//! Publishing pages on the web through the user's own Cloudflare account.
//!
//! One Worker (`notecraft-pub`) serves pages kept in one KV namespace (`notecraft-pages`).
//! Publishing writes keys `<secret>/index.html`, `<secret>/<slug>/index.html` and
//! `<secret>/a/<file>`; unpublishing deletes them. The secret is random, so an address cannot be
//! guessed, and the Worker answers 404 for anything else. The API token comes from the Keychain.

use super::Timeouts;
use notecraft_net::{ureq, Blocked, Client, Purpose};
use serde_json::{json, Value};
use std::fmt;

const API: &str = "https://api.cloudflare.com/client/v4";
const WORKER_NAME: &str = "notecraft-pub";
const NAMESPACE: &str = "notecraft-pages";
const WORKER_JS: &str = include_str!("publish_worker.js");

#[derive(Debug, Clone, PartialEq)]
pub enum PubError {
    /// The token is refused or lacks a permission.
    BadToken(String),
    /// The account has no workers.dev name yet: the user has to pick one (`set_subdomain`).
    NeedSubdomain,
    Network(String),
    Api(String),
}

impl fmt::Display for PubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PubError::BadToken(m) => write!(f, "Cloudflare refused the token: {m}"),
            PubError::NeedSubdomain => write!(f, "Choose a name for your web address first"),
            PubError::Network(m) => write!(f, "Network problem: {m}"),
            PubError::Api(m) => write!(f, "Cloudflare: {m}"),
        }
    }
}

impl std::error::Error for PubError {}

/// Stamp of the Worker this build deploys: a stored setup made with another one is done again.
pub fn worker_version() -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in WORKER_JS.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:016x}")
}

/// What setup found or created; keep it to skip setup next time.
#[derive(Debug, Clone, PartialEq)]
pub struct Setup {
    pub account: String,
    pub namespace: String,
    /// `https://notecraft-pub.<name>.workers.dev`
    pub host: String,
}

pub struct Cloudflare {
    token: String,
    t: Timeouts,
}

/// The client of the Cloudflare account: every request is checked by the network guard first.
fn client(t: Timeouts) -> Client {
    Client::new(Purpose::Publish, |b| {
        b.timeout_connect(Some(t.connect)).timeout_global(Some(t.total)).http_status_as_error(false)
    })
}

fn blocked(b: Blocked) -> PubError {
    PubError::Network(b.to_string())
}

fn net(e: ureq::Error) -> PubError {
    PubError::Network(e.to_string())
}

/// Percent-encode a KV key (slashes included).
pub fn enc(key: &str) -> String {
    let mut o = String::new();
    for b in key.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// A new secret for a published page or section: 128 random bits, URL safe (22 characters).
pub fn new_secret() -> String {
    let mut bytes = [0u8; 16];
    // the system's random source, on every platform: a secret must not be guessable
    if getrandom::fill(&mut bytes).is_err() {
        // last resort if the system refuses: per-process random keys mixed with the clock
        use std::hash::{BuildHasher, Hasher};
        for (i, chunk) in bytes.chunks_mut(8).enumerate() {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(i as u64);
            h.write_u128(
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0),
            );
            chunk.copy_from_slice(&h.finish().to_le_bytes());
        }
    }
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut o = String::new();
    for c in bytes.chunks(3) {
        let n =
            (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        o.push(T[(n >> 18) as usize & 63] as char);
        o.push(T[(n >> 12) as usize & 63] as char);
        if c.len() > 1 {
            o.push(T[(n >> 6) as usize & 63] as char);
        }
        if c.len() > 2 {
            o.push(T[n as usize & 63] as char);
        }
    }
    o
}

/// A workers.dev name: 3 to 30 lowercase letters, digits or hyphens, not starting or ending with one.
pub fn valid_subdomain(s: &str) -> bool {
    (3..=30).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

impl Cloudflare {
    pub fn new(token: &str, t: Timeouts) -> Self {
        Cloudflare { token: token.trim().to_string(), t }
    }

    fn read(mut resp: ureq::http::Response<ureq::Body>) -> Result<(u16, Value), PubError> {
        let status = resp.status().as_u16();
        let body = resp.body_mut().read_to_string().map_err(net)?;
        let v: Value = serde_json::from_str(&body)
            .unwrap_or_else(|_| json!({ "raw": body.chars().take(200).collect::<String>() }));
        Ok((status, v))
    }

    fn message(v: &Value) -> String {
        v["errors"]
            .as_array()
            .map(|a| a.iter().filter_map(|e| e["message"].as_str()).collect::<Vec<_>>().join("; "))
            .filter(|m| !m.is_empty())
            .or_else(|| v["raw"].as_str().map(String::from))
            .unwrap_or_else(|| "unknown error".into())
    }

    fn check(status: u16, v: &Value) -> Result<(), PubError> {
        match status {
            200..=299 if v["success"].as_bool().unwrap_or(true) => Ok(()),
            401 | 403 => Err(PubError::BadToken(Self::message(v))),
            _ => Err(PubError::Api(format!("{} ({status})", Self::message(v)))),
        }
    }

    fn get(&self, path: &str) -> Result<Value, PubError> {
        let resp = client(self.t)
            .get(&format!("{API}{path}"))
            .map_err(blocked)?
            .header("Authorization", format!("Bearer {}", self.token))
            .call()
            .map_err(net)?;
        let (s, v) = Self::read(resp)?;
        Self::check(s, &v)?;
        Ok(v)
    }

    fn send(&self, put: bool, path: &str, ctype: &str, body: &[u8]) -> Result<Value, PubError> {
        let a = client(self.t);
        let url = format!("{API}{path}");
        let resp = if put { a.put(&url) } else { a.post(&url) }
            .map_err(blocked)?
            .header("Authorization", format!("Bearer {}", self.token))
            .content_type(ctype)
            .send(body)
            .map_err(net)?;
        let (s, v) = Self::read(resp)?;
        Self::check(s, &v)?;
        Ok(v)
    }

    fn delete(&self, path: &str) -> Result<Value, PubError> {
        let resp = client(self.t)
            .delete(&format!("{API}{path}"))
            .map_err(blocked)?
            .header("Authorization", format!("Bearer {}", self.token))
            .call()
            .map_err(net)?;
        let (s, v) = Self::read(resp)?;
        // deleting something that is already gone is fine
        if s == 404 {
            return Ok(v);
        }
        Self::check(s, &v)?;
        Ok(v)
    }

    /// Find or create everything the pages need, from the token alone. Safe to repeat.
    pub fn setup(&self) -> Result<Setup, PubError> {
        let accounts = self.get("/accounts")?;
        let account = accounts["result"][0]["id"]
            .as_str()
            .ok_or_else(|| PubError::BadToken("no Cloudflare account found for this token".into()))?
            .to_string();
        let acc = format!("/accounts/{account}");

        let list = self.get(&format!("{acc}/storage/kv/namespaces?per_page=100"))?;
        let found = list["result"]
            .as_array()
            .and_then(|a| a.iter().find(|n| n["title"] == NAMESPACE))
            .and_then(|n| n["id"].as_str())
            .map(String::from);
        let namespace = match found {
            Some(id) => id,
            None => {
                let v = self.send(
                    false,
                    &format!("{acc}/storage/kv/namespaces"),
                    "application/json",
                    json!({ "title": NAMESPACE }).to_string().as_bytes(),
                )?;
                v["result"]["id"].as_str().ok_or_else(|| PubError::Api("no namespace id".into()))?.to_string()
            }
        };

        let meta = json!({
            "main_module": "worker.js",
            "compatibility_date": "2026-11-01",
            "bindings": [{ "type": "kv_namespace", "name": "PAGES", "namespace_id": namespace }],
        });
        let b = "----ncpub7f3a91c2";
        let mut body = Vec::new();
        body.extend_from_slice(
            format!("--{b}\r\nContent-Disposition: form-data; name=\"metadata\"\r\nContent-Type: application/json\r\n\r\n{meta}\r\n").as_bytes(),
        );
        body.extend_from_slice(
            format!(
                "--{b}\r\nContent-Disposition: form-data; name=\"worker.js\"; filename=\"worker.js\"\r\nContent-Type: application/javascript+module\r\n\r\n{WORKER_JS}\r\n--{b}--\r\n"
            )
            .as_bytes(),
        );
        self.send(
            true,
            &format!("{acc}/workers/scripts/{WORKER_NAME}"),
            &format!("multipart/form-data; boundary={b}"),
            &body,
        )?;

        let sub = self
            .get(&format!("{acc}/workers/subdomain"))
            .ok()
            .and_then(|v| v["result"]["subdomain"].as_str().map(String::from));
        let Some(sub) = sub.filter(|s| !s.is_empty()) else { return Err(PubError::NeedSubdomain) };
        self.send(
            false,
            &format!("{acc}/workers/scripts/{WORKER_NAME}/subdomain"),
            "application/json",
            json!({ "enabled": true, "previews_enabled": false }).to_string().as_bytes(),
        )?;
        Ok(Setup { account, namespace, host: format!("https://{WORKER_NAME}.{sub}.workers.dev") })
    }

    /// Register the workers.dev name of the account (first time only). Names are global.
    pub fn set_subdomain(&self, account: &str, name: &str) -> Result<(), PubError> {
        if !valid_subdomain(name) {
            return Err(PubError::Api("use 3 to 30 lowercase letters, digits or hyphens".into()));
        }
        self.send(
            true,
            &format!("/accounts/{account}/workers/subdomain"),
            "application/json",
            json!({ "subdomain": name }).to_string().as_bytes(),
        )
        .map(|_| ())
    }

    /// The account to use before `setup` has succeeded (for `set_subdomain`).
    pub fn account_id(&self) -> Result<String, PubError> {
        let v = self.get("/accounts")?;
        v["result"][0]["id"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| PubError::BadToken("no Cloudflare account found".into()))
    }

    pub fn put(&self, s: &Setup, key: &str, bytes: &[u8]) -> Result<(), PubError> {
        self.send(
            true,
            &format!("/accounts/{}/storage/kv/namespaces/{}/values/{}", s.account, s.namespace, enc(key)),
            "application/octet-stream",
            bytes,
        )
        .map(|_| ())
    }

    pub fn remove(&self, s: &Setup, key: &str) -> Result<(), PubError> {
        self.delete(&format!("/accounts/{}/storage/kv/namespaces/{}/values/{}", s.account, s.namespace, enc(key)))
            .map(|_| ())
    }

    /// Every key starting with `prefix` (all files of a publication).
    pub fn keys(&self, s: &Setup, prefix: &str) -> Result<Vec<String>, PubError> {
        let base = format!(
            "/accounts/{}/storage/kv/namespaces/{}/keys?prefix={}&limit=1000",
            s.account,
            s.namespace,
            enc(prefix)
        );
        all_keys(
            |cursor| {
                if cursor.is_empty() {
                    self.get(&base)
                } else {
                    self.get(&format!("{base}&cursor={}", enc(cursor)))
                }
            },
        )
    }
}

/// Follow the cursor of a key listing to its end: one answer holds 1000 keys at most.
fn all_keys(mut page: impl FnMut(&str) -> Result<Value, PubError>) -> Result<Vec<String>, PubError> {
    let mut out = Vec::new();
    let mut cursor = String::new();
    for _ in 0..1000 {
        let v = page(&cursor)?;
        if let Some(a) = v["result"].as_array() {
            out.extend(a.iter().filter_map(|k| k["name"].as_str().map(String::from)));
        }
        cursor = v["result_info"]["cursor"].as_str().unwrap_or_default().to_string();
        if cursor.is_empty() {
            return Ok(out);
        }
    }
    Err(PubError::Api("the key list does not end".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_list_is_read_to_its_last_page() {
        let mut asked = Vec::new();
        let keys = all_keys(|c| {
            asked.push(c.to_string());
            Ok(match c {
                "" => json!({ "result": [{ "name": "s/a" }], "result_info": { "cursor": "next" } }),
                _ => json!({ "result": [{ "name": "s/b" }], "result_info": { "cursor": "" } }),
            })
        })
        .unwrap();
        assert_eq!(keys, vec!["s/a", "s/b"]);
        assert_eq!(asked, vec!["", "next"]);
        assert!(all_keys(|_| Err(PubError::Network("down".into()))).is_err());
    }

    #[test]
    fn secrets_are_long_and_url_safe() {
        let a = new_secret();
        assert_eq!(a.len(), 22);
        assert!(a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        assert_ne!(a, new_secret());
    }

    #[test]
    fn keys_are_encoded() {
        assert_eq!(enc("tok/a/x.png"), "tok%2Fa%2Fx.png");
    }

    #[test]
    fn subdomain_rules() {
        assert!(valid_subdomain("nc-yim"));
        assert!(!valid_subdomain("-ab"));
        assert!(!valid_subdomain("AB"));
        assert!(!valid_subdomain("ab"));
    }
}
