use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use zeroize::Zeroizing;

use crate::model::{AppData, TreeNode};

type HmacSha256 = Hmac<Sha256>;

pub const ENC_PREFIX_V1: &str = "enc:v1:";
pub const ENC_PREFIX_V2: &str = "enc:v2:";
/// Backwards-compatible alias pointing to the current encryption prefix check helper.
pub const ENC_PREFIX: &str = ENC_PREFIX_V2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultError {
    KeyCorrupt(String),
    KeyIo(String),
    MalformedCiphertext,
    MacMismatch,
    InvalidUtf8,
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::KeyCorrupt(m) => write!(f, "Vault 密钥损坏: {m}"),
            VaultError::KeyIo(m) => write!(f, "Vault 密钥读写失败: {m}"),
            VaultError::MalformedCiphertext => write!(f, "密文格式非法"),
            VaultError::MacMismatch => write!(f, "密文完整性校验失败（密钥不匹配或被篡改）"),
            VaultError::InvalidUtf8 => write!(f, "解密结果不是合法 UTF-8"),
        }
    }
}

enum KeySlot {
    Ready([u8; 32]),
    Degraded(String),
}

static MASTER_KEY: OnceLock<KeySlot> = OnceLock::new();
static VAULT_WARNINGS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn record_vault_warning(msg: String) {
    let lock = VAULT_WARNINGS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut list) = lock.lock()
        && list.len() < 32
        && !list.iter().any(|existing| existing == &msg)
    {
        list.push(msg);
    }
}

/// Returns any critical vault health error (e.g. corrupt `vault.key`) so the UI can warn and block overwrites.
pub fn vault_health_error() -> Option<String> {
    match master_key_slot() {
        KeySlot::Ready(_) => None,
        KeySlot::Degraded(err) => Some(err.clone()),
    }
}

/// Drains accumulated decryption/integrity warnings for UI alerting.
pub fn take_vault_warnings() -> Vec<String> {
    let lock = VAULT_WARNINGS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut list) = lock.lock() {
        std::mem::take(&mut *list)
    } else {
        Vec::new()
    }
}

/// Returns true if a string is already encrypted by either v1 or v2 format.
pub fn is_encrypted_value(value: &str) -> bool {
    value.starts_with(ENC_PREFIX_V2) || value.starts_with(ENC_PREFIX_V1)
}

fn vault_key_path() -> PathBuf {
    crate::storage::app_data_dir().join("vault.key")
}

/// Generates a 256-bit key mixing OS CSPRNG (via UUIDv4) + timestamp + process entropy via SHA-256.
fn generate_random_key() -> Zeroizing<[u8; 32]> {
    let mut hasher = Sha256::new();
    hasher.update(b"wepost-keygen-v2");
    hasher.update(uuid::Uuid::new_v4().as_bytes());
    hasher.update(uuid::Uuid::new_v4().as_bytes());
    hasher.update(uuid::Uuid::new_v4().as_bytes());
    hasher.update(std::process::id().to_le_bytes());
    if let Ok(d) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        hasher.update(d.as_nanos().to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&digest);
    key
}

fn decode_key_hex(raw: &str) -> Option<[u8; 32]> {
    let bytes = Zeroizing::new(hex::decode(raw.trim()).ok()?);
    if bytes.len() != 32 {
        return None;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Some(key)
}

/// RFC 5869 HKDF-SHA256 Extract + Expand (single 32-byte block) for strict key separation.
pub fn hkdf_sha256_32(ikm: &[u8], salt: &[u8], info: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut extract =
        <HmacSha256 as Mac>::new_from_slice(if salt.is_empty() { &[0u8; 32] } else { salt })
            .expect("HMAC accepts any key size");
    extract.update(ikm);
    let mut prk = Zeroizing::new([0u8; 32]);
    prk.copy_from_slice(&extract.finalize().into_bytes());

    let mut expand =
        <HmacSha256 as Mac>::new_from_slice(prk.as_slice()).expect("HMAC accepts any key size");
    expand.update(info);
    expand.update(&[1u8]);
    let okm = expand.finalize().into_bytes();
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&okm);
    out
}

/// Optional macOS Keychain lookup/store (enabled when `WEPOST_USE_KEYCHAIN=1` and non-portable mode).
#[cfg(target_os = "macos")]
fn try_load_or_store_macos_keychain(fallback_key: Option<[u8; 32]>) -> Option<[u8; 32]> {
    if std::env::var("WEPOST_USE_KEYCHAIN").ok().as_deref() != Some("1") {
        return None;
    }
    let service = "com.wepost.gpui.vault";
    let account = "master-key";
    if let Ok(out) = std::process::Command::new("security")
        .args(["find-generic-password", "-s", service, "-a", account, "-w"])
        .output()
        && out.status.success()
    {
        let raw = Zeroizing::new(String::from_utf8_lossy(&out.stdout).into_owned());
        if let Some(k) = decode_key_hex(&raw) {
            return Some(k);
        }
    }
    if let Some(k) = fallback_key {
        let hex_key = Zeroizing::new(hex::encode(k));
        let _ = std::process::Command::new("security")
            .args([
                "add-generic-password",
                "-U",
                "-s",
                service,
                "-a",
                account,
                "-w",
                hex_key.as_str(),
            ])
            .output();
        return Some(k);
    }
    None
}

fn load_or_create_key_checked(path: &Path) -> Result<[u8; 32], VaultError> {
    // 1. Explicit env override for CI / enterprise KMS injection
    if let Ok(env_key) = std::env::var("WEPOST_VAULT_KEY") {
        let trimmed = env_key.trim();
        if !trimmed.is_empty() {
            return decode_key_hex(trimmed).ok_or_else(|| {
                VaultError::KeyCorrupt(
                    "环境变量 WEPOST_VAULT_KEY 不是合法的 64 位十六进制密钥".into(),
                )
            });
        }
    }

    // 2. Optional macOS Keychain integration
    #[cfg(target_os = "macos")]
    if let Some(k) = try_load_or_store_macos_keychain(None) {
        return Ok(k);
    }

    // 3. If vault.key already exists on disk, NEVER overwrite or silently degrade to an ephemeral key!
    if path.exists() {
        let raw = Zeroizing::new(fs::read_to_string(path).map_err(|e| {
            VaultError::KeyIo(format!("读取密钥文件 {} 失败: {e}", path.display()))
        })?);
        return decode_key_hex(&raw).ok_or_else(|| {
            VaultError::KeyCorrupt(format!(
                "密钥文件 {} 内容损坏或长度非法，已拒绝覆盖并阻止静默降级",
                path.display()
            ))
        });
    }

    let key = generate_random_key();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            VaultError::KeyIo(format!("创建密钥目录 {} 失败: {e}", parent.display()))
        })?;
    }

    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    match opts.open(path) {
        Ok(mut file) => {
            let encoded = Zeroizing::new(hex::encode(*key));
            file.write_all(encoded.as_bytes()).map_err(|e| {
                VaultError::KeyIo(format!("写入密钥文件 {} 失败: {e}", path.display()))
            })?;
            file.sync_all().map_err(|e| {
                VaultError::KeyIo(format!("同步密钥文件 {} 失败: {e}", path.display()))
            })?;
            #[cfg(target_os = "macos")]
            {
                let _ = try_load_or_store_macos_keychain(Some(*key));
            }
            Ok(*key)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let raw = Zeroizing::new(fs::read_to_string(path).map_err(|re| {
                VaultError::KeyIo(format!("并发读取密钥文件 {} 失败: {re}", path.display()))
            })?);
            decode_key_hex(&raw).ok_or_else(|| {
                VaultError::KeyCorrupt(format!("并发创建的密钥文件 {} 无法解码", path.display()))
            })
        }
        Err(e) => Err(VaultError::KeyIo(format!(
            "创建密钥文件 {} 失败: {e}",
            path.display()
        ))),
    }
}

fn master_key_slot() -> &'static KeySlot {
    MASTER_KEY.get_or_init(|| {
        let path = vault_key_path();
        match load_or_create_key_checked(&path) {
            Ok(k) => KeySlot::Ready(k),
            Err(e) => {
                let msg = e.to_string();
                eprintln!("[WePost vault] CRITICAL: {msg}");
                record_vault_warning(msg.clone());
                KeySlot::Degraded(msg)
            }
        }
    })
}

fn keystream_block_v1(key: &[u8; 32], nonce: &[u8; 16], counter: u32) -> Zeroizing<[u8; 32]> {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(b"wepost-ctr-v1");
    mac.update(nonce);
    mac.update(&counter.to_be_bytes());
    let out = mac.finalize().into_bytes();
    let mut block = Zeroizing::new([0u8; 32]);
    block.copy_from_slice(&out);
    block
}

fn verify_auth_tag_v1(key: &[u8; 32], nonce: &[u8; 16], ct: &[u8], tag: &[u8]) -> bool {
    if tag.len() != 16 {
        return false;
    }
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(b"wepost-mac-v1");
    mac.update(nonce);
    mac.update(ct);
    mac.verify_truncated_left(tag).is_ok()
}

fn derive_v2_subkeys(
    master: &[u8; 32],
    nonce: &[u8; 16],
) -> (Zeroizing<[u8; 32]>, Zeroizing<[u8; 32]>) {
    let enc_key = hkdf_sha256_32(master, nonce, b"wepost-v2-enc");
    let mac_key = hkdf_sha256_32(master, nonce, b"wepost-v2-mac");
    (enc_key, mac_key)
}

fn keystream_block_v2(enc_key: &[u8; 32], nonce: &[u8; 16], counter: u32) -> Zeroizing<[u8; 32]> {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(enc_key).expect("HMAC accepts any key size");
    mac.update(b"wepost-ctr-v2");
    mac.update(nonce);
    mac.update(&counter.to_be_bytes());
    let out = mac.finalize().into_bytes();
    let mut block = Zeroizing::new([0u8; 32]);
    block.copy_from_slice(&out);
    block
}

fn auth_tag_v2(mac_key: &[u8; 32], nonce: &[u8; 16], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(mac_key).expect("HMAC accepts any key size");
    mac.update(b"wepost-mac-v2");
    mac.update(nonce);
    mac.update(&(aad.len() as u32).to_be_bytes());
    mac.update(aad);
    mac.update(&(ct.len() as u64).to_be_bytes());
    mac.update(ct);
    let out = mac.finalize().into_bytes();
    let mut tag = [0u8; 16];
    tag.copy_from_slice(&out[..16]);
    tag
}

fn verify_auth_tag_v2(
    mac_key: &[u8; 32],
    nonce: &[u8; 16],
    aad: &[u8],
    ct: &[u8],
    tag: &[u8],
) -> bool {
    if tag.len() != 16 {
        return false;
    }
    let mut mac = <HmacSha256 as Mac>::new_from_slice(mac_key).expect("HMAC accepts any key size");
    mac.update(b"wepost-mac-v2");
    mac.update(nonce);
    mac.update(&(aad.len() as u32).to_be_bytes());
    mac.update(aad);
    mac.update(&(ct.len() as u64).to_be_bytes());
    mac.update(ct);
    mac.verify_truncated_left(tag).is_ok()
}

pub fn encrypt_secret_with_aad(plain: &str, aad: &str) -> Result<String, VaultError> {
    if plain.is_empty() || is_encrypted_value(plain) {
        return Ok(plain.to_string());
    }
    let key = match master_key_slot() {
        KeySlot::Ready(k) => k,
        KeySlot::Degraded(err) => return Err(VaultError::KeyCorrupt(err.clone())),
    };
    encrypt_with_raw_key(key, plain, aad.as_bytes())
}

fn encrypt_with_raw_key(key: &[u8; 32], plain: &str, aad: &[u8]) -> Result<String, VaultError> {
    let nonce = *uuid::Uuid::new_v4().as_bytes();
    let (enc_key, mac_key) = derive_v2_subkeys(key, &nonce);
    let pt = plain.as_bytes();
    let mut ct = vec![0u8; pt.len()];
    for (block_idx, chunk) in pt.chunks(32).enumerate() {
        let ks = keystream_block_v2(&enc_key, &nonce, block_idx as u32);
        let offset = block_idx * 32;
        for (i, b) in chunk.iter().enumerate() {
            ct[offset + i] = b ^ ks[i];
        }
    }
    let tag = auth_tag_v2(&mac_key, &nonce, aad, &ct);
    Ok(format!(
        "{ENC_PREFIX_V2}{}:{}:{}",
        hex::encode(nonce),
        hex::encode(ct),
        hex::encode(tag)
    ))
}

/// Encrypts a secret using v2 (HKDF key-separated EtM). If the vault is degraded, refuses to
/// encrypt with an ephemeral key and leaves the value untouched while recording an alert.
pub fn encrypt_secret(plain: &str) -> String {
    match encrypt_secret_with_aad(plain, "") {
        Ok(v) => v,
        Err(e) => {
            record_vault_warning(format!("加密跳过（保护原数据不丢失）: {e}"));
            plain.to_string()
        }
    }
}

pub fn decrypt_secret_checked(value: &str) -> Result<String, VaultError> {
    decrypt_secret_with_aad_checked(value, "")
}

pub fn decrypt_secret_with_aad_checked(value: &str, aad: &str) -> Result<String, VaultError> {
    if !is_encrypted_value(value) {
        return Ok(value.to_string());
    }
    let key = match master_key_slot() {
        KeySlot::Ready(k) => k,
        KeySlot::Degraded(err) => return Err(VaultError::KeyCorrupt(err.clone())),
    };
    decrypt_with_raw_key(key, value, aad.as_bytes())
}

fn decrypt_with_raw_key(key: &[u8; 32], value: &str, aad: &[u8]) -> Result<String, VaultError> {
    let (is_v2, rest) = if let Some(r) = value.strip_prefix(ENC_PREFIX_V2) {
        (true, r)
    } else if let Some(r) = value.strip_prefix(ENC_PREFIX_V1) {
        (false, r)
    } else {
        return Ok(value.to_string());
    };

    let mut parts = rest.split(':');
    let (Some(nonce_hex), Some(ct_hex), Some(tag_hex)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(VaultError::MalformedCiphertext);
    };
    if parts.next().is_some() {
        return Err(VaultError::MalformedCiphertext);
    }
    let (Ok(nonce_vec), Ok(ct), Ok(tag_vec)) = (
        hex::decode(nonce_hex),
        hex::decode(ct_hex),
        hex::decode(tag_hex),
    ) else {
        return Err(VaultError::MalformedCiphertext);
    };
    if nonce_vec.len() != 16 || tag_vec.len() != 16 {
        return Err(VaultError::MalformedCiphertext);
    }
    let mut nonce = [0u8; 16];
    nonce.copy_from_slice(&nonce_vec);

    let mut pt = Zeroizing::new(vec![0u8; ct.len()]);
    if is_v2 {
        let (enc_key, mac_key) = derive_v2_subkeys(key, &nonce);
        if !verify_auth_tag_v2(&mac_key, &nonce, aad, &ct, &tag_vec) {
            return Err(VaultError::MacMismatch);
        }
        for (block_idx, chunk) in ct.chunks(32).enumerate() {
            let ks = keystream_block_v2(&enc_key, &nonce, block_idx as u32);
            let offset = block_idx * 32;
            for (i, b) in chunk.iter().enumerate() {
                pt[offset + i] = b ^ ks[i];
            }
        }
    } else {
        if !verify_auth_tag_v1(key, &nonce, &ct, &tag_vec) {
            return Err(VaultError::MacMismatch);
        }
        for (block_idx, chunk) in ct.chunks(32).enumerate() {
            let ks = keystream_block_v1(key, &nonce, block_idx as u32);
            let offset = block_idx * 32;
            for (i, b) in chunk.iter().enumerate() {
                pt[offset + i] = b ^ ks[i];
            }
        }
    }

    String::from_utf8(pt.to_vec()).map_err(|_| VaultError::InvalidUtf8)
}

/// Compatibility helper that records any integrity/key failure into `VAULT_WARNINGS` so the UI alerts the user.
pub fn decrypt_secret(value: &str) -> String {
    match decrypt_secret_checked(value) {
        Ok(plain) => plain,
        Err(e) => {
            record_vault_warning(format!("凭据解密失败: {e}"));
            value.to_string()
        }
    }
}

/// Encrypts a secret with field-level AAD context binding; if the vault is degraded, leaves untouched.
pub fn encrypt_secret_aad(plain: &str, aad: &str) -> String {
    match encrypt_secret_with_aad(plain, aad) {
        Ok(v) => v,
        Err(e) => {
            record_vault_warning(format!("加密跳过（保护原数据不丢失）: {e}"));
            plain.to_string()
        }
    }
}

/// Decrypts a secret with field-level AAD, falling back to empty AAD for legacy ciphertexts.
pub fn decrypt_secret_aad(value: &str, aad: &str) -> String {
    if !is_encrypted_value(value) {
        return value.to_string();
    }
    match decrypt_secret_with_aad_checked(value, aad) {
        Ok(plain) => plain,
        Err(VaultError::MacMismatch) if !aad.is_empty() => match decrypt_secret_checked(value) {
            Ok(plain) => plain,
            Err(e) => {
                record_vault_warning(format!("凭据解密失败: {e}"));
                value.to_string()
            }
        },
        Err(e) => {
            record_vault_warning(format!("凭据解密失败: {e}"));
            value.to_string()
        }
    }
}

pub fn is_sensitive_env_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.contains("token")
        || k.contains("secret")
        || k.contains("password")
        || k.contains("passwd")
        || k.contains("apikey")
        || k.contains("api_key")
        || k.contains("private")
        || k.contains("private_key")
        || k.contains("access_key")
        || k.contains("auth")
        || k.contains("bearer")
        || k.contains("cookie")
        || k.contains("session")
        || k.contains("jwt")
        || k.contains("credential")
        || k.contains("signature")
        || k.contains("client_secret")
}

pub fn is_sensitive_header_name(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n == "authorization"
        || n == "proxy-authorization"
        || n == "cookie"
        || n == "set-cookie"
        || n == "x-api-key"
        || n == "api-key"
        || n == "x-auth-token"
        || n == "x-access-token"
        || n == "x-secret-key"
        || n == "x-session-token"
        || n == "x-csrf-token"
        || n.ends_with("-token")
        || n.ends_with("-secret")
        || n.ends_with("-api-key")
}

fn encrypt_node_secrets(scope: &str, node: &mut TreeNode) {
    let nid = &node.id;
    if let Some(auth) = node.auth.as_mut() {
        if let Some(t) = auth.token.as_mut() {
            *t = encrypt_secret_aad(t, &format!("{scope}:{nid}:auth:token"));
        }
        if let Some(p) = auth.password.as_mut() {
            *p = encrypt_secret_aad(p, &format!("{scope}:{nid}:auth:password"));
        }
        if let Some(v) = auth.api_key_value.as_mut() {
            *v = encrypt_secret_aad(v, &format!("{scope}:{nid}:auth:api_key_value"));
        }
        if let Some(s) = auth.oauth2_client_secret.as_mut() {
            *s = encrypt_secret_aad(s, &format!("{scope}:{nid}:auth:oauth2_client_secret"));
        }
        if let Some(s) = auth.aws_secret_key.as_mut() {
            *s = encrypt_secret_aad(s, &format!("{scope}:{nid}:auth:aws_secret_key"));
        }
        if let Some(s) = auth.aws_session_token.as_mut() {
            *s = encrypt_secret_aad(s, &format!("{scope}:{nid}:auth:aws_session_token"));
        }
        if let Some(s) = auth.oauth2_pkce_verifier.as_mut() {
            *s = encrypt_secret_aad(s, &format!("{scope}:{nid}:auth:oauth2_pkce_verifier"));
        }
    }
    for h in &mut node.headers {
        if is_sensitive_header_name(&h.key) && !h.value.trim().starts_with("{{") {
            h.value = encrypt_secret_aad(&h.value, &format!("{scope}:{nid}:hdr:{}", h.key));
        }
    }
    for p in &mut node.params {
        if is_sensitive_env_key(&p.key) && !p.value.trim().starts_with("{{") {
            p.value = encrypt_secret_aad(&p.value, &format!("{scope}:{nid}:param:{}", p.key));
        }
    }
    for p in &mut node.form_params {
        if is_sensitive_env_key(&p.key) && !p.value.trim().starts_with("{{") {
            p.value = encrypt_secret_aad(&p.value, &format!("{scope}:{nid}:form:{}", p.key));
        }
    }
}

fn decrypt_node_secrets(scope: &str, node: &mut TreeNode) {
    let nid = &node.id;
    if let Some(auth) = node.auth.as_mut() {
        if let Some(t) = auth.token.as_mut() {
            *t = decrypt_secret_aad(t, &format!("{scope}:{nid}:auth:token"));
        }
        if let Some(p) = auth.password.as_mut() {
            *p = decrypt_secret_aad(p, &format!("{scope}:{nid}:auth:password"));
        }
        if let Some(v) = auth.api_key_value.as_mut() {
            *v = decrypt_secret_aad(v, &format!("{scope}:{nid}:auth:api_key_value"));
        }
        if let Some(s) = auth.oauth2_client_secret.as_mut() {
            *s = decrypt_secret_aad(s, &format!("{scope}:{nid}:auth:oauth2_client_secret"));
        }
        if let Some(s) = auth.aws_secret_key.as_mut() {
            *s = decrypt_secret_aad(s, &format!("{scope}:{nid}:auth:aws_secret_key"));
        }
        if let Some(s) = auth.aws_session_token.as_mut() {
            *s = decrypt_secret_aad(s, &format!("{scope}:{nid}:auth:aws_session_token"));
        }
        if let Some(s) = auth.oauth2_pkce_verifier.as_mut() {
            *s = decrypt_secret_aad(s, &format!("{scope}:{nid}:auth:oauth2_pkce_verifier"));
        }
    }
    for h in &mut node.headers {
        if is_encrypted_value(&h.value) {
            h.value = decrypt_secret_aad(&h.value, &format!("{scope}:{nid}:hdr:{}", h.key));
        }
    }
    for p in &mut node.params {
        if is_encrypted_value(&p.value) {
            p.value = decrypt_secret_aad(&p.value, &format!("{scope}:{nid}:param:{}", p.key));
        }
    }
    for p in &mut node.form_params {
        if is_encrypted_value(&p.value) {
            p.value = decrypt_secret_aad(&p.value, &format!("{scope}:{nid}:form:{}", p.key));
        }
    }
}

/// Returns a cloned `AppData` with sensitive credentials encrypted for safe disk storage.
pub fn encrypt_app_data_for_disk(data: &AppData) -> AppData {
    let mut out = data.clone();
    out.proxy_config.password =
        encrypt_secret_aad(&out.proxy_config.password, "global:proxy:password");
    for prof in &mut out.proxy_profiles {
        prof.config.password = encrypt_secret_aad(
            &prof.config.password,
            &format!("proxy_profile:{}:password", prof.id),
        );
    }
    for preset in &mut out.saved_proxy_presets {
        preset.password = encrypt_secret_aad(
            &preset.password,
            &format!("saved_proxy_preset:{}:password", preset.id),
        );
    }
    for (req_id, ov) in &mut out.request_proxy_overrides {
        ov.proxy_password = encrypt_secret_aad(
            &ov.proxy_password,
            &format!("req_proxy:{req_id}:proxy_password"),
        );
        ov.ssh_password = encrypt_secret_aad(
            &ov.ssh_password,
            &format!("req_proxy:{req_id}:ssh_password"),
        );
    }
    for cookie in &mut out.cookies {
        cookie.value = encrypt_secret_aad(
            &cookie.value,
            &format!("cookie:{}:{}:value", cookie.domain, cookie.name),
        );
    }
    for ws in &mut out.workspaces {
        let ws_scope = format!("ws:{}", ws.id);
        for env in &mut ws.envs {
            for (k, v) in env.vars.iter_mut() {
                if is_sensitive_env_key(k) {
                    *v = encrypt_secret_aad(v, &format!("{ws_scope}:env:{}:{k}", env.id));
                }
            }
        }
        for node in &mut ws.nodes {
            encrypt_node_secrets(&ws_scope, node);
        }
    }
    for node in &mut out.trash {
        encrypt_node_secrets("trash", node);
    }
    out
}

/// Decrypts any `enc:v1:...` / `enc:v2:...` secrets in-place after loading from disk.
pub fn decrypt_app_data_in_place(data: &mut AppData) {
    data.proxy_config.password =
        decrypt_secret_aad(&data.proxy_config.password, "global:proxy:password");
    for prof in &mut data.proxy_profiles {
        prof.config.password = decrypt_secret_aad(
            &prof.config.password,
            &format!("proxy_profile:{}:password", prof.id),
        );
    }
    for preset in &mut data.saved_proxy_presets {
        if is_encrypted_value(&preset.password) {
            preset.password = decrypt_secret_aad(
                &preset.password,
                &format!("saved_proxy_preset:{}:password", preset.id),
            );
        }
    }
    for (req_id, ov) in &mut data.request_proxy_overrides {
        if is_encrypted_value(&ov.proxy_password) {
            ov.proxy_password = decrypt_secret_aad(
                &ov.proxy_password,
                &format!("req_proxy:{req_id}:proxy_password"),
            );
        }
        if is_encrypted_value(&ov.ssh_password) {
            ov.ssh_password = decrypt_secret_aad(
                &ov.ssh_password,
                &format!("req_proxy:{req_id}:ssh_password"),
            );
        }
    }
    for cookie in &mut data.cookies {
        if is_encrypted_value(&cookie.value) {
            cookie.value = decrypt_secret_aad(
                &cookie.value,
                &format!("cookie:{}:{}:value", cookie.domain, cookie.name),
            );
        }
    }
    for ws in &mut data.workspaces {
        let ws_scope = format!("ws:{}", ws.id);
        for env in &mut ws.envs {
            for (k, v) in env.vars.iter_mut() {
                if is_encrypted_value(v) {
                    *v = decrypt_secret_aad(v, &format!("{ws_scope}:env:{}:{k}", env.id));
                }
            }
        }
        for node in &mut ws.nodes {
            decrypt_node_secrets(&ws_scope, node);
        }
    }
    for node in &mut data.trash {
        decrypt_node_secrets("trash", node);
    }
}

/// Pure-Rust PBKDF2-HMAC-SHA256 master passphrase derivation (#316).
pub fn derive_master_key_pbkdf2(
    passphrase: &[u8],
    salt: &[u8],
    iterations: u32,
) -> zeroize::Zeroizing<[u8; 32]> {
    let iters = iterations.max(1);
    let mut u = [0u8; 32];
    let mut t = [0u8; 32];
    let mut mac = <HmacSha256 as Mac>::new_from_slice(passphrase).expect("HMAC key");
    mac.update(salt);
    mac.update(&1u32.to_be_bytes());
    u.copy_from_slice(&mac.finalize().into_bytes());
    t.copy_from_slice(&u);
    for _ in 1..iters {
        let mut m = <HmacSha256 as Mac>::new_from_slice(passphrase).expect("HMAC key");
        m.update(&u);
        u.copy_from_slice(&m.finalize().into_bytes());
        for i in 0..32 {
            t[i] ^= u[i];
        }
    }
    zeroize::Zeroizing::new(t)
}

/// Key-ID tagged encryption for master key rotation (#308): `enc:kid:<kid>:<v2_payload>`.
pub fn encrypt_with_kid(
    kid: &str,
    key: &[u8; 32],
    plaintext: &str,
    aad: &[u8],
) -> Result<String, VaultError> {
    let inner = encrypt_with_raw_key(key, plaintext, aad)?;
    Ok(format!("enc:kid:{kid}:{inner}"))
}

/// Decrypt a key-ID tagged ciphertext by looking up `kid` in a key ring (#308).
pub fn decrypt_with_keyring(
    keyring: &std::collections::HashMap<String, [u8; 32]>,
    ciphertext: &str,
    aad: &[u8],
) -> Result<String, VaultError> {
    if let Some(rest) = ciphertext.strip_prefix("enc:kid:")
        && let Some((kid, inner)) = rest.split_once(':')
    {
        let key = keyring.get(kid).ok_or(VaultError::MacMismatch)?;
        return decrypt_with_raw_key(key, inner, aad);
    }
    Err(VaultError::MalformedCiphertext)
}

/// Cross-platform strict owner-only file permission hardening (Unix `0o600` / Windows `icacls`) (#309).
pub fn harden_file_permissions_platform(path: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("设置 0600 权限失败: {e}"))?;
    }
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").unwrap_or_default();
        if !user.is_empty() {
            let _ = std::process::Command::new("icacls")
                .arg(path)
                .args(["/inheritance:r", "/grant:r", &format!("{user}:(R,W)")])
                .output();
        }
    }
    Ok(())
}

/// Encrypt sensitive fields inside `AppData.history` entries before persisting (#310).
pub fn encrypt_history_entries(entries: &mut [crate::model::HistoryEntry]) {
    for h in entries {
        for hdr in &mut h.request_headers {
            if is_sensitive_header_name(&hdr.key) {
                let aad = format!("history:{}:hdr:{}", h.id, hdr.key.to_ascii_lowercase());
                hdr.value = encrypt_secret_aad(&hdr.value, &aad);
            }
        }
        if let Some(ref mut rb) = h.request_body
            && !rb.is_empty()
        {
            let aad = format!("history:{}:req_body", h.id);
            *rb = encrypt_secret_aad(rb, &aad);
        }
    }
}

/// Decrypt sensitive fields inside `AppData.history` entries after loading (#310).
pub fn decrypt_history_entries(entries: &mut [crate::model::HistoryEntry]) {
    for h in entries {
        for hdr in &mut h.request_headers {
            let aad = format!("history:{}:hdr:{}", h.id, hdr.key.to_ascii_lowercase());
            hdr.value = decrypt_secret_aad(&hdr.value, &aad);
        }
        if let Some(ref mut rb) = h.request_body {
            let aad = format!("history:{}:req_body", h.id);
            *rb = decrypt_secret_aad(rb, &aad);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CookieRecord, KVItem};

    #[test]
    fn roundtrip_encrypt_decrypt_secret() {
        let secret = "sk-live-super-secret-token-2026!@#";
        let enc = encrypt_secret(secret);
        assert!(enc.starts_with(ENC_PREFIX_V2));
        assert_ne!(enc, secret);
        assert_eq!(encrypt_secret(&enc), enc);
        assert_eq!(decrypt_secret(&enc), secret);
        assert_eq!(decrypt_secret_checked(&enc).unwrap(), secret);
    }

    #[test]
    fn aad_binding_rejects_mismatched_context() {
        let key = [0x42u8; 32];
        let enc = encrypt_with_raw_key(&key, "secret-value", b"node:1:token").unwrap();
        assert_eq!(
            decrypt_with_raw_key(&key, &enc, b"node:1:token").unwrap(),
            "secret-value"
        );
        assert_eq!(
            decrypt_with_raw_key(&key, &enc, b"node:2:token").unwrap_err(),
            VaultError::MacMismatch
        );
    }

    #[test]
    fn v1_ciphertext_still_decrypts_cleanly() {
        let key = [0x11u8; 32];
        let nonce = [0x22u8; 16];
        let pt = b"legacy-v1-secret";
        let ks = keystream_block_v1(&key, &nonce, 0);
        let ct: Vec<u8> = pt.iter().enumerate().map(|(i, b)| b ^ ks[i]).collect();
        let mut mac = <HmacSha256 as Mac>::new_from_slice(&key).unwrap();
        mac.update(b"wepost-mac-v1");
        mac.update(&nonce);
        mac.update(&ct);
        let tag = &mac.finalize().into_bytes()[..16];
        let enc = format!(
            "{ENC_PREFIX_V1}{}:{}:{}",
            hex::encode(nonce),
            hex::encode(&ct),
            hex::encode(tag)
        );
        assert_eq!(
            decrypt_with_raw_key(&key, &enc, b"").unwrap(),
            "legacy-v1-secret"
        );
    }

    #[test]
    fn tampered_ciphertext_does_not_decrypt() {
        let enc = encrypt_secret("my-password");
        let tampered = format!("{}00", &enc[..enc.len() - 2]);
        assert_eq!(
            decrypt_secret_checked(&tampered).unwrap_err(),
            VaultError::MacMismatch
        );
        assert_eq!(decrypt_secret(&tampered), tampered);
    }

    #[test]
    fn rejects_extra_trailing_colon_segments() {
        let enc = encrypt_secret("sensitive-value");
        let with_extra = format!("{enc}:extra");
        assert_eq!(
            decrypt_secret_checked(&with_extra).unwrap_err(),
            VaultError::MalformedCiphertext
        );
    }

    #[test]
    fn sensitive_env_key_matches_expanded_keywords() {
        for k in [
            "AUTH_HEADER",
            "bearerValue",
            "session_cookie",
            "user_session",
            "jwt_payload",
            "db_credential",
            "aws_access_key",
            "rsa_private_key",
            "API_TOKEN",
        ] {
            assert!(is_sensitive_env_key(k), "expected sensitive: {k}");
        }
        assert!(!is_sensitive_env_key("baseUrl"));
        assert!(!is_sensitive_env_key("pageSize"));
    }

    #[test]
    fn encrypts_and_decrypts_cookies_headers_params_and_form() {
        let mut data = AppData::default();
        data.cookies.push(CookieRecord {
            id: "c1".into(),
            domain: "example.com".into(),
            name: "sid".into(),
            value: "cookie-secret-val".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            same_site: None,
            expires_at: None,
            host_only: false,
        });
        data.workspaces[0].nodes[1].headers.push(KVItem {
            id: "h_auth".into(),
            key: "Authorization".into(),
            value: "Bearer super-secret-jwt".into(),
            enabled: true,
            description: None,
        });
        data.workspaces[0].nodes[1].headers.push(KVItem {
            id: "h_api".into(),
            key: "X-Api-Key".into(),
            value: "api-key-999".into(),
            enabled: true,
            description: None,
        });
        data.workspaces[0].nodes[1].params.push(KVItem {
            id: "q_tok".into(),
            key: "api_key".into(),
            value: "query-secret-123".into(),
            enabled: true,
            description: None,
        });
        data.workspaces[0].nodes[1].form_params.push(KVItem {
            id: "f_pwd".into(),
            key: "client_secret".into(),
            value: "form-secret-456".into(),
            enabled: true,
            description: None,
        });

        let mut encrypted = encrypt_app_data_for_disk(&data);
        assert!(is_encrypted_value(&encrypted.cookies[0].value));
        let auth_h = encrypted.workspaces[0].nodes[1]
            .headers
            .iter()
            .find(|h| h.key == "Authorization")
            .unwrap();
        assert!(is_encrypted_value(&auth_h.value));
        let q_tok = encrypted.workspaces[0].nodes[1]
            .params
            .iter()
            .find(|p| p.key == "api_key")
            .unwrap();
        assert!(is_encrypted_value(&q_tok.value));
        let f_pwd = encrypted.workspaces[0].nodes[1]
            .form_params
            .iter()
            .find(|p| p.key == "client_secret")
            .unwrap();
        assert!(is_encrypted_value(&f_pwd.value));

        decrypt_app_data_in_place(&mut encrypted);
        assert_eq!(encrypted.cookies[0].value, "cookie-secret-val");
        assert_eq!(
            encrypted.workspaces[0].nodes[1]
                .params
                .iter()
                .find(|p| p.key == "api_key")
                .unwrap()
                .value,
            "query-secret-123"
        );
        assert_eq!(
            encrypted.workspaces[0].nodes[1]
                .form_params
                .iter()
                .find(|p| p.key == "client_secret")
                .unwrap()
                .value,
            "form-secret-456"
        );
    }

    #[test]
    fn key_creation_atomic_and_corrupt_key_returns_error_without_clobbering() {
        let dir = std::env::temp_dir().join(format!("wepost_vault_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("vault.key");

        let k1 = load_or_create_key_checked(&key_path).unwrap();
        let k2 = load_or_create_key_checked(&key_path).unwrap();
        assert_eq!(k1, k2);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let corrupt_path = dir.join("corrupt.key");
        fs::write(&corrupt_path, "not-valid-hex!!!").unwrap();
        let err = load_or_create_key_checked(&corrupt_path).unwrap_err();
        assert!(matches!(err, VaultError::KeyCorrupt(_)));
        assert_eq!(
            fs::read_to_string(&corrupt_path).unwrap(),
            "not-valid-hex!!!"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
