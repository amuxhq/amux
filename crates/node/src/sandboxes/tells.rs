//! Telling the person's phones that a sandbox can't start until they do
//! something about it. When is decided in [`sandbox_core::tell`].

use daemon_core::payload::{Push, Pushed};
use sandbox_core::device::Trouble;
use shared_values::List;
use uuid::Uuid;
use wire::{Said, SandboxStop};

use crate::HostId;
use crate::runtime::ProfileRuntime;
use crate::shared::providers::PROVIDER;
use crate::shared::sandboxes::Sandbox;
use crate::terminals::{phones, send_push};

/// When the entry of the account `sandbox_provider_id` was last written, as by a new
/// key.
fn account_is_of(list: &List, sandbox_provider_id: &[u8]) -> Option<i64> {
    let id = Uuid::from_slice(sandbox_provider_id).ok()?;
    let entry = list.entry(&format!("{PROVIDER}{id}"))?;
    Some(entry.stamp.at_ms)
}

impl ProfileRuntime {
    pub(super) fn account_changed_at(&self, sandbox_provider_id: &[u8]) -> i64 {
        let at = self
            .shared()
            .read(|list| account_is_of(list, sandbox_provider_id));
        at.unwrap_or_default()
    }

    /// Says on the phones paired with this device what stops the sandbox `id`.
    /// A tap there opens its chat.
    pub(super) async fn tell_stopped(&self, id: HostId, sandbox: Sandbox, trouble: Trouble) {
        let Some(chat) = sandbox.said.chat else {
            return;
        };
        let why = match trouble {
            Trouble::SignIn => SandboxStop::Key,
            Trouble::Plan => SandboxStop::Plan,
            Trouble::Refused => SandboxStop::Refused,
            Trouble::NeverAnswered => SandboxStop::NeverAnswered,
            Trouble::Gone => SandboxStop::Gone,
            // Nothing is told of these.
            Trouble::NeedsPro
            | Trouble::DeviceOffline
            | Trouble::DeviceGettingReady
            | Trouble::TooManyAwake
            | Trouble::Paused
            | Trouble::StartsUsed
            | Trouble::Busy => return,
        };
        let runs_on = self.runs_on(&sandbox.started.sandbox_provider_id);
        let push = Push {
            host_id: id.as_bytes().to_vec(),
            agent_id: chat.agent_id,
            revision: 0,
            name: chat.name,
            what: Pushed::Sandbox {
                about: match trouble.is_the_accounts() {
                    true => sandbox.started.sandbox_provider_id,
                    false => id.as_bytes().to_vec(),
                },
                said: Said::SandboxStopped { runs_on, why },
            },
            recipients: phones(self).await,
        };
        send_push(self, push);
    }
}
