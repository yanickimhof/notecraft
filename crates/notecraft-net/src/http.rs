//! The only way to open an HTTP connection in NoteCraft. A [`Client`] is made for one [`Purpose`], and every
//! request it builds goes through [`crate::check`] first: an address the guard refuses never gets a request.
//! No other crate depends on `ureq` (the `no_other_crate_opens_a_connection` test enforces it).
//!
//! A client never follows a redirect by itself: a hop is a new request to a new address, and the guard
//! must see it. [`Client::get_following`] follows redirects and checks every hop; a plain `get` returns
//! the 3xx answer as it is.

use crate::{check, host_of, resolve_location, Blocked, Purpose};
use ureq::config::ConfigBuilder;
use ureq::typestate::{AgentScope, WithBody, WithoutBody};
use ureq::RequestBuilder;

/// The most redirects [`Client::get_following`] follows.
const MAX_HOPS: usize = 5;

/// Why [`Client::get_following`] gave no answer.
#[derive(Debug)]
pub enum FetchError {
    /// The guard refused the first address or a redirect hop.
    Blocked(Blocked),
    /// The request failed.
    Http(ureq::Error),
    /// A redirect without a usable `Location`, to an address that is not http(s), or too many of them.
    Redirect(&'static str),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Blocked(b) => write!(f, "{b}"),
            FetchError::Http(e) => write!(f, "{e}"),
            FetchError::Redirect(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for FetchError {}

impl From<Blocked> for FetchError {
    fn from(b: Blocked) -> Self {
        FetchError::Blocked(b)
    }
}

impl From<ureq::Error> for FetchError {
    fn from(e: ureq::Error) -> Self {
        FetchError::Http(e)
    }
}

/// An HTTP client that asks the network guard before every request.
pub struct Client {
    agent: ureq::Agent,
    purpose: Purpose,
}

impl Client {
    /// A client for `purpose`. `configure` sets timeouts, redirects, proxy or certificates.
    pub fn new(
        purpose: Purpose,
        configure: impl FnOnce(ConfigBuilder<AgentScope>) -> ConfigBuilder<AgentScope>,
    ) -> Self {
        // whatever `configure` says, redirects are never followed inside ureq: the guard could not see them
        let agent = configure(ureq::Agent::config_builder()).max_redirects(0).build().new_agent();
        Client { agent, purpose }
    }

    /// The purpose every request of this client is checked against.
    pub fn purpose(&self) -> Purpose {
        self.purpose
    }

    pub fn get(&self, url: &str) -> Result<RequestBuilder<WithoutBody>, Blocked> {
        check(self.purpose, url)?;
        Ok(self.agent.get(url))
    }

    pub fn delete(&self, url: &str) -> Result<RequestBuilder<WithoutBody>, Blocked> {
        check(self.purpose, url)?;
        Ok(self.agent.delete(url))
    }

    pub fn post(&self, url: &str) -> Result<RequestBuilder<WithBody>, Blocked> {
        check(self.purpose, url)?;
        Ok(self.agent.post(url))
    }

    pub fn put(&self, url: &str) -> Result<RequestBuilder<WithBody>, Blocked> {
        check(self.purpose, url)?;
        Ok(self.agent.put(url))
    }

    /// A GET that follows redirects, the guard checking every address (the first one included). `headers` go
    /// only to the host of the first address, never to another one a redirect leads to.
    pub fn get_following(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<ureq::http::Response<ureq::Body>, FetchError> {
        let first_host = host_of(url);
        let mut current = url.to_string();
        for _ in 0..=MAX_HOPS {
            let mut req = self.get(&current)?;
            if host_of(&current) == first_host {
                for (k, v) in headers {
                    req = req.header(*k, *v);
                }
            }
            let resp = req.call()?;
            if !resp.status().is_redirection() {
                return Ok(resp);
            }
            let location = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or(FetchError::Redirect("a redirect without an address"))?;
            current = resolve_location(&current, location)
                .ok_or(FetchError::Redirect("a redirect to an address that is not http or https"))?;
        }
        Err(FetchError::Redirect("too many redirects"))
    }
}
