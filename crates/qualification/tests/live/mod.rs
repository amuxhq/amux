//! The live provider compatibility lane: a real daemon started from the
//! built amux binary, hosting the real provider under the operator's own
//! login, driven through the CLI verbs, and judged by what the daemon
//! committed to the profile store as a client subscribed to it reads it.
//!
//! Each target runs one provider entry point through its scenarios:
//! initialization and capabilities, one response, one native decision,
//! interrupt and resume; a plan decided, questions skipped and replied to
//! instead (asks.rs); usage windows read, and what the agent and the host
//! offer (offers.rs). Codex adds a permission change, a mode change and
//! attach: its own app co-driving the agent beside amux's client, captured
//! terminal by terminal (attach.rs). Each kind's corpus scenarios follow
//! (corpus.rs for both Claude kinds, codex_corpus.rs), and terminal Claude
//! adds its own (pty.rs) and asks answered in its own attached terminal
//! (terminal.rs). A scenario asserts protocol structure
//! and real effects, never generated prose: the item classes, asks,
//! decisions, phase changes and turn ends the interpreter records have the
//! shape it records for the matching probe recording, replayed from the
//! interpreter fixture that points at the recording beside it in
//! crates/interpret/fixtures. A scenario with no such recording is judged against its own
//! provider traffic replayed through the interpreter.
//!
//! The provider runs behind the probes' capture proxies, so every
//! scenario's traffic is recorded where it can join the corpus
//! (capture.rs).
//!
//! Every result is pass, fail, unavailable (no login, no binary, or a
//! provider older than the corpus) or not_run. With no scenario selected a
//! target reports not_run for each one and starts nothing.

mod asks;
mod attach;
mod capture;
mod codex_corpus;
mod codex_subagents;
mod corpus;
mod offers;
mod pty;
mod pty_subagents;
mod subagents;
mod terminal;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use interpret::Replayed;
use tokio::process::{Child, Command};
use tonic::transport::{Channel, Endpoint};
use ui_state::{AgentState, ItemBody, OpenAsk};
use wire::installation_service_client::InstallationServiceClient;
use wire::{
    AgentSettings, ClaudeAnswer, ClaudePtyInput, ClaudeSdkInput, CodexInput, Input, Item, Kind,
    Phase, Snapshot, claude_answer, claude_pty_input, claude_sdk_input, codex_input,
    permission_answer, send_input_response, session_event,
};

/// Claude runs on its cheapest model; the lane judges structure, not wit.
const CLAUDE_MODEL: &str = "haiku";
/// Claude must not update itself under a run: the version a run reports
/// is the version it judged.
const UPDATE_GUARDS: &[(&str, &str)] = &[
    ("DISABLE_AUTOUPDATER", "1"),
    ("DISABLE_UPDATES", "1"),
    ("DISABLE_INSTALLATION_CHECKS", "1"),
];
/// How long a new agent may take to accept input.
const READY: Duration = Duration::from_secs(120);
/// How long a start may take to finish reporting after it takes input.
const SETTLE: Duration = Duration::from_secs(15);
/// How long one turn may take.
const TURN: Duration = Duration::from_secs(240);
/// How long a whole scenario may take before it is a hang.
const SCENARIO: Duration = Duration::from_secs(600);
/// How long one CLI verb may take.
const VERB: Duration = Duration::from_secs(60);
/// The stack the run's thread has: Linux's default main thread's.
const RUN_STACK: usize = 8 << 20;
/// Whether an agent's Codex listens on a socket another client can join:
/// Codex's own app attached (attach.rs), or the second client that stops a
/// child (codex_subagents/stop.rs). A Windows host runs Codex over stdio.
// out of scope on Windows: attach.
const CODEX_SOCKET: bool = cfg!(unix);
/// Why a scenario that needs Codex's socket did not run.
const NO_CODEX_SOCKET: &str = "it needs Codex's socket, which a Windows host doesn't open \
     (attach is out of scope on Windows)";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    Initialize,
    Respond,
    Decide,
    Interrupt,
    Resume,
    Plan,
    Questions,
    Usage,
    Catalogue,
    HostCatalogue,
    Permission,
    Mode,
    Attach,
    MultiTurn,
    Compacted,
    Cleared,
    Controls,
    Effort,
    ConfiguredTurn,
    QuestionAsked,
    QuestionEveryShape,
    QuestionDismissed,
    PlanReviewed,
    ElicitationAccepted,
    ElicitationDeclined,
    ElicitationCancelled,
    ElicitationLinkAccepted,
    FailedToolServer,
    FailingCommand,
    TaskList,
    BackgroundShell,
    SubagentTask,
    Image,
    SignInProblem,
    SteerFolded,
    ReviewAttachment,
    ApprovalDeny,
    InjectIdle,
    InjectDrain,
    TwoAssistantMessages,
    ReasoningSummary,
    Exploring,
    FileChanges,
    FileMoved,
    Compaction,
    TurnError,
    TurnRetries,
    SignedOut,
    WebSearch,
    Subagent,
    BackgroundTerminal,
    ToolServerForm,
    AccessGrant,
    AutomaticReview,
    ApprovalScopes,
    ModeCycle,
    LongPrompt,
    ApiError,
    PermissionScoped,
    PermissionDenied,
    TerminalAllow,
    TerminalEscape,
    TerminalQuestion,
    SubagentsParallel,
    SubagentNested,
    SubagentAsk,
    SubagentStopped,
    SubagentContinued,
    SubagentResumed,
    SubagentAmuxTools,
    SubagentElicitation,
    ChildCommand,
    ChildApproval,
    ChildStop,
    ChildContinued,
    ChildResume,
    ChildTools,
    PtySubagentsParallel,
    PtySubagentNested,
    PtySubagentAsk,
    PtySubagentStopped,
    PtySubagentStoppedForeground,
    PtySubagentContinued,
    PtySubagentResumed,
    PtySubagentAmuxTools,
    PtySubagentElicitation,
}

/// Every scenario, in the order a run takes them.
pub const SCENARIOS: [Scenario; 86] = [
    Scenario::Initialize,
    Scenario::Respond,
    Scenario::Decide,
    Scenario::Interrupt,
    Scenario::Resume,
    Scenario::Plan,
    Scenario::Questions,
    Scenario::Usage,
    Scenario::Catalogue,
    Scenario::HostCatalogue,
    Scenario::Permission,
    Scenario::Mode,
    Scenario::Attach,
    Scenario::MultiTurn,
    Scenario::Compacted,
    Scenario::Cleared,
    Scenario::Controls,
    Scenario::Effort,
    Scenario::ConfiguredTurn,
    Scenario::QuestionAsked,
    Scenario::QuestionEveryShape,
    Scenario::QuestionDismissed,
    Scenario::PlanReviewed,
    Scenario::ElicitationAccepted,
    Scenario::ElicitationDeclined,
    Scenario::ElicitationCancelled,
    Scenario::ElicitationLinkAccepted,
    Scenario::FailedToolServer,
    Scenario::FailingCommand,
    Scenario::TaskList,
    Scenario::BackgroundShell,
    Scenario::SubagentTask,
    Scenario::Image,
    Scenario::SignInProblem,
    Scenario::SteerFolded,
    Scenario::ReviewAttachment,
    Scenario::ApprovalDeny,
    Scenario::InjectIdle,
    Scenario::InjectDrain,
    Scenario::TwoAssistantMessages,
    Scenario::ReasoningSummary,
    Scenario::Exploring,
    Scenario::FileChanges,
    Scenario::FileMoved,
    Scenario::Compaction,
    Scenario::TurnError,
    Scenario::TurnRetries,
    Scenario::SignedOut,
    Scenario::WebSearch,
    Scenario::Subagent,
    Scenario::BackgroundTerminal,
    Scenario::ToolServerForm,
    Scenario::AccessGrant,
    Scenario::AutomaticReview,
    Scenario::ApprovalScopes,
    Scenario::ModeCycle,
    Scenario::LongPrompt,
    Scenario::ApiError,
    Scenario::PermissionScoped,
    Scenario::PermissionDenied,
    Scenario::TerminalAllow,
    Scenario::TerminalEscape,
    Scenario::TerminalQuestion,
    Scenario::SubagentsParallel,
    Scenario::SubagentNested,
    Scenario::SubagentAsk,
    Scenario::SubagentStopped,
    Scenario::SubagentContinued,
    Scenario::SubagentResumed,
    Scenario::SubagentAmuxTools,
    Scenario::SubagentElicitation,
    Scenario::ChildCommand,
    Scenario::ChildApproval,
    Scenario::ChildStop,
    Scenario::ChildContinued,
    Scenario::ChildResume,
    Scenario::ChildTools,
    Scenario::PtySubagentsParallel,
    Scenario::PtySubagentNested,
    Scenario::PtySubagentAsk,
    Scenario::PtySubagentStopped,
    Scenario::PtySubagentStoppedForeground,
    Scenario::PtySubagentContinued,
    Scenario::PtySubagentResumed,
    Scenario::PtySubagentAmuxTools,
    Scenario::PtySubagentElicitation,
];

impl Scenario {
    pub fn name(self) -> &'static str {
        match self {
            Scenario::Initialize => "initialize",
            Scenario::Respond => "respond",
            Scenario::Decide => "decide",
            Scenario::Interrupt => "interrupt",
            Scenario::Resume => "resume",
            Scenario::Plan => "plan",
            Scenario::Questions => "questions",
            Scenario::Usage => "usage",
            Scenario::Catalogue => "catalogue",
            Scenario::HostCatalogue => "host_catalogue",
            Scenario::Permission => "permission",
            Scenario::Mode => "mode",
            Scenario::Attach => "attach",
            Scenario::MultiTurn => "multi_turn",
            Scenario::Compacted => "compacted",
            Scenario::Cleared => "cleared",
            Scenario::Controls => "controls",
            Scenario::Effort => "effort",
            Scenario::ConfiguredTurn => "configured_turn",
            Scenario::QuestionAsked => "question_asked",
            Scenario::QuestionEveryShape => "question_every_shape",
            Scenario::QuestionDismissed => "question_dismissed",
            Scenario::PlanReviewed => "plan_reviewed",
            Scenario::ElicitationAccepted => "elicitation_accepted",
            Scenario::ElicitationDeclined => "elicitation_declined",
            Scenario::ElicitationCancelled => "elicitation_cancelled",
            Scenario::ElicitationLinkAccepted => "elicitation_link_accepted",
            Scenario::FailedToolServer => "failed_tool_server",
            Scenario::FailingCommand => "failing_command",
            Scenario::TaskList => "task_list",
            Scenario::BackgroundShell => "background_shell",
            Scenario::SubagentTask => "subagent_task",
            Scenario::Image => "image",
            Scenario::SignInProblem => "sign_in_problem",
            Scenario::SteerFolded => "steer_folded",
            Scenario::ReviewAttachment => "review_attachment",
            Scenario::ApprovalDeny => "approval_deny",
            Scenario::InjectIdle => "inject_idle",
            Scenario::InjectDrain => "inject_drain",
            Scenario::TwoAssistantMessages => "two_assistant_messages",
            Scenario::ReasoningSummary => "reasoning_summary",
            Scenario::Exploring => "exploring",
            Scenario::FileChanges => "file_changes",
            Scenario::FileMoved => "file_moved",
            Scenario::Compaction => "compaction",
            Scenario::TurnError => "turn_error",
            Scenario::TurnRetries => "turn_retries",
            Scenario::SignedOut => "signed_out",
            Scenario::WebSearch => "web_search",
            Scenario::Subagent => "subagent",
            Scenario::BackgroundTerminal => "background_terminal",
            Scenario::ToolServerForm => "tool_server_form",
            Scenario::AccessGrant => "access_grant",
            Scenario::AutomaticReview => "automatic_review",
            Scenario::ApprovalScopes => "approval_scopes",
            Scenario::ModeCycle => "mode_cycle",
            Scenario::LongPrompt => "long_prompt",
            Scenario::ApiError => "api_error",
            Scenario::PermissionScoped => "permission_scoped",
            Scenario::PermissionDenied => "permission_denied",
            Scenario::TerminalAllow => "terminal_allow",
            Scenario::TerminalEscape => "terminal_escape",
            Scenario::TerminalQuestion => "terminal_question",
            Scenario::SubagentsParallel => "subagents_parallel",
            Scenario::SubagentNested => "subagent_nested",
            Scenario::SubagentAsk => "subagent_ask",
            Scenario::SubagentStopped => "subagent_stopped",
            Scenario::SubagentContinued => "subagent_continued",
            Scenario::SubagentResumed => "subagent_resumed",
            Scenario::SubagentAmuxTools => "subagent_amux_tools",
            Scenario::SubagentElicitation => "subagent_elicitation",
            Scenario::ChildCommand => "child_command",
            Scenario::ChildApproval => "child_approval",
            Scenario::ChildStop => "child_stop",
            Scenario::ChildContinued => "child_continued",
            Scenario::ChildResume => "child_resume",
            Scenario::ChildTools => "child_tools",
            Scenario::PtySubagentsParallel => "subagents_parallel",
            Scenario::PtySubagentNested => "subagent_nested",
            Scenario::PtySubagentAsk => "subagent_ask",
            Scenario::PtySubagentStopped => "subagent_stopped",
            Scenario::PtySubagentStoppedForeground => "subagent_stopped_foreground",
            Scenario::PtySubagentContinued => "subagent_continued",
            Scenario::PtySubagentResumed => "subagent_resumed",
            Scenario::PtySubagentAmuxTools => "subagent_amux_tools",
            Scenario::PtySubagentElicitation => "subagent_elicitation",
        }
    }

    /// The scenario's agent's name: agent names take hyphens, not
    /// underscores.
    fn agent(self) -> String {
        self.name().replace('_', "-")
    }

    /// Whether `kind` has what the scenario exercises: terminal Claude
    /// reports no usage or tool-server health and takes no permission,
    /// model or effort from amux, and its capture cannot show how amux
    /// answered a tool server's form on its hook (authored fixtures cover
    /// that); only Codex has amux-set permissions and modes and an app of
    /// its own to attach; the rest record each kind's corpus (corpus.rs for
    /// both Claude kinds, pty.rs and terminal.rs for terminal Claude alone,
    /// codex_corpus.rs for Codex), a failing command, an image and a
    /// message sent into the running turn on every kind. A sent review is
    /// recorded where the corpora that the strict decode tests read are
    /// taken, headless Claude and Codex.
    fn applies(self, kind: Kind) -> bool {
        match self {
            Scenario::Initialize
            | Scenario::Respond
            | Scenario::Decide
            | Scenario::Interrupt
            | Scenario::Resume
            | Scenario::Plan
            | Scenario::Questions
            | Scenario::Catalogue
            | Scenario::HostCatalogue
            | Scenario::FailingCommand
            | Scenario::Image
            | Scenario::SteerFolded => true,
            Scenario::Usage | Scenario::ReviewAttachment => kind != Kind::ClaudePty,
            Scenario::Controls
            | Scenario::Effort
            | Scenario::ElicitationAccepted
            | Scenario::ElicitationDeclined
            | Scenario::ElicitationCancelled
            | Scenario::ElicitationLinkAccepted
            | Scenario::FailedToolServer
            | Scenario::SubagentsParallel
            | Scenario::SubagentNested
            | Scenario::SubagentAsk
            | Scenario::SubagentStopped
            | Scenario::SubagentContinued
            | Scenario::SubagentResumed
            | Scenario::SubagentAmuxTools
            | Scenario::SubagentElicitation => kind == Kind::ClaudeSdk,
            Scenario::MultiTurn
            | Scenario::Compacted
            | Scenario::Cleared
            | Scenario::ConfiguredTurn
            | Scenario::QuestionAsked
            | Scenario::QuestionEveryShape
            | Scenario::QuestionDismissed
            | Scenario::PlanReviewed
            | Scenario::TaskList
            | Scenario::BackgroundShell
            | Scenario::SubagentTask
            | Scenario::SignInProblem => kind != Kind::Codex,
            Scenario::ModeCycle
            | Scenario::LongPrompt
            | Scenario::ApiError
            | Scenario::PermissionScoped
            | Scenario::PermissionDenied
            | Scenario::TerminalAllow
            | Scenario::TerminalEscape
            | Scenario::TerminalQuestion => kind == Kind::ClaudePty,
            Scenario::Permission
            | Scenario::Mode
            | Scenario::Attach
            | Scenario::ApprovalDeny
            | Scenario::InjectIdle
            | Scenario::InjectDrain
            | Scenario::TwoAssistantMessages
            | Scenario::ReasoningSummary
            | Scenario::Exploring
            | Scenario::FileChanges
            | Scenario::FileMoved
            | Scenario::Compaction
            | Scenario::TurnError
            | Scenario::TurnRetries
            | Scenario::SignedOut
            | Scenario::WebSearch
            | Scenario::Subagent
            | Scenario::BackgroundTerminal
            | Scenario::ToolServerForm
            | Scenario::AccessGrant
            | Scenario::AutomaticReview
            | Scenario::ApprovalScopes
            | Scenario::ChildCommand
            | Scenario::ChildApproval
            | Scenario::ChildStop
            | Scenario::ChildContinued
            | Scenario::ChildResume
            | Scenario::ChildTools => kind == Kind::Codex,
            // Terminal Claude's own subagents, named as headless Claude's
            // are (pty_subagents.rs).
            Scenario::PtySubagentsParallel
            | Scenario::PtySubagentNested
            | Scenario::PtySubagentAsk
            | Scenario::PtySubagentStopped
            | Scenario::PtySubagentStoppedForeground
            | Scenario::PtySubagentContinued
            | Scenario::PtySubagentResumed
            | Scenario::PtySubagentAmuxTools
            | Scenario::PtySubagentElicitation => kind == Kind::ClaudePty,
        }
    }
}

/// One provider entry point.
pub struct Driver {
    pub kind: Kind,
    /// The provider command, found on the PATH as the daemon finds it.
    pub command: &'static str,
    /// The interpreter fixture replaying each scenario's probe recording,
    /// by name under crates/interpret/fixtures/<kind>; None for a scenario
    /// judged against its own traffic.
    pub recording: fn(Scenario) -> Option<&'static str>,
    pub replay: fn(&Path) -> Result<Vec<Replayed>, String>,
}

impl Driver {
    fn scenarios(&self) -> Vec<Scenario> {
        SCENARIOS
            .into_iter()
            .filter(|scenario| scenario.applies(self.kind))
            .collect()
    }

    fn tag(&self) -> &'static str {
        match self.kind {
            Kind::ClaudePty => "claude_pty",
            Kind::ClaudeSdk => "claude_sdk",
            Kind::Codex => "codex",
            Kind::Acp => "acp",
            Kind::Unspecified => "unknown",
        }
    }

    fn fixture(&self, scenario: Scenario) -> Option<PathBuf> {
        (self.recording)(scenario).map(|recording| {
            source_tree::crate_dir!()
                .join("../interpret/fixtures")
                .join(self.tag())
                .join(format!("{recording}.json"))
        })
    }
}

pub enum Verdict {
    Pass,
    Fail(String),
    Unavailable(String),
    NotRun(String),
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Verdict::Pass => write!(f, "pass"),
            Verdict::Fail(why) => write!(f, "fail: {why}"),
            Verdict::Unavailable(why) => write!(f, "unavailable: {why}"),
            Verdict::NotRun(why) => write!(f, "not_run: {why}"),
        }
    }
}

struct Report {
    kind: &'static str,
    provider: String,
    corpus: String,
    model: String,
    results: Vec<(Scenario, Verdict)>,
}

impl Report {
    fn print(&self) {
        println!("live {}", self.kind);
        println!("provider  {}", self.provider);
        println!("corpus    {}", self.corpus);
        println!("model     {}", self.model);
        for (scenario, verdict) in &self.results {
            println!("{:<15} {verdict}", scenario.name());
        }
    }

    fn failed(&self) -> bool {
        self.results
            .iter()
            .any(|(_, verdict)| matches!(verdict, Verdict::Fail(_)))
    }
}

/// A target's entry: `<target> all | <scenario>...`.
pub fn main(driver: Driver) -> ExitCode {
    // As every amux `main` does: on Windows a child otherwise inherits this
    // process's output pipe whatever its `Stdio` says, and an agent, which
    // outlives the daemon by design, would hold the pipe Buck's test reads
    // open after the lane has ended, so the run would never finish.
    os::process::harden_start();
    // And as Buck's test runner holds every other test: on Windows the
    // daemon and its agents are born in this process's job, so however the
    // lane ends (a stack overflow, a bound), nothing it started outlives it
    // to hold the worker's folder open.
    let _family = os::process::Family::contain_self();
    // Flags are cargo's or libtest's, handed to every target; a name that
    // is no scenario is a filter that matched nothing here.
    let names: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .collect();
    let selected: Vec<Scenario> = if names.iter().any(|name| name == "all") {
        driver.scenarios()
    } else {
        driver
            .scenarios()
            .iter()
            .copied()
            .filter(|scenario| names.iter().any(|name| name == scenario.name()))
            .collect()
    };
    for name in &names {
        if name != "all"
            && !driver
                .scenarios()
                .iter()
                .any(|scenario| scenario.name() == name)
        {
            eprintln!(
                "no {} scenario named {name}; known: all, {}",
                driver.tag(),
                driver
                    .scenarios()
                    .iter()
                    .map(|scenario| scenario.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    let mut report = Report {
        kind: driver.tag(),
        provider: "not probed".into(),
        corpus: corpus(&driver, &driver.scenarios()).to_string(),
        model: "none".into(),
        results: Vec::new(),
    };
    if selected.is_empty() {
        report.results = driver
            .scenarios()
            .iter()
            .map(|scenario| (*scenario, Verdict::NotRun("no scenario selected".into())))
            .collect();
        report.print();
        return ExitCode::SUCCESS;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    // The run's future holds every scenario's, and an unoptimized build
    // polls it through deep frames: the 1 MiB a Windows main thread has
    // overflowed in `decide`, so it runs on a thread with room.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("live".into())
            .stack_size(RUN_STACK)
            .spawn_scoped(scope, || {
                runtime.block_on(run(&driver, &selected, &mut report))
            })
            .expect("the run's thread")
            .join()
            .expect("the run")
    });
    for scenario in driver.scenarios() {
        if !selected.contains(&scenario) {
            report
                .results
                .push((scenario, Verdict::NotRun("not selected".into())));
        }
    }
    report
        .results
        .sort_by_key(|(scenario, _)| driver.scenarios().iter().position(|s| s == scenario));
    // The attach capture carries its verdict beside it.
    if let Some((_, verdict)) = report.results.iter().find(|(scenario, verdict)| {
        *scenario == Scenario::Attach && !matches!(verdict, Verdict::NotRun(_))
    }) {
        attach::write_verdict(verdict);
    }
    report.print();
    if report.failed() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

async fn run(driver: &Driver, selected: &[Scenario], report: &mut Report) {
    let unavailable = |report: &mut Report, why: String| {
        report.results = selected
            .iter()
            .map(|scenario| (*scenario, Verdict::Unavailable(why.clone())))
            .collect();
    };
    let version = match provider_version(driver.command).await {
        Ok(version) => version,
        Err(why) => return unavailable(report, why),
    };
    report.provider = format!("{} {version}", driver.command);
    let corpus = corpus(driver, selected);
    report.corpus = corpus.to_string();
    if Version::parse(&version) < corpus.version {
        return unavailable(
            report,
            format!(
                "{} {version} is older than the corpus ({})",
                driver.command, corpus.version
            ),
        );
    }
    let install = match Install::start(driver).await {
        Ok(install) => install,
        Err(why) if why.starts_with("no Codex login") => return unavailable(report, why),
        Err(why) => {
            report.results = selected
                .iter()
                .map(|scenario| (*scenario, Verdict::Fail(format!("the daemon: {why}"))))
                .collect();
            return;
        }
    };
    for scenario in selected {
        let mut verdict = match tokio::time::timeout(SCENARIO, install.scenario(*scenario)).await {
            Ok(Ok(verdict)) => verdict,
            Ok(Err(why)) => Verdict::Fail(why),
            Err(_) => Verdict::Fail(format!("did not finish within {SCENARIO:?}")),
        };
        // Whatever the verdict, an agent's traffic is kept for a look.
        if install.has_agent(*scenario) {
            match install.collect(*scenario) {
                Ok(fixture) => {
                    // amux draws no deprecation notice and the agent only
                    // logs one, so the run is where the next one is heard.
                    let notices = capture::deprecation_notices(&fixture);
                    if !notices.is_empty() && matches!(verdict, Verdict::Pass) {
                        verdict = Verdict::Fail(format!(
                            "Codex sent a deprecation notice: {}",
                            notices.join(" | ")
                        ));
                    }
                }
                Err(why) => {
                    eprintln!("{} {}: no recording: {why}", driver.tag(), scenario.name())
                }
            }
        }
        eprintln!("{} {}: {verdict}", driver.tag(), scenario.name());
        report.results.push((*scenario, verdict));
    }
    if let Some(model) = install.model.lock().unwrap().clone() {
        report.model = model;
    }
    install.shutdown().await;
}

/// The provider's version, from `<command> --version`, run as the daemon
/// would find it.
async fn provider_version(command: &str) -> Result<String, String> {
    let (program, path) = capture::on_path(command)?;
    let output = Command::new(program)
        .arg("--version")
        .env("PATH", path)
        .envs(UPDATE_GUARDS.iter().copied())
        .stdin(Stdio::null())
        .output();
    let output = tokio::time::timeout(VERB, output)
        .await
        .map_err(|_| format!("`{command} --version` did not answer"))?
        .map_err(|error| format!("no {command} on the PATH: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace()
        .find(|word| word.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_owned)
        .ok_or_else(|| format!("`{command} --version` said {text:?}"))
}

/// A dotted numeric version, compared number by number.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Version(Vec<u64>);

impl Version {
    fn parse(text: &str) -> Version {
        Version(
            text.split(|c: char| !c.is_ascii_digit())
                .take_while(|part| !part.is_empty())
                .filter_map(|part| part.parse().ok())
                .collect(),
        )
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self.0.iter().map(u64::to_string).collect();
        write!(f, "{}", parts.join("."))
    }
}

/// The newest provider version the scenarios' recordings were recorded
/// against: a provider older than that is not what they describe.
struct Corpus {
    version: Version,
    recordings: Vec<String>,
}

impl fmt::Display for Corpus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.version, self.recordings.join(", "))
    }
}

fn corpus(driver: &Driver, scenarios: &[Scenario]) -> Corpus {
    let mut version = Version::default();
    let mut recordings = BTreeSet::new();
    for scenario in scenarios {
        let Some(recording) = driver
            .fixture(*scenario)
            .and_then(|fixture| recording_dir(&fixture))
        else {
            continue;
        };
        recordings.insert(
            recording
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        let Ok(manifest) = std::fs::read_to_string(recording.join("manifest.json")) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&manifest) else {
            continue;
        };
        if let Some(seen) = manifest["recorded"]["version"].as_str() {
            version = version.max(Version::parse(seen));
        }
    }
    Corpus {
        version,
        recordings: recordings.into_iter().collect(),
    }
}

/// The recording directory an interpreter fixture replays.
fn recording_dir(fixture: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(fixture).ok()?;
    let fixture_json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let path = fixture_json["recording"]["path"].as_str()?;
    Some(fixture.parent()?.join(path).parent()?.to_owned())
}

/// An installation in a temporary directory: its own state, sockets and
/// project, the operator's own provider login.
struct Install {
    kind: Kind,
    root: tempfile::TempDir,
    amux: PathBuf,
    env: Vec<(String, OsString)>,
    daemon: tokio::sync::Mutex<Child>,
    /// A person's client of the installation's profile, as the apps reach
    /// it over its socket.
    client: client::Client,
    /// The profile's host id: every act on its agents is addressed to it.
    host_id: Vec<u8>,
    driver_fixture: Box<dyn Fn(Scenario) -> Option<PathBuf> + Send + Sync>,
    replay: fn(&Path) -> Result<Vec<Replayed>, String>,
    model: Mutex<Option<String>>,
    capture: capture::Capture,
    /// Codex's scratch home, holding the operator's login (codex_corpus.rs
    /// writes a config into it for a scenario's start).
    codex_home: Option<PathBuf>,
    /// Each scenario's agent, as it was created.
    agents: Mutex<Vec<(Scenario, Vec<u8>)>>,
}

impl Install {
    async fn start(driver: &Driver) -> Result<Install, String> {
        let amux = net_harness::Binaries::built().amux();
        // A Unix socket's path has a short limit, which the system temp
        // dir can overrun, so the installation goes in /tmp; Windows has
        // none, and its local sockets are named pipes, which have no such
        // limit. AMUX_LIVE_KEEP leaves the installation behind for a
        // post-mortem.
        let keep = std::env::var_os("AMUX_LIVE_KEEP").is_some();
        let short = Path::new("/tmp");
        let root = tempfile::Builder::new()
            .prefix("al-")
            .disable_cleanup(keep)
            .tempdir_in(if short.is_dir() {
                short.to_owned()
            } else {
                std::env::temp_dir()
            })
            .map_err(|error| error.to_string())?;
        let path = root.path().to_owned();
        if keep {
            eprintln!("keeping the installation at {}", path.display());
        }
        let config = path.join("config.toml");
        let socket = path.join("data").join("amux.sock");
        std::fs::create_dir_all(path.join("project")).map_err(|error| error.to_string())?;
        std::fs::write(
            &config,
            format!(
                "root = {:?}\nhost_name = \"live\"\nsupervisor = false\n\
                 [agent]\ngrace_secs = 10\ndrain_secs = 5\n[discovery]\nscope = \"amux-live-{}\"\n",
                path.join("data").display().to_string(),
                uuid::Uuid::new_v4().simple(),
            ),
        )
        .map_err(|error| error.to_string())?;
        // A scripted local network: real mDNS would have macOS ask for Local
        // Network access, and no scenario here is about discovery.
        let mut env: Vec<(String, OsString)> = vec![
            ("AMUX_CONFIG".into(), config.into()),
            ("AMUX_TEST_DISCOVERY_MODE".into(), "disabled".into()),
        ];
        env.extend(
            UPDATE_GUARDS
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).into())),
        );
        let codex_home = match driver.kind {
            Kind::Codex => Some(seed_codex_home(&path)?),
            _ => None,
        };
        if let Some(home) = &codex_home {
            env.push(("CODEX_HOME".into(), home.clone().into()));
        }
        let (capture, proxied) =
            capture::Capture::install(&path, driver.kind, driver.tag(), driver.command)?;
        env.extend(proxied);

        let log = std::fs::File::create(path.join("daemon.log")).map_err(|e| e.to_string())?;
        let mut daemon = Command::new(&amux);
        daemon
            .arg("daemon")
            .envs(env.iter().map(|(key, value)| (key, value)))
            .env_remove("AMUX_LOG")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .kill_on_drop(true);
        let daemon = daemon.spawn().map_err(|error| error.to_string())?;
        let door = wait_for(Duration::from_secs(30), || async {
            channel(&socket).await.ok()
        })
        .await
        .ok_or("its front door never answered")?;
        let mut door = InstallationServiceClient::new(door);
        let profile = door
            .list_profiles(wire::ListProfilesRequest {})
            .await
            .map_err(|status| status.to_string())?
            .into_inner()
            .profiles
            .into_iter()
            .next()
            .ok_or("it has no profile")?;
        // An installation set up long ago, as a person's is: the client
        // opens on its agents, not on setting up.
        door.answer_onboarding(wire::AnswerOnboardingRequest {
            profile_id: Vec::new(),
            answer: Some(wire::answer_onboarding_request::Answer::Dismiss(
                wire::Empty {},
            )),
        })
        .await
        .map_err(|status| status.to_string())?;
        let client =
            client::Client::connect(Path::new(&profile.socket_path), client::Surface::Terminal)
                .await
                .map_err(|error| error.to_string())?;
        let host_id = client
            .admin()
            .get_device_identity()
            .await
            .map_err(|error| error.to_string())?
            .host_id;
        let fixtures: Vec<(Scenario, Option<PathBuf>)> = driver
            .scenarios()
            .into_iter()
            .map(|scenario| (scenario, driver.fixture(scenario)))
            .collect();
        Ok(Install {
            kind: driver.kind,
            root,
            amux,
            env,
            daemon: tokio::sync::Mutex::new(daemon),
            client,
            host_id,
            driver_fixture: Box::new(move |scenario| {
                fixtures
                    .iter()
                    .find(|(s, _)| *s == scenario)
                    .and_then(|(_, path)| path.clone())
            }),
            replay: driver.replay,
            model: Mutex::new(None),
            capture,
            codex_home,
            agents: Mutex::new(Vec::new()),
        })
    }

    /// Kills every agent and stops the daemon, so nothing outlives the run.
    async fn shutdown(&self) {
        if let Ok(listing) = self.amux(&["ls"]).await {
            for name in SCENARIOS.map(Scenario::agent) {
                if listing
                    .lines()
                    .any(|line| line.split_whitespace().next() == Some(name.as_str()))
                {
                    let _ = self.amux(&["settle", &name]).await;
                }
            }
        }
        let _ = self.amux(&["server", "stop"]).await;
        let mut daemon = self.daemon.lock().await;
        if tokio::time::timeout(Duration::from_secs(10), daemon.wait())
            .await
            .is_err()
        {
            let _ = daemon.kill().await;
        }
    }

    /// Runs a CLI verb to completion and returns what it printed.
    async fn amux(&self, args: &[&str]) -> Result<String, String> {
        let output = Command::new(&self.amux)
            .args(args)
            .envs(self.env.iter().map(|(key, value)| (key, value)))
            .env_remove("AMUX_LOG")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output();
        let output = tokio::time::timeout(VERB, output)
            .await
            .map_err(|_| format!("amux {} did not finish", args.join(" ")))?
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "amux {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn project(&self, scenario: Scenario) -> Result<PathBuf, String> {
        let dir = self.root.path().join("project").join(scenario.name());
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        Ok(dir)
    }

    /// `amux new`, named after the scenario, in its own project.
    async fn create(&self, scenario: Scenario) -> Result<Vec<u8>, String> {
        self.create_with(scenario, &[]).await
    }

    /// `amux new` with more of the provider's own arguments. Claude runs in
    /// a terminal for its own interface and headless for amux's.
    async fn create_with(&self, scenario: Scenario, extra: &[&str]) -> Result<Vec<u8>, String> {
        self.create_as(scenario, CLAUDE_MODEL, &[], extra).await
    }

    /// `amux new` on a Claude `model`, with more of amux's own `options`.
    async fn create_as(
        &self,
        scenario: Scenario,
        model: &str,
        options: &[&str],
        extra: &[&str],
    ) -> Result<Vec<u8>, String> {
        let cwd = self.project(scenario)?.to_string_lossy().into_owned();
        let agent: &[&str] = match self.kind {
            Kind::ClaudePty => &["claude", "--in", "native"],
            Kind::Codex => &["codex"],
            _ => &["claude", "--in", "amux"],
        };
        let mut args = vec!["new"];
        args.extend(agent);
        let name = scenario.agent();
        args.extend(["--name", name.as_str(), "--cwd", cwd.as_str()]);
        args.extend(options);
        if self.kind != Kind::Codex {
            // Only amux's own tool server and no settings but the
            // project's (it has none): the operator's MCP servers and
            // permission rules stay out of the run.
            args.extend([
                "--model",
                model,
                "--",
                "--setting-sources",
                "project",
                "--strict-mcp-config",
            ]);
        }
        // Terminal Claude's interrupt recording cancels a running Bash
        // command it was allowed to run without asking.
        if self.kind == Kind::ClaudePty && scenario == Scenario::Interrupt {
            args.extend(["--allowedTools", "Bash"]);
        }
        // Terminal Claude takes the operator's default permission mode even
        // with only project settings, and an `auto` default runs commands
        // without asking: a scenario starts in the default one unless it
        // names its own.
        if self.kind == Kind::ClaudePty && !extra.contains(&"--permission-mode") {
            args.extend(["--permission-mode", "default"]);
        }
        args.extend(extra);
        let output = self.amux(&args).await?;
        let agent = created_id(&output).ok_or_else(|| format!("amux create said {output:?}"))?;
        self.created(scenario, &agent);
        Ok(agent)
    }

    fn created(&self, scenario: Scenario, agent: &[u8]) {
        self.agents.lock().unwrap().push((scenario, agent.to_vec()));
    }

    fn has_agent(&self, scenario: Scenario) -> bool {
        self.agents
            .lock()
            .unwrap()
            .iter()
            .any(|(s, _)| *s == scenario)
    }

    /// Writes the scenario's recorded traffic beside the run and returns
    /// the fixture that replays it.
    fn collect(&self, scenario: Scenario) -> Result<PathBuf, String> {
        let agent = self
            .agents
            .lock()
            .unwrap()
            .iter()
            .find(|(s, _)| *s == scenario)
            .map(|(_, agent)| agent.clone());
        let prelude = match (self.kind, agent) {
            (Kind::ClaudePty, Some(agent)) => capture::launch_facts(self.root.path(), &agent),
            _ => Vec::new(),
        };
        self.capture
            .collect(scenario, &self.project(scenario)?, prelude)
    }

    /// What the real provider did in this scenario, as the interpreter
    /// replays the traffic the probe recorded.
    fn captured(&self, scenario: Scenario) -> Result<Log, String> {
        self.replay_log(&self.collect(scenario)?, false)
    }

    /// Codex asks before a command only under an asking approval policy,
    /// here on-request in a read-only sandbox as its decision recording ran.
    /// The CLI has no verb for either, so this create is AgentService's
    /// CreateAgent addressed to the host, as the apps issue it.
    async fn create_asking_codex(&self, scenario: Scenario) -> Result<Vec<u8>, String> {
        self.create_codex(
            scenario,
            AgentSettings {
                permission: Some("read-only".into()),
                ..AgentSettings::default()
            },
        )
        .await
    }

    /// A Codex agent made as the apps make one, with settings the CLI has
    /// no flag for.
    async fn create_codex(
        &self,
        scenario: Scenario,
        config: AgentSettings,
    ) -> Result<Vec<u8>, String> {
        let agent = self
            .client
            .host(&self.host_id)
            .agents()
            .create(wire::CreateAgentRequest {
                agent_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
                name: Some(scenario.agent()),
                cwd: self.project(scenario)?.to_string_lossy().into_owned(),
                provider: wire::agents::CODEX.into(),
                settings: Some(config),
                ..wire::CreateAgentRequest::default()
            })
            .await
            .map_err(|error| error.to_string())?;
        self.created(scenario, &agent.agent_id);
        Ok(agent.agent_id)
    }

    /// Follows the agent's session as a client does, for as long as the
    /// returned log lives.
    fn follow(&self, agent: &[u8]) -> Follow {
        let log = Arc::new(Mutex::new(Log::default()));
        let task = tokio::spawn({
            let log = log.clone();
            let sessions = self.client.sessions();
            let agent = agent.to_vec();
            async move {
                use futures_util::StreamExt as _;
                loop {
                    if let Ok(mut stream) = sessions.subscribe(&agent, 1000).await {
                        while let Some(Ok(event)) = stream.next().await {
                            let mut log = log.lock().unwrap();
                            match event.of {
                                Some(session_event::Of::Item(item)) => log.item(item),
                                Some(session_event::Of::Turn(entry)) => {
                                    entry.shown.into_iter().for_each(|item| log.item(item));
                                    log.turn(entry.turn.unwrap_or_default());
                                }
                                Some(session_event::Of::Snapshot(snapshot)) => {
                                    log.snapshots.push(snapshot)
                                }
                                _ => {}
                            }
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        });
        Follow {
            kind: self.kind,
            log,
            task,
        }
    }

    /// What the scenario's recording replays to.
    fn recorded(&self, scenario: Scenario) -> Result<Log, String> {
        self.replayed(scenario, false)
    }

    /// What the scenario's recording replays to, up to and including the
    /// first frame that takes input when `until_ready`.
    fn replayed(&self, scenario: Scenario, until_ready: bool) -> Result<Log, String> {
        let fixture = (self.driver_fixture)(scenario)
            .ok_or_else(|| format!("{} has no recording in the corpus", scenario.name()))?;
        self.replay_log(&fixture, until_ready)
    }

    fn replay_log(&self, fixture: &Path, until_ready: bool) -> Result<Log, String> {
        let frames = (self.replay)(fixture)
            .map_err(|error| format!("replaying {}: {error}", fixture.display()))?;
        let mut log = Log::default();
        for frame in frames {
            if let Some((_, catalogue)) = frame.catalogue {
                log.catalogue = Some(catalogue);
            }
            for item in frame.step.items {
                log.item(item);
            }
            for turn in frame.step.turns {
                log.turn(turn);
            }
            if let Some(snapshot) = frame.step.snapshot {
                let ready = snapshot.phase() == Phase::Idle;
                log.snapshots.push(snapshot);
                if until_ready && ready {
                    break;
                }
            }
        }
        Ok(log)
    }

    async fn send(&self, scenario: Scenario, text: &str) -> Result<(), String> {
        self.amux(&["send", &scenario.agent(), text])
            .await
            .map(drop)
    }

    /// Sends an input the CLI has no verb for, as the apps send it.
    async fn input(&self, agent: &[u8], of: wire::KindInput) -> Result<(), String> {
        let response = self
            .agent(agent)
            .send_input(Input::new(uuid::Uuid::new_v4().as_bytes().to_vec(), of))
            .await
            .map_err(|error| error.to_string())?;
        match response.of {
            Some(send_input_response::Of::Accepted(_)) => Ok(()),
            Some(send_input_response::Of::Rejected(rejected)) => Err(format!(
                "the input was refused: {:?} {}",
                rejected.refusal(),
                rejected.detail.unwrap_or_default()
            )),
            None => Err("the daemon gave no verdict".into()),
        }
    }

    /// The host services for one of the installation's agents.
    fn agent(&self, agent: &[u8]) -> client::Agent {
        self.client.agent(&wire::AgentRef {
            host_id: self.host_id.clone(),
            agent_id: agent.to_vec(),
        })
    }

    fn interrupt(&self) -> wire::KindInput {
        match self.kind {
            Kind::Codex => wire::KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::Interrupt(wire::Interrupt {})),
            }),
            Kind::ClaudeSdk => wire::KindInput::ClaudeSdk(ClaudeSdkInput {
                of: Some(claude_sdk_input::Of::Interrupt(wire::Interrupt {})),
            }),
            _ => wire::KindInput::ClaudePty(ClaudePtyInput {
                of: Some(claude_pty_input::Of::Interrupt(wire::Interrupt {})),
            }),
        }
    }

    /// Allows an open ask once, the way the apps' primary choice does.
    fn allow(&self, ask: &OpenAsk) -> Result<wire::KindInput, String> {
        match ask {
            OpenAsk::Claude(ask) => {
                if !matches!(ask.body, Some(wire::claude_ask::Body::Permission(_))) {
                    return Err(format!(
                        "an unexpected ask opened: {}",
                        ask_token(&OpenAsk::Claude(ask.clone()))
                    ));
                }
                let answer = ClaudeAnswer {
                    ask_key: ask.key.clone(),
                    of: Some(claude_answer::Of::Permission(wire::PermissionAnswer {
                        of: Some(permission_answer::Of::Allow(wire::PermissionAllow {
                            scope: None,
                        })),
                    })),
                };
                Ok(match self.kind {
                    Kind::ClaudeSdk => wire::KindInput::ClaudeSdk(ClaudeSdkInput {
                        of: Some(claude_sdk_input::Of::Answer(answer)),
                    }),
                    _ => wire::KindInput::ClaudePty(ClaudePtyInput {
                        of: Some(claude_pty_input::Of::Answer(answer)),
                    }),
                })
            }
            OpenAsk::Codex(ask) => {
                if !matches!(
                    ask.body,
                    Some(wire::codex_ask::Body::Command(_) | wire::codex_ask::Body::FileChange(_))
                ) {
                    return Err(format!(
                        "an unexpected ask opened: {}",
                        ask_token(&OpenAsk::Codex(ask.clone()))
                    ));
                }
                Ok(wire::KindInput::Codex(CodexInput {
                    of: Some(codex_input::Of::Answer(wire::CodexAnswer {
                        ask_key: ask.key.clone(),
                        of: Some(wire::codex_answer::Of::Approve(
                            wire::CodexDecision::Approve as i32,
                        )),
                    })),
                }))
            }
            // These lanes drive Claude and Codex; an ACP agent's ask in one
            // is a harness mistake.
            OpenAsk::Acp(ask) => Err(format!(
                "an ACP ask opened in a {:?} lane: {}",
                self.kind,
                ask_token(&OpenAsk::Acp(ask.clone()))
            )),
        }
    }

    async fn scenario(&self, scenario: Scenario) -> Result<Verdict, String> {
        match scenario {
            Scenario::Initialize => self.initialize().await,
            Scenario::Respond => self.respond().await,
            Scenario::Decide => self.decide().await,
            Scenario::Interrupt => self.interrupt_turn().await,
            Scenario::Resume => self.resume().await,
            Scenario::Plan => self.plan().await,
            Scenario::Questions => self.questions().await,
            Scenario::Usage => self.usage().await,
            Scenario::Catalogue => self.catalogue().await,
            Scenario::HostCatalogue => self.host_catalogue().await,
            Scenario::Permission => self.permission().await,
            Scenario::Mode => self.mode().await,
            Scenario::Attach if !CODEX_SOCKET => Ok(Verdict::NotRun(NO_CODEX_SOCKET.into())),
            Scenario::Attach => self.attach().await,
            Scenario::MultiTurn => self.multi_turn().await,
            Scenario::Compacted => self.compacted().await,
            Scenario::Cleared => self.cleared().await,
            Scenario::Controls => self.controls().await,
            Scenario::Effort => self.effort().await,
            Scenario::ConfiguredTurn => self.configured_turn().await,
            Scenario::QuestionAsked => self.question_asked().await,
            Scenario::QuestionEveryShape => self.question_every_shape().await,
            Scenario::QuestionDismissed => self.question_dismissed().await,
            Scenario::PlanReviewed => self.plan_reviewed().await,
            Scenario::ElicitationAccepted => self.elicitation_accepted().await,
            Scenario::ElicitationDeclined => self.elicitation_declined().await,
            Scenario::ElicitationCancelled => self.elicitation_cancelled().await,
            Scenario::ElicitationLinkAccepted => self.elicitation_link_accepted().await,
            Scenario::FailedToolServer => self.failed_tool_server().await,
            Scenario::FailingCommand if self.kind == Kind::Codex => {
                self.codex_failing_command().await
            }
            Scenario::FailingCommand => self.failing_command().await,
            Scenario::TaskList => self.task_list().await,
            Scenario::BackgroundShell => self.background_shell().await,
            Scenario::SubagentTask => self.subagent_task().await,
            Scenario::Image if self.kind == Kind::Codex => self.codex_image().await,
            Scenario::Image => self.image().await,
            Scenario::SignInProblem => self.sign_in_problem().await,
            Scenario::SteerFolded if self.kind == Kind::Codex => self.codex_steer_folded().await,
            Scenario::SteerFolded => self.steer_folded().await,
            Scenario::ReviewAttachment if self.kind == Kind::Codex => {
                self.codex_review_attachment().await
            }
            Scenario::ReviewAttachment => self.review_attachment().await,
            Scenario::ApprovalDeny => self.approval_deny().await,
            Scenario::InjectIdle => self.inject_idle().await,
            Scenario::InjectDrain => self.inject_drain().await,
            Scenario::TwoAssistantMessages => self.two_assistant_messages().await,
            Scenario::ReasoningSummary => self.reasoning_summary().await,
            Scenario::Exploring => self.exploring().await,
            Scenario::FileChanges => self.file_changes().await,
            Scenario::FileMoved => self.file_moved().await,
            Scenario::Compaction => self.compaction().await,
            Scenario::TurnError => self.turn_error().await,
            Scenario::TurnRetries => self.turn_retries().await,
            Scenario::SignedOut => self.signed_out().await,
            Scenario::WebSearch => self.web_search().await,
            Scenario::Subagent => self.subagent().await,
            Scenario::BackgroundTerminal => self.background_terminal().await,
            Scenario::ToolServerForm => self.tool_server_form().await,
            Scenario::AccessGrant => self.access_grant().await,
            Scenario::AutomaticReview => self.automatic_review().await,
            Scenario::ApprovalScopes => self.approval_scopes().await,
            Scenario::ModeCycle => self.mode_cycle().await,
            Scenario::LongPrompt => self.long_prompt().await,
            Scenario::ApiError => self.api_error().await,
            Scenario::PermissionScoped => self.permission_scoped().await,
            Scenario::PermissionDenied => self.permission_denied().await,
            Scenario::TerminalAllow => self.terminal_allow().await,
            Scenario::TerminalEscape => self.terminal_escape().await,
            Scenario::TerminalQuestion => self.terminal_question().await,
            Scenario::SubagentsParallel => self.subagents_parallel().await,
            Scenario::SubagentNested => self.subagent_nested().await,
            Scenario::SubagentAsk => self.subagent_ask().await,
            Scenario::SubagentStopped => self.subagent_stopped().await,
            Scenario::SubagentContinued => self.subagent_continued().await,
            Scenario::SubagentResumed => self.subagent_resumed().await,
            Scenario::SubagentAmuxTools => self.subagent_amux_tools().await,
            Scenario::SubagentElicitation => self.subagent_elicitation().await,
            Scenario::ChildCommand => self.child_command().await,
            Scenario::ChildApproval => self.child_approval().await,
            // out of scope on Windows: attach (codex_subagents/stop.rs).
            #[cfg(unix)]
            Scenario::ChildStop => self.child_stop().await,
            #[allow(unreachable_patterns)]
            Scenario::ChildStop => Ok(Verdict::NotRun(NO_CODEX_SOCKET.into())),
            Scenario::ChildContinued => self.child_continued().await,
            Scenario::ChildResume => self.child_resume().await,
            Scenario::ChildTools => self.child_tools().await,
            Scenario::PtySubagentsParallel => self.pty_subagents_parallel().await,
            Scenario::PtySubagentNested => self.pty_subagent_nested().await,
            Scenario::PtySubagentAsk => self.pty_subagent_ask().await,
            Scenario::PtySubagentStopped => self.pty_subagent_stopped().await,
            Scenario::PtySubagentStoppedForeground => self.pty_subagent_stopped_foreground().await,
            Scenario::PtySubagentContinued => self.pty_subagent_continued().await,
            Scenario::PtySubagentResumed => self.pty_subagent_resumed().await,
            Scenario::PtySubagentAmuxTools => self.pty_subagent_amux_tools().await,
            Scenario::PtySubagentElicitation => self.pty_subagent_elicitation().await,
        }
    }

    /// A new agent takes input, signed in, knowing at least what the
    /// recording knew by then.
    async fn initialize(&self) -> Result<Verdict, String> {
        let agent = self.create(Scenario::Initialize).await?;
        let follow = self.follow(&agent);
        follow.ready().await?;
        if let Some(why) = follow.signed_out() {
            return Ok(Verdict::Unavailable(why));
        }
        let recorded = self.replayed(Scenario::Initialize, true)?;
        // What the provider reports at start may land just after it takes
        // input: terminal Claude's start hook races its prompt drawing, and
        // Codex's account may be read a second after its thread starts.
        let kind = self.kind;
        let items = recorded.shape(kind).items;
        let recorded_known = known(&recorded.state(kind));
        let _ = follow
            .until(SETTLE, "the start the recording made", |log| {
                log.shape(kind).items == items && recorded_known.is_subset(&known(&log.state(kind)))
            })
            .await;
        let live = follow.snapshot();
        judge(&recorded.shape(self.kind), &live.shape(self.kind))?;
        let live_known = known(&live.state(self.kind));
        let missing: Vec<_> = recorded_known.difference(&live_known).collect();
        if !missing.is_empty() {
            return Err(format!(
                "ready without what the recording knew by then: {missing:?} (live knew {live_known:?})"
            ));
        }
        Ok(Verdict::Pass)
    }

    /// One prompt, one completed turn with an answer in it.
    async fn respond(&self) -> Result<Verdict, String> {
        let agent = self.create(Scenario::Respond).await?;
        let follow = self.follow(&agent);
        follow.ready().await?;
        if let Some(why) = follow.signed_out() {
            return Ok(Verdict::Unavailable(why));
        }
        self.send(
            Scenario::Respond,
            "Reply with the single word pong and nothing else.",
        )
        .await?;
        let outcome = follow.turn_end(1).await?;
        self.note_model(&follow);
        let live = follow.snapshot();
        expect_outcome(outcome, wire::TurnOutcome::Completed)?;
        if !live.answered(self.kind) {
            return Err("the turn ended without a complete answer item".into());
        }
        judge(
            &self.recorded(Scenario::Respond)?.shape(self.kind),
            &live.shape(self.kind),
        )?;
        Ok(Verdict::Pass)
    }

    /// The provider asks before running a command; allowing it runs the
    /// command and the file exists.
    async fn decide(&self) -> Result<Verdict, String> {
        let agent = match self.kind {
            Kind::Codex => self.create_asking_codex(Scenario::Decide).await?,
            _ => self.create(Scenario::Decide).await?,
        };
        let follow = self.follow(&agent);
        follow.ready().await?;
        if let Some(why) = follow.signed_out() {
            return Ok(Verdict::Unavailable(why));
        }
        let effect = self.project(Scenario::Decide)?.join("decided.txt");
        // Codex's sandbox is read-only, so the command needs its approval;
        // the model is told so, or it may answer without trying.
        let prompt = match self.kind {
            Kind::Codex => {
                "Run exactly this shell command once, with your shell tool, and nothing \
                 else: touch decided.txt. The sandbox is read-only, so request escalated \
                 permissions for it; I will approve. Then reply with the single word done."
            }
            _ => {
                "Run exactly this shell command once, with your shell tool, and nothing \
                 else: touch decided.txt. Then reply with the single word done."
            }
        };
        self.send(Scenario::Decide, prompt).await?;
        let mut answered = BTreeSet::new();
        let deadline = tokio::time::Instant::now() + TURN;
        loop {
            let live = follow.snapshot();
            if !live.turns().is_empty() {
                break;
            }
            for ask in live.state(self.kind).asks {
                if answered.insert(ask.key().to_owned()) {
                    self.input(&agent, self.allow(&ask)?).await?;
                }
            }
            if tokio::time::Instant::now() > deadline {
                return Err(format!("the turn did not end within {TURN:?}"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.note_model(&follow);
        let live = follow.snapshot();
        if answered.is_empty() {
            return Err(format!(
                "the turn ended without the provider asking: {:?}",
                live.shape(self.kind).items
            ));
        }
        expect_outcome(live.turns()[0], wire::TurnOutcome::Completed)?;
        if !effect.exists() {
            return Err(format!("allowed, but {} does not exist", effect.display()));
        }
        judge(
            &self.recorded(Scenario::Decide)?.shape(self.kind),
            &live.shape(self.kind),
        )?;
        Ok(Verdict::Pass)
    }

    /// Interrupting a running turn ends it as interrupted and the agent
    /// takes input again.
    async fn interrupt_turn(&self) -> Result<Verdict, String> {
        let agent = self.create(Scenario::Interrupt).await?;
        let follow = self.follow(&agent);
        follow.ready().await?;
        if let Some(why) = follow.signed_out() {
            return Ok(Verdict::Unavailable(why));
        }
        // Each kind's prompt is its recording's: the terminal recording
        // interrupts a long command, the others a long reply.
        let prompt = match self.kind {
            Kind::ClaudePty => {
                "Use Bash to run exactly: python3 -c 'import select; select.select([], [], [], \
                 30)'; printf SHOULD_NOT_FINISH. Do not do anything else."
            }
            _ => "Count from 1 to 1000, one number per line, in plain text.",
        };
        self.send(Scenario::Interrupt, prompt).await?;
        // The turn is under way once the provider has said anything of its
        // own: an interrupt before that races the prompt, not the turn.
        follow
            .until(TURN, "the turn to get under way", |log| {
                log.phase() == Phase::Working && log.under_way(self.kind)
            })
            .await?;
        self.input(&agent, self.interrupt()).await?;
        let outcome = follow.turn_end(1).await?;
        self.note_model(&follow);
        expect_outcome(outcome, wire::TurnOutcome::Interrupted)?;
        follow
            .until(READY, "the agent to take input again", |log| {
                log.phase() == Phase::Idle
            })
            .await?;
        judge(
            &self.recorded(Scenario::Interrupt)?.shape(self.kind),
            &follow.snapshot().shape(self.kind),
        )?;
        Ok(Verdict::Pass)
    }

    /// Stopped and resumed, the agent continues the same provider session:
    /// the new incarnation starts with a resume boundary, the provider
    /// reports the session it had, and its turn has the one-response
    /// recording's shape.
    async fn resume(&self) -> Result<Verdict, String> {
        let name = Scenario::Resume.name();
        let agent = self.create(Scenario::Resume).await?;
        let follow = self.follow(&agent);
        follow.ready().await?;
        if let Some(why) = follow.signed_out() {
            return Ok(Verdict::Unavailable(why));
        }
        self.send(
            Scenario::Resume,
            "Reply with the single word one and nothing else.",
        )
        .await?;
        expect_outcome(follow.turn_end(1).await?, wire::TurnOutcome::Completed)?;
        let first = follow.snapshot();
        let session = first
            .state(self.kind)
            .provider_session
            .ok_or("the first incarnation reported no provider session")?;
        self.amux(&["settle", name]).await?;
        self.listed(name, "settled").await?;
        let mark = follow.snapshot().items.len();
        let before = follow.snapshot();
        // Resumed bare, then prompted once it takes input, as the recording
        // was: a prompt given to the resume would be its first input.
        self.amux(&["resume", name]).await?;
        self.listed(name, "idle").await?;
        self.send(
            Scenario::Resume,
            "Reply with the single word two and nothing else.",
        )
        .await?;
        expect_outcome(follow.turn_end(2).await?, wire::TurnOutcome::Completed)?;
        self.note_model(&follow);
        let live = follow.snapshot();
        let resumed: Vec<wire::Boundary> = live
            .ordered()
            .into_iter()
            .skip(mark)
            .filter_map(|item| boundary(self.kind, item))
            .filter(|boundary| boundary.kind() == wire::BoundaryKind::Resumed)
            .collect();
        if resumed.is_empty() {
            return Err("the new incarnation has no resume boundary".into());
        }
        let now = live.state(self.kind).provider_session;
        if now.as_deref() != Some(session.as_str()) {
            return Err(format!("the session is now {now:?}, not {session}"));
        }
        // The second incarnation alone, judged against one response with
        // its start boundary a resume.
        let mut recorded = self.recorded(Scenario::Resume)?.shape(self.kind);
        for token in &mut recorded.items {
            if token == "boundary started" {
                *token = "boundary resumed".into();
            }
        }
        recorded.phases.retain(|phase| *phase != Phase::Starting);
        let mut second = live.since(mark, &before).shape(self.kind);
        second.phases.retain(|phase| *phase != Phase::Starting);
        judge(&recorded, &second)?;
        Ok(Verdict::Pass)
    }

    /// Waits until `amux ls` lists the agent in the named state.
    async fn listed(&self, name: &str, state: &str) -> Result<(), String> {
        wait_for(READY, || async {
            self.amux(&["ls"]).await.ok().filter(|listing| {
                listing.lines().any(|line| {
                    let mut words = line.split_whitespace();
                    words.next() == Some(name)
                        && words
                            .nth(2)
                            .is_some_and(|word| word.trim_end_matches(':') == state)
                })
            })
        })
        .await
        .map(drop)
        .ok_or_else(|| format!("amux ls never listed {name} {state}"))
    }

    fn note_model(&self, follow: &Follow) {
        if let Some(model) = follow.snapshot().state(self.kind).model {
            self.model.lock().unwrap().get_or_insert(model);
        }
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        if let Ok(mut daemon) = self.daemon.try_lock() {
            let _ = daemon.start_kill();
        }
    }
}

/// A scratch CODEX_HOME holding only the operator's login: their config,
/// tool servers and history stay out of the run.
fn seed_codex_home(root: &Path) -> Result<PathBuf, String> {
    let source = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| os::paths::home_dir().map(|home| home.join(".codex")))
        .ok_or("no Codex login: neither CODEX_HOME nor a home folder is set")?;
    let auth = source.join("auth.json");
    if !auth.exists() {
        return Err(format!(
            "no Codex login: {} does not exist; run `codex login`",
            auth.display()
        ));
    }
    let home = root.join("codex-home");
    os::fs::create_private_dir(&home).map_err(|error| error.to_string())?;
    std::fs::copy(&auth, home.join("auth.json")).map_err(|error| error.to_string())?;
    // Codex refuses a pristine home before it starts its app server; these
    // are its local setup sentinels, nothing of the operator's.
    for (file, text) in [
        (".personality_migration", "v1\n".to_owned()),
        (".sandbox_migration", "v1\n".to_owned()),
        ("installation_id", format!("{}\n", uuid::Uuid::new_v4())),
    ] {
        std::fs::write(home.join(file), text).map_err(|error| error.to_string())?;
    }
    Ok(home)
}

/// One agent's session as a subscribed client has read it.
#[derive(Clone, Default)]
struct Log {
    items: BTreeMap<String, (u64, Item)>,
    /// Each turn's newest record, by id.
    turns: BTreeMap<u64, wire::Turn>,
    snapshots: Vec<Snapshot>,
    /// The last catalogue a replay wrote.
    catalogue: Option<wire::Catalogue>,
}

impl Log {
    /// Upserts an item. A replayed item has no order yet: it takes the
    /// next, as the daemon assigns one on first commit.
    fn item(&mut self, item: Item) {
        let next = self.items.len() as u64 + 1;
        let order = match self.items.get(&item.key) {
            Some((order, _)) => *order,
            None if item.order == 0 => next,
            None => item.order,
        };
        self.items.insert(item.key.clone(), (order, item));
    }

    fn turn(&mut self, turn: wire::Turn) {
        self.turns.insert(turn.id, turn);
    }

    fn ordered(&self) -> Vec<&Item> {
        let mut items: Vec<&(u64, Item)> = self.items.values().collect();
        items.sort_by_key(|(order, _)| *order);
        items.into_iter().map(|(_, item)| item).collect()
    }

    fn phase(&self) -> Phase {
        self.snapshots
            .last()
            .map(Snapshot::phase)
            .unwrap_or(Phase::Starting)
    }

    fn state(&self, kind: Kind) -> AgentState {
        self.snapshots
            .last()
            .map(|snapshot| AgentState::from_snapshot(kind, snapshot))
            .unwrap_or_default()
    }

    /// Something of the provider's own follows the prompt: more than the
    /// status headless Claude reports as it sends each request.
    fn under_way(&self, kind: Kind) -> bool {
        let items = self.ordered();
        items
            .iter()
            .position(|item| item_token(kind, item).as_deref() == Some("prompt"))
            .is_some_and(|at| {
                items[at + 1..].iter().any(|item| {
                    !matches!(
                        ItemBody::decode(kind, &item.body),
                        ItemBody::Claude(wire::claude_item::Kind::Status(_))
                    )
                })
            })
    }

    /// The items after the first `mark` in order, and the snapshots since
    /// `before` was taken.
    fn since(&self, mark: usize, before: &Log) -> Log {
        let keep: BTreeSet<String> = self
            .ordered()
            .into_iter()
            .skip(mark)
            .map(|item| item.key.clone())
            .collect();
        let items: BTreeMap<String, (u64, Item)> = self
            .items
            .iter()
            .filter(|(key, _)| keep.contains(*key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let turns = self
            .turns
            .iter()
            .filter(|(id, _)| items.values().any(|(_, item)| item.turn == **id))
            .map(|(id, turn)| (*id, turn.clone()))
            .collect();
        Log {
            items,
            turns,
            snapshots: self.snapshots[before.snapshots.len().min(self.snapshots.len())..].to_vec(),
            catalogue: None,
        }
    }

    /// How each turn that ended ended, oldest first, as its record says.
    fn turns(&self) -> Vec<wire::TurnOutcome> {
        self.turns
            .values()
            .filter(|turn| turn.ended_at_ms.is_some())
            .map(wire::Turn::outcome)
            .collect()
    }

    /// How the turn ended whose last item is `ordered[at]`, once its
    /// record says it ended: a turn's end reads after its work.
    fn ended_at(&self, ordered: &[&Item], at: usize) -> Option<wire::TurnOutcome> {
        let turn = ordered[at].turn;
        let last = ordered[at + 1..].iter().all(|later| later.turn != turn);
        self.turns
            .get(&turn)
            .filter(|record| last && turn != 0 && record.ended_at_ms.is_some())
            .map(wire::Turn::outcome)
    }

    /// A complete answer item: the provider said something back.
    fn answered(&self, kind: Kind) -> bool {
        self.items.values().any(|(_, item)| {
            matches!(
                ItemBody::decode(kind, &item.body).class(),
                ui_state::ItemClass::Prose { complete: true }
            )
        })
    }

    fn shape(&self, kind: Kind) -> Shape {
        let ordered = self.ordered();
        let mut items = Vec::new();
        for (at, item) in ordered.iter().enumerate() {
            let tokens =
                item_token(kind, item)
                    .into_iter()
                    .chain(self.ended_at(&ordered, at).map(|outcome| {
                        format!("turn {}", short(outcome.as_str_name(), "TURN_OUTCOME_"))
                    }));
            for token in tokens {
                if items.last() != Some(&token) {
                    items.push(token);
                }
            }
        }
        // Every agent begins starting; a client that subscribes after the
        // create may first see a later phase.
        let mut phases = vec![Phase::Starting];
        let mut asks = Vec::new();
        let mut seen = BTreeSet::new();
        for snapshot in &self.snapshots {
            if phases.last() != Some(&snapshot.phase()) {
                phases.push(snapshot.phase());
            }
            for ask in AgentState::from_snapshot(kind, snapshot).asks {
                if seen.insert(ask.key().to_owned()) {
                    let token = ask_token(&ask);
                    if asks.last() != Some(&token) {
                        asks.push(token);
                    }
                }
            }
        }
        Shape {
            items,
            phases,
            asks,
        }
    }
}

/// The structure of a session: its item classes in order (prose and
/// thinking left out, their count being the model's choice), its phase
/// changes and the asks it opened, consecutive repeats collapsed.
#[derive(Debug, PartialEq)]
struct Shape {
    items: Vec<String>,
    phases: Vec<Phase>,
    asks: Vec<String>,
}

impl Shape {
    /// Terminal Claude's capture carries none of amux's keys, so its replay
    /// cannot tell a question amux replied to instead from one dismissed:
    /// it reads the last question dismissed, and idle from the interruption
    /// that cancels it until the row of the reply amux typed in its place;
    /// the session, which typed the reply the moment the interruption
    /// landed, reads it replied and working throughout.
    fn reply_typed_at_once(&mut self) {
        if let Some(at) = self
            .phases
            .iter()
            .rposition(|phase| *phase == Phase::NeedsYou)
            && self.phases[at + 1..].starts_with(&[Phase::Working, Phase::Idle, Phase::Working])
        {
            self.phases.drain(at + 2..at + 4);
        }
        if let Some(last) = self
            .items
            .iter_mut()
            .rev()
            .find(|item| item.starts_with("ask "))
            && last == "ask dismissed"
        {
            *last = "ask replied".into();
        }
    }

    /// A command amux typed into terminal Claude that Claude runs on its
    /// own, as `/compact` is, writes no prompt row: its replay stays idle
    /// where the session, which sent it, reads working until it is done.
    fn command_typed_unseen(&mut self) {
        if self
            .phases
            .ends_with(&[Phase::Idle, Phase::Working, Phase::Idle])
        {
            self.phases.truncate(self.phases.len() - 2);
        }
    }

    /// A prompt queued behind a turn starts the moment that turn ends. Its
    /// recording carries the prompt as a line written after the turn's
    /// result, so the replay reads idle in between, which a session never
    /// shows for longer than the step that ended the turn.
    fn queued_ran_at_once(&mut self) {
        if let Some(at) = self
            .phases
            .windows(3)
            .position(|window| window == [Phase::Working, Phase::Idle, Phase::Working])
        {
            self.phases.drain(at + 1..at + 3);
        }
    }
}

/// The live shape matches the recording's. A recording that stops before
/// its turn ends (terminal Claude's permission recording ends at the tool
/// result) judges the live run only as far as it goes; the scenario checks
/// how the live turn ended itself.
fn judge(recorded: &Shape, live: &Shape) -> Result<(), String> {
    if recorded == live {
        return Ok(());
    }
    let unfinished = !recorded.items.iter().any(|item| item.starts_with("turn "));
    if unfinished
        && live.items.starts_with(&recorded.items)
        && live.phases.starts_with(&recorded.phases)
        && live.asks == recorded.asks
    {
        return Ok(());
    }
    Err(format!(
        "the committed shape differs from the recording's\n    recorded {recorded:?}\n    live     {live:?}"
    ))
}

fn expect_outcome(outcome: wire::TurnOutcome, want: wire::TurnOutcome) -> Result<(), String> {
    if outcome == want {
        Ok(())
    } else {
        Err(format!(
            "the turn ended {}, not {}",
            outcome.as_str_name(),
            want.as_str_name()
        ))
    }
}

fn item_token(kind: Kind, item: &Item) -> Option<String> {
    use wire::claude_item::Kind as Claude;
    use wire::codex_item::Kind as Codex;
    if let Some(boundary) = boundary(kind, item) {
        return Some(format!(
            "boundary {}",
            short(boundary.kind().as_str_name(), "BOUNDARY_KIND_")
        ));
    }
    let tool = |state: i32, decision: Option<&wire::ToolDecision>| {
        let state = wire::ToolState::try_from(state).unwrap_or_default();
        let mut token = format!("tool {}", short(state.as_str_name(), "TOOL_STATE_"));
        if let Some(decision) = decision.filter(|d| d.outcome != 0) {
            token.push(' ');
            token.push_str(&short(
                decision.outcome().as_str_name(),
                "DECISION_OUTCOME_",
            ));
        }
        token
    };
    let ask = |ask: &wire::AskItem| {
        let outcome = ask.closed.as_ref().map_or("open".to_owned(), |closed| {
            short(closed.outcome().as_str_name(), "ASK_OUTCOME_")
        });
        format!("ask {outcome}")
    };
    match ItemBody::decode(kind, &item.body) {
        ItemBody::Claude(body) => match body {
            Claude::Prompt(_) => Some("prompt".into()),
            Claude::Steer(_) => Some("steer".into()),
            Claude::Tool(call) => Some(tool(call.state, call.decision.as_ref())),
            Claude::ApiError(_) => Some("error".into()),
            Claude::AgentMessage(_) => Some("agent message".into()),
            Claude::Ask(item) => Some(ask(&item)),
            Claude::Plan(plan) => Some(plan_token(&plan)),
            _ => None,
        },
        ItemBody::Codex(body) => match body {
            Codex::Prompt(_) => Some("prompt".into()),
            Codex::Steer(_) => Some("steer".into()),
            Codex::Work(work) => Some(tool(work.state, work.decision.as_ref())),
            Codex::Error(_) => Some("error".into()),
            Codex::AgentMessage(_) => Some("agent message".into()),
            Codex::Ask(item) => Some(ask(&item)),
            Codex::Plan(plan) => Some(plan_token(&plan)),
            _ => None,
        },
        // The live lanes run Claude and Codex, whose bodies these are.
        ItemBody::Acp(_) => Some("acp".into()),
        ItemBody::Undecodable => Some("undecodable".into()),
    }
}

fn plan_token(plan: &wire::Plan) -> String {
    format!(
        "plan {}",
        short(plan.verdict().as_str_name(), "PLAN_VERDICT_")
    )
}

fn boundary(kind: Kind, item: &Item) -> Option<wire::Boundary> {
    use wire::claude_item::Kind as Claude;
    use wire::codex_item::Kind as Codex;
    match ItemBody::decode(kind, &item.body) {
        ItemBody::Claude(Claude::Boundary(boundary))
        | ItemBody::Codex(Codex::Boundary(boundary)) => Some(boundary),
        _ => None,
    }
}

fn ask_token(ask: &OpenAsk) -> String {
    match ask {
        OpenAsk::Claude(ask) => match &ask.body {
            Some(wire::claude_ask::Body::Permission(_)) => "permission",
            Some(wire::claude_ask::Body::Question(_)) => "question",
            Some(wire::claude_ask::Body::Plan(_)) => "plan",
            Some(wire::claude_ask::Body::Form(_)) => "form",
            Some(wire::claude_ask::Body::Link(_)) => "link",
            Some(wire::claude_ask::Body::Unanswerable(_)) => "unanswerable",
            None => "empty",
        },
        OpenAsk::Codex(ask) => match &ask.body {
            Some(wire::codex_ask::Body::Command(_)) => "command",
            Some(wire::codex_ask::Body::FileChange(_)) => "file change",
            Some(wire::codex_ask::Body::McpForm(_)) => "form",
            Some(wire::codex_ask::Body::McpLink(_)) => "link",
            Some(wire::codex_ask::Body::Access(_)) => "access",
            Some(wire::codex_ask::Body::Question(_)) => "question",
            Some(wire::codex_ask::Body::McpTool(_)) => "tool",
            Some(wire::codex_ask::Body::Plan(_)) => "plan",
            None => "empty",
        },
        OpenAsk::Acp(ask) => match &ask.body {
            Some(wire::acp_ask::Body::Permission(_)) => "permission",
            Some(wire::acp_ask::Body::Form(_)) => "form",
            Some(wire::acp_ask::Body::Link(_)) => "link",
            Some(wire::acp_ask::Body::Question(_)) => "question",
            None => "empty",
        },
    }
    .to_owned()
}

fn short(name: &str, prefix: &str) -> String {
    name.trim_start_matches(prefix).to_lowercase()
}

/// The snapshot fields the provider has told the interpreter about.
fn known(state: &AgentState) -> BTreeSet<&'static str> {
    [
        ("model", state.model.is_some()),
        ("effort", state.effort.is_some()),
        ("permission", state.permission.is_some()),
        ("mode", state.mode.is_some()),
        ("approval_policy", state.approval_policy.is_some()),
        ("session", state.provider_session.is_some()),
        ("context", state.context.known),
        (
            "usage",
            state.usage.state() != wire::UsageState::Unspecified,
        ),
        ("servers", !state.servers.is_empty()),
        ("sign_in", state.sign_in.state != 0),
    ]
    .into_iter()
    .filter_map(|(name, known)| known.then_some(name))
    .collect()
}

struct Follow {
    kind: Kind,
    log: Arc<Mutex<Log>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Follow {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Follow {
    fn snapshot(&self) -> Log {
        self.log.lock().unwrap().clone()
    }

    async fn until(
        &self,
        patience: Duration,
        what: &str,
        done: impl Fn(&Log) -> bool,
    ) -> Result<(), String> {
        let deadline = tokio::time::Instant::now() + patience;
        while !done(&self.log.lock().unwrap()) {
            if tokio::time::Instant::now() > deadline {
                return Err(format!("timed out after {patience:?} waiting for {what}"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(())
    }

    async fn ready(&self) -> Result<(), String> {
        self.until(READY, "the agent to take input", |log| {
            log.phase() != Phase::Starting
        })
        .await
    }

    /// Why the provider cannot run turns here, if it says it is signed out.
    fn signed_out(&self) -> Option<String> {
        let state = self.snapshot().state(self.kind);
        match state.sign_in.state() {
            wire::SignInState::SignedOut => Some(format!(
                "the provider is not signed in: {}",
                state.sign_in.message
            )),
            _ => None,
        }
    }

    /// Waits for the `n`th turn to end and returns how it ended.
    async fn turn_end(&self, n: usize) -> Result<wire::TurnOutcome, String> {
        self.until(TURN, "the turn to end", |log| log.turns().len() >= n)
            .await?;
        Ok(self.snapshot().turns()[n - 1])
    }
}

async fn channel(path: &Path) -> std::io::Result<Channel> {
    let path = path.to_owned();
    Endpoint::from_static("http://amux.live")
        .connect_with_connector(tower::service_fn(move |_| {
            let path = path.clone();
            async move {
                agent_dir::local_socket::connect(&path)
                    .await
                    .map(hyper_util::rt::TokioIo::new)
            }
        }))
        .await
        .map_err(std::io::Error::other)
}

async fn wait_for<T, F: std::future::Future<Output = Option<T>>>(
    patience: Duration,
    mut attempt: impl FnMut() -> F,
) -> Option<T> {
    let deadline = tokio::time::Instant::now() + patience;
    loop {
        if let Some(value) = attempt().await {
            return Some(value);
        }
        if tokio::time::Instant::now() > deadline {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// The id of the agent `amux create` just created, from its output.
fn created_id(output: &str) -> Option<Vec<u8>> {
    let start = output.find('(')? + 1;
    let end = output[start..].find(')')? + start;
    uuid::Uuid::parse_str(&output[start..end])
        .ok()
        .map(|id| id.as_bytes().to_vec())
}
