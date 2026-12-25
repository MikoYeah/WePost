//! Cross-platform at-rest credential encryption for WePost (`enc:v1:...`).
//! Uses a local 256-bit master key (`vault.key`, 0600 on Unix) with HMAC-SHA256-CTR + Encrypt-then-MAC.

use crate::model::{AppData, TreeNode};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

type HmacSha256 = Hmac<Sha256>;

const ENC_PREFIX: &str = "enc:v1:";

static MASTER_KEY: OnceLock<[u8; 32]> = OnceLock::new();

fn vault_key_path() -> PathBuf {
    crate::storage::app_data_dir().join("vault.key")
}

fn generate_random_key() -> [u8; 32] {
    // Generate a fresh 256-bit key from two UUID v4s hashed with SHA-256
    let mut hasher = Sha256::new();
    hasher.update(uuid::Uuid::new_v4().as_bytes());
    hasher.update(uuid::Uuid::new_v4().as_bytes());
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn decode_key_hex(raw: &str) -> Option<[u8; 32]> {
    let bytes = hex::decode(raw.trim()).ok()?;
    if bytes.len() != 32 {
        return None;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Some(key)
}

fn load_or_create_key_at(path: &Path) -> [u8; 32] {
    // If vault.key already exists on disk, NEVER overwrite it even if reading/decoding fails.
    if path.exists() {
        match fs::read_to_string(path) {
            Ok(raw) => {
                if let Some(key) = decode_key_hex(&raw) {
                    return key;
                }
                eprintln!(
                    "[WePost vault] ERROR: existing vault key at {} is invalid; refusing to overwrite",
                    path.display()
                );
            }
            Err(e) => {
                eprintln!(
                    "[WePost vault] ERROR: failed to read existing vault key at {}: {e}; refusing to overwrite",
                    path.display()
                );
            }
        }
        return generate_random_key();
    }

    let key = generate_random_key();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    // Create vault.key atomically with 0o600 permissions on Unix (no chmod race window).
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    match opts.open(path) {
        Ok(mut file) => {
            if let Err(e) = file.write_all(hex::encode(key).as_bytes()) {
                eprintln!(
                    "[WePost vault] ERROR: failed to write vault key at {}: {e}",
                    path.display()
                );
            } else {
                let _ = file.sync_all();
            }
            key
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if let Ok(raw) = fs::read_to_string(path)
                && let Some(existing) = decode_key_hex(&raw)
            {
                return existing;
            }
            eprintln!(
                "[WePost vault] ERROR: vault key at {} exists but could not be decoded; refusing to overwrite",
                path.display()
            );
            key
        }
        Err(e) => {
            eprintln!(
                "[WePost vault] ERROR: failed to create vault key at {}: {e}",
                path.display()
            );
            key
        }
    }
}

fn master_key() -> &'static [u8; 32] {
    MASTER_KEY.get_or_init(|| {
        let path = vault_key_path();
        load_or_create_key_at(&path)
    })
}

fn keystream_block(key: &[u8; 32], nonce: &[u8; 16], counter: u32) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(b"wepost-ctr-v1");
    mac.update(nonce);
    mac.update(&counter.to_be_bytes());
    let out = mac.finalize().into_bytes();
    let mut block = [0u8; 32];
    block.copy_from_slice(&out);
    block
}

fn auth_tag(key: &[u8; 32], nonce: &[u8; 16], ct: &[u8]) -> [u8; 16] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(b"wepost-mac-v1");
    mac.update(nonce);
    mac.update(ct);
    let out = mac.finalize().into_bytes();
    let mut tag = [0u8; 16];
    tag.copy_from_slice(&out[..16]);
    tag
}

fn verify_auth_tag(key: &[u8; 32], nonce: &[u8; 16], ct: &[u8], tag: &[u8]) -> bool {
    if tag.len() != 16 {
        return false;
    }
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(b"wepost-mac-v1");
    mac.update(nonce);
    mac.update(ct);
    // Constant-time truncated MAC verification provided by `hmac::Mac`
    mac.verify_truncated_left(tag).is_ok()
}

pub fn encrypt_secret(plain: &str) -> String {
    if plain.is_empty() || plain.starts_with(ENC_PREFIX) {
        return plain.to_string();
    }
    let key = master_key();
    let nonce = *uuid::Uuid::new_v4().as_bytes();
    let pt = plain.as_bytes();
    let mut ct = vec![0u8; pt.len()];
    for (block_idx, chunk) in pt.chunks(32).enumerate() {
        let ks = keystream_block(key, &nonce, block_idx as u32);
        let offset = block_idx * 32;
        for (i, b) in chunk.iter().enumerate() {
            ct[offset + i] = b ^ ks[i];
        }
    }
    let tag = auth_tag(key, &nonce, &ct);
    format!(
        "{ENC_PREFIX}{}:{}:{}",
        hex::encode(nonce),
        hex::encode(ct),
        hex::encode(tag)
    )
}

pub fn decrypt_secret(value: &str) -> String {
    let Some(rest) = value.strip_prefix(ENC_PREFIX) else {
        return value.to_string();
    };
    let mut parts = rest.split(':');
    let (Some(nonce_hex), Some(ct_hex), Some(tag_hex)) = (parts.next(), parts.next(), parts.next())
    else {
        return value.to_string();
    };
    // Reject extra colon-separated trailing segments
    if parts.next().is_some() {
        return value.to_string();
    }
    let (Ok(nonce_vec), Ok(ct), Ok(tag_vec)) =
        (hex::decode(nonce_hex), hex::decode(ct_hex), hex::decode(tag_hex))
    else {
        return value.to_string();
    };
    if nonce_vec.len() != 16 || tag_vec.len() != 16 {
        return value.to_string();
    }
    let mut nonce = [0u8; 16];
    nonce.copy_from_slice(&nonce_vec);
    let key = master_key();
    if !verify_auth_tag(key, &nonce, &ct, &tag_vec) {
        return value.to_string();
    }
    let mut pt = vec![0u8; ct.len()];
    for (block_idx, chunk) in ct.chunks(32).enumerate() {
        let ks = keystream_block(key, &nonce, block_idx as u32);
        let offset = block_idx * 32;
        for (i, b) in chunk.iter().enumerate() {
            pt[offset + i] = b ^ ks[i];
        }
    }
    String::from_utf8(pt).unwrap_or_else(|_| value.to_string())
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
}

pub fn is_sensitive_header_name(name: &str) -> bool {
    let n = name.trim();
    n.eq_ignore_ascii_case("authorization")
        || n.eq_ignore_ascii_case("proxy-authorization")
        || n.eq_ignore_ascii_case("cookie")
        || n.eq_ignore_ascii_case("set-cookie")
        || n.eq_ignore_ascii_case("x-api-key")
        || n.eq_ignore_ascii_case("x-auth-token")
}

fn encrypt_node_secrets(node: &mut TreeNode) {
    if let Some(auth) = node.auth.as_mut() {
        if let Some(t) = auth.token.as_mut() {
            *t = encrypt_secret(t);
        }
        if let Some(p) = auth.password.as_mut() {
            *p = encrypt_secret(p);
        }
        if let Some(v) = auth.api_key_value.as_mut() {
            *v = encrypt_secret(v);
        }
        if let Some(s) = auth.oauth2_client_secret.as_mut() {
            *s = encrypt_secret(s);
        }
    }
    for h in &mut node.headers {
        if is_sensitive_header_name(&h.key) {
            h.value = encrypt_secret(&h.value);
        }
    }
}

fn decrypt_node_secrets(node: &mut TreeNode) {
    if let Some(auth) = node.auth.as_mut() {
        if let Some(t) = auth.token.as_mut() {
            *t = decrypt_secret(t);
        }
        if let Some(p) = auth.password.as_mut() {
            *p = decrypt_secret(p);
        }
        if let Some(v) = auth.api_key_value.as_mut() {
            *v = decrypt_secret(v);
        }
        if let Some(s) = auth.oauth2_client_secret.as_mut() {
            *s = decrypt_secret(s);
        }
    }
    for h in &mut node.headers {
        if h.value.starts_with(ENC_PREFIX) {
            h.value = decrypt_secret(&h.value);
        }
    }
}

/// Returns a cloned `AppData` with sensitive credentials encrypted for safe disk storage.
pub fn encrypt_app_data_for_disk(data: &AppData) -> AppData {
    let mut out = data.clone();
    out.proxy_config.password = encrypt_secret(&out.proxy_config.password);
    for prof in &mut out.proxy_profiles {
        prof.config.password = encrypt_secret(&prof.config.password);
    }
    for cookie in &mut out.cookies {
        cookie.value = encrypt_secret(&cookie.value);
    }
    for ws in &mut out.workspaces {
        for env in &mut ws.envs {
            for (k, v) in env.vars.iter_mut() {
                if is_sensitive_env_key(k) {
                    *v = encrypt_secret(v);
                }
            }
        }
        for node in &mut ws.nodes {
            encrypt_node_secrets(node);
        }
    }
    for node in &mut out.trash {
        encrypt_node_secrets(node);
    }
    out
}

/// Decrypts any `enc:v1:...` secrets in-place after loading from disk.
pub fn decrypt_app_data_in_place(data: &mut AppData) {
    data.proxy_config.password = decrypt_secret(&data.proxy_config.password);
    for prof in &mut data.proxy_profiles {
        prof.config.password = decrypt_secret(&prof.config.password);
    }
    for cookie in &mut data.cookies {
        if cookie.value.starts_with(ENC_PREFIX) {
            cookie.value = decrypt_secret(&cookie.value);
        }
    }
    for ws in &mut data.workspaces {
        for env in &mut ws.envs {
            for v in env.vars.values_mut() {
                if v.starts_with(ENC_PREFIX) {
                    *v = decrypt_secret(v);
                }
            }
        }
        for node in &mut ws.nodes {
            decrypt_node_secrets(node);
        }
    }
    for node in &mut data.trash {
        decrypt_node_secrets(node);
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
        assert!(enc.starts_with(ENC_PREFIX));
        assert_ne!(enc, secret);
        // Encrypting an already-encrypted value is idempotent
        assert_eq!(encrypt_secret(&enc), enc);
        assert_eq!(decrypt_secret(&enc), secret);
    }

    #[test]
    fn tampered_ciphertext_does_not_decrypt() {
        let enc = encrypt_secret("my-password");
        let tampered = format!("{}00", &enc[..enc.len() - 2]);
        assert_eq!(decrypt_secret(&tampered), tampered);
    }

    #[test]
    fn rejects_extra_trailing_colon_segments() {
        let enc = encrypt_secret("sensitive-value");
        let with_extra = format!("{enc}:extra");
        assert_eq!(decrypt_secret(&with_extra), with_extra);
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
    fn encrypts_and_decrypts_cookies_and_sensitive_headers() {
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

        let mut encrypted = encrypt_app_data_for_disk(&data);
        assert!(encrypted.cookies[0].value.starts_with(ENC_PREFIX));
        let auth_h = encrypted.workspaces[0].nodes[1]
            .headers
            .iter()
            .find(|h| h.key == "Authorization")
            .unwrap();
        assert!(auth_h.value.starts_with(ENC_PREFIX));
        let api_h = encrypted.workspaces[0].nodes[1]
            .headers
            .iter()
            .find(|h| h.key == "X-Api-Key")
            .unwrap();
        assert!(api_h.value.starts_with(ENC_PREFIX));

        decrypt_app_data_in_place(&mut encrypted);
        assert_eq!(encrypted.cookies[0].value, "cookie-secret-val");
        let auth_h = encrypted.workspaces[0].nodes[1]
            .headers
            .iter()
            .find(|h| h.key == "Authorization")
            .unwrap();
        assert_eq!(auth_h.value, "Bearer super-secret-jwt");
        let api_h = encrypted.workspaces[0].nodes[1]
            .headers
            .iter()
            .find(|h| h.key == "X-Api-Key")
            .unwrap();
        assert_eq!(api_h.value, "api-key-999");
    }

    #[test]
    fn key_creation_atomic_and_never_clobbers_corrupt_file() {
        let dir = std::env::temp_dir().join(format!("wepost_vault_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("vault.key");

        let k1 = load_or_create_key_at(&key_path);
        let k2 = load_or_create_key_at(&key_path);
        assert_eq!(k1, k2);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Corrupt existing key file and verify it is NOT overwritten
        let corrupt_path = dir.join("corrupt.key");
        fs::write(&corrupt_path, "not-valid-hex!!!").unwrap();
        let _fallback = load_or_create_key_at(&corrupt_path);
        assert_eq!(
            fs::read_to_string(&corrupt_path).unwrap(),
            "not-valid-hex!!!"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
