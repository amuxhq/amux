//! What the provider offers and allows: its account's limits and what a
//! turn used of them, the catalogue an agent offers and the one the host offers with no agent, and, for
//! Codex, a permission and a mode changed from amux.
//!
//! Judged as the asks are: against the scenario's own traffic, recorded
//! through the probe and replayed through the interpreter.

use prost::Message as _;
use wire::{AgentSettings, CodexInput, Kind, codex_input, inventory_event};

use super::asks::settled;
use super::{Install, READY, SETTLE, Scenario, Verdict, expect_outcome, judge};

/// What a catalogue lists, by value, for comparing two of them.
#[derive(Debug, PartialEq)]
struct Offered {
    models: Vec<String>,
    commands: Vec<String>,
    permissions: Vec<String>,
    modes: Vec<String>,
}

impl Offered {
    fn of(catalogue: &wire::Catalogue) -> Offered {
        Offered {
            models: catalogue.models.iter().map(|m| m.value.clone()).collect(),
            commands: catalogue.commands.iter().map(|c| c.name.clone()).collect(),
            permissions: catalogue
                .permissions
                .iter()
                .map(|p| p.value.clone())
                .collect(),
            modes: catalogue.modes.iter().map(|m| m.value.clone()).collect(),
        }
    }
}

impl Install {
    /// Creates the scenario's agent and waits until it takes input, signed
    /// in; None with the reason when it is not.
    pub(super) async fn ready_agent(
        &self,
        scenario: Scenario,
        config: Option<AgentSettings>,
    ) -> Result<Result<(Vec<u8>, super::Follow), Verdict>, String> {
        let agent = match config {
            Some(config) => self.create_codex(scenario, config).await?,
            None => self.create(scenario).await?,
        };
        let follow = self.follow(&agent);
        follow.ready().await?;
        if let Some(why) = follow.signed_out() {
            return Ok(Err(Verdict::Unavailable(why)));
        }
        Ok(Ok((agent, follow)))
    }

    /// One turn, then the host names the account with every window the
    /// interpreter's replay heard of, and has filed under the agent every
    /// token the replay counts.
    pub(super) async fn usage(&self) -> Result<Verdict, String> {
        const HOUR: i64 = 3_600_000;
        let (agent, follow) = match self.ready_agent(Scenario::Usage, None).await? {
            Ok(ready) => ready,
            Err(verdict) => return Ok(verdict),
        };
        self.send(
            Scenario::Usage,
            "Reply with the single word pong and nothing else.",
        )
        .await?;
        expect_outcome(follow.turn_end(1).await?, wire::TurnOutcome::Completed)?;
        self.note_model(&follow);
        // Codex says what the account has left a moment after the turn.
        tokio::time::sleep(SETTLE).await;
        let captured = self.captured(Scenario::Usage)?;
        if captured.tokens == 0 {
            return Err("the replay counts no tokens".into());
        }

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_millis() as i64;
        let this_hour = now - now % HOUR;
        let activity = self
            .client
            .host(&self.host_id)
            .activity(vec![this_hour - HOUR, this_hour + HOUR])
            .await
            .map_err(|error| format!("the host's activity: {error}"))?;
        let filed: u64 = activity
            .rows
            .iter()
            .filter(|row| activity.agents[row.agent as usize].agent_id == agent)
            .map(|row| {
                row.input_tokens
                    + row.cache_read_tokens
                    + row.cache_write_tokens
                    + row.output_tokens
            })
            .sum();
        if filed != captured.tokens {
            return Err(format!(
                "the host filed {filed} tokens, the replay counts {}",
                captured.tokens
            ));
        }

        let provider = match self.kind {
            Kind::Codex => wire::agents::CODEX,
            _ => wire::agents::CLAUDE,
        };
        let host = self.host_entry().await?;
        let account = host
            .provider(provider)
            .and_then(|offered| offered.accounts.iter().find(|account| account.current))
            .ok_or("the host names no account")?;
        let windows = account
            .limits
            .iter()
            .flat_map(|limits| &limits.windows)
            .map(|window| (window.minutes, window.scope.clone()))
            .collect();
        if !captured.windows.is_subset(&windows) {
            return Err(format!(
                "the replay heard of {:?}, the host names {windows:?}",
                captured.windows
            ));
        }
        judge(
            &captured.shape(self.kind),
            &follow.snapshot().shape(self.kind),
        )?;
        Ok(Verdict::Pass)
    }

    /// What a provider offers on a host, with the hash the host names it by.
    async fn host_catalogue_of(
        &self,
        host_id: Vec<u8>,
        provider: &str,
    ) -> Result<(Vec<u8>, wire::Catalogue), String> {
        let blob = self
            .client
            .host(&host_id)
            .catalogue(provider)
            .await
            .map_err(|error| format!("the host's catalogue: {error}"))?;
        let catalogue = wire::Catalogue::decode(blob.bytes.as_slice())
            .map_err(|error| format!("the host's catalogue does not decode: {error}"))?;
        Ok((blob.hash, catalogue))
    }

    /// The catalogue blob an agent's snapshot names, as a client reads it.
    async fn agent_catalogue_of(
        &self,
        agent_id: Vec<u8>,
        hash: Vec<u8>,
    ) -> Result<wire::Catalogue, String> {
        let bytes = self
            .client
            .sessions()
            .get_blob(&agent_id, &hash)
            .await
            .map_err(|error| format!("the catalogue: {error}"))?;
        wire::Catalogue::decode(bytes.as_slice())
            .map_err(|error| format!("the catalogue does not decode: {error}"))
    }

    /// The agent says what it offers; the catalogue it names reads back
    /// with the permissions it may be given, and the interpreter's replay
    /// offers the same.
    pub(super) async fn catalogue(&self) -> Result<Verdict, String> {
        let (agent, follow) = match self.ready_agent(Scenario::Catalogue, None).await? {
            Ok(ready) => ready,
            Err(verdict) => return Ok(verdict),
        };
        let kind = self.kind;
        follow
            .until(SETTLE * 4, "the agent's catalogue", |log| {
                log.state(kind).catalogue.is_some()
            })
            .await?;
        let named = follow
            .snapshot()
            .state(kind)
            .catalogue
            .ok_or("the agent names no catalogue")?;
        let catalogue = self.agent_catalogue_of(agent, named).await?;
        if catalogue.permissions.is_empty() {
            return Err("the catalogue offers no permission".into());
        }
        if catalogue.models.is_empty() {
            return Err("the catalogue offers no model".into());
        }
        if kind == Kind::Codex && catalogue.modes.is_empty() {
            return Err("Codex's catalogue offers no mode".into());
        }
        let captured = self.captured(Scenario::Catalogue)?;
        // The agent offers what its provider told the interpreter.
        if let Some(expected) = &captured.catalogue
            && Offered::of(expected) != Offered::of(&catalogue)
        {
            return Err(format!(
                "the replay offers {:?}, the agent {:?}",
                Offered::of(expected),
                Offered::of(&catalogue)
            ));
        }
        judge(&captured.shape(kind), &follow.snapshot().shape(kind))?;
        Ok(Verdict::Pass)
    }

    /// With no agent to ask, the host says what its provider offers and
    /// names that copy, signed in, on its own fleet entry.
    pub(super) async fn host_catalogue(&self) -> Result<Verdict, String> {
        let provider = match self.kind {
            Kind::Codex => "codex",
            _ => "claude",
        };
        let host = self.host_entry().await?;
        let (hash, catalogue) = self
            .host_catalogue_of(host.host_id().to_vec(), provider)
            .await?;
        if catalogue.models.is_empty() || catalogue.permissions.is_empty() {
            return Err(format!("the host offers {:?}", Offered::of(&catalogue)));
        }
        let host = self.host_entry().await?;
        let named = host
            .provider(provider)
            .ok_or_else(|| format!("the host's entry names no {provider:?}"))?;
        if named.catalogue.as_ref() != Some(&hash) {
            return Err("the host's entry names another catalogue".into());
        }
        if named.signed_in != Some(true) {
            return Ok(Verdict::Unavailable(format!(
                "the host says {provider:?} is not signed in"
            )));
        }
        Ok(Verdict::Pass)
    }

    /// This host's entry in the fleet list, as the inventory opens with it.
    async fn host_entry(&self) -> Result<wire::HostEntry, String> {
        use futures_util::StreamExt as _;
        let mut inventory = self
            .client
            .inventory()
            .subscribe()
            .await
            .map_err(|error| error.to_string())?;
        let event = tokio::time::timeout(READY, inventory.next())
            .await
            .map_err(|_| "the inventory said nothing".to_owned())?
            .ok_or("the inventory ended")?
            .map_err(|error| error.to_string())?;
        match event.of {
            Some(inventory_event::Of::Host(entry)) => Ok(entry),
            other => Err(format!("the inventory opens with {other:?}, not this host")),
        }
    }

    /// A setting changed from amux, then a turn: the session reads it, and
    /// so does the replay.
    async fn change(
        &self,
        scenario: Scenario,
        of: codex_input::Of,
        read: fn(&ui_state::AgentState) -> Option<String>,
        want: &str,
    ) -> Result<Verdict, String> {
        let (agent, follow) = match self
            .ready_agent(scenario, Some(AgentSettings::default()))
            .await?
        {
            Ok(ready) => ready,
            Err(verdict) => return Ok(verdict),
        };
        let kind = self.kind;
        self.input(&agent, wire::KindInput::Codex(CodexInput { of: Some(of) }))
            .await?;
        self.send(
            scenario,
            "Reply with the single word pong and nothing else. Do not plan anything.",
        )
        .await?;
        // A turn in plan mode may still end with a plan; it is left be.
        self.drive(
            &agent,
            &follow,
            "the turn to end",
            |_| {
                Ok(super::asks::Answer::Codex(wire::codex_answer::Of::Plan(
                    wire::PlanAnswer {
                        choice: wire::PlanChoice::KeepPlanning as i32,
                        note: None,
                    },
                )))
            },
            |log| settled(kind, log),
        )
        .await?;
        self.note_model(&follow);
        let live = follow.snapshot();
        let now = read(&live.state(kind));
        if now.as_deref() != Some(want) {
            return Err(format!("the session reads {now:?}, not {want}"));
        }
        let captured = self.captured(scenario)?;
        let replayed = read(&captured.state(kind));
        if replayed != now {
            return Err(format!(
                "the replay reads {replayed:?}, the session {now:?}"
            ));
        }
        judge(&captured.shape(kind), &live.shape(kind))?;
        Ok(Verdict::Pass)
    }

    /// Codex made read-only from amux.
    pub(super) async fn permission(&self) -> Result<Verdict, String> {
        self.change(
            Scenario::Permission,
            codex_input::Of::Permission(wire::SetPermission {
                value: "read-only".into(),
            }),
            |state| state.permission.clone(),
            "read-only",
        )
        .await
    }

    /// Codex put in plan mode from amux.
    pub(super) async fn mode(&self) -> Result<Verdict, String> {
        self.change(
            Scenario::Mode,
            codex_input::Of::Mode(wire::SetMode {
                value: "plan".into(),
            }),
            |state| state.mode.clone(),
            "plan",
        )
        .await
    }
}
