//! The only way to open an HTTP connection in NoteCraft. A [`Client`] is made for one [`Purpose`], and every
//! request it builds goes through [`crate::check`] first: an address the guard refuses never gets a request.
//! No other crate depends on `ureq` (the `no_other_crate_opens_a_connection` test enforces it).

use crate::{check, Blocked, Purpose};
use ureq::config::ConfigBuilder;
use ureq::typestate::{AgentScope, WithBody, WithoutBody};
use ureq::RequestBuilder;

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
        let agent = configure(ureq::Agent::config_builder()).build().new_agent();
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
}
