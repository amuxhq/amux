//! What the sandboxes on the person's own computers take there: only the
//! computer knows, and it is asked again once it says that they take another
//! amount in all.

use std::collections::BTreeMap;
use std::sync::Arc;

use sandbox_core::provider::{MachineName, Takes};

use crate::runtime::ProfileRuntime;
use crate::shared::providers::connected;
use crate::shared::sandboxes::Sandbox;

#[derive(Default)]
pub(super) struct OnComputer {
    /// The memory and the disk of all of them, and how many were awake, when
    /// each was asked for.
    in_all: Option<[u32; 3]>,
    each: BTreeMap<MachineName, Takes>,
}

impl ProfileRuntime {
    pub(super) fn find_takes(self: &Arc<Self>) {
        let accounts: Vec<_> = self.shared().read(|list| connected(list).collect());
        for (id, account) in accounts {
            let Some(held) = self.computer_holds(id, &account) else {
                continue;
            };
            let id_of = id.as_bytes().to_vec();
            let in_all = [held.used_memory_gb, held.used_disk_gb, held.awake];
            {
                let mut takes = self.sandboxes.takes.lock().unwrap();
                let known = takes.entry(id_of.clone()).or_default();
                if known.in_all.replace(in_all) == Some(in_all) {
                    continue;
                }
            }
            let Some(open) = self.open_account(id, &account) else {
                continue;
            };
            let me = self.clone();
            tokio::spawn(async move {
                let Ok(listing) = open.list().await else {
                    return;
                };
                let each = listing.machines.into_iter();
                let each = each.filter_map(|machine| Some((machine.name, machine.takes?)));
                let each = each.collect();
                if let Some(known) = me.sandboxes.takes.lock().unwrap().get_mut(&id_of) {
                    known.each = each;
                }
                me.sandboxes.moved.send_replace(());
            });
        }
    }

    /// None where nobody has said, as of one in the cloud.
    pub(super) fn takes_of(&self, sandbox: &Sandbox) -> Option<Takes> {
        let name = MachineName(sandbox.machine.machine.as_ref()?.name.clone());
        let takes = self.sandboxes.takes.lock().unwrap();
        let there = takes.get(&sandbox.started.sandbox_provider_id)?;
        there.each.get(&name).copied()
    }
}
