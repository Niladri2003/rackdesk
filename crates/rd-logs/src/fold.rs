//! The fold key of a log message: lines that say the same thing get the
//! same key, so the UI and the summary can show them as 1 row with a count.
//!
//! The key is the message with these parts replaced by a fixed mark: IPv4
//! and IPv6 addresses, UUIDs, hex texts of 8 or more characters, and numbers
//! of 2 or more digits. 2 lines that differ only in such a part are equal.

use std::net::{Ipv4Addr, Ipv6Addr};

/// Stands for a part that was replaced.
const MARK: char = '#';

/// The characters that join the parts of an address, an id or a time.
fn joins(c: char) -> bool {
    matches!(c, '.' | ':' | '-')
}

fn is_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// A word of letters and digits. A long hex text becomes the mark. So does
/// each number of 2 or more digits in the word.
fn fold_word(word: &str, out: &mut String) {
    let is_hex = word.len() >= 8
        && word.bytes().all(|b| b.is_ascii_hexdigit())
        // A plain word such as "feedback" has no digit.
        && word.bytes().any(|b| b.is_ascii_digit());
    if is_hex {
        out.push(MARK);
        return;
    }
    let mut digits = String::new();
    let flush = |digits: &mut String, out: &mut String| {
        if digits.len() >= 2 {
            out.push(MARK);
        } else {
            out.push_str(digits);
        }
        digits.clear();
    };
    for c in word.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            flush(&mut digits, out);
            out.push(c);
        }
    }
    flush(&mut digits, out);
}

/// A text without ":", such as "127.0.0.1", "example.com." or a UUID.
fn fold_part(part: &str, out: &mut String) {
    let core = part.trim_matches(|c| c == '.' || c == '-');
    if core.is_empty() {
        out.push_str(part);
        return;
    }
    let start = part.find(core).unwrap_or(0);
    out.push_str(&part[..start]);
    if core.parse::<Ipv4Addr>().is_ok() || is_uuid(core) {
        out.push(MARK);
    } else {
        let mut word = String::new();
        for c in core.chars() {
            if joins(c) {
                fold_word(&word, out);
                word.clear();
                out.push(c);
            } else {
                word.push(c);
            }
        }
        fold_word(&word, out);
    }
    out.push_str(&part[start + core.len()..]);
}

/// A run of letters, digits, ".", ":" and "-".
fn fold_run(run: &str, out: &mut String) {
    if run.matches(':').count() >= 2 {
        // "::1" and "2001:db8::7". A sentence can end with ":" after it.
        let address = run.trim_end_matches(':');
        if address.parse::<Ipv6Addr>().is_ok() {
            out.push(MARK);
            out.push_str(&run[address.len()..]);
            return;
        }
    }
    for (i, part) in run.split(':').enumerate() {
        if i > 0 {
            out.push(':');
        }
        fold_part(part, out);
    }
}

/// The fold key of a message.
pub fn fold_key(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut run = String::new();
    for c in message.chars() {
        if c.is_ascii_alphanumeric() || joins(c) {
            run.push(c);
        } else {
            if !run.is_empty() {
                fold_run(&run, &mut out);
                run.clear();
            }
            out.push(c);
        }
    }
    if !run.is_empty() {
        fold_run(&run, &mut out);
    }
    out
}

/// A short hash of the fold key: 16 hex characters (FNV-1a, 64 bits). The
/// UI compares these. It is not a secret and not a security control: 2
/// different messages with the same hash would only share a row.
pub fn fold_hash(message: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in fold_key(message).bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_that_differ_in_an_address_a_port_or_an_id_are_equal() {
        let equal = [
            (
                "Failed password for invalid user oracle from 198.51.100.23 port 40112",
                "Failed password for invalid user oracle from 203.0.113.7 port 51422",
            ),
            (
                r#"upstream timed out (110: Connection timed out), client: 198.51.100.24, upstream: "http://127.0.0.1:3000/api/report""#,
                r#"upstream timed out (110: Connection timed out), client: 10.0.0.5, upstream: "http://127.0.0.1:3001/api/report""#,
            ),
            (
                "request 550e8400-e29b-41d4-a716-446655440000 failed",
                "request 6ba7b810-9dad-11d1-80b4-00c04fd430c8 failed",
            ),
            (
                "connection from 2001:db8::7 closed",
                "connection from ::1 closed",
            ),
            (
                "commit 9fceb02d0ae598e95dc970b74767f19372d61af8 not found",
                "commit 0b5c3f1a not found",
            ),
            (
                "2026-12-26T19:33:47.538808Z slow request took 4812 ms.",
                "2026-12-27T08:01:02.000001Z slow request took 950 ms.",
            ),
            ("worker12 [pid 2211] exited", "worker47 [pid 90133] exited"),
        ];
        for (a, b) in equal {
            assert_eq!(fold_key(a), fold_key(b), "{a}");
            assert_eq!(fold_hash(a), fold_hash(b), "{a}");
        }
        assert_eq!(
            fold_key("Failed password for root from 203.0.113.7 port 40112"),
            "Failed password for root from # port #"
        );
    }

    #[test]
    fn different_messages_are_not_equal() {
        let different = [
            ("Failed password for root", "Failed password for admin"),
            ("upstream timed out", "upstream refused the connection"),
            // 1 digit is not replaced: these are 2 devices.
            ("eth0: link down", "eth1: link down"),
            ("status=1/FAILURE", "status=2/INVALIDARGUMENT"),
            // A word of hex letters without a digit is a word.
            ("feedback accepted", "deadbeef accepted"),
            ("GET /api/report", "GET /api/orders"),
        ];
        for (a, b) in different {
            assert_ne!(fold_key(a), fold_key(b), "{a}");
            assert_ne!(fold_hash(a), fold_hash(b), "{a}");
        }
        assert_eq!(fold_key(""), "");
        assert_eq!(fold_key("caf\u{e9} 1234 \u{2603}"), "caf\u{e9} # \u{2603}");
    }
}
