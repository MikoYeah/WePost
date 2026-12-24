//! Cross-platform at-rest credential encryption for WePost (`enc:v1:...`).
//! Uses a local 256-bit master key (`vault.key`, 0600 on Unix) with HMAC-SHA256-CTR + Encrypt-then-MAC.

use crate::model::AppData;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

type HmacSha256 = Hmac<Sha256>;

const ENC_PREFIX: &str = "enc:v1:";

static MASTER_KEY: OnceLock<[u8; 32]> = OnceLock::new();

fn vault_key_path() -> PathBuf {
    crate::storage::app_data_dir().join("vault.key")
}

fn master_key() -> &'static [u8; 32] {
    MASTER_KEY.get_or_init(|| {
        let path = vault_key_path();
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(bytes) = hex::decode(raw.trim())
            && bytes.len() == 32
        {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return key;
        }
        // Generate a fresh 256-bit key from two UUID v4s hashed with SHA-256
        let mut hasher = Sha256::new();
        hasher.update(uuid::Uuid::new_v4().as_bytes());
        hasher.update(uuid::Uuid::new_v4().as_bytes());
        let digest = hasher.finalize();
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest);

        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&path, hex::encode(key));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        key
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
    format!("{ENC_PREFIX}{}:{}:{}", hex::encode(nonce), hex::encode(ct), hex::encode(tag))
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
    let expected = auth_tag(key, &nonce, &ct);
    if expected.as_slice() != tag_vec.as_slice() {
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
    let k = key.to_lowercase();
    k.contains("token")
        || k.contains("secret")
        || k.contains("password")
        || k.contains("passwd")
        || k.contains("apikey")
        || k.contains("api_key")
        || k.contains("private")
}

/// Returns a cloned `AppData` with sensitive credentials encrypted for safe disk storage.
pub fn encrypt_app_data_for_disk(data: &AppData) -> AppData {
    let mut out = data.clone();
    out.proxy_config.password = encrypt_secret(&out.proxy_config.password);
    for prof in &mut out.proxy_profiles {
        prof.config.password = encrypt_secret(&prof.config.password);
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
        }
    }
    out
}

/// Decrypts any `enc:v1:...` secrets in-place after loading from disk.
pub fn decrypt_app_data_in_place(data: &mut AppData) {
    data.proxy_config.password = decrypt_secret(&data.proxy_config.password);
    for prof in &mut data.proxy_profiles {
        prof.config.password = decrypt_secret(&prof.config.password);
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
