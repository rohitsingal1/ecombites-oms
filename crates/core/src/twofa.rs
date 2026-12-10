//! Two-step login (optional, off by default): after the app password, a 6-digit code from an
//! authenticator app (Google Authenticator, Microsoft Authenticator, Authy, ...).
//!
//! Standard TOTP (RFC 6238: HMAC-SHA1, 30-second steps, 6 digits) built on the RustCrypto
//! `hmac` and `sha1` crates. The seed is sealed with a workspace subkey before it goes into the
//! (already encrypted) database, and travels inside encrypted backups with the master key.
//! A code can't be used twice. Eight one-time recovery codes are given when it is switched on;
//! only their SHA-256 hashes are kept.
//!
//! Honest scope: on the computer itself the database key comes from the app password, so this
//! guards the app's screens, not the file. It matters most once the app can be reached from
//! other devices.

use hmac::{Hmac, Mac};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::crypto::{self, CryptoError};

/// Workspace subkey purpose for sealing the seed.
pub const KEY_PURPOSE: &str = "two-factor-v1";
pub const ISSUER: &str = "ecombites OMS";
const STEP_SECS: i64 = 30;
const DIGITS: u32 = 6;
/// Accept the code before and after the current one (clocks drift).
const WINDOW: i64 = 1;
const RECOVERY_CODES: usize = 8;

const K_SEED: &str = "twofa_seed";
const K_PENDING: &str = "twofa_pending";
const K_RECOVERY: &str = "twofa_recovery";
const K_LAST: &str = "twofa_last_step";
const AAD: &[u8] = b"ecombites-oms two-factor seed v1";

#[derive(Debug, thiserror::Error)]
pub enum TwoFactorError {
    #[error("That code is not correct. Check the time on your phone and try the newest code.")]
    WrongCode,
    #[error("Start again: scan the new QR code first.")]
    NoSetup,
    #[error("Two-step login is not switched on.")]
    NotOn,
    #[error("Could not read the two-step login key ({0}).")]
    Crypto(#[from] CryptoError),
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
}

type Result<T> = std::result::Result<T, TwoFactorError>;

/// What the seller scans or types into the authenticator app.
#[derive(Debug, Clone, Serialize)]
pub struct Setup {
    /// Base32 key in groups of four, for typing by hand.
    pub secret: String,
    /// `otpauth://` link, shown as a QR code.
    pub uri: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TwoFactorStatus {
    pub enabled: bool,
    pub recovery_left: usize,
}

fn get(conn: &Connection, k: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [k], |r| {
        r.get(0)
    })
    .optional()
}

fn put(conn: &Connection, k: &str, v: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![k, v],
    )?;
    Ok(())
}

fn del(conn: &Connection, k: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM settings WHERE key = ?1", [k])?;
    Ok(())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

fn seal_seed(key: &[u8; 32], seed: &[u8]) -> Result<String> {
    let (nonce, ct) = crypto::seal(key, AAD, seed)?;
    Ok(format!("{}:{}", hex(&nonce), hex(&ct)))
}

fn open_seed(key: &[u8; 32], stored: &str) -> Result<Zeroizing<Vec<u8>>> {
    let (n, c) = stored.split_once(':').ok_or(CryptoError::Decrypt)?;
    let (n, c) = (
        unhex(n).ok_or(CryptoError::Decrypt)?,
        unhex(c).ok_or(CryptoError::Decrypt)?,
    );
    Ok(crypto::open(key, AAD, &n, &c)?)
}

/// RFC 4648 base32 without padding (what authenticator apps expect).
fn base32(data: &[u8]) -> String {
    const A: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for &b in data {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(A[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(A[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// The code an authenticator app shows for this key (as given in [`Setup::secret`]) at this
/// time. For tests and for checking a phone's clock; never needed at login.
pub fn code_for(secret: &str, unix: i64) -> Option<String> {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let (mut buf, mut bits, mut seed) = (0u32, 0u32, Zeroizing::new(Vec::new()));
    for c in secret.chars().filter(|c| !c.is_whitespace()) {
        let v = A
            .iter()
            .position(|&a| a as char == c.to_ascii_uppercase())? as u32;
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            seed.push((buf >> (bits - 8)) as u8);
            bits -= 8;
        }
    }
    Some(format!("{:06}", code_at(&seed, unix.div_euclid(STEP_SECS))))
}

/// The code for one 30-second step (RFC 4226 dynamic truncation).
fn code_at(seed: &[u8], step: i64) -> u32 {
    let mut mac = Hmac::<Sha1>::new_from_slice(seed).expect("HMAC accepts any key length");
    mac.update(&(step as u64).to_be_bytes());
    let h = mac.finalize().into_bytes();
    let off = (h[19] & 0x0f) as usize;
    let bin = u32::from_be_bytes([h[off] & 0x7f, h[off + 1], h[off + 2], h[off + 3]]);
    bin % 10u32.pow(DIGITS)
}

/// Digits only (spaces and dashes allowed in between). None if it isn't a 6-digit code.
fn parse_code(code: &str) -> Option<u32> {
    let d: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if d.len() == DIGITS as usize && d.chars().all(|c| c.is_ascii_digit()) {
        d.parse().ok()
    } else {
        None
    }
}

/// Which step in the window matches, if any.
fn matching_step(seed: &[u8], code: u32, now_unix: i64) -> Option<i64> {
    let now = now_unix.div_euclid(STEP_SECS);
    (-WINDOW..=WINDOW)
        .map(|d| now + d)
        .find(|&s| code_at(seed, s) == code)
}

pub fn status(conn: &Connection) -> Result<TwoFactorStatus> {
    let enabled = get(conn, K_SEED)?.is_some();
    let recovery_left = if enabled {
        recovery_hashes(conn)?.len()
    } else {
        0
    };
    Ok(TwoFactorStatus {
        enabled,
        recovery_left,
    })
}

pub fn enabled(conn: &Connection) -> Result<bool> {
    Ok(get(conn, K_SEED)?.is_some())
}

/// Step 1 of switching on: make a new key (kept aside until a code proves it was scanned).
pub fn begin(conn: &Connection, key: &[u8; 32]) -> Result<Setup> {
    let seed: Zeroizing<[u8; 20]> = Zeroizing::new(crypto::random_bytes()?);
    put(conn, K_PENDING, &seal_seed(key, seed.as_ref())?)?;
    let b32 = base32(seed.as_ref());
    let issuer = ISSUER.replace(' ', "%20");
    let uri = format!(
        "otpauth://totp/{issuer}?secret={b32}&issuer={issuer}&algorithm=SHA1&digits={DIGITS}&period={STEP_SECS}"
    );
    let secret = b32
        .as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(Setup { secret, uri })
}

/// Step 2: the first code from the phone. Switches it on and returns the recovery codes
/// (shown once; only hashes are kept).
pub fn confirm(
    conn: &Connection,
    key: &[u8; 32],
    code: &str,
    now_unix: i64,
) -> Result<Vec<String>> {
    let pending = get(conn, K_PENDING)?.ok_or(TwoFactorError::NoSetup)?;
    let seed = open_seed(key, &pending)?;
    let code = parse_code(code).ok_or(TwoFactorError::WrongCode)?;
    let step = matching_step(&seed, code, now_unix).ok_or(TwoFactorError::WrongCode)?;
    let codes = new_recovery_codes()?;
    let hashes: Vec<String> = codes.iter().map(|c| hash_recovery(c)).collect();
    put(conn, K_SEED, &pending)?;
    put(conn, K_RECOVERY, &hashes.join(","))?;
    put(conn, K_LAST, &step.to_string())?;
    del(conn, K_PENDING)?;
    Ok(codes)
}

/// Check a login code: the authenticator code, or one unused recovery code (used up).
pub fn verify(conn: &Connection, key: &[u8; 32], code: &str, now_unix: i64) -> Result<()> {
    let stored = get(conn, K_SEED)?.ok_or(TwoFactorError::NotOn)?;
    if let Some(n) = parse_code(code) {
        let seed = open_seed(key, &stored)?;
        let last: i64 = get(conn, K_LAST)?
            .and_then(|s| s.parse().ok())
            .unwrap_or(i64::MIN);
        return match matching_step(&seed, n, now_unix) {
            // A code already used (or an older one) is refused.
            Some(step) if step > last => {
                put(conn, K_LAST, &step.to_string())?;
                Ok(())
            }
            _ => Err(TwoFactorError::WrongCode),
        };
    }
    let h = hash_recovery(code);
    let mut left = recovery_hashes(conn)?;
    let before = left.len();
    left.retain(|x| x != &h);
    if left.len() == before {
        return Err(TwoFactorError::WrongCode);
    }
    put(conn, K_RECOVERY, &left.join(","))?;
    Ok(())
}

/// Switch off (the caller checks a current code first).
pub fn disable(conn: &Connection) -> Result<()> {
    for k in [K_SEED, K_PENDING, K_RECOVERY, K_LAST] {
        del(conn, k)?;
    }
    Ok(())
}

fn recovery_hashes(conn: &Connection) -> Result<Vec<String>> {
    Ok(get(conn, K_RECOVERY)?
        .map(|s| {
            s.split(',')
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default())
}

fn normalise_recovery(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn hash_recovery(code: &str) -> String {
    hex(&Sha256::digest(normalise_recovery(code).as_bytes()))
}

/// `abcd-efgh` from letters and digits that can't be confused (no 0/o, 1/l/i).
fn new_recovery_codes() -> Result<Vec<String>> {
    const A: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";
    (0..RECOVERY_CODES)
        .map(|_| {
            let r: [u8; 8] = crypto::random_bytes()?;
            let s: String = r.iter().map(|b| A[*b as usize % A.len()] as char).collect();
            Ok(format!("{}-{}", &s[..4], &s[4..]))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
        c
    }

    #[test]
    fn rfc6238_test_vectors() {
        // RFC 6238 appendix B, SHA-1 seed, last 6 digits.
        let seed = b"12345678901234567890";
        for (t, want) in [
            (59, 287082),
            (1111111109, 81804),
            (1111111111, 50471),
            (1234567890, 5924),
            (2000000000, 279037),
        ] {
            assert_eq!(code_at(seed, t / 30), want, "t={t}");
        }
    }

    #[test]
    fn base32_matches_rfc4648() {
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32(b"f"), "MY");
        let seed = b"12345678901234567890";
        assert_eq!(code_for(&base32(seed), 59).unwrap(), "287082");
    }

    #[test]
    fn switch_on_login_no_replay_recovery_and_off() {
        let c = conn();
        let key = [7u8; 32];
        assert!(!enabled(&c).unwrap());
        let setup = begin(&c, &key).unwrap();
        assert!(setup
            .uri
            .starts_with("otpauth://totp/ecombites%20OMS?secret="));
        // Nothing is stored in readable form.
        let raw: String = c
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [K_PENDING],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!raw.contains(&setup.secret.replace(' ', "")));

        let seed = open_seed(&key, &raw).unwrap();
        let now = 1_800_000_000;
        let first_n = code_at(&seed, now / 30);
        let wrong = (first_n + 1) % 1_000_000;
        if (-1..=1).all(|d| code_at(&seed, now / 30 + d) != wrong) {
            assert!(matches!(
                confirm(&c, &key, &format!("{wrong:06}"), now),
                Err(TwoFactorError::WrongCode)
            ));
        }
        let first = format!("{first_n:06}");
        let recovery = confirm(&c, &key, &first, now).unwrap();
        assert_eq!(recovery.len(), 8);
        assert!(enabled(&c).unwrap());

        // The code used to switch on can't log in again; the next one can, once.
        assert!(verify(&c, &key, &first, now).is_err());
        let next = format!("{:06}", code_at(&seed, now / 30 + 1));
        verify(&c, &key, &next, now + 30).unwrap();
        assert!(verify(&c, &key, &next, now + 30).is_err());

        // A recovery code works once, in any case and with or without the dash.
        let rc = recovery[3].to_uppercase().replace('-', "");
        verify(&c, &key, &rc, now).unwrap();
        assert!(verify(&c, &key, &rc, now).is_err());
        assert_eq!(status(&c).unwrap().recovery_left, 7);

        // Wrong key can't open the seed.
        assert!(verify(
            &c,
            &[8u8; 32],
            &format!("{:06}", code_at(&seed, now / 30 + 3)),
            now + 90
        )
        .is_err());

        disable(&c).unwrap();
        assert!(!enabled(&c).unwrap());
        assert!(matches!(
            verify(&c, &key, &next, now),
            Err(TwoFactorError::NotOn)
        ));
    }
}
