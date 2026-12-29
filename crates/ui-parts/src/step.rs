//! What an agent did, as the lines a chat has of it: for each step its icon,
//! its words and what is said after them, and under it what it said or
//! printed. Each app draws them its own way.

use app_core::feed::FeedAct;
use app_core::{
    AgentStanding, AskRow, CallPhase, ChildAction, DecisionView, ExploreVerb, FileChangeView,
    FileRow, KeyAnswered, NoticeSeverity, PlanVerdict, Resolution, RowKind,
};
use gui::brush::Drawing;
use gui::el::Offer;
use ui_format::{FileLink, Markdown, ProsePart, THUMBNAIL_SIZE_LIMIT};
use wire::{BlobRef, EnvelopeKind, SendState};

use crate::does::Does;
use crate::feed::{Run, Shown};
use crate::icons;
use crate::said::{self, facts, first_line, state, verb};

/// How loud something on a line is said, or what it says by its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Quiet,
    Faint,
    Failed,
    /// It asks the person something.
    Asks,
    /// An agent it started waits for the person.
    You,
}

/// One line of a row, whatever kind of step it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Line<A> {
    pub icon: Drawing,
    pub tint: Ink,
    pub verb: String,
    /// The verb says what went on rather than one thing that was done.
    pub quiet: bool,
    pub subject: String,
    /// The subject is words, not something typed.
    pub plain: bool,
    /// The subject is a path, whose end says which it is.
    pub path: bool,
    /// The whole path of the file the subject names, and what opens it.
    pub file: Option<(String, A)>,
    /// Lines added and removed.
    pub change: Option<(u32, u32)>,
    pub facts: Vec<(String, Ink)>,
    /// Smaller, under the words: a command, or a few lines more.
    pub command: Option<String>,
    pub note: Option<String>,
    /// What the person said as they refused it.
    pub refused: Option<String>,
    pub failed: bool,
    /// At work, which its icon gives way to.
    pub works: bool,
    /// The agent is at it, and for how long.
    pub clock: Option<String>,
    pub does: Offer<A>,
    pub opens: Opens,
    pub more: Vec<More>,
}

/// What a press on a line opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    Nothing,
    /// More of it, below; it is open now, or not.
    More(bool),
    /// A chat.
    Chat,
}

/// What stands under a line and says more of it.
#[derive(Clone, Debug, PartialEq)]
pub enum More {
    /// Words of prose, all of them or the first few lines.
    Aloud(String, Option<usize>),
    /// What it printed or answered, as it came; the same.
    Printed(String, Option<usize>),
    /// A command's last lines, and how many there were.
    Tail {
        lines: Vec<String>,
        all: u32,
        trimmed: bool,
        failed: bool,
    },
}

/// What stands under a whole row, for being looked at or read by itself.
pub enum Below<'a> {
    Picture(&'a BlobRef),
    Plan(&'a Markdown),
}

/// All a row has: its lines, the last of which may have something under it.
pub struct Lines<'a, A> {
    pub lines: Vec<Line<A>>,
    pub below: Option<Below<'a>>,
}

impl<A: Does> Line<A> {
    fn new(icon: Drawing, verb: impl Into<String>) -> Self {
        Self {
            icon,
            tint: Ink::Quiet,
            verb: verb.into(),
            quiet: false,
            subject: String::new(),
            plain: false,
            path: false,
            file: None,
            change: None,
            facts: Vec::new(),
            command: None,
            note: None,
            refused: None,
            failed: false,
            works: false,
            clock: None,
            does: Offer::Hidden,
            opens: Opens::Nothing,
            more: Vec::new(),
        }
    }

    fn subject(self, subject: impl Into<String>) -> Self {
        let subject = subject.into();
        Self { subject, ..self }
    }

    fn facts(self, facts: impl Into<String>) -> Self {
        self.fact(facts, Ink::Faint)
    }

    fn fact(mut self, fact: impl Into<String>, ink: Ink) -> Self {
        let fact = fact.into();
        if !fact.is_empty() {
            self.facts.push((fact, ink));
        }
        self
    }

    fn failed(self, failed: bool) -> Self {
        let tint = if failed { Ink::Failed } else { self.tint };
        Self {
            failed,
            tint,
            ..self
        }
    }

    fn tinted(self, tint: Ink) -> Self {
        Self { tint, ..self }
    }

    /// A press shows what was sent and what came back, one under the other.
    fn opens_all(self, shown: &Shown<A>, printed: [&String; 2]) -> Self {
        let mut printed = printed.into_iter().filter(|words| !words.is_empty());
        let mut line = match printed.next() {
            None => self,
            Some(first) => self.opens(shown, true, || More::Printed(first.clone(), None)),
        };
        if shown.open {
            line.more
                .extend(printed.map(|words| More::Printed(words.clone(), None)));
        }
        line
    }

    /// A press shows more of it, and puts it away again.
    fn opens(self, shown: &Shown<A>, any: bool, more: impl FnOnce() -> More) -> Self {
        if !any {
            return self;
        }
        let mut line = self;
        line.does = Offer::Ready(shown.act(FeedAct::Detail(shown.row.id.clone())));
        line.opens = Opens::More(shown.open);
        if shown.open {
            line.more.push(more());
        }
        line
    }
}

/// The one line of a run of steps, over them or in their place.
pub fn run<A: Does>(run: &Run<A>) -> Line<A> {
    let mut line = Line::new(icons::LAYERS, said::run(&run.clauses));
    line.quiet = true;
    line.opens = Opens::More(run.open);
    line.does = Offer::Ready(run.does.clone());
    line.works = run.works;
    line
}

/// The lines of a row that is a step, and none for one that is not.
pub fn lines<A: Does>(shown: &Shown<A>) -> Lines<'_, A> {
    let mut lines = Vec::new();
    let mut below = None;
    let row = &shown.row;
    let own = match &row.group {
        Some(group) if group.first == row.id => {
            lines.push(group_line(shown, group.open));
            group.open
        }
        _ => true,
    };
    if own {
        below = own_lines(shown, &mut lines);
    }
    // The mark goes where the next step will come.
    if let (Some(None), Some(last)) = (&shown.live, lines.last_mut()) {
        last.works = true;
    }
    Lines { lines, below }
}

fn opens<A: Does>(shown: &Shown<A>, link: FileLink) -> (String, A) {
    let does = shown.leads().changed(&link);
    (link.path, does)
}

fn some(words: String) -> Option<String> {
    Some(words).filter(|words| !words.is_empty())
}

fn standing_ink(standing: AgentStanding) -> Ink {
    match standing {
        AgentStanding::NeedsYou => Ink::You,
        AgentStanding::Failed => Ink::Failed,
        _ => Ink::Faint,
    }
}

/// The agents a turn started, in one line.
fn group_line<A: Does>(shown: &Shown<A>, open: bool) -> Line<A> {
    let group = shown.row.group.as_ref();
    let state = shown.group.as_ref();
    let count = state.map_or(group.map_or(0, |it| it.agents.len()), |it| {
        it.agents as usize
    });
    let standing = state.map(|state| state.summary.standing);
    let words = said::plural(count, "subagent", "subagents");
    let icon = match standing {
        Some(AgentStanding::NeedsYou) => icons::NEEDS_YOU,
        _ => icons::AGENT,
    };
    let mut line = Line::new(icon, words).failed(standing == Some(AgentStanding::Failed));
    if standing == Some(AgentStanding::NeedsYou) {
        line.tint = Ink::You;
    }
    line.works = standing == Some(AgentStanding::Running);
    for part in state.iter().flat_map(|state| &state.summary.parts) {
        line = line.fact(said::standing_count(part), standing_ink(part.standing));
    }
    line.does = Offer::Ready(shown.act(FeedAct::Group(shown.row.id.clone())));
    line.opens = Opens::More(open);
    line
}

/// The lines a step has of its own, and what stands under them.
fn own_lines<'a, A: Does>(shown: &'a Shown<A>, lines: &mut Vec<Line<A>>) -> Option<Below<'a>> {
    let row = &shown.row;
    let decision = row.decision.as_ref();
    let refused = decision
        .filter(|decision| decision.outcome == DecisionView::Denied)
        .and_then(|decision| decision.note.as_deref())
        .map(|note| first_line(note).to_owned())
        .and_then(some);
    let clock = shown.live.clone().flatten();
    // A call's line, in the colours of how it goes.
    let called = |phase: CallPhase, icon, verb: String| {
        let icon = match phase {
            CallPhase::Asking => icons::NEEDS_YOU,
            CallPhase::Denied | CallPhase::Cancelled => icons::BAN,
            _ => icon,
        };
        let asks = row.attention && phase == CallPhase::Asking;
        let line = Line::new(icon, verb).tinted(if asks { Ink::Asks } else { Ink::Quiet });
        Line {
            refused: refused.clone(),
            ..line.failed(phase == CallPhase::Failed)
        }
    };
    let meta = |known: Vec<String>, phase| said::meta(known, decision, phase);
    let stands = |phase| state(phase, decision.is_some()).to_owned();
    let mut below = None;
    let line = match &row.kind {
        RowKind::Thinking {
            text,
            open,
            duration_ms,
        } => Line {
            quiet: true,
            ..Line::new(icons::BRAIN, said::thinking(*open, *duration_ms))
        }
        .opens(shown, !text.is_empty(), || {
            More::Aloud(text.to_owned(), None)
        }),
        RowKind::ToolCall {
            server,
            tool,
            fact,
            state,
            result,
        } => {
            let did = verb(*state, decision, ["Wants to use", "Using", "Used"]);
            let failed = if *state == CallPhase::Failed {
                "failed"
            } else {
                ""
            };
            called(*state, icons::WRENCH, did.to_owned())
                .subject(facts([server.clone(), tool.clone()]))
                .facts(meta(vec![fact.clone(), failed.to_owned()], Some(*state)))
                .opens(shown, !result.is_empty(), || {
                    More::Printed(result.clone(), None)
                })
        }
        RowKind::Asked {
            runs,
            keys,
            request,
            sent,
            state,
            result,
        } => {
            let did = verb(
                *state,
                decision,
                match runs {
                    true => ["Wants to use", "Asking to use", "Asked to use"],
                    false => ["Wants to ask", "Asking", "Asked"],
                },
            );
            let failed = if *state == CallPhase::Failed {
                "failed"
            } else {
                ""
            };
            called(*state, icons::KEY, format!("{did} {keys}"))
                .subject(request.clone())
                .facts(meta(vec![failed.to_owned()], Some(*state)))
                .opens_all(shown, [sent, result])
        }
        RowKind::KeyAnswer {
            answered,
            said,
            request,
            sent,
            answer,
            ..
        } => {
            let icon = match answered {
                KeyAnswered::Open | KeyAnswered::WasOpen | KeyAnswered::Once => icons::LOCK_OPEN,
                KeyAnswered::Refused | KeyAnswered::Stopped => icons::BAN,
                KeyAnswered::CutOff => icons::TRIANGLE_ALERT,
            };
            Line::new(icon, said.clone())
                .failed(*answered == KeyAnswered::CutOff)
                .subject(request.clone())
                .opens_all(shown, [sent, answer])
        }
        RowKind::KeyLocked { said } => Line {
            quiet: true,
            ..Line::new(icons::LOCK, said.clone())
        },
        RowKind::Child {
            action,
            name,
            host,
            kind,
            state,
            result,
        } => {
            let stops = *action == ChildAction::Stop;
            let did = match (stops, state) {
                (false, CallPhase::Failed) => "Couldn’t start",
                (true, CallPhase::Failed) => "Couldn’t stop",
                (false, _) => verb(*state, decision, ["Wants to start", "Starting", "Started"]),
                (true, _) => verb(*state, decision, ["Wants to stop", "Stopping", "Stopped"]),
            };
            let who = match (name.as_str(), action) {
                ("", ChildAction::StartTopLevel) => "an agent",
                ("", _) => "a subagent",
                (name, _) => name,
            };
            let who = match host.as_str() {
                "" => who.to_owned(),
                host => format!("{who} on {}", said::device(host)),
            };
            let icon = if stops && shown.opened.is_none() {
                icons::USER_MINUS
            } else {
                icons::USER_PLUS
            };
            let line = called(*state, icon, did.to_owned()).subject(who);
            let meta = meta(vec![kind.clone()], Some(*state));
            match &shown.opened {
                Some(opened) => {
                    let ink = standing_ink(opened.standing);
                    let words = facts([meta, said::standing(opened.standing).to_owned()]);
                    to_chat(shown, opened.standing, line.fact(words, ink))
                }
                None => line.facts(meta).opens(shown, !result.is_empty(), || {
                    More::Printed(result.clone(), None)
                }),
            }
        }
        RowKind::FileChange { files, state } => {
            let meta = meta(vec![stands(*state)], None);
            if files.is_empty() {
                called(*state, icons::FILE_PEN, "Editing".to_owned()).facts(meta)
            } else {
                for (at, file) in files.iter().enumerate() {
                    let (icon, did, change) = changed(file, *state);
                    let mut line = called(*state, icon, did).subject(file.path.clone());
                    line.path = true;
                    // No line of it has come yet, or its name.
                    line.change = change.filter(|change| *change != (0, 0));
                    if file.path.is_empty() {
                        line = line.subject("a file");
                        (line.plain, line.path) = (true, false);
                    }
                    let landed = *state == CallPhase::Succeeded;
                    line.file = file
                        .link()
                        .filter(|_| landed)
                        .map(|link| opens(shown, link));
                    if at == 0 {
                        line = line.facts(meta.clone());
                        line.clock = clock.clone();
                    } else {
                        line.refused = None;
                    }
                    lines.push(line);
                }
                return None;
            }
        }
        RowKind::Command {
            command,
            description,
            state,
            exit_code,
            output_trimmed,
            output_tail,
            output_lines,
            duration_ms,
        } => {
            let failed = *state == CallPhase::Failed;
            let ended = match exit_code {
                Some(0) => String::new(),
                Some(code) => format!("exit {code}"),
                None if failed => "failed".to_owned(),
                None => String::new(),
            };
            let took = duration_ms.map(said::duration).unwrap_or_default();
            let line = match first_line(description).trim() {
                "" => {
                    let did = verb(*state, decision, ["Wants to run", "Running", "Ran"]);
                    called(*state, icons::TERMINAL, did.to_owned())
                        .subject(first_line(command))
                        .facts(meta(vec![ended, took], Some(*state)))
                }
                described => {
                    let stands = if failed {
                        String::new()
                    } else {
                        stands(*state)
                    };
                    let line = called(*state, icons::TERMINAL, described.to_owned());
                    Line {
                        command: Some(format!("$ {}", first_line(command))),
                        ..line.facts(meta(vec![ended, took, stands], None))
                    }
                }
            };
            line.opens(shown, !output_tail.is_empty(), || More::Tail {
                lines: output_tail.clone(),
                all: *output_lines,
                trimmed: *output_trimmed,
                failed,
            })
        }
        RowKind::Explore {
            verb,
            subject,
            state,
            result,
        } => {
            let icon = match verb {
                ExploreVerb::Read => icons::FILE_TEXT,
                ExploreVerb::Search => icons::SEARCH,
                ExploreVerb::List => icons::FOLDER,
                ExploreVerb::Fetch | ExploreVerb::WebSearch => icons::GLOBE,
            };
            let mut line = called(*state, icon, said::explored(*verb).to_owned())
                .subject(subject.clone())
                .facts(meta(vec![stands(*state)], None));
            line.path = true;
            line.file = row.reads.clone().map(|link| opens(shown, link));
            line.opens(shown, !result.is_empty(), || {
                More::Printed(result.clone(), None)
            })
        }
        RowKind::Subagent {
            description,
            continued,
            state,
            answer,
            duration_ms,
            ..
        } => {
            let standing = AgentStanding::of(shown.opened.as_ref(), *state);
            let did = if *continued { "Continued" } else { "Subagent" };
            let live = standing.is_live();
            let asked = first_line(description).to_owned();
            let line = Line::new(icons::AGENT, did).failed(standing == AgentStanding::Failed);
            let answered = !live && !answer.is_empty();
            let mut line = if row.opens.is_some() {
                let named = shown.opened.as_ref().map(|it| it.name.clone());
                let subject = some(asked).or(named).unwrap_or_default();
                let words = said::standing(standing);
                let line = line.subject(subject).fact(words, standing_ink(standing));
                let mut line = to_chat(shown, standing, line);
                line.works = live;
                line
            } else {
                let took = duration_ms.filter(|_| !live).map(said::duration);
                let facts = facts(
                    [said::standing(standing).to_owned()]
                        .into_iter()
                        .chain(took),
                );
                let mut line = line.subject(asked).facts(facts);
                line.does = Offer::Ready(shown.act(FeedAct::Detail(row.id.clone())));
                line.opens = Opens::More(shown.open);
                line
            };
            line.plain = true;
            if answered {
                let all = shown.open && row.opens.is_none();
                line.more
                    .push(More::Aloud(answer.clone(), (!all).then_some(2)));
            }
            line
        }
        RowKind::Task {
            description,
            state,
            result,
            exit_code,
        } => {
            let failed = *state == CallPhase::Failed;
            let exit = exit_code.filter(|_| failed);
            let exit = exit.map(|code| format!("exit {code}")).unwrap_or_default();
            let mut line = called(
                *state,
                icons::COG,
                said::background_task(*state, description),
            );
            line.refused = None;
            line.facts(exit).opens(shown, !result.is_empty(), || {
                More::Printed(result.clone(), None)
            })
        }
        RowKind::Background {
            command,
            description,
            running,
            ..
        } => {
            // What is over is the start: how the work ends is its own row's to say.
            let how = if *running { "running" } else { "started" };
            match first_line(description).trim() {
                "" => Line::new(icons::PLAY, "In background")
                    .subject(first_line(command))
                    .facts(how),
                described => Line {
                    command: Some(format!("$ {}", first_line(command))),
                    ..Line::new(icons::PLAY, described).facts(format!("in background · {how}"))
                },
            }
        }
        RowKind::Image {
            image,
            path,
            generated,
        } => {
            let did = if *generated {
                "Generated image"
            } else {
                "Image"
            };
            let named = image.as_ref().map(|image| image.name.clone());
            let size = image.as_ref().map(|image| said::bytes(image.size));
            // One too large to fetch unasked is its line alone, not an
            // empty place for it.
            let small = image
                .as_ref()
                .filter(|file| file.size <= THUMBNAIL_SIZE_LIMIT);
            below = small.map(Below::Picture);
            Line::new(icons::IMAGE, did)
                .subject(some(path.clone()).or(named).unwrap_or_default())
                .facts(size.unwrap_or_default())
        }
        RowKind::SlashOutput {
            command,
            args,
            output,
        } => {
            let line = Line::new(icons::SLASH, command.clone()).subject(args.clone());
            first_lines(shown, line, output, 6, |text, most| {
                More::Printed(text.to_owned(), most)
            })
        }
        RowKind::Ask(ask) => {
            below = asked(shown, ask, lines);
            return below;
        }
        RowKind::Error {
            error_kind,
            message,
            attempts,
            gave_up,
        } => {
            let named = !error_kind.is_empty();
            let what = if named {
                error_kind
            } else {
                first_line(message)
            };
            let tries = match attempts {
                0 | 1 => String::new(),
                tries if *gave_up => format!("gave up after {tries} tries"),
                tries => format!("{tries} tries"),
            };
            let line = Line::new(icons::TRIANGLE_ALERT, what)
                .failed(true)
                .facts(tries);
            let more = if named { message } else { "" };
            first_lines(shown, line, more, 3, |text, most| {
                More::Printed(text.to_owned(), most)
            })
        }
        RowKind::ModelSwitch { to, reason } => Line {
            note: some(reason.clone()),
            ..Line::new(icons::ARROW_LEFT_RIGHT, "Switched to").subject(to.clone())
        },
        RowKind::AgentMessage {
            from,
            kind,
            text,
            to,
            sent,
            rejection,
            cannot_answer,
        } => {
            let how = match (kind, sent) {
                (EnvelopeKind::Finished, _) => "finished".to_owned(),
                (EnvelopeKind::Failed, _) => "failed".to_owned(),
                (EnvelopeKind::Stopped, _) => "stopped".to_owned(),
                (EnvelopeKind::Waits, _) => "waiting for you".to_owned(),
                (_, SendState::Sending) => "sending".to_owned(),
                (_, SendState::Rejected) => format!("not delivered · {rejection}"),
                _ if *cannot_answer => app_core::CANNOT_ANSWER.to_owned(),
                _ => String::new(),
            };
            let (icon, did, who) = match to.as_str() {
                "" => (icons::CORNER_DOWN_LEFT, "From", from),
                _ => (icons::CORNER_UP_RIGHT, "To", to),
            };
            let line = Line::new(icon, did)
                .failed(*sent == SendState::Rejected)
                .subject(who.clone())
                .facts(how);
            let text = says_all(text);
            first_lines(shown, line, text.trim(), 1, |text, most| match most {
                Some(_) => More::Aloud(first_line(text).to_owned(), Some(1)),
                None => More::Aloud(text.to_owned(), None),
            })
        }
        RowKind::AutoReview {
            status,
            status_word,
            risk,
            rationale,
            ..
        } => {
            let risk = some(risk.clone()).map(|risk| format!("{risk} risk"));
            Line::new(icons::SHIELD_CHECK, said::auto_review(*status, status_word))
                .facts(risk.unwrap_or_default())
                .opens(shown, !rationale.is_empty(), || {
                    More::Aloud(rationale.clone(), None)
                })
        }
        RowKind::Notice {
            reason,
            severity,
            title,
            text,
        } => {
            let (first, rest) = said::notice(*reason, title, text);
            let icon = match severity {
                NoticeSeverity::Error => icons::TRIANGLE_ALERT,
                NoticeSeverity::Warning => icons::CIRCLE_ALERT,
                NoticeSeverity::Info => icons::INFO,
            };
            let line = Line::new(icon, first).failed(*severity == NoticeSeverity::Error);
            first_lines(shown, line, &rest, 3, |text, most| {
                More::Aloud(text.to_owned(), most)
            })
        }
        RowKind::SetUpReady { repository } => Line::new(
            icons::SANDBOX,
            format!("New sandboxes for {repository} start ready"),
        ),
        RowKind::Unrecognized { what, summary } => Line {
            note: some(first_line(summary).to_owned()),
            ..Line::new(icons::FILE_QUESTION, "Can’t show").subject(what.clone())
        },
        RowKind::Prompt { .. }
        | RowKind::Prose { .. }
        | RowKind::TurnLine(_)
        | RowKind::EarlierWork { .. }
        | RowKind::Compaction { .. }
        | RowKind::Boundary { .. }
        | RowKind::Hidden => return None,
    };
    lines.push(Line { clock, ..line });
    below
}

/// A line with the first lines of more, all of it once it is opened.
fn first_lines<A: Does>(
    shown: &Shown<A>,
    line: Line<A>,
    more: &str,
    few: usize,
    view: impl Fn(&str, Option<usize>) -> More,
) -> Line<A> {
    if more.is_empty() {
        return line;
    }
    let mut line = line.opens(shown, true, || view(more, None));
    if !shown.open {
        line.more.push(view(more, Some(few)));
    }
    line
}

/// A line that leads to the chat of the agent it started.
fn to_chat<A: Does>(shown: &Shown<A>, standing: AgentStanding, line: Line<A>) -> Line<A> {
    let mut line = line;
    if standing == AgentStanding::NeedsYou {
        (line.icon, line.tint) = (icons::NEEDS_YOU, Ink::You);
    }
    if shown.go != Offer::Hidden {
        line.does = shown.go.clone();
        line.opens = Opens::Chat;
    }
    line
}

fn changed(file: &FileRow, state: CallPhase) -> (Drawing, String, Option<(u32, u32)>) {
    let both = Some((file.added, file.removed));
    let wants = state == CallPhase::Asking;
    let does = |wanted: &str, did: &str| if wants { wanted } else { did }.to_owned();
    match &file.change {
        FileChangeView::Edited => (icons::FILE_PEN, does("Wants to edit", ""), both),
        FileChangeView::Created { lines } => {
            let did = does("Wants to create", "Created");
            (icons::FILE_PLUS, did, Some((*lines, 0)))
        }
        FileChangeView::Deleted => (icons::FILE_X, does("Wants to delete", "Deleted"), None),
        FileChangeView::Moved { to } => {
            let did = format!("{} {to}", does("Wants to move to", "Moved to"));
            (icons::FILE_SYMLINK, did, None)
        }
        FileChangeView::Writing { lines } => {
            let did = does("Wants to write", "Writing");
            (icons::FILE_PLUS, did, Some((*lines, 0)))
        }
    }
}

/// A message's words, with the names of what was sent among them.
fn says_all(parts: &[ProsePart]) -> String {
    let parts = parts.iter().map(|part| match part {
        ProsePart::Text(text) => text.source.clone(),
        ProsePart::Attachment(view) => said::chip_words(view).0,
    });
    parts.collect()
}

/// What the agent asked the person that is the work itself, and how it came
/// out.
fn asked<'a, A: Does>(
    shown: &Shown<A>,
    ask: &'a AskRow,
    lines: &mut Vec<Line<A>>,
) -> Option<Below<'a>> {
    let line = |icon, verb: &str, resolution: Resolution| {
        let open = resolution == Resolution::Open;
        Line::new(icon, verb).tinted(if open { Ink::Asks } else { Ink::Quiet })
    };
    match ask {
        AskRow::Plan {
            title,
            body,
            verdict,
            note,
            writing,
            ..
        } => {
            let did = match verdict {
                PlanVerdict::Open => "Plan proposed",
                PlanVerdict::Approved | PlanVerdict::ApprovedSwitching => "Plan approved",
                PlanVerdict::SentBack => "Plan sent back",
                PlanVerdict::Dismissed => "Plan dismissed",
            };
            let open = *verdict == PlanVerdict::Open;
            lines.push(Line {
                note: note.clone(),
                clock: shown.live.clone().flatten(),
                ..Line::new(icons::LIST_CHECKS, did)
                    .tinted(if open { Ink::Asks } else { Ink::Quiet })
                    .subject(title.clone().unwrap_or_default())
                    .facts(if *writing { "writing" } else { "" })
            });
            return Some(Below::Plan(body));
        }
        AskRow::Questions {
            questions,
            answers,
            reply,
            resolution,
            ..
        } => {
            for (at, question) in questions.iter().enumerate() {
                let answer = answers.get(at).map(said::answer).unwrap_or_default();
                let icon = match resolution {
                    Resolution::Open => icons::NEEDS_YOU,
                    _ => icons::CIRCLE_HELP,
                };
                let named = match question.header.as_str() {
                    "" => "Asked",
                    header => header,
                };
                lines.push(Line {
                    plain: true,
                    ..line(icon, named, *resolution)
                        .subject(question.question.clone())
                        .facts(said::resolution(*resolution, answer))
                });
            }
            if let Some(reply) = reply {
                lines.push(Line {
                    note: Some(reply.clone()),
                    ..Line::new(icons::MESSAGE_SQUARE_TEXT, "You replied")
                });
            }
        }
        AskRow::Form {
            server,
            message,
            fields,
            resolution,
        } => {
            let sent = said::plural(fields.len(), "field", "fields");
            lines.push(Line {
                plain: true,
                ..line(icons::LIST_CHECKS, server, *resolution)
                    .subject(message.clone())
                    .facts(said::resolution(*resolution, format!("Sent {sent}")))
            });
        }
        AskRow::Link {
            server,
            message,
            url,
            resolution,
        } => lines.push(Line {
            plain: true,
            note: Some(url.clone()),
            ..line(icons::LINK, server, *resolution)
                .subject(message.clone())
                .facts(said::resolution(*resolution, "Opened".to_owned()))
        }),
        AskRow::Grant {
            reason, resolution, ..
        } => lines.push(Line {
            plain: true,
            ..line(icons::LOCK_OPEN, "Asked for access", *resolution)
                .subject(reason.clone())
                .facts(said::resolution(*resolution, "Granted".to_owned()))
        }),
    }
    None
}
