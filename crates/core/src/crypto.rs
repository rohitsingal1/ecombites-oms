//! Master key and key slots: password → Argon2id → wraps the master key (XChaCha20-Poly1305).
//! Sub-keys for other purposes (credential vault, backups) come from the master key via
//! HKDF-SHA256. Only well-known RustCrypto crates are used; nothing here is hand-rolled.
//! Keys and passwords are never logged or printed.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const SLOT_AAD: &[u8] = b"ecombites-oms-keyslot-v1";

#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("wrong password")]
    WrongPassword,
    #[error("cannot remove the last key slot")]
    LastSlot,
    #[error("key slot not found")]
    NoSuchSlot,
    #[error("random generator failed")]
    Random,
    #[error("key derivation failed")]
    Kdf,
    #[error("encrypted data is damaged or was made with a different key")]
    Decrypt,
}

#[derive(Clone, PartialEq, Eq, ZeroizeOnDrop)]
pub struct MasterKey([u8; 32]);

impl std::fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MasterKey(<redacted>)")
    }
}

pub fn random_bytes<const N: usize>() -> Result<[u8; N], CryptoError> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|_| CryptoError::Random)?;
    Ok(b)
}

impl MasterKey {
    pub fn generate() -> Result<Self, CryptoError> {
        Ok(MasterKey(random_bytes()?))
    }

    /// SQLCipher raw-key pragma value, e.g. `x'ab..'`. Zeroized on drop.
    pub fn sqlcipher_pragma_value(&self) -> Zeroizing<String> {
        let mut s = String::with_capacity(67);
        s.push_str("x'");
        for b in self.0 {
            s.push_str(&format!("{b:02x}"));
        }
        s.push('\'');
        Zeroizing::new(s)
    }

    /// Raw key bytes, for sealing inside an encrypted backup only.
    pub(crate) fn expose_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0)
    }

    pub(crate) fn from_bytes(b: &[u8]) -> Option<MasterKey> {
        <[u8; 32]>::try_from(b).ok().map(MasterKey)
    }

    /// A separate 256-bit key for one purpose (e.g. `"credential-vault-v1"`).
    pub fn subkey(&self, purpose: &str) -> Zeroizing<[u8; 32]> {
        let hk = Hkdf::<Sha256>::new(Some(b"ecombites-oms"), &self.0);
        let mut out = Zeroizing::new([0u8; 32]);
        hk.expand(purpose.as_bytes(), out.as_mut())
            .expect("32 bytes is a valid HKDF-SHA256 output length");
        out
    }
}

/// Encrypt with XChaCha20-Poly1305 and a fresh random nonce. Returns (nonce, ciphertext).
pub fn seal(key: &[u8; 32], aad: &[u8], plain: &[u8]) -> Result<(Vec<u8>, Vec<u8>), CryptoError> {
    let nonce: [u8; 24] = random_bytes()?;
    let ct = XChaCha20Poly1305::new(Key::from_slice(key))
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad })
        .map_err(|_| CryptoError::Kdf)?;
    Ok((nonce.to_vec(), ct))
}

/// Encrypt with a nonce the caller chose (it must be random and never reused with this key).
/// Used where the nonce has to be known before encrypting, e.g. to authenticate it in a header.
pub fn seal_with_nonce(
    key: &[u8; 32],
    aad: &[u8],
    nonce: &[u8; 24],
    plain: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    XChaCha20Poly1305::new(Key::from_slice(key))
        .encrypt(XNonce::from_slice(nonce), Payload { msg: plain, aad })
        .map_err(|_| CryptoError::Kdf)
}

/// Decrypt what [`seal`] produced. Fails if the key, AAD or data differ.
pub fn open(
    key: &[u8; 32],
    aad: &[u8],
    nonce: &[u8],
    ct: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    if nonce.len() != 24 {
        return Err(CryptoError::Decrypt);
    }
    XChaCha20Poly1305::new(Key::from_slice(key))
        .decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad })
        .map(Zeroizing::new)
        .map_err(|_| CryptoError::Decrypt)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl KdfParams {
    /// Production default (64 MiB, 3 passes).
    pub const DEFAULT: KdfParams = KdfParams {
        m_kib: 64 * 1024,
        t: 3,
        p: 1,
    };
    /// Cheap parameters for tests only.
    pub const TEST: KdfParams = KdfParams {
        m_kib: 8,
        t: 1,
        p: 1,
    };
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeySlot {
    pub id: String,
    pub label: String,
    pub kdf: KdfParams,
    pub salt: Vec<u8>,
    pub nonce: Vec<u8>,
    pub wrapped_key: Vec<u8>,
}

pub(crate) fn derive(
    password: &str,
    salt: &[u8],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
    let params = Params::new(kdf.m_kib, kdf.t, kdf.p, Some(32)).map_err(|_| CryptoError::Kdf)?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, out.as_mut())
        .map_err(|_| CryptoError::Kdf)?;
    Ok(out)
}

impl KeySlot {
    pub fn create(
        master: &MasterKey,
        password: &str,
        label: &str,
        kdf: KdfParams,
    ) -> Result<KeySlot, CryptoError> {
        let salt: [u8; 16] = random_bytes()?;
        let id: [u8; 8] = random_bytes()?;
        let wk = derive(password, &salt, kdf)?;
        let (nonce, wrapped) = seal(&wk, SLOT_AAD, &master.0)?;
        Ok(KeySlot {
            id: id.iter().map(|b| format!("{b:02x}")).collect(),
            label: label.to_string(),
            kdf,
            salt: salt.to_vec(),
            nonce,
            wrapped_key: wrapped,
        })
    }

    pub fn unwrap(&self, password: &str) -> Result<MasterKey, CryptoError> {
        let wk = derive(password, &self.salt, self.kdf)?;
        let plain = open(&wk, SLOT_AAD, &self.nonce, &self.wrapped_key)
            .map_err(|_| CryptoError::WrongPassword)?;
        if plain.len() != 32 {
            return Err(CryptoError::WrongPassword);
        }
        let mut k = [0u8; 32];
        k.copy_from_slice(&plain);
        let key = MasterKey(k);
        k.zeroize();
        Ok(key)
    }
}

/// The set of slots stored in `header.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KeySlots {
    pub slots: Vec<KeySlot>,
}

impl KeySlots {
    pub fn open(&self, password: &str) -> Result<MasterKey, CryptoError> {
        // Try every slot (don't reveal which one matched).
        let mut found = None;
        for s in &self.slots {
            if let Ok(k) = s.unwrap(password) {
                found.get_or_insert(k);
            }
        }
        found.ok_or(CryptoError::WrongPassword)
    }

    pub fn add(
        &mut self,
        master: &MasterKey,
        password: &str,
        label: &str,
        kdf: KdfParams,
    ) -> Result<String, CryptoError> {
        let slot = KeySlot::create(master, password, label, kdf)?;
        let id = slot.id.clone();
        self.slots.push(slot);
        Ok(id)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), CryptoError> {
        let pos = self
            .slots
            .iter()
            .position(|s| s.id == id)
            .ok_or(CryptoError::NoSuchSlot)?;
        if self.slots.len() == 1 {
            return Err(CryptoError::LastSlot);
        }
        self.slots.remove(pos);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_password_fails_every_slot_opens_removed_slot_closed() {
        let master = MasterKey::generate().unwrap();
        let mut slots = KeySlots::default();
        let a = slots
            .add(&master, "password-a", "a", KdfParams::TEST)
            .unwrap();
        let b = slots
            .add(&master, "password-b", "b", KdfParams::TEST)
            .unwrap();

        assert!(matches!(
            slots.open("nope"),
            Err(CryptoError::WrongPassword)
        ));
        assert_eq!(slots.open("password-a").unwrap(), master);
        assert_eq!(slots.open("password-b").unwrap(), master);

        slots.remove(&a).unwrap();
        assert!(slots.open("password-a").is_err());
        assert_eq!(slots.open("password-b").unwrap(), master);
        assert!(matches!(slots.remove(&b), Err(CryptoError::LastSlot)));
    }

    #[test]
    fn debug_does_not_leak_key() {
        let k = MasterKey::generate().unwrap();
        assert_eq!(format!("{k:?}"), "MasterKey(<redacted>)");
    }

    #[test]
    fn seal_open_roundtrip_and_tamper() {
        let m = MasterKey::generate().unwrap();
        let k = m.subkey("test-v1");
        let (n, ct) = seal(&k, b"aad", b"hello").unwrap();
        assert_eq!(open(&k, b"aad", &n, &ct).unwrap().as_slice(), b"hello");
        assert!(open(&k, b"other-aad", &n, &ct).is_err());
        let mut bad = ct.clone();
        bad[0] ^= 1;
        assert!(open(&k, b"aad", &n, &bad).is_err());
        let other = m.subkey("other-v1");
        assert!(open(&other, b"aad", &n, &ct).is_err());
    }

    #[test]
    fn subkeys_differ_by_purpose_and_master() {
        let a = MasterKey::generate().unwrap();
        let b = MasterKey::generate().unwrap();
        assert_ne!(*a.subkey("x"), *a.subkey("y"));
        assert_ne!(*a.subkey("x"), *b.subkey("x"));
        assert_eq!(*a.subkey("x"), *a.subkey("x"));
    }
}
