//! Encrypted pages: a passphrase protects the body of a page file.
//!
//! The key comes from the passphrase with Argon2id and a random salt kept in the
//! file; the body is sealed with ChaCha20-Poly1305 (authenticated: a wrong
//! passphrase or a damaged file is detected, never silently misread). The
//! result is stored as text between two marker lines, so the file stays a
//! normal Markdown file whose front matter (title, icon, order…) is readable.
//! There is no recovery: without the passphrase the body cannot be read.

use crate::{Error, Result};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use zeroize::Zeroize;

pub const BEGIN: &str = "-----BEGIN NOTECRAFT ENCRYPTED PAGE-----";
pub const END: &str = "-----END NOTECRAFT ENCRYPTED PAGE-----";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;

#[cfg(not(test))]
const COST: (u32, u32, u32) = (65_536, 3, 1);
#[cfg(test)]
const COST: (u32, u32, u32) = (1_024, 1, 1);

fn bad() -> Error {
    Error::Invalid("wrong passphrase or damaged encrypted page".into())
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| Error::Invalid(format!("no secure random source: {e}")))?;
    Ok(b)
}

/// A key derived for one page (salt included). Never printed, wiped when dropped.
#[derive(Clone, PartialEq)]
pub struct VaultKey {
    salt: [u8; SALT_LEN],
    cost: (u32, u32, u32),
    key: [u8; 32],
}

impl std::fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultKey(<hidden>)")
    }
}

impl Drop for VaultKey {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

impl VaultKey {
    fn derive(pass: &str, salt: [u8; SALT_LEN], cost: (u32, u32, u32)) -> Result<Self> {
        let params = Params::new(cost.0, cost.1, cost.2, Some(32)).map_err(|_| bad())?;
        let mut key = [0u8; 32];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(pass.as_bytes(), &salt, &mut key)
            .map_err(|_| bad())?;
        Ok(VaultKey { salt, cost, key })
    }

    /// A new key for `pass` with a fresh random salt.
    pub fn new(pass: &str) -> Result<Self> {
        Self::derive(pass, random::<SALT_LEN>()?, COST)
    }

    /// Encrypt `plain` into the armored text stored in the page file.
    pub fn seal(&self, plain: &str) -> Result<String> {
        let nonce = random::<NONCE_LEN>()?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key));
        let ct = cipher.encrypt(Nonce::from_slice(&nonce), plain.as_bytes()).map_err(|_| bad())?;
        let mut raw = Vec::with_capacity(SALT_LEN + NONCE_LEN + ct.len());
        raw.extend_from_slice(&self.salt);
        raw.extend_from_slice(&nonce);
        raw.extend_from_slice(&ct);
        let b64 = crate::render::base64(&raw);
        let mut out = format!("{BEGIN}\nv1 argon2id m={} t={} p={}\n", self.cost.0, self.cost.1, self.cost.2);
        for chunk in b64.as_bytes().chunks(76) {
            out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
            out.push('\n');
        }
        out.push_str(END);
        out.push('\n');
        Ok(out)
    }
}

/// Suffix of an encrypted attachment: `assets/enc-<id>.pdf.ncenc`.
pub const FILE_SUFFIX: &str = ".ncenc";
const FILE_MAGIC: &[u8] = b"NCFILE1\n";

impl VaultKey {
    /// Encrypt an attachment. The original file name travels inside the ciphertext.
    pub fn seal_file(&self, name: &str, bytes: &[u8]) -> Result<Vec<u8>> {
        let name_len = u16::try_from(name.len()).map_err(|_| bad())?;
        let mut plain = Vec::with_capacity(2 + name.len() + bytes.len());
        plain.extend_from_slice(&name_len.to_le_bytes());
        plain.extend_from_slice(name.as_bytes());
        plain.extend_from_slice(bytes);
        let nonce = random::<NONCE_LEN>()?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key));
        let ct = cipher.encrypt(Nonce::from_slice(&nonce), plain.as_slice()).map_err(|_| bad());
        plain.zeroize();
        let header = format!("argon2id m={} t={} p={}\n", self.cost.0, self.cost.1, self.cost.2);
        let mut out = FILE_MAGIC.to_vec();
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct?);
        Ok(out)
    }

    /// Whether this key was derived with the salt of the encrypted file.
    pub fn fits_file(&self, data: &[u8]) -> bool {
        parse_file(data).is_ok_and(|f| f.salt == self.salt && f.cost == self.cost)
    }

    /// Decrypt an attachment sealed with this key: `(original name, content)`.
    pub fn open_file(&self, data: &[u8]) -> Result<(String, Vec<u8>)> {
        let f = parse_file(data)?;
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key));
        let mut plain = cipher.decrypt(Nonce::from_slice(f.nonce), f.sealed).map_err(|_| bad())?;
        if plain.len() < 2 {
            return Err(bad());
        }
        let n = usize::from(u16::from_le_bytes([plain[0], plain[1]]));
        if plain.len() < 2 + n {
            return Err(bad());
        }
        let content = plain.split_off(2 + n);
        let name = String::from_utf8(plain.split_off(2)).map_err(|_| bad())?;
        Ok((name, content))
    }

    /// The key that opens this attachment, from the passphrase.
    pub fn for_file(pass: &str, data: &[u8]) -> Result<Self> {
        let f = parse_file(data)?;
        Self::derive(pass, f.salt, f.cost)
    }
}

/// Highest Argon2 cost accepted from a file. The cost is written in the file itself, so a file
/// made on purpose could otherwise ask for gigabytes of memory or hours of work the moment it
/// is opened. The limits leave room above the cost used to seal (m=65536 KiB, t=3, p=1):
/// - memory: 256 MiB (4 × the 64 MiB used, the second recommended setting of RFC 9106), what
///   any machine running the app can still give for a second;
/// - passes: 16 (5 × the 3 used); time grows with memory × passes, this bounds it to seconds;
/// - lanes: 16; this build computes them one after the other, they only add bookkeeping.
pub const MAX_MEMORY_KIB: u32 = 256 * 1024;
pub const MAX_PASSES: u32 = 16;
pub const MAX_LANES: u32 = 16;

/// Read `m=… t=… p=…` from a header, refusing any value above the limits with a clear message.
fn parse_cost<'a>(parts: impl Iterator<Item = &'a str>) -> Result<(u32, u32, u32)> {
    let mut cost = COST;
    for p in parts {
        let (k, v) = p.split_once('=').ok_or_else(bad)?;
        let v: u32 = v.parse().map_err(|_| bad())?;
        match k {
            "m" => cost.0 = v,
            "t" => cost.1 = v,
            "p" => cost.2 = v,
            _ => {}
        }
    }
    let over = |what: &str, v: u32, max: u32| {
        Error::Invalid(format!(
            "encrypted content asks for an Argon2 {what} of {v}, above the limit of {max}: \
             the file is damaged or was made to exhaust this computer, it is not opened"
        ))
    };
    if cost.0 > MAX_MEMORY_KIB {
        return Err(over("memory (KiB)", cost.0, MAX_MEMORY_KIB));
    }
    if cost.1 > MAX_PASSES {
        return Err(over("number of passes", cost.1, MAX_PASSES));
    }
    if cost.2 > MAX_LANES {
        return Err(over("number of lanes", cost.2, MAX_LANES));
    }
    Ok(cost)
}

struct SealedFile<'a> {
    cost: (u32, u32, u32),
    salt: [u8; SALT_LEN],
    nonce: &'a [u8],
    sealed: &'a [u8],
}

fn parse_file(data: &[u8]) -> Result<SealedFile<'_>> {
    let rest = data.strip_prefix(FILE_MAGIC).ok_or_else(bad)?;
    let end = rest.iter().take(128).position(|b| *b == b'\n').ok_or_else(bad)?;
    let header = std::str::from_utf8(&rest[..end]).map_err(|_| bad())?;
    let mut parts = header.split_whitespace();
    if parts.next() != Some("argon2id") {
        return Err(bad());
    }
    let cost = parse_cost(parts)?;
    let rest = &rest[end + 1..];
    if rest.len() < SALT_LEN + NONCE_LEN + 16 {
        return Err(bad());
    }
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&rest[..SALT_LEN]);
    Ok(SealedFile { cost, salt, nonce: &rest[SALT_LEN..SALT_LEN + NONCE_LEN], sealed: &rest[SALT_LEN + NONCE_LEN..] })
}

pub(crate) fn decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

struct Parsed {
    cost: (u32, u32, u32),
    raw: Vec<u8>,
}

fn parse(armored: &str) -> Result<Parsed> {
    let mut lines = armored.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some(BEGIN) {
        return Err(bad());
    }
    let header = lines.next().ok_or_else(bad)?;
    let mut parts = header.split_whitespace();
    if parts.next() != Some("v1") || parts.next() != Some("argon2id") {
        return Err(bad());
    }
    let cost = parse_cost(parts)?;
    let body: String = lines.take_while(|l| *l != END).collect();
    let raw = decode(&body).ok_or_else(bad)?;
    if raw.len() < SALT_LEN + NONCE_LEN + 16 {
        return Err(bad());
    }
    Ok(Parsed { cost, raw })
}

fn decrypt(key: &VaultKey, raw: &[u8]) -> Result<String> {
    let nonce = &raw[SALT_LEN..SALT_LEN + NONCE_LEN];
    let cipher = ChaCha20Poly1305::new(Key::from_slice(&key.key));
    let plain = cipher.decrypt(Nonce::from_slice(nonce), &raw[SALT_LEN + NONCE_LEN..]).map_err(|_| bad())?;
    String::from_utf8(plain).map_err(|_| bad())
}

/// Decrypt an armored body with the passphrase. Returns the text and the key (reuse it to save).
pub fn open(pass: &str, armored: &str) -> Result<(String, VaultKey)> {
    let p = parse(armored)?;
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&p.raw[..SALT_LEN]);
    let key = VaultKey::derive(pass, salt, p.cost)?;
    let plain = decrypt(&key, &p.raw)?;
    Ok((plain, key))
}

/// Decrypt with a key already derived for this page (no new key derivation).
pub fn open_with(key: &VaultKey, armored: &str) -> Result<String> {
    decrypt(key, &parse(armored)?.raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_wrong_passphrase() {
        let key = VaultKey::new("correct horse").unwrap();
        let sealed = key.seal("Secret é€ text\n- item").unwrap();
        assert!(sealed.starts_with(BEGIN) && sealed.trim_end().ends_with(END));
        assert!(!sealed.contains("Secret"));
        let (plain, _) = open("correct horse", &sealed).unwrap();
        assert_eq!(plain, "Secret é€ text\n- item");
        assert!(open("wrong", &sealed).is_err());
        assert_eq!(open_with(&key, &sealed).unwrap(), plain);
    }

    #[test]
    fn two_seals_differ_and_tampering_is_detected() {
        let key = VaultKey::new("pw").unwrap();
        let a = key.seal("same").unwrap();
        let b = key.seal("same").unwrap();
        assert_ne!(a, b, "fresh nonce each time");
        let mut lines: Vec<String> = a.lines().map(String::from).collect();
        let n = lines.len();
        let mid = &mut lines[n - 2];
        let flipped = if mid.starts_with('A') { "B" } else { "A" };
        mid.replace_range(0..1, flipped);
        assert!(open("pw", &lines.join("\n")).is_err());
    }

    fn with_page_cost(sealed: &str, cost: &str) -> String {
        let mut lines: Vec<String> = sealed.lines().map(String::from).collect();
        lines[1] = format!("v1 argon2id {cost}");
        lines.join("\n")
    }

    fn with_file_cost(sealed: &[u8], cost: &str) -> Vec<u8> {
        let rest = &sealed[FILE_MAGIC.len()..];
        let end = rest.iter().position(|b| *b == b'\n').unwrap();
        let mut out = FILE_MAGIC.to_vec();
        out.extend_from_slice(format!("argon2id {cost}").as_bytes());
        out.extend_from_slice(&rest[end..]);
        out
    }

    fn limit_error(r: Result<impl Sized>) -> String {
        match r {
            Err(Error::Invalid(m)) if m.contains("above the limit") => m,
            Err(e) => panic!("not the limit error: {e}"),
            Ok(_) => panic!("accepted"),
        }
    }

    #[test]
    fn a_cost_above_the_limits_is_refused_before_any_key_derivation() {
        let key = VaultKey::new("pw").unwrap();
        let page = key.seal("text").unwrap();
        let file = key.seal_file("a.pdf", b"%PDF").unwrap();
        for (cost, what) in [
            ("m=4294967295 t=1 p=1", "memory"),
            ("m=262145 t=1 p=1", "memory"),
            ("m=1024 t=4294967295 p=1", "passes"),
            ("m=1024 t=17 p=1", "passes"),
            ("m=1024 t=1 p=17", "lanes"),
            ("m=4294967295 t=4294967295 p=16777215", "memory"),
        ] {
            let m = limit_error(parse(&with_page_cost(&page, cost)).map(|p| p.cost));
            assert!(m.contains(what), "{cost}: {m}");
            limit_error(open("pw", &with_page_cost(&page, cost)));
            let f = with_file_cost(&file, cost);
            let m = limit_error(parse_file(&f).map(|f| f.cost));
            assert!(m.contains(what), "{cost}: {m}");
            limit_error(VaultKey::for_file("pw", &f));
            assert!(!key.fits_file(&f));
        }
    }

    #[test]
    fn the_production_cost_and_the_limits_themselves_are_accepted() {
        let key = VaultKey::new("pw").unwrap();
        let page = key.seal("text").unwrap();
        let file = key.seal_file("a.pdf", b"%PDF").unwrap();
        for (cost, want) in
            [("m=65536 t=3 p=1", (65_536, 3, 1)), ("m=262144 t=16 p=16", (MAX_MEMORY_KIB, MAX_PASSES, MAX_LANES))]
        {
            assert_eq!(parse(&with_page_cost(&page, cost)).unwrap().cost, want);
            assert_eq!(parse_file(&with_file_cost(&file, cost)).unwrap().cost, want);
        }
        // the header written today is within the limits, and still opens
        assert_eq!(open("pw", &page).unwrap().0, "text");
        assert_eq!(VaultKey::for_file("pw", &file).unwrap().open_file(&file).unwrap().1, b"%PDF");
    }

    #[test]
    fn debug_never_shows_the_key() {
        let key = VaultKey::new("pw").unwrap();
        assert_eq!(format!("{key:?}"), "VaultKey(<hidden>)");
    }
}
