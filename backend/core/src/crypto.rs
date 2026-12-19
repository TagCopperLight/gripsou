use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, AeadCore, KeyInit, rand_core::OsRng},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("encryption failed")]
    EncryptionFailed,
    #[error("decryption failed: wrong key or corrupted data")]
    DecryptionFailed,
    #[error("invalid base64")]
    InvalidBase64,
}

#[derive(Clone)]
pub struct EncryptionKey([u8; 32]);

impl std::fmt::Debug for EncryptionKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EncryptionKey(..)")
    }
}

impl EncryptionKey {
    pub fn parse(raw: Option<&str>) -> Result<EncryptionKey, String> {
        match raw {
            None | Some("") => Err(
                "ENCRYPTION_KEY must be set (generate one with `openssl rand -hex 32`)".into(),
            ),
            Some(k) => from_hex(k).map(EncryptionKey).ok_or_else(|| {
                "ENCRYPTION_KEY is not a valid key: expected 64 hex characters (`openssl rand -hex 32`)"
                    .into()
            }),
        }
    }

    fn cipher(&self) -> Aes256Gcm {
        Aes256Gcm::new(&self.0.into())
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> Result<String, CryptoError> {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = self
            .cipher()
            .encrypt(&nonce, plaintext)
            .map_err(|_| CryptoError::EncryptionFailed)?;
        let mut combined = nonce.to_vec();
        combined.extend_from_slice(&ciphertext);
        Ok(STANDARD.encode(&combined))
    }

    pub fn decrypt(&self, blob: &str) -> Result<Vec<u8>, CryptoError> {
        let combined = STANDARD
            .decode(blob)
            .map_err(|_| CryptoError::InvalidBase64)?;
        if combined.len() < 12 {
            return Err(CryptoError::DecryptionFailed);
        }
        let (nonce, ciphertext) = combined.split_at(12);
        self.cipher()
            .decrypt(Nonce::from_slice(nonce), ciphertext)
            .map_err(|_| CryptoError::DecryptionFailed)
    }
}

fn from_hex(key_hex: &str) -> Option<[u8; 32]> {
    if key_hex.len() != 64 {
        return None;
    }
    let mut bytes = [0u8; 32];
    for (i, chunk) in key_hex.as_bytes().chunks(2).enumerate() {
        let s = std::str::from_utf8(chunk).ok()?;
        bytes[i] = u8::from_str_radix(s, 16).ok()?;
    }
    Some(bytes)
}
