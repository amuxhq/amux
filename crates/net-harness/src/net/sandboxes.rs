//! A pretend provider on a net, whose machines reach only the net's relay.

use sandbox_fakes::folders::{Folders, Inside};
use sandbox_fakes::rules::Traits;

use super::*;

impl Net {
    /// A provider whose machines run the amux under test, and as their
    /// agents what `host` runs for a client: the host's script. They end
    /// with it, so it is dropped before the net is.
    pub fn pretend_provider(&self, host: &str, traits: Traits) -> Result<Folders, NetError> {
        let programs = self.host(host)?.dir.join("bin");
        let inside = Inside {
            amux: self.binaries.amux(),
            programs,
            environment: [
                ("AMUX_TEST_DISCOVERY_MODE", "disabled".to_owned()),
                ("AMUX_TEST_INTERFACES", String::new()),
                (
                    "AMUX_TEST_ACCOUNT_SERVICE",
                    self.account_service().unwrap_or_default(),
                ),
                (
                    "AMUX_CLOUD_TLS_CA",
                    self.root.path().join(RELAY_CA).display().to_string(),
                ),
            ]
            .map(|(name, value)| (name.to_owned(), value))
            .to_vec(),
        };
        let root = self.root.path().join("p");
        Ok(Folders::new(root, traits, inside)?)
    }
}
