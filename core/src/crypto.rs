//! The local store, each replicated document and each vault have independent
//! keys. Passwords and derived vault keys never enter a serializable type.
use anyhow::{Result, anyhow, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub type Secret = Zeroizing<[u8; 32]>;
pub const OVERHEAD: usize = 24 + 16;

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0; N];
    OsRng
        .try_fill_bytes(&mut buf)
        .map_err(|_| anyhow!("OS random source unavailable"))?;
    Ok(buf)
}

pub fn seal(key: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    let nonce = random::<24>()?;
    let body = XChaCha20Poly1305::new(key.into())
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| anyhow!("Encryption failed"))?;
    Ok([nonce.as_slice(), &body].concat())
}

pub fn open(key: &[u8; 32], aad: &[u8], ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(ciphertext.len() >= OVERHEAD, "Truncated ciphertext");
    let (nonce, body) = ciphertext.split_at(24);
    XChaCha20Poly1305::new(key.into())
        .decrypt(XNonce::from_slice(nonce), Payload { msg: body, aad })
        .map(Zeroizing::new)
        .map_err(|_| anyhow!("Invalid key or damaged data"))
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Vault {
    salt: [u8; 16],
    check: String,
}

const CHECK: &[u8] = b"notatnik/v1/vault";

impl Vault {
    pub(crate) fn pin_length(password: &str) -> Option<usize> {
        (password.len() >= 6 && password.bytes().all(|b| b.is_ascii_digit()))
            .then_some(password.len())
    }

    fn derive(salt: &[u8; 16], password: &str) -> Result<Secret> {
        ensure!(password.len() <= 1024, "Password too long");
        let mut key = Secret::new([0; 32]);
        let params =
            Params::new(65536, 3, 1, Some(32)).map_err(|_| anyhow!("Invalid KDF parameters"))?;
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), salt, &mut *key)
            .map_err(|_| anyhow!("Key derivation failed"))?;
        Ok(key)
    }

    pub fn create(password: &str) -> Result<(Self, Secret)> {
        ensure!(
            Self::pin_length(password).is_some() || password.trim().chars().count() >= 8,
            "Use at least 8 characters or 6 PIN digits"
        );
        let salt = random()?;
        let key = Self::derive(&salt, password)?;
        let check = B64.encode(seal(&key, CHECK, &[])?);
        Ok((Self { salt, check }, key))
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(B64.decode(&self.check)?.len() == OVERHEAD, "Invalid vault");
        Ok(())
    }

    pub fn unlock(&self, password: &str) -> Result<Secret> {
        let key = Self::derive(&self.salt, password)?;
        open(&key, CHECK, &B64.decode(&self.check)?)
            .map_err(|_| anyhow!("Incorrect password or damaged vault"))?;
        Ok(key)
    }
}
