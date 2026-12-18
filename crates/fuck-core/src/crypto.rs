//! Encryption helpers: Argon2id KDF + XChaCha20-Poly1305 AEAD.

use crate::crc::sha256;
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};

pub const CIPHER_NONE: u8 = 0;
pub const CIPHER_XCHACHA20POLY1305: u8 = 1;
pub const KDF_NONE: u8 = 0;
pub const KDF_ARGON2ID: u8 = 1;

pub fn random_bytes(buf: &mut [u8]) -> Result<(), String> {
    getrandom::getrandom(buf).map_err(|e| format!("rng failure: {}", e))
}

pub fn random_vec(n: usize) -> Result<Vec<u8>, String> {
    let mut v = vec![0u8; n];
    random_bytes(&mut v)?;
    Ok(v)
}

pub fn derive_kek(
    password: &[u8],
    salt: &[u8],
    m_kib: u32,
    t: u32,
    p: u32,
) -> Result<[u8; 32], String> {
    let params = Params::new(m_kib, t, p, Some(32)).map_err(|e| format!("argon2 params: {}", e))?;
    let a2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; 32];
    a2.hash_password_into(password, salt, &mut out)
        .map_err(|e| format!("argon2: {}", e))?;
    Ok(out)
}

pub fn seal(key: &[u8; 32], nonce: &[u8; 24], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    let n = XNonce::from_slice(nonce);
    cipher
        .encrypt(n, Payload { msg: plaintext, aad })
        .map_err(|_| "encrypt failed".to_string())
}

pub fn open(key: &[u8; 32], nonce: &[u8; 24], aad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    let n = XNonce::from_slice(nonce);
    cipher
        .decrypt(n, Payload { msg: ciphertext, aad })
        .map_err(|_| "decrypt failed (wrong password or corrupted data)".to_string())
}

/// Nonce used to wrap the DEK.
pub fn wrap_nonce(salt: &[u8]) -> [u8; 24] {
    let mut input = Vec::with_capacity(16 + salt.len());
    input.extend_from_slice(b"FUCK-WRAP-KEY-v1");
    input.extend_from_slice(salt);
    let h = sha256(&input);
    let mut n = [0u8; 24];
    n.copy_from_slice(&h[..24]);
    n
}

/// Data chunk nonce: prefix(8) || counter(8 LE) || zeros(8).
pub fn chunk_nonce(prefix: &[u8; 8], counter: u64) -> [u8; 24] {
    let mut n = [0u8; 24];
    n[..8].copy_from_slice(prefix);
    n[8..16].copy_from_slice(&counter.to_le_bytes());
    n
}

/// Derive per-archive subkeys from the DEK for domain separation.
pub fn derive_subkey(dek: &[u8; 32], label: &[u8]) -> [u8; 32] {
    use crate::crc::hmac_sha256;
    hmac_sha256(dek, label)
}
