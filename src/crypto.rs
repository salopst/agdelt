use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use std::path::Path;
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 8] = b"AGDELT01";
pub const SALT_LEN: usize = 16;
pub const NONCE_LEN: usize = 12;
const HEADER_LEN: usize = 8 + SALT_LEN + NONCE_LEN;
const TAG_LEN: usize = 16;

/// Derived 256-bit AEAD key + Argon2id salt held in memory while an encrypted note is unlocked.
/// Key bytes are automatically wiped from memory on drop via `Zeroizing`.
pub struct SecretKey {
    salt: [u8; SALT_LEN],
    key: Zeroizing<[u8; 32]>,
}

impl SecretKey {
    /// Derive a fresh key with a new random 16-byte salt (for creating or re-keying a secret note).
    pub fn from_new_passphrase(passphrase: &str) -> Result<Self, String> {
        let mut salt = [0u8; SALT_LEN];
        getrandom::getrandom(&mut salt).map_err(|e| format!("CSPRNG error: {e}"))?;
        Self::from_passphrase_and_salt(passphrase, salt)
    }

    /// Derive the 256-bit key from `passphrase` and an existing `salt` using Argon2id.
    pub fn from_passphrase_and_salt(
        passphrase: &str,
        salt: [u8; SALT_LEN],
    ) -> Result<Self, String> {
        // 32 MiB memory, 3 iterations, 1 lane — strong against brute-force while staying ~50 ms interactive.
        let params = Params::new(32 * 1024, 3, 1, Some(32))
            .map_err(|e| format!("Argon2 params error: {e}"))?;
        let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
        let mut raw = Zeroizing::new([0u8; 32]);
        argon2
            .hash_password_into(passphrase.as_bytes(), &salt, &mut *raw)
            .map_err(|e| format!("Key derivation failed: {e}"))?;
        Ok(Self { salt, key: raw })
    }
}

/// Returns `true` when `path` is an encrypted secret note (`.enc` extension, e.g. `keys.md.enc`).
pub fn is_secret_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("enc"))
}

/// Encrypt `plaintext` using ChaCha20-Poly1305 with a fresh random 12-byte nonce and authenticated header.
pub fn encrypt_bytes(secret: &SecretKey, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let mut nonce_bytes = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut nonce_bytes).map_err(|e| format!("CSPRNG error: {e}"))?;

    let mut aad = [0u8; 8 + SALT_LEN];
    aad[..8].copy_from_slice(MAGIC);
    aad[8..].copy_from_slice(&secret.salt);

    let cipher = ChaCha20Poly1305::new(Key::from_slice(&*secret.key));
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| "Encryption failed".to_string())?;

    let mut out = Vec::with_capacity(HEADER_LEN + ciphertext.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&secret.salt);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Decrypt an `AGDELT01` blob using `passphrase`, returning `(plaintext_utf8, derived_secret_key)`.
pub fn decrypt_to_string(passphrase: &str, blob: &[u8]) -> Result<(String, SecretKey), String> {
    if blob.len() < HEADER_LEN + TAG_LEN {
        return Err("Encrypted note is truncated or corrupted".to_string());
    }
    if &blob[..8] != MAGIC {
        return Err("Not a valid agdelt encrypted note".to_string());
    }
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&blob[8..8 + SALT_LEN]);
    let nonce_bytes = &blob[8 + SALT_LEN..HEADER_LEN];
    let ciphertext = &blob[HEADER_LEN..];

    let secret = SecretKey::from_passphrase_and_salt(passphrase, salt)?;
    let mut aad = [0u8; 8 + SALT_LEN];
    aad[..8].copy_from_slice(MAGIC);
    aad[8..].copy_from_slice(&salt);

    let cipher = ChaCha20Poly1305::new(Key::from_slice(&*secret.key));
    let nonce = Nonce::from_slice(nonce_bytes);
    let plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| "Wrong passphrase (or corrupted file)".to_string())?;

    let text = String::from_utf8(plaintext)
        .map_err(|_| "Decrypted note is not valid UTF-8".to_string())?;
    Ok((text, secret))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encrypt_decrypt_rejects_wrong_passphrase_and_tampering() {
        let key = SecretKey::from_new_passphrase("correct horse battery staple").unwrap();
        let msg = "# Secret\n\nAPI_KEY=sk-test-12345\n";

        let blob1 = encrypt_bytes(&key, msg.as_bytes()).unwrap();
        let blob2 = encrypt_bytes(&key, msg.as_bytes()).unwrap();
        // Fresh random nonce on every save produces distinct ciphertexts
        assert_ne!(blob1, blob2);
        assert_eq!(&blob1[..8], MAGIC);

        let (dec, _) = decrypt_to_string("correct horse battery staple", &blob1).unwrap();
        assert_eq!(dec, msg);

        // Wrong passphrase must fail
        assert!(decrypt_to_string("wrong passphrase", &blob1).is_err());

        // Tampering with ciphertext fails authentication
        let mut tampered_ct = blob1.clone();
        let last = tampered_ct.len() - 1;
        tampered_ct[last] ^= 0xFF;
        assert!(decrypt_to_string("correct horse battery staple", &tampered_ct).is_err());

        // Tampering with header salt fails authentication
        let mut tampered_hdr = blob1.clone();
        tampered_hdr[10] ^= 0x01;
        assert!(decrypt_to_string("correct horse battery staple", &tampered_hdr).is_err());
    }

    #[test]
    fn detects_secret_note_extension() {
        assert!(is_secret_path(Path::new("/tmp/api-keys.md.enc")));
        assert!(is_secret_path(Path::new("secrets.ENC")));
        assert!(!is_secret_path(Path::new("00-scratch.md")));
    }
}
