//! What an agent did, as rows of its chat: a line for each step with its
//! icon, and under it what it said or printed.

use std::time::Duration;

use app_core::feed::FeedAct;
use app_core::{
    AgentStanding, AskRow, CallPhase, ChildAction, DecisionView, ExploreVerb, FileChangeView,
    FileRow, NoticeSeverity, PlanVerdict, Resolution, RowKind, RunClause,
};
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{Align, El, Offer, column, layers, mark, maybe, nothing, rich, row, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_format::{FileLink, ProsePart};
use wire::{EnvelopeKind, SendState};

use crate::does::Do;
use crate::feed::Shown;
use crate::prose::prose;
use crate::theme::*;
use crate::words::{chat as says, facts, first_line, state, verb};
use crate::{icons, pictures, words as said};

/// Where a line's words start, after its icon.
const WORDS: f32 = 28.0;
/// How far the ring of the keyboard stands off a line's words.
pub const RING_X: f32 = 6.0;
pub const RING_Y: f32 = 2.0;
/// Between a line and what is under it, which says more of it.
const UNDER: f32 = 4.0;

/// Words no longer than this are never cut on a line.
const KEPT: usize = 32;

/// One line of a row, whatever kind of step it is.
struct Line {
    icon: Drawing,
    tint: Shade,
    verb: String,
    subject: String,
    /// The subject is words, not something typed.
    plain: bool,
    /// The subject is a path, whose end says which it is.
    path: bool,
    /// The whole path of the file the subject names, and what opens it.
    file: Option<(String, Do)>,
    /// Lines added and removed.
    change: Option<(u32, u32)>,
    facts: Vec<(String, Shade)>,
    /// Smaller, under the words: a command, or a few lines more.
    command: Option<String>,
    note: Option<String>,
    /// What the person said as they refused it.
    refused: Option<String>,
    failed: bool,
    /// At work, which its icon gives way to.
    works: bool,
    /// The agent is at it, and for how long.
    clock: Option<String>,
    does: Offer<Do>,
    opens: Opens,
    more: Vec<El<Do>>,
}

/// What a press on a line opens.
#[derive(Clone, Copy, PartialEq)]
enum Opens {
    Nothing,
    /// More of it, below; it is open now, or not.
    More(bool),
    /// A chat.
    Chat,
}

impl Line {
    fn new(icon: Drawing, verb: impl Into<String>) -> Self {
        Self {
            icon,
            tint: SECONDARY,
            verb: verb.into(),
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
        self.fact(facts, TERTIARY)
    }

    fn fact(mut self, fact: impl Into<String>, ink: Shade) -> Self {
        let fact = fact.into();
        if !fact.is_empty() {
            self.facts.push((fact, ink));
        }
        self
    }

    fn failed(self, failed: bool) -> Self {
        let tint = if failed { FAILURE } else { self.tint };
        Self {
            failed,
            tint,
            ..self
        }
    }

    fn tinted(self, tint: Shade) -> Self {
        Self { tint, ..self }
    }

    /// A press shows more of it: `more` where that is open, and `less`
    /// where it is not.
    fn opens(self, shown: &Shown, any: bool, more: impl FnOnce() -> El<Do>) -> Self {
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
#[derive(PartialEq)]
pub struct RunLine {
    pub clauses: Vec<RunClause>,
    pub open: bool,
    /// The agent is at a step it folds away.
    pub works: bool,
    /// What it is the line of is under it.
    pub goes_on: bool,
    pub does: Do,
}

/// How tall it is over what goes on under it.
pub const RUN_LINE: f32 = 20.0 + GOES_ON;
/// Between two steps of one run, and after the last.
const GOES_ON: f32 = 8.0;
const ENDS: f32 = 14.0;

pub fn run_line(run: &RunLine) -> El<Do> {
    let mut line = Line::new(icons::LAYERS, says::run(&run.clauses));
    line.opens = Opens::More(run.open);
    line.does = Offer::Ready(run.does.clone());
    line.works = run.works;
    drawn(line).pads([0.0, 0.0, if run.goes_on { GOES_ON } else { ENDS }, 0.0])
}

/// The rows a step draws, and nothing for a row that is none.
pub fn step(shown: &Shown) -> El<Do> {
    let mut lines = Vec::new();
    // Lines before the last of a row belong to what goes on under them.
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
    let last = lines.len().saturating_sub(1);
    let lines = lines.into_iter().enumerate().map(|(at, line)| {
        let goes_on = at < last || shown.goes_on;
        drawn(line).pads([0.0, 0.0, if goes_on { GOES_ON } else { ENDS }, 0.0])
    });
    column(lines.chain([maybe(below, |below| below)]))
}

fn drawn(line: Line) -> El<Do> {
    let ink = if line.failed { FAILURE } else { SECONDARY };
    let icon = match line.works || line.clock.is_some() {
        true => working(),
        false => mark(line.icon, 14.0, line.tint),
    };
    let subject = maybe(some(line.subject), |subject| {
        let set = if line.plain { ROW } else { CODE };
        let ink = if line.clock.is_some() {
            TEXT
        } else {
            SECONDARY
        };
        let one = span(subject, set, ink);
        let subject = match &line.file {
            Some(_) => words(one.dotted(TERTIARY)),
            None => words(one),
        };
        let subject = match line.path {
            true => subject.cut_start(),
            false => subject.lines(1),
        };
        match line.file {
            Some((path, opens)) => {
                let subject = subject.role(Role::Link).help(path);
                // The ring of the keyboard stands off its letters.
                let subject = subject
                    .pad_xy(4.0, 0.0)
                    .round(4.0)
                    .press(Offer::Ready(opens));
                column([column([subject]).pad_xy(-4.0, 0.0)])
            }
            None => subject,
        }
    });
    let digits = ROW.even_digits();
    let change = maybe(line.change, |(added, removed)| {
        let added = span(format!("+{added}"), digits, ADDED);
        let removed = (removed > 0).then(|| span(format!(" −{removed}"), digits, REMOVED));
        rich([added].into_iter().chain(removed)).lines(1).stiff()
    });
    let facts = match line.clock {
        Some(clock) => vec![(clock, TERTIARY)],
        None => line.facts,
    };
    let facts = facts.into_iter().enumerate().flat_map(|(at, (fact, ink))| {
        let apart = (at > 0).then(|| span(" · ", ROW, TERTIARY));
        apart.into_iter().chain([span(fact, digits, ink)])
    });
    let facts: Vec<_> = facts.collect();
    let has_facts = !facts.is_empty();
    // A long command or path gives way to what is said of it. Only what is
    // long itself is cut with it.
    let keeps = |what: El<Do>, letters: usize| match letters <= KEPT {
        true => what.stiff(),
        false => what,
    };
    let of_facts = facts.iter().map(|fact| fact.words.chars().count()).sum();
    // The face sits low in its line: this puts the middle of its letters at
    // the icon's.
    let raised = |words: El<Do>| words.pads([0.0, 0.0, 2.0, 0.0]);
    let head = row([
        maybe(some(line.verb), |verb| {
            let letters = verb.chars().count();
            keeps(raised(words(span(verb, ROW, ink)).lines(1)), letters)
        }),
        raised(subject),
        raised(change).stiff(),
        match has_facts {
            true => keeps(raised(rich(facts).lines(1)), of_facts),
            false => nothing(),
        },
        match line.opens {
            Opens::Nothing => nothing(),
            Opens::More(true) => chevron(icons::CHEVRON_DOWN),
            Opens::More(false) | Opens::Chat => chevron(icons::CHEVRON_RIGHT),
        },
    ])
    .gap(7.0)
    .grow();
    let head = row([
        layers([icon.side(Align::Middle).level(Align::Middle)]).size(18.0, 20.0),
        head,
    ])
    // The words of a line stand a little in from what is under it.
    .gap(WORDS + 2.0 - 18.0)
    .height(20.0);
    let pressed = line.does != Offer::Hidden;
    let head = match line.does {
        Offer::Hidden => head,
        does => head
            .height(20.0 + 2.0 * RING_Y)
            .pad_xy(RING_X, RING_Y)
            .round(CONTROL)
            .press(does),
    };
    let head = match line.opens {
        Opens::Chat => head.help("Open chat"),
        Opens::More(open) => head.on(open).role(Role::DisclosureTriangle),
        Opens::Nothing => head,
    };
    let head = match pressed {
        true => column([head]).pad_xy(-RING_X, -RING_Y),
        false => head,
    };
    let under = |what: El<Do>| what.pads([UNDER, 0.0, 0.0, WORDS]);
    let said_under = |what: El<Do>| column([what]).pads([UNDER - 1.0, 0.0, 1.0, WORDS + 2.0]);
    let command = maybe(line.command, |command| {
        let command = words(span(command, SMALL_CODE, TERTIARY)).lines(1);
        said_under(command)
    });
    let note = maybe(line.note, |note| {
        said_under(words(span(note, SMALL, SECONDARY)).lines(3))
    });
    let refused = maybe(line.refused, |refused| {
        let refused = span(format!("“{refused}”"), SMALL.italic(), SECONDARY);
        said_under(words(refused).lines(2))
    });
    let more = line.more.into_iter().map(|more| under(column([more])));
    column([head, command, note, refused].into_iter().chain(more))
}

fn opens(shown: &Shown, link: FileLink) -> (String, Do) {
    let does = shown.leads().changed(&link);
    (link.path, does)
}

fn some(words: String) -> Option<String> {
    Some(words).filter(|words| !words.is_empty())
}

fn chevron(icon: Drawing) -> El<Do> {
    mark(icon, 12.0, TERTIARY).hover_ink(SECONDARY)
}

/// The agent is at work here. It fades and does not move.
pub fn working() -> El<Do> {
    let round = column([]).size(6.0, 6.0).round(3.0).fill(SECONDARY);
    round.breathes(Duration::from_millis(850))
}

/// Words of prose under a line, all of them or the first few.
fn aloud(text: &str, most: Option<usize>) -> El<Do> {
    let words = words(span(text.to_owned(), ROW, SECONDARY));
    let words = match most {
        Some(most) => words.lines(most),
        None => words,
    };
    column([words]).pads([0.0, 0.0, 0.0, 2.0])
}

/// What it printed or answered, as it came.
fn printed(text: &str, most: Option<usize>, ink: Shade) -> El<Do> {
    let words = words(span(text.to_owned(), SMALL_CODE, ink));
    let words = match most {
        Some(most) => words.lines(most),
        None => words,
    };
    well([words])
}

fn well(what: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    column(what)
        .pad_xy(12.0, 9.0)
        .fill(INSET)
        .border(1.0, LINE)
        .round(CONTROL)
}

/// A command's last lines, and how much came before.
fn tail(lines: &[String], all: u32, trimmed: bool, failed: bool) -> El<Do> {
    let before = (all as usize).saturating_sub(lines.len());
    let before = (before > 0).then(|| {
        let lines = if before == 1 { "line" } else { "lines" };
        format!("… {} earlier {lines}", said::usage::grouped(before as u64))
    });
    let trimmed = trimmed.then(|| "… earlier output trimmed".to_owned());
    let before: Vec<_> = trimmed.into_iter().chain(before).collect();
    let ink = if failed { FAILURE } else { SECONDARY };
    well([
        maybe(some(before.join("\n")), |before| {
            words(span(before, CAPTION, TERTIARY)).pads([0.0, 0.0, 4.0, 0.0])
        }),
        words(span(lines.join("\n"), SMALL_CODE, ink)),
    ])
}

fn standing_ink(standing: AgentStanding) -> Shade {
    match standing {
        AgentStanding::NeedsYou => YOU,
        AgentStanding::Failed => FAILURE,
        _ => TERTIARY,
    }
}

/// The agents a turn started, in one line.
fn group_line(shown: &Shown, open: bool) -> Line {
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
        line.tint = YOU;
    }
    line.works = standing == Some(AgentStanding::Running);
    for part in state.iter().flat_map(|state| &state.summary.parts) {
        line = line.fact(says::standing_count(part), standing_ink(part.standing));
    }
    line.does = Offer::Ready(shown.act(FeedAct::Group(shown.row.id.clone())));
    line.opens = Opens::More(open);
    line
}

/// The lines a step has of its own, and what stands under them.
fn own_lines(shown: &Shown, lines: &mut Vec<Line>) -> Option<El<Do>> {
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
        let line = Line::new(icon, verb).tinted(if asks { ACCENT } else { SECONDARY });
        Line {
            refused: refused.clone(),
            ..line.failed(phase == CallPhase::Failed)
        }
    };
    let meta = |known: Vec<String>, phase| says::meta(known, decision, phase);
    let stands = |phase| state(phase, decision.is_some()).to_owned();
    let mut below = None;
    let line = match &row.kind {
        RowKind::Thinking {
            text,
            open,
            duration_ms,
        } => Line::new(icons::BRAIN, says::thinking(*open, *duration_ms)).opens(
            shown,
            !text.is_empty(),
            || aloud(text, None),
        ),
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
                    printed(result, None, SECONDARY)
                })
        }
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
                    let words = facts([meta, says::standing(opened.standing).to_owned()]);
                    to_chat(shown, opened.standing, line.fact(words, ink))
                }
                None => line.facts(meta).opens(shown, !result.is_empty(), || {
                    printed(result, None, SECONDARY)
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
            line.opens(shown, !output_tail.is_empty(), || {
                tail(output_tail, *output_lines, *output_trimmed, failed)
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
                printed(result, None, SECONDARY)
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
                let words = says::standing(standing);
                let line = line.subject(subject).fact(words, standing_ink(standing));
                let mut line = to_chat(shown, standing, line);
                line.works = live;
                line
            } else {
                let took = duration_ms.filter(|_| !live).map(said::duration);
                let facts = facts(
                    [says::standing(standing).to_owned()]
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
                line.more.push(aloud(answer, (!all).then_some(2)));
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
                says::background_task(*state, description),
            );
            line.refused = None;
            line.facts(exit).opens(shown, !result.is_empty(), || {
                printed(result, None, SECONDARY)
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
            if let Some(image) = image {
                let one = pictures::whole(&shown.of, image, 420.0, 320.0);
                below = Some(row_of(one).pads([6.0, 0.0, 10.0, WORDS]));
            }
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
                printed(text, most, SECONDARY)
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
                printed(text, most, SECONDARY)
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
        } => {
            let how = match (kind, sent) {
                (EnvelopeKind::Finished, _) => "finished".to_owned(),
                (EnvelopeKind::Failed, _) => "failed".to_owned(),
                (_, SendState::Sending) => "sending".to_owned(),
                (_, SendState::Rejected) => format!("not delivered · {rejection}"),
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
                Some(_) => aloud(first_line(text), Some(1)),
                None => aloud(text, None),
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
            Line::new(icons::SHIELD_CHECK, says::auto_review(*status, status_word))
                .facts(risk.unwrap_or_default())
                .opens(shown, !rationale.is_empty(), || aloud(rationale, None))
        }
        RowKind::Notice {
            reason,
            severity,
            title,
            text,
        } => {
            let (first, rest) = says::notice(*reason, title, text);
            let icon = match severity {
                NoticeSeverity::Error => icons::TRIANGLE_ALERT,
                NoticeSeverity::Warning => icons::CIRCLE_ALERT,
                NoticeSeverity::Info => icons::INFO,
            };
            let line = Line::new(icon, first).failed(*severity == NoticeSeverity::Error);
            first_lines(shown, line, &rest, 3, aloud)
        }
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

fn row_of(what: El<Do>) -> El<Do> {
    row([what]).cross(Align::Start)
}

/// A line with the first lines of more, all of it once it is opened.
fn first_lines(
    shown: &Shown,
    line: Line,
    more: &str,
    few: usize,
    view: impl Fn(&str, Option<usize>) -> El<Do>,
) -> Line {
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
fn to_chat(shown: &Shown, standing: AgentStanding, line: Line) -> Line {
    let mut line = line;
    if standing == AgentStanding::NeedsYou {
        (line.icon, line.tint) = (icons::NEEDS_YOU, YOU);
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
fn asked(shown: &Shown, ask: &AskRow, lines: &mut Vec<Line>) -> Option<El<Do>> {
    let line = |icon, verb: &str, resolution: Resolution| {
        let open = resolution == Resolution::Open;
        Line::new(icon, verb).tinted(if open { ACCENT } else { SECONDARY })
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
                    .tinted(if open { ACCENT } else { SECONDARY })
                    .subject(title.clone().unwrap_or_default())
                    .facts(if *writing { "writing" } else { "" })
            });
            let body = column([prose(&body.blocks, &shown.leads())])
                .pad(12.0)
                .fill(WELL)
                .round(CARD_CORNER);
            return Some(column([body]).pads([8.0, 0.0, 12.0, WORDS]));
        }
        AskRow::Questions {
            questions,
            answers,
            reply,
            resolution,
            ..
        } => {
            for (at, question) in questions.iter().enumerate() {
                let answer = answers.get(at).map(says::answer).unwrap_or_default();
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
                        .facts(says::resolution(*resolution, answer))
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
                    .facts(says::resolution(*resolution, format!("Sent {sent}")))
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
                .facts(says::resolution(*resolution, "Opened".to_owned()))
        }),
        AskRow::Grant {
            reason, resolution, ..
        } => lines.push(Line {
            plain: true,
            ..line(icons::LOCK_OPEN, "Asked for access", *resolution)
                .subject(reason.clone())
                .facts(says::resolution(*resolution, "Granted".to_owned()))
        }),
    }
    None
}
