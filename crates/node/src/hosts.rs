//! The shell's copy of the host set the profile's core publishes on the
//! inventory (see `daemon_core::host_set`), for the shell's own reads: a
//! host's name, capabilities and whether its rows are current. The core is
//! told this host's own entry as the shell describes it, whenever what it
//! is made of moves: the edge starting, signing in or out, a provider's
//! offer read again, the settings changing its name or its agents.

use wire::HostEntry;

use crate::runtime::ProfileRuntime;

impl ProfileRuntime {
    /// This host's entry as the core lists it: always trusted and online
    /// to itself, and signed in or out of its account as it is now, so a
    /// client can say a host only the relay reaches is offline because this
    /// machine signed out.
    pub fn host_entry(&self) -> HostEntry {
        let edge = self.edge();
        HostEntry {
            host: Some(wire::Host {
                host_id: self.host().as_bytes().to_vec(),
                name: edge
                    .as_ref()
                    .map(|edge| edge.host_name())
                    .unwrap_or_default(),
                version: crate::version().to_owned(),
                capabilities: edge.as_ref().map(|edge| edge.capabilities()),
                platform: link_layer::routing::local_platform() as i32,
                account_signed_in: edge.as_ref().and_then(|edge| edge.cloud().signed_in()),
            }),
            generation: self.generation(),
            providers: self.offers().on_host(&self.launch()),
            standing: Some(wire::host_entry::Standing::Trusted(wire::Trusted {
                reach: Some(wire::trusted::Reach::Here(wire::Here {})),
                current: true,
                ..Default::default()
            })),
            fresh: false,
            folders: self.folders(),
            push_key: self
                .push_key
                .lock()
                .unwrap()
                .clone()
                .map(|public_key| wire::PushKey {
                    suite: wire::PushSuite::HpkeX25519Chacha20 as i32,
                    public_key,
                }),
            experimental: self.experiments_said(),
        }
    }

    /// What this host's experiments say on its own entry: `tunnels/1`
    /// while it answers Tunnels1. Fixed while the daemon runs, since the
    /// switch is read as it starts.
    fn experiments_said(&self) -> wire::experimental::Map {
        let mut map = wire::experimental::Map::new();
        if self.answers_tunnels() {
            wire::experimental::TUNNELS.put(&mut map, &wire::experimental::TunnelHostEntry {});
        }
        map
    }

    /// Says on this host's own entry whether it wants notifications, and the
    /// key they are sealed to. The owner of the private half says so at every
    /// start, so nothing here is kept.
    pub fn want_notifications(&self, public_key: Option<Vec<u8>>) {
        *self.push_key.lock().unwrap() = public_key;
        self.tell_own_host();
    }

    /// Tells the core this host's own entry as it stands now. One caller at
    /// a time reads it and reports it: the core keeps the entry it was told
    /// last, so one read before something moved must never follow one read
    /// after.
    pub(crate) fn tell_own_host(&self) {
        let _telling = self.telling_own_host.lock().unwrap();
        self.driver()
            .report(daemon_core::Input::OwnHost(Box::new(self.host_entry())));
    }

    /// `host`'s entry as last published.
    pub fn host_entry_of(&self, host: crate::HostId) -> Option<HostEntry> {
        self.hosts
            .borrow()
            .iter()
            .find(|entry| entry.host_id() == host.as_bytes())
            .cloned()
    }

    /// The host set as last published: what an inventory opening lists.
    pub(crate) fn published_hosts(&self) -> Vec<HostEntry> {
        self.hosts.borrow().clone()
    }

    /// Rings whenever the core publishes the host set anew.
    pub(crate) fn subscribe_hosts(&self) -> tokio::sync::watch::Receiver<Vec<HostEntry>> {
        self.hosts.subscribe()
    }

    /// The name of a phone the profile trusts, the first listed: a host
    /// whose own entry says it runs on iOS or Android.
    pub(crate) fn trusted_phone_name(&self) -> Option<String> {
        trusted_phone(&self.hosts.borrow(), self.host()).map(|entry| entry.name().to_owned())
    }

    /// The name of the paired host `host` as its entry gives it.
    pub(crate) fn host_entry_name(&self, host: crate::HostId) -> Option<String> {
        self.hosts
            .borrow()
            .iter()
            .find(|entry| entry.host_id() == host.as_bytes())
            .map(|entry| entry.name().to_owned())
    }

    /// The core published the host set anew.
    pub(crate) fn hosts_published(&self, entries: Vec<HostEntry>) {
        self.hosts.send_replace(entries);
    }
}

fn trusted_phone(entries: &[HostEntry], self_host: crate::HostId) -> Option<&HostEntry> {
    entries.iter().find(|entry| {
        entry.trusted().is_some()
            && entry.platform().is_phone()
            && entry.host_id() != self_host.as_bytes()
    })
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn entry(host_id: Uuid, platform: wire::Platform, trusted: bool) -> HostEntry {
        HostEntry {
            host: Some(wire::Host {
                host_id: host_id.as_bytes().to_vec(),
                name: "peer".to_owned(),
                platform: platform as i32,
                ..wire::Host::default()
            }),
            standing: Some(if trusted {
                wire::host_entry::Standing::Trusted(wire::Trusted::default())
            } else {
                wire::host_entry::Standing::Candidate(wire::Candidate::default())
            }),
            ..HostEntry::default()
        }
    }

    /// What a host's own entry is made of moves on several threads at once
    /// as it starts: its edge comes up while its agents answer what they
    /// offer. The entry it lists itself under ends as it stands, never as
    /// one thread read it before another moved it.
    #[tokio::test(flavor = "multi_thread")]
    async fn own_entry_ends_as_it_stands_however_its_changes_race() {
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let daemon = crate::start(
            crate::StartOptions {
                settings: Default::default(),
                data_dir,
                boot_id: Some("boot-1".to_owned()),
                launch: crate::Launch {
                    install_path: "/nonexistent/amux".into(),
                    step_budget: daemon_core::StepBudget::UNLIMITED,
                    ..crate::Launch::default()
                },
                clock: std::sync::Arc::new(agent_dir::SystemClock),
                push: std::sync::Arc::new(crate::NoopSender),
                daemon_log: None,
                supervisor_log: None,
                front_door: None,
                edge: crate::EdgeOptions::default(),
                analytics: crate::Telemetry::Off,
                auto_reports: crate::AutoReports::off(),
            },
            None,
        )
        .await
        .unwrap();
        let runtime = daemon.profiles().remove(0);
        let edge = runtime.edge().unwrap();
        let mut published = runtime.subscribe_hosts();
        for round in 0..100 {
            std::thread::scope(|scope| {
                for thread in 0..4 {
                    let (runtime, edge) = (&runtime, &edge);
                    scope.spawn(move || {
                        edge.rename(&format!("desk {round} {thread}"));
                        runtime.tell_own_host();
                    });
                }
            });
            let stands = edge.host_name();
            let listed = published.wait_for(|entries| {
                entries.iter().any(|entry| {
                    entry.host_id() == runtime.host().as_bytes() && entry.name() == stands
                })
            });
            tokio::time::timeout(std::time::Duration::from_secs(10), listed)
                .await
                .unwrap_or_else(|_| panic!("the desk never listed itself as {stands:?}"))
                .unwrap();
        }
        drop((published, edge, runtime));
        daemon.shutdown().await.unwrap();
    }

    #[test]
    fn a_trusted_phone_is_a_trusted_ios_or_android_peer() {
        let hosts_trust_a_phone =
            |entries: &[HostEntry], host| trusted_phone(entries, host).is_some();
        let desktop = Uuid::from_u128(1);
        let phone = Uuid::from_u128(2);

        assert!(!hosts_trust_a_phone(
            &[entry(phone, wire::Platform::Macos, true)],
            desktop
        ));
        assert!(!hosts_trust_a_phone(
            &[entry(phone, wire::Platform::Android, false)],
            desktop
        ));
        assert!(!hosts_trust_a_phone(
            &[entry(desktop, wire::Platform::Android, true)],
            desktop
        ));
        assert!(hosts_trust_a_phone(
            &[entry(phone, wire::Platform::Ios, true)],
            desktop
        ));
        assert!(hosts_trust_a_phone(
            &[entry(phone, wire::Platform::Android, true)],
            desktop
        ));
    }
}
