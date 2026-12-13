//! The daemon as one function of its state and an input.
//!
//! [`Daemon::step`] takes one decoded [`Input`] and appends the [`Output`]s
//! it wants done. It owns fast WAL SQLite transactions (`synchronous=NORMAL`)
//! with zero disk fsyncs, zero journal file reads, and zero filesystem
//! mutations (`read_dir` / `remove_file`): time and randomness arrive as
//! inputs, sockets, codecs, journal reads and segment reclamation are the
//! driver's, and anything slow is a [`Job`] whose outcome comes back as an
//! input. Every step ends by checking the cheap invariants, and a violation
//! is reported as [`Output::Dump`] rather than carried on from.
//! `docs/ARCHITECTURE.md` gives the principles.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use store::Sqlite;

pub mod blobs;
pub mod catalogue;
pub mod checkpoints;
mod codec;
pub mod deliveries;
pub mod drafts;
mod families;
pub mod fingerprint;
pub mod generation;
mod git;
pub mod host_set;
pub mod ids;
pub mod ingest;
mod introductions;
mod io;
pub mod links;
pub mod names;
mod notifications;
pub mod pairing;
pub mod payload;
mod peers;
pub mod presence;
pub mod reach;
pub mod redact;
pub mod retention;
pub mod reviews;
pub mod serve;
pub mod sources;
pub mod subagents;
pub mod trust;
pub mod usage;
pub mod workspaces;

pub use blobs::Blobs;
pub use checkpoints::Checkpoints;
pub use deliveries::{Deliveries, DrainReport, delivery_envelope_id};
pub use families::{
    CAUSELESS_GRACE_MS, CONTINUE_AFTER_RESTART, Create, Ended, FamilyState, Filing, Refusal,
    Resume, Waiting, reopens,
};
pub use fingerprint::Fingerprint;
pub use ids::{
    AccountId, AgentId, AttemptId, CallId, ChannelId, HostId, JobId, LinkId, PairingId, TimerId,
};
pub use ingest::Journals;
pub use io::{
    IngestEnd, Ingested, Input, Job, JournalRead, Output, ParentSays, Recorded, Settings,
    ShellWork, SourcePolicy,
};
pub use links::LinkRegistry;
pub use notifications::Notifications;
pub use pairing::PairingState;
pub use presence::{HostView, Presence, PresenceState, Route};
pub use reach::{
    AttemptOutcome, DialPath, Dialling, Plan, Reach, RelayCarriers, RelayOutcome, RelayReach,
};
pub use redact::Redactor;
pub use retention::{Retain, Retained};
pub use serve::Answers;
pub use sources::{Sources, Standing, from_wire};
pub use usage::AccountRead;

/// The daemon's whole state: the store owned outright, one machine per
/// concern, open calls by id, armed timers and jobs awaiting their result.
pub struct Daemon {
    store: Sqlite,
    routing: RoutingState,
    presence: PresenceState,
    host_set: host_set::HostSet,
    sources: Sources,
    families: FamilyState,
    pairing: PairingState,
    trust: trust::Trust,
    answers: Answers,
    journals: Journals,
    checkpoints: Checkpoints,
    notifications: Notifications,
    blobs: Blobs,
    deliveries: Deliveries,
    /// The workspaces experiment's lifecycle, idle when it is off.
    workspaces: workspaces::WorkspaceState,
    timers: Timers,
    pending: Pending,
    settings: Settings,
    options: StartOptions,
    /// What the step under way touched, for the cheap invariants at its
    /// end. Not part of the core's state: every step starts it empty.
    touched: Touched,
    /// The store's count of changed rows as of the last step's end, so a
    /// step that wrote anything is told apart. Not part of the core's
    /// state: a core over another connection counts from its own.
    changes: u64,
}

/// What a daemon runs under, fixed for the run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartOptions {
    /// The installation's generation as of this run: the one this host's
    /// own rows are served under.
    pub generation: u64,
    /// The directory holding each own agent's directory, named by its id.
    /// Not part of the checkpoint: a restored core is handed the place it
    /// reads its agents from, which a dump's replay unpacks elsewhere.
    #[serde(skip)]
    pub agents: PathBuf,
    /// The directory holding each paired host's replicas' files, by host
    /// and then by agent.
    pub replicas: PathBuf,
    /// How long one step may take before it is reported with a dump.
    pub budget: StepBudget,
    /// The daemon runs the workspaces experiment (`workspaces/1`), switched
    /// on as it started: each own agent is a member of the workspace its
    /// folder is in, and a create in a new workspace writes its row first.
    pub workspaces: bool,
    /// The daemon runs the suspension experiment (`suspension/1`): an own
    /// agent's run is kept across the resumes that continue it, an end its
    /// journal gives no cause for is recorded only after a grace, and after
    /// a restart of the machine each agent found gone is suspended or
    /// continued. Rows already suspended are handled with it off too.
    pub suspension: bool,
    /// The daemon runs the reviews experiment (`reviews/1`): each own
    /// agent may have a review of its working tree, written through the
    /// core and told to every client on the agent's row.
    pub reviews: bool,
    /// The machine has booted since the daemon before this one started: an
    /// agent this start finds gone ended with the machine, not by a fault.
    pub rebooted: bool,
}

impl Daemon {
    /// A daemon over `store` with nothing linked, open or armed.
    pub fn new(store: Sqlite, options: StartOptions) -> Self {
        Self {
            changes: store.changes(),
            trust: trust::Trust::load(&store),
            store,
            options,
            routing: RoutingState::default(),
            presence: PresenceState::default(),
            host_set: host_set::HostSet::default(),
            sources: Sources::default(),
            families: FamilyState::default(),
            pairing: PairingState::default(),
            answers: Answers::default(),
            journals: Journals::default(),
            checkpoints: Checkpoints::default(),
            notifications: Notifications::default(),
            blobs: Blobs::default(),
            deliveries: Deliveries::default(),
            workspaces: workspaces::WorkspaceState::default(),
            timers: Timers::default(),
            pending: Pending::default(),
            settings: Settings::default(),
            touched: Touched::default(),
        }
    }

    /// One input in, outputs appended. Ends by checking the cheap
    /// invariants; a violation appends [`Output::Dump`], and so does a step
    /// that took longer than its budget.
    pub fn step(&mut self, input: Input, out: &mut Vec<Output>) {
        // The step's own duration is the one reading of the world a core
        // makes: it decides nothing but whether to ask for a dump.
        let started = StepStart::now();
        let kind = input.kind();
        self.touched = Touched::default();
        // What waited out a WAL checkpoint that has ended goes first, so
        // writes land in the order they came.
        let mut released = 0;
        self.release_held(&mut released, false, out);
        if let Some(input) = self.checkpoints.hold(input) {
            self.dispatch(input, out);
        }
        // A failed WAL checkpoint lets go of what waited at once; one that
        // is done serialized the core with it waiting, so it waits for the
        // next step, the driver's Checkpointed, which the ring segment
        // started at that state records.
        if !self.touched.serialized {
            self.release_held(&mut released, true, out);
        }
        self.settle_deliveries(out);
        self.settle_introductions(out);
        self.tell_presence();
        self.publish_host_set(out);
        self.follow_touched(out);
        self.arm_on_commit(out);
        let checked = self.check_step_invariants();
        let budget = self.options.budget;
        for reason in finish_step(started, budget, 0, Some(kind), checked) {
            tracing::error!(%reason, input = kind, "a daemon core step asked for a dump");
            out.push(Output::Dump { reason });
        }
    }

    /// Steps one input: the work of [`Daemon::step`] between the hold and
    /// the checks.
    fn dispatch(&mut self, input: Input, out: &mut Vec<Output>) {
        match input {
            Input::Tick { now_ms, link_ms } => {
                self.timers.now_ms = now_ms;
                self.timers.link_ms = link_ms;
            }
            Input::ClientCall { call, request } => self.client_call(call, request, out),
            Input::PeerCall {
                from,
                call,
                request,
            } => self.peer_call(from, call, request, out),
            Input::PeerAnswer { call, answer } => self.peer_answered(call, answer, out),
            Input::CallCancelled { call } => {
                self.cancelled(call);
                self.pairing_call_closed(call, out);
                self.publish_pairing(out);
                self.message_cancelled(call, out);
            }
            Input::AnswerLagged { call } => self.lagged(call, out),
            Input::JobDone { job, result } if self.is_checkpoint(job) => {
                self.checkpoint_done(result, out)
            }
            Input::JobDone { job, result } => {
                if !self.push_done(job, &result, out)
                    && !self.blob_done(job, &result, out)
                    && !self.workspace_job_done(job, &result, out)
                    && !self.review_job_done(job, &result, out)
                {
                    self.registry_job(job, result, out);
                }
            }
            Input::WorkspaceEnvironment { agent, problem } => {
                self.workspace_environment(agent, problem.map_or(Ok(()), Err), out)
            }
            Input::Nudge { agent } => self.ingest(agent, out),
            Input::JournalFrames {
                agent,
                read_id,
                read,
            } => self.journal_frames(agent, read_id, *read, out),
            Input::AgentHello { agent } => self.process_hello(agent, out),
            Input::ControlClosed { agent, ended } => self.control_closed(agent, ended, out),
            Input::Adopted { agent } => self.adopted(agent, out),
            Input::Exiting { agent } => self.exiting(agent),
            Input::Stopping => self.daemon_stopping(),
            Input::Retain(retain) => self.retain(retain, out),
            Input::Swept => {
                self.swept(out);
                self.lanes_swept(out);
                self.deliveries_due();
                self.drain_notifications(out);
            }
            Input::Checkpointed => self.checkpointed(out),
            Input::Verdict {
                agent,
                input_id,
                verdict,
            } => self.verdict(agent, &input_id, verdict, out),
            Input::Timer {
                id: TimerId::Lane(agent),
            } => self.lane_timer(agent, out),
            Input::Timer {
                id: id @ (TimerId::Start(_) | TimerId::Exit(_) | TimerId::Grace(_)),
            } => self.registry_timer(id, out),
            Input::Timer {
                id: TimerId::Ingest(agent),
            } => self.ingest_again(agent, out),
            Input::Timer {
                id: TimerId::ReleaseHeld,
            } => {}
            Input::Timer {
                id: TimerId::Deliveries,
            } => {
                self.deliveries_due();
                self.introductions_due();
            }
            Input::Timer {
                id: TimerId::Checkpoint,
            } => self.take_checkpoint(out),
            Input::Timer {
                id: TimerId::Notifications,
            } => self.notifications_due(out),
            Input::Timer {
                id: TimerId::Follow(host),
            } => self.follow_due(host, out),
            Input::Timer {
                id: TimerId::Source(host, agent),
            } => self.source_due(host, agent, out),
            Input::Configure(settings) => self.settings = settings,
            Input::ShellSession { agent, event } => self.publish_session(&agent, event, out),
            Input::LinkUp {
                link,
                peer,
                kind,
                lan,
                resumed,
            } => self.link_up(link, peer, kind, lan, resumed.as_ref(), out),
            Input::LinkDown { link, reason } => self.link_down(link, reason, out),
            Input::LinkCarried { link, kind, lan } => self.link_carried(link, kind, lan),
            Input::LinkControl { link, frame } => self.link_control(link, frame, out),
            Input::Credential {
                link,
                expires_at_ms,
                fetched_at_ms,
            } => self.credential(link, expires_at_ms, fetched_at_ms, out),
            Input::Timer {
                id: TimerId::Refresh(link),
            } => self.refresh_due(link, out),
            Input::WantChannel { link, peer } => self.want_channel(link, peer, out),
            Input::ChannelClosed { channel } => self.channel_closed(channel),
            Input::Plan { pays } => self.plan_said(pays, out),

            Input::Started => {
                self.trust_started(out);
                self.load_providers();
                self.say_accounts(out);
            }
            Input::ChangeTrust(change) => self.change_trust(change, None, out),
            Input::Policy(policy) => self.set_policy(policy, out),
            Input::HostForgotten { host } => {
                self.forget_addresses(host);
                self.forget_host(host);
                self.stop_reaching(host, out);
            }
            Input::Dialling(dialling) => self.dialling(dialling, out),
            Input::Listening(listening) => self.listening(listening),
            Input::Wanted { host } => self.want_host(host, out),
            Input::AttemptEnded {
                host,
                attempt,
                outcome,
            } => self.attempt_ended(host, attempt, outcome, out),
            Input::Timer {
                id: TimerId::Attempt(host),
            } => self.attempt_due(host, out),
            Input::Timer {
                id: TimerId::Retry(host),
            } => self.retry_due(host, out),
            Input::NetworkChanged => self.relay_network_changed(out),
            Input::RelayWanted(wanted) => self.relay_wanted(wanted, out),
            Input::RelayPrepared { attempt, host } => self.relay_prepared(attempt, &host),
            Input::RelayUdp { host, reached } => self.relay_udp(host, reached),
            Input::RelayLinked { attempt } => self.relay_linked(attempt),
            Input::RelayEnded { attempt, outcome } => self.relay_ended(attempt, outcome, out),
            Input::Timer {
                id: TimerId::RelayRetry,
            } => self.relay_retry_due(out),
            Input::PairingOpened { session, opened } => {
                self.pairing_opened(session, opened, out);
                self.publish_pairing(out);
            }
            Input::PairingMessage { session, message } => {
                self.pairing_message(session, message, out);
                self.publish_pairing(out);
            }
            Input::PairingClosed { session, status } => {
                self.pairing_closed(session, status, out);
                self.publish_pairing(out);
            }
            Input::Timer {
                id: TimerId::Pairing(session),
            } => {
                self.pairing_timer(session, out);
                self.publish_pairing(out);
            }
            Input::Entropy(fresh) => self.entropy(fresh),
            Input::PeerRevoked { host } => {
                self.peer_revoked(host);
            }
            Input::ChannelAnswered { channel } => self.channel_answered(channel, out),
            Input::OwnHost(entry) => self.own_host_said(*entry),
            Input::AccountRead(read) => self.account_read(&read, out),
            Input::Timer {
                id: TimerId::Accounts,
            } => self.accounts_due(out),
            Input::Candidates { found } => self.candidates_found(found, out),
            Input::OwnProfiles { hosts } => self.own_profiles(hosts),
        }
    }

    /// The cheap predicates production checks after every step, at the
    /// boundaries the step crossed: each costs constant time per row the
    /// step touched and never scans the block.
    pub fn check_step_invariants(&self) -> Result<(), Violation> {
        for page in &self.touched.paged {
            let PageJoined {
                agent,
                before_order,
                lowest,
                highest,
                boundary,
            } = page;
            // Joined where the block began, the block now begins at the
            // page's lowest item, or where it did for an empty page.
            let joined_below = highest.is_none_or(|highest| highest < *before_order);
            if !joined_below || *boundary != Some(lowest.unwrap_or(*before_order)) {
                return Err(Violation {
                    invariant: PAGE_OFF_THE_BOUNDARY,
                    detail: format!(
                        "a page below order {before_order} holding orders {lowest:?}..={highest:?} \
                         joined replica {}'s block, whose lower boundary is now {boundary:?}",
                        hex(&agent.agent)
                    ),
                });
            }
        }
        for (parent, caught_up) in &self.touched.deleted_parents {
            if parent.host != self.store.own_host() && !caught_up {
                return Err(Violation {
                    invariant: DELETED_UNDER_A_STALE_LISTING,
                    detail: format!(
                        "children of {} were deleted with it before host {}'s listing caught up",
                        hex(&parent.agent),
                        hex(&parent.host)
                    ),
                });
            }
        }
        for (parent, id, parent_incarnation, removal) in &self.touched.outbox_removed {
            let held = match removal {
                deliveries::Removal::Accepted => self
                    .store
                    .item_by_input(parent, id)
                    .ok()
                    .flatten()
                    .is_some(),
                // Judged where the parent lives, from its own row: gone,
                // exited (an exited agent's next life is a new run), or in a
                // run the report's incarnation is not of.
                deliveries::Removal::Stale => {
                    self.store.agent(parent).ok().flatten().is_none_or(|row| {
                        row.lifecycle == wire::Lifecycle::Exited as i32
                            || !self
                                .of_current_run(&row, *parent_incarnation)
                                .unwrap_or(false)
                    })
                }
                deliveries::Removal::Unpaired => {
                    HostId::from_slice(&parent.host).is_some_and(|host| !self.sources.trusts(host))
                }
                deliveries::Removal::AcceptedThere | deliveries::Removal::StaleThere => true,
            };
            if !held {
                return Err(Violation {
                    invariant: OUTBOX_ROW_DELETED_UNACCEPTED,
                    detail: format!(
                        "the report {} to {} was deleted as {removal:?}, which its parent's row \
                         and items do not bear out",
                        hex(id),
                        hex(&parent.agent)
                    ),
                });
            }
        }
        for (id, already) in &self.touched.handed {
            if *already {
                return Err(Violation {
                    invariant: REPORT_HANDED_TWICE,
                    detail: format!(
                        "the report {} was handed to its parent while it was already in hand",
                        hex(id)
                    ),
                });
            }
        }
        for (agent, revision) in &self.touched.answered {
            let committed = match self.store.agent(agent) {
                Ok(Some(row)) => row.next_revision.saturating_sub(1),
                // Deleted later in the step, which ended its streams: what
                // they were answered was committed then.
                Ok(None) => continue,
                Err(_) => 0,
            };
            if *revision > committed {
                return Err(Violation {
                    invariant: ANSWERED_UNCOMMITTED,
                    detail: format!(
                        "an answer about agent {} carried revision {revision}; the store has \
                         committed through {committed}",
                        hex(&agent.agent)
                    ),
                });
            }
        }
        for (agent, below) in &self.touched.reclaimed {
            let durable = self.checkpoints.durable_cursor(*agent);
            if durable.is_none_or(|durable| *below > durable) {
                return Err(Violation {
                    invariant: RECLAIMED_ABOVE_CHECKPOINT,
                    detail: format!(
                        "agent {}'s journal was reclaimed below {below}; the newest checkpoint on \
                         the drive holds its cursor at {durable:?}",
                        hex(&agent.0)
                    ),
                });
            }
        }
        if let Some((opened, before)) = self.touched.opened_under
            && opened < before
        {
            return Err(Violation {
                invariant: GENERATION_FELL,
                detail: format!(
                    "a stream opened under generation {opened} after one under {before}"
                ),
            });
        }
        if let Some(broken) = &self.touched.workspace_broken {
            return Err(Violation {
                invariant: Check {
                    id: broken.check.id,
                    sentence: broken.check.sentence,
                },
                detail: broken.detail.clone(),
            });
        }
        if let Some(agent) = self.touched.after_end.first() {
            return Err(Violation {
                invariant: SUBAGENT_AFTER_ITS_END,
                detail: format!(
                    "provider subagent {} was given items after its end, with no start",
                    hex(&agent.agent)
                ),
            });
        }
        if let Some(violation) = self.touched.turn_violations.first() {
            let agent = hex(&violation.agent.agent);
            let turn = violation.turn;
            let (invariant, detail) = match &violation.broke {
                store::TurnBreak::NewKeyAfterEnd { key } => (
                    NEW_ITEM_IN_ENDED_TURN,
                    format!(
                        "agent {agent}'s new item {key} was stamped with turn {turn}, which had \
                         ended; it was filed between turns"
                    ),
                ),
                store::TurnBreak::ChangedAfterEnd { key } => (
                    ENDED_TURN_CHANGED,
                    format!(
                        "agent {agent}'s item {key} of turn {turn} changed after the turn ended"
                    ),
                ),
                store::TurnBreak::EndedByNewer { newer } => (
                    TURN_OPENED_OVER_UNFINISHED,
                    format!(
                        "agent {agent}'s turn {newer} came while turn {turn} was unfinished; the \
                         store ended {turn}"
                    ),
                ),
            };
            return Err(Violation { invariant, detail });
        }
        if let Some((host, named)) = self.touched.foreign_parts.first() {
            return Err(Violation {
                invariant: PART_OF_ANOTHER_AGENT,
                detail: format!(
                    "agent {}'s journal held a part for agent {}, which is not one of its provider \
                     subagents",
                    hex(&host.agent),
                    hex(named)
                ),
            });
        }
        if self.touched.committed_while_held {
            return Err(Violation {
                invariant: NO_COMMIT_WHILE_HELD,
                detail: format!(
                    "the store committed while its WAL was being moved, {} inputs waiting",
                    self.checkpoints.held()
                ),
            });
        }
        Ok(())
    }

    /// The core as of this step, serialized. With the store's main file
    /// after a passive WAL checkpoint that no commit has followed, it is
    /// the daemon exactly. A checkpoint is read only by the build that
    /// wrote it: rings are reset with the stores they sit beside, so no
    /// other layout is ever met.
    pub fn checkpoint(&self) -> Vec<u8> {
        let core = (
            &self.routing,
            &self.presence,
            &self.sources,
            &self.families,
            (&self.pairing, &self.trust),
            (&self.answers, &self.host_set),
            &self.journals,
            &self.checkpoints,
            &self.notifications,
            &self.blobs,
            (&self.deliveries, &self.workspaces),
            &self.timers,
            &self.pending,
            &self.settings,
            &self.options,
        );
        postcard::to_allocvec(&core).expect("the core's state serializes")
    }

    /// Rebuilds a core from a checkpoint and the store it was taken beside,
    /// its agents' directories under `agents`. A checkpoint that does not
    /// decode is refused, never half applied.
    pub fn restore(
        checkpoint: &[u8],
        store: Sqlite,
        agents: PathBuf,
    ) -> Result<Daemon, RestoreError> {
        let (
            routing,
            presence,
            sources,
            families,
            (pairing, trust),
            (mut answers, host_set),
            journals,
            mut checkpoints,
            notifications,
            blobs,
            (deliveries, workspaces),
            timers,
            pending,
            settings,
            mut options,
        ) = checkpoint_parts(checkpoint)?;
        options.agents = agents;
        answers.rebuild_indexes();
        checkpoints.rebuild_dedup();
        let trust = trust.restored(&store);
        Ok(Daemon {
            routing,
            presence,
            sources,
            families,
            pairing,
            trust,
            answers,
            host_set,
            journals,
            checkpoints,
            notifications,
            blobs,
            deliveries,
            workspaces,
            timers,
            pending,
            settings,
            ..Daemon::new(store, options)
        })
    }

    /// What the core remembers about its checkpoints.
    pub fn checkpoints(&self) -> &Checkpoints {
        &self.checkpoints
    }

    /// The store the core owns, for reading.
    pub fn store(&self) -> &Sqlite {
        &self.store
    }

    /// The store the core owned, once the core is done with.
    pub fn into_store(self) -> Sqlite {
        self.store
    }

    /// Sets how long one step may take before it is reported: a replay of
    /// a checkpoint the daemon took under its own budget runs under none,
    /// so that its steps are a function of their inputs alone.
    pub fn set_budget(&mut self, budget: StepBudget) {
        self.options.budget = budget;
    }
}

/// The single daemon's cheap invariants, as the sentences a violation
/// names.
pub const ANSWERED_UNCOMMITTED: Check = Check {
    id: "daemon.answered_uncommitted",
    sentence: "no answer carries a revision of this host's agent that the store has not committed",
};
pub const RECLAIMED_ABOVE_CHECKPOINT: Check = Check {
    id: "daemon.reclaimed_above_checkpoint",
    sentence: "an agent's journal is reclaimed only below the cursor of the newest checkpoint on the drive",
};
pub const GENERATION_FELL: Check = Check {
    id: "daemon.generation_fell",
    sentence: "the generation this host's streams open under only ever rises",
};

/// No store commit lands while a checkpoint's WAL job moves the WAL into
/// the main file, so the main file then holds exactly what the checkpoint
/// serializes beside it.
pub const NO_COMMIT_WHILE_HELD: Check = Check {
    id: "daemon.no_commit_while_held",
    sentence: "nothing is committed while a checkpoint moves the WAL into the main file",
};

/// The sources' and families' cheap invariants.
pub const PAGE_OFF_THE_BOUNDARY: Check = Check {
    id: "daemon.page_off_the_boundary",
    sentence: "a page from the origin joins a replica's block only at the block's lower boundary",
};
pub const DELETED_UNDER_A_STALE_LISTING: Check = Check {
    id: "daemon.deleted_under_a_stale_listing",
    sentence: "a child is deleted for its parent on another host only under that host's caught-up listing",
};

/// The deliveries' cheap invariants.
pub const OUTBOX_ROW_DELETED_UNACCEPTED: Check = Check {
    id: "daemon.outbox_row_deleted_unaccepted",
    sentence: "an outbox row is deleted only once its parent \
     accepted it, or once the parent's incarnation or pairing it was for is gone",
};
pub const REPORT_HANDED_TWICE: Check = Check {
    id: "daemon.report_handed_twice",
    sentence: "a report is handed to its parent at most once at a time",
};

pub const SUBAGENT_AFTER_ITS_END: Check = Check {
    id: "daemon.subagent_after_its_end",
    sentence: "a provider subagent's end comes after its last item: no part gives it items once it \
               has ended, unless a start continues it or the part carries an end of its own",
};
pub const PART_OF_ANOTHER_AGENT: Check = Check {
    id: "daemon.part_of_another_agent",
    sentence: "each frame's parts name agents the host runs: no part names an agent that is not one \
               of its own provider subagents",
};

/// The turns' cheap invariants, judged at commit: a finished turn never
/// changes, and only an agent's newest turn is unfinished.
pub const NEW_ITEM_IN_ENDED_TURN: Check = Check {
    id: "daemon.new_item_in_ended_turn",
    sentence: "no new item is stamped with a turn that has ended",
};
pub const ENDED_TURN_CHANGED: Check = Check {
    id: "daemon.ended_turn_changed",
    sentence: "no item of a turn that has ended is revised or appended to",
};
pub const TURN_OPENED_OVER_UNFINISHED: Check = Check {
    id: "daemon.turn_opened_over_unfinished",
    sentence: "a turn opens only once the agent's turn before it has ended",
};

/// Every check the daemon core makes at the end of a step.
pub const CHECKS: &[Check] = &[
    ANSWERED_UNCOMMITTED,
    RECLAIMED_ABOVE_CHECKPOINT,
    GENERATION_FELL,
    NO_COMMIT_WHILE_HELD,
    PAGE_OFF_THE_BOUNDARY,
    DELETED_UNDER_A_STALE_LISTING,
    OUTBOX_ROW_DELETED_UNACCEPTED,
    REPORT_HANDED_TWICE,
    SUBAGENT_AFTER_ITS_END,
    PART_OF_ANOTHER_AGENT,
    NEW_ITEM_IN_ENDED_TURN,
    ENDED_TURN_CHANGED,
    TURN_OPENED_OVER_UNFINISHED,
];

/// An id as a violation names it.
fn hex(id: &[u8]) -> String {
    id.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A page from the origin that joined a replica's block, as the store held
/// the row after it.
#[derive(Debug)]
struct PageJoined {
    agent: store::AgentKey,
    /// The order the page was asked below.
    before_order: u64,
    /// The page's lowest and highest orders; none for an empty page.
    lowest: Option<u64>,
    highest: Option<u64>,
    /// The block's lower boundary after the page joined.
    boundary: Option<u64>,
}

/// What the step under way touched, as the cheap invariants judge it.
#[derive(Debug, Default)]
struct Touched {
    /// Each own agent answered about, with the newest revision an answer
    /// carried.
    answered: Vec<(store::AgentKey, u64)>,
    /// Each agent whose journal was reclaimed, and the cursor below which.
    reclaimed: Vec<(AgentId, u64)>,
    /// The generation an own stream opened under, and the highest one
    /// opened under before it.
    opened_under: Option<(u64, u64)>,
    /// Each host whose routes or presence the step moved.
    hosts: Vec<HostId>,
    /// Something a host set entry is made of moved.
    host_set: bool,
    /// Each page that joined a replica's block.
    paged: Vec<PageJoined>,
    /// Each parent whose deletion this host's children followed, and
    /// whether its host's listing had caught up then.
    deleted_parents: Vec<(store::AgentKey, bool)>,
    /// The host whose listing this step reads at its CaughtUp.
    judging: Option<HostId>,
    /// Something may have made an outbox row deliverable or stale.
    deliveries_due: bool,
    /// A paired host may have something to be told of another.
    introductions_due: bool,
    /// Each outbox row deleted: its parent, envelope id, the parent
    /// incarnation it was for, and why.
    outbox_removed: Vec<(store::AgentKey, Vec<u8>, u32, deliveries::Removal)>,
    /// Each report handed to its parent, by envelope id, and whether one
    /// with that id was already in hand.
    handed: Vec<(Vec<u8>, bool)>,
    /// The step began moving the WAL into the main file.
    hold_began: bool,
    /// The step serialized the core for a checkpoint.
    serialized: bool,
    /// The store committed while the WAL was being moved.
    committed_while_held: bool,
    /// Each provider subagent a commit gave items after its end.
    after_end: Vec<store::AgentKey>,
    /// What a commit's records did against the rules a turn keeps.
    turn_violations: Vec<store::TurnViolation>,
    /// Each agent whose journal held a part naming an agent with a row that
    /// is not one of its provider subagents, and that agent's id. A part
    /// naming no row at all is not one: a subagent retention reclaimed may
    /// still be reported ended.
    foreign_parts: Vec<(store::AgentKey, Vec<u8>)>,
    /// The workspace core's own check that failed after an input the step
    /// fed it.
    workspace_broken: Option<workspace_core::Broken>,
}

impl Touched {
    fn answered(&mut self, agent: &store::AgentKey, revision: u64) {
        match self.answered.iter_mut().find(|(seen, _)| seen == agent) {
            Some((_, newest)) => *newest = (*newest).max(revision),
            None => self.answered.push((agent.clone(), revision)),
        }
    }

    fn host(&mut self, host: HostId) {
        if !self.hosts.contains(&host) {
            self.hosts.push(host);
        }
    }
}

/// Links and the routes they make.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingState {
    links: LinkRegistry,
    catalogue: catalogue::Catalogue,
    /// The addresses each trusted host last listed for itself, each with
    /// where it came from: the trust file's, until the host says them
    /// again.
    addresses: std::collections::BTreeMap<HostId, Vec<payload::PeerAddress>>,
    /// The address the relay last saw this host's packets come from.
    observed: Option<std::net::SocketAddr>,
    /// Each host being dialled, and when it is tried next.
    reach: reach::Reach,
}

/// The clock as last told and the timers armed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timers {
    now_ms: u64,
    link_ms: u64,
    /// The timers armed that the core keeps count of, so one cancelled
    /// after it rang is told apart.
    armed: std::collections::BTreeSet<TimerId>,
}

/// Jobs and calls to peers awaiting their result.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    /// The last job id minted.
    next_job: u64,
    /// The calls made of peers.
    peers: peers::PeerCalls,
}

pub use core_ring::{Check, DumpReason, StepBudget, StepStart, Violation, finish_step};

/// The core's state as a checkpoint holds it, in the order
/// [`Daemon::checkpoint`] writes it.
type Parts = (
    RoutingState,
    PresenceState,
    Sources,
    FamilyState,
    (PairingState, trust::Trust),
    (Answers, host_set::HostSet),
    Journals,
    Checkpoints,
    Notifications,
    Blobs,
    (Deliveries, workspaces::WorkspaceState),
    Timers,
    Pending,
    Settings,
    StartOptions,
);

/// A checkpoint's state read back.
fn checkpoint_parts(checkpoint: &[u8]) -> Result<Parts, RestoreError> {
    postcard::from_bytes(checkpoint).map_err(RestoreError::of)
}

/// Why a checkpoint could not be restored: its bytes do not decode under
/// this build's layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreError(String);

impl RestoreError {
    fn of(error: postcard::Error) -> Self {
        Self(error.to_string())
    }
}

impl fmt::Display for RestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the checkpoint does not decode: {}", self.0)
    }
}

impl std::error::Error for RestoreError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checkpoint_that_does_not_decode_is_refused() {
        let store = Sqlite::open_in_memory(*b"own-host-0000000").expect("a store opens");
        assert!(Daemon::restore(&[0xff], store, PathBuf::new()).is_err());
    }
}
