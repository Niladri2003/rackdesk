//! The second step of the sign-in: a 6-digit code from an authenticator app.
//!
//! The codes are TOTP as in RFC 6238: HMAC-SHA1, 6 digits, a new code every
//! 30 s. Every authenticator app supports this set. The secret is 20 random
//! bytes, kept as base32 text (RFC 4648, no padding).
//!
//! A code works once: [`Totp::last_step`] holds the last 30 s step a code was
//! accepted for, and that step and older ones are refused.
//!
//! Every function that needs the time takes it as an argument, in Unix
//! seconds. Tests pass their own time and do not sleep.

use crate::AuthError;
use ring::{digest, hmac};
use serde::{Deserialize, Serialize};

/// Seconds that 1 code is valid for.
pub const PERIOD_SECS: u64 = 30;
pub const DIGITS: usize = 6;
/// Bytes of a new secret. RFC 4226 recommends 160 bits.
const SECRET_BYTES: usize = 20;
/// How many recovery codes a setup gives.
pub const RECOVERY_CODES: usize = 10;
/// Characters of 1 recovery code. With the 56 symbols of the password
/// alphabet this is about 70 bits, so a fast hash is enough to store it.
const RECOVERY_LEN: usize = 12;
/// The longest text accepted as a code. A recovery code with hyphens has 14
/// characters.
pub const MAX_CODE_LEN: usize = 32;

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// The second step as stored in the credentials file.
#[derive(Clone, Serialize, Deserialize)]
pub struct Totp {
    /// Base32, no padding. Stored readable, because the server needs it to
    /// compute the codes. The file mode 0600 is its only protection.
    pub secret: String,
    /// The last 30 s step a code was accepted for.
    pub last_step: u64,
    /// SHA-256 of each unused recovery code, as hex.
    pub recovery: Vec<String>,
}

// Written by hand, so the secret can't reach a log line through `{:?}`.
impl std::fmt::Debug for Totp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Totp")
            .field("secret", &"<hidden>")
            .field("last_step", &self.last_step)
            .field(
                "recovery",
                &format_args!("<{} hidden>", self.recovery.len()),
            )
            .finish()
    }
}

/// Which kind of code passed the check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Used {
    /// A code of the authenticator app.
    Code,
    /// A recovery code. It is removed from the list.
    Recovery,
}

impl Totp {
    /// Checks what a person typed as their code and marks it as used.
    ///
    /// Text of 6 digits is a code of the app. Any other text is a recovery
    /// code. Spaces and hyphens are ignored. The caller saves `self` when
    /// this returns `Some`.
    pub fn check(&mut self, input: &str, now_unix: u64) -> Option<Used> {
        if input.len() > MAX_CODE_LEN {
            return None;
        }
        let text: String = input
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect();
        if text.len() == DIGITS && text.bytes().all(|b| b.is_ascii_digit()) {
            let step = verify(&self.secret, &text, now_unix, self.last_step)?;
            self.last_step = step;
            Some(Used::Code)
        } else {
            use_recovery_code(&mut self.recovery, &text).then_some(Used::Recovery)
        }
    }
}

/// A new secret: 20 random bytes as base32.
pub fn generate_secret() -> Result<String, AuthError> {
    let mut raw = [0u8; SECRET_BYTES];
    getrandom::fill(&mut raw).map_err(|e| AuthError::Random(e.to_string()))?;
    Ok(base32_encode(&raw))
}

pub fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for &b in bytes {
        buffer = (buffer << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(BASE32[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(BASE32[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// Accepts lower case. `None` for any character outside the alphabet.
pub fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let value = BASE32.iter().position(|b| *b == c.to_ascii_uppercase())?;
        buffer = (buffer << 5) | value as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// The code for one 30 s step. `None` if the secret is not base32.
pub fn code_at(secret: &str, step: u64) -> Option<String> {
    let key = base32_decode(secret)?;
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &key);
    let tag = hmac::sign(&key, &step.to_be_bytes());
    let mac = tag.as_ref();
    // Dynamic truncation, RFC 4226 section 5.3: the low 4 bits of the last
    // byte choose 4 bytes, and their top bit is dropped. A SHA-1 tag has 20
    // bytes, so the offset is at most 15 and the slice is inside it.
    let offset = usize::from(mac[mac.len() - 1] & 0x0f);
    let number = u32::from_be_bytes([
        mac[offset] & 0x7f,
        mac[offset + 1],
        mac[offset + 2],
        mac[offset + 3],
    ]);
    Some(format!("{:06}", number % 1_000_000))
}

/// The step that `code` is valid for: the current one, 1 before or 1 after,
/// so a clock that is up to 30 s off still works. `None` for a wrong code,
/// and for a step that is not newer than `last_step`.
pub fn verify(secret: &str, code: &str, now_unix: u64, last_step: u64) -> Option<u64> {
    let current = now_unix / PERIOD_SECS;
    let mut matched = None;
    // All 3 steps are always computed and compared, so the time taken does
    // not show which one matched.
    for step in [current.saturating_sub(1), current, current + 1] {
        let expected = code_at(secret, step)?;
        if same(expected.as_bytes(), code.as_bytes()) && step > last_step {
            matched = Some(step);
        }
    }
    matched
}

/// Compares in constant time for inputs of equal length.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The text an authenticator app reads from the QR code.
pub fn otpauth_uri(issuer: &str, account: &str, secret: &str) -> String {
    let label = percent_encode(&format!("{issuer}:{account}"));
    let issuer = percent_encode(issuer);
    format!(
        "otpauth://totp/{label}?secret={secret}&issuer={issuer}&algorithm=SHA1&digits={DIGITS}&period={PERIOD_SECS}"
    )
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// New recovery codes: the plain codes for the person, as `xxxx-xxxx-xxxx`,
/// and their hashes for the credentials file.
pub fn generate_recovery_codes() -> Result<(Vec<String>, Vec<String>), AuthError> {
    let mut plain = Vec::with_capacity(RECOVERY_CODES);
    let mut hashes = Vec::with_capacity(RECOVERY_CODES);
    for _ in 0..RECOVERY_CODES {
        let code = crate::random_text(RECOVERY_LEN)?;
        hashes.push(recovery_hash(&code));
        plain.push(format!("{}-{}-{}", &code[..4], &code[4..8], &code[8..]));
    }
    Ok((plain, hashes))
}

fn recovery_hash(code: &str) -> String {
    let hash = digest::digest(&digest::SHA256, code.as_bytes());
    hash.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Removes the hash of `input` from the list. False if it is not there.
/// Spaces and hyphens in `input` are ignored.
pub fn use_recovery_code(hashes: &mut Vec<String>, input: &str) -> bool {
    let code: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    let hash = recovery_hash(&code);
    // Every entry is compared, so the time taken does not show the position.
    let mut found = None;
    for (i, stored) in hashes.iter().enumerate() {
        if same(stored.as_bytes(), hash.as_bytes()) {
            found = Some(i);
        }
    }
    match found {
        Some(i) => {
            hashes.remove(i);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CredentialStore, Credentials};

    /// The secret of the RFC 6238 test vectors: the ASCII text
    /// `12345678901234567890`.
    fn rfc_secret() -> String {
        base32_encode(b"12345678901234567890")
    }

    #[test]
    fn codes_match_the_rfc_6238_test_vectors() {
        // The SHA-1 rows of RFC 6238 appendix B, cut to 6 digits.
        let secret = rfc_secret();
        for (time, code) in [
            (59u64, "287082"),
            (1_111_111_109, "081804"),
            (1_234_567_890, "005924"),
        ] {
            assert_eq!(code_at(&secret, time / PERIOD_SECS).unwrap(), code);
        }
    }

    #[test]
    fn a_code_passes_1_step_away_and_fails_2_steps_away() {
        let secret = rfc_secret();
        let now = 1_700_000_000u64;
        let step = now / PERIOD_SECS;
        for near in [step - 1, step, step + 1] {
            let code = code_at(&secret, near).unwrap();
            assert_eq!(verify(&secret, &code, now, 0), Some(near));
        }
        for far in [step - 2, step + 2] {
            let code = code_at(&secret, far).unwrap();
            assert_eq!(verify(&secret, &code, now, 0), None);
        }
        assert_eq!(verify(&secret, "12345", now, 0), None);
    }

    #[test]
    fn a_used_step_and_older_steps_are_refused() {
        let secret = rfc_secret();
        let now = 1_700_000_000u64;
        let step = now / PERIOD_SECS;
        let mut totp = Totp {
            secret: secret.clone(),
            last_step: 0,
            recovery: Vec::new(),
        };
        let code = code_at(&secret, step).unwrap();
        assert_eq!(totp.check(&code, now), Some(Used::Code));
        assert_eq!(totp.last_step, step);
        // The same code again, and the code of the step before.
        assert_eq!(totp.check(&code, now), None);
        let older = code_at(&secret, step - 1).unwrap();
        assert_eq!(totp.check(&older, now), None);
        // The next step still works.
        let next = code_at(&secret, step + 1).unwrap();
        assert_eq!(totp.check(&next, now), Some(Used::Code));
    }

    #[test]
    fn a_recovery_code_works_once_with_and_without_hyphens() {
        let (plain, hashes) = generate_recovery_codes().unwrap();
        assert_eq!(plain.len(), RECOVERY_CODES);
        assert!(plain.iter().all(|c| c.len() == 14));
        let mut totp = Totp {
            secret: rfc_secret(),
            last_step: 0,
            recovery: hashes,
        };
        assert_eq!(totp.check(&plain[0], 0), Some(Used::Recovery));
        assert_eq!(totp.check(&plain[0], 0), None);
        let bare = plain[1].replace('-', "");
        assert_eq!(totp.check(&format!(" {bare} "), 0), Some(Used::Recovery));
        assert_eq!(totp.check(&bare, 0), None);
        assert_eq!(totp.recovery.len(), RECOVERY_CODES - 2);
        assert_eq!(totp.check("not-a-code", 0), None);
        assert_eq!(totp.check(&"a".repeat(MAX_CODE_LEN + 1), 0), None);
    }

    #[test]
    fn base32_round_trip_and_bad_characters() {
        for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
            assert_eq!(base32_decode(&base32_encode(bytes)).unwrap(), bytes);
        }
        // RFC 4648 section 10, without padding.
        assert_eq!(base32_encode(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32_decode("mzxw6ytboi").unwrap(), b"foobar");
        for bad in ["MZXW6YTB0I", "MZXW 6YTB", "MZXW6YT=", "caf\u{e9}"] {
            assert!(base32_decode(bad).is_none(), "{bad}");
        }
        let secret = generate_secret().unwrap();
        assert_eq!(secret.len(), 32);
        assert_eq!(base32_decode(&secret).unwrap().len(), SECRET_BYTES);
    }

    #[test]
    fn the_uri_encodes_the_label() {
        let uri = otpauth_uri("RackDesk", "admin@web 1", "ABC");
        assert_eq!(
            uri,
            "otpauth://totp/RackDesk%3Aadmin%40web%201?secret=ABC&issuer=RackDesk&algorithm=SHA1&digits=6&period=30"
        );
    }

    #[test]
    fn a_credentials_file_without_the_field_loads_as_off() {
        let dir = tempfile::tempdir().unwrap();
        let store = CredentialStore::new(dir.path());
        // The format written before the second step existed.
        std::fs::write(
            store.path(),
            r#"{"username":"admin","password_hash":"x","must_change_password":false}"#,
        )
        .unwrap();
        let creds = store.load().unwrap().unwrap();
        assert!(creds.totp.is_none());
        // And it is written back without the field.
        store.save(&creds).unwrap();
        assert!(!std::fs::read_to_string(store.path())
            .unwrap()
            .contains("totp"));
    }

    #[test]
    fn a_reset_turns_the_second_step_off() {
        let dir = tempfile::tempdir().unwrap();
        let store = CredentialStore::new(dir.path());
        let (mut creds, _) = store.load_or_init().unwrap();
        creds.totp = Some(Totp {
            secret: rfc_secret(),
            last_step: 5,
            recovery: vec!["ab".into()],
        });
        store.save(&creds).unwrap();
        assert!(store.load().unwrap().unwrap().totp.is_some());
        store.reset().unwrap();
        assert!(store.load().unwrap().unwrap().totp.is_none());
    }

    #[test]
    fn debug_output_hides_the_secret_and_the_recovery_hashes() {
        let creds = Credentials {
            username: "admin".into(),
            password_hash: "hash".into(),
            must_change_password: false,
            totp: Some(Totp {
                secret: "SECRETSECRET".into(),
                last_step: 1,
                recovery: vec!["recoveryhash".into()],
            }),
        };
        let text = format!("{creds:?}");
        assert!(!text.contains("SECRETSECRET"));
        assert!(!text.contains("recoveryhash"));
    }
}
