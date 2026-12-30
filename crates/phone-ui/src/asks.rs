//! What the agent asks, on a card over the end of its chat in place of the
//! composer, and every way to answer it.

use app_core::approvals::{KeyLine, KeyLineKind, KeyOther, KeySlot, KeyUse, KeyView};
use app_core::asks::{
    AskField, AsksView, FormEntry, FormFieldView, NoteView, PickOffer, QuestionOffers,
    QuestionsView, SwitchView,
};
use app_core::kit::{ChatId, Offer as Offered};
use app_core::{
    Act, AskBody, AskMode, CardState, ChoiceOutcome, FieldId, FormField, FormFieldKind, OptionView,
    QuestionAnswerSummary, QuestionView, Scope, Why,
};
use gui::brush::Drawing;
use gui::code::code;
use gui::el::{
    Align, El, Item, Link, Offer, column, hosted, layers, mark, maybe, nothing, rich, row, scroll,
    sideways, space, words,
};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_format::InlineRun;
use ui_parts::look::{MEDIUM, SEMIBOLD};
use ui_parts::prose::{Leads, asked, line};
use ui_parts::said::{device, offer};
use ui_parts::{asking as says, icons, middle, writing};

use crate::FromApp;
use crate::controls::{Tone, answers, button, panel, segmented, switch};
use crate::does::Do;
use crate::fields::number;
use crate::look::*;

/// How many lines of an edit show at first, and at most: longer ones are read
/// in the review.
const DIFF_START: usize = 12;
const DIFF_MOST: usize = 400;
/// The shared sentence names the desktop's button. A phone's says Interrupt.
const UNKNOWN: &str = "The agent is asking something this version of amux can’t read. \
                       Interrupt the turn to move on.";

/// What is over the field a reply is written in, and what it is called.
pub const REPLY: &str = "Reply in your own words";

/// The same of the note an answer goes with.
pub fn note_wanted(required: bool) -> &'static str {
    match required {
        true => "What should change",
        false => "Tell it why (optional)",
    }
}

/// What an answer's button says.
fn answer(outcome: &ChoiceOutcome) -> String {
    match outcome {
        ChoiceOutcome::SendBack => "Send Back".to_owned(),
        ChoiceOutcome::UseSetUp => "Use".to_owned(),
        other => says::answer(other),
    }
}

/// Between the icon of what is asked and its words.
const LEADS: f32 = 10.0;

/// How tall a card has to be for its head and its buttons to stand still, for
/// somebody who reads at the usual size.
const SHORT: f32 = 260.0;

struct Ask<'a> {
    look: &'a Look,
    app: &'a FromApp<'a>,
    id: &'a ChatId,
    view: &'a AsksView,
    leads: Leads,
}

/// `stop` ends the turn, for whoever answers in no other way.
pub fn asks(
    app: &FromApp,
    id: &ChatId,
    view: &AsksView,
    stop: &Offered<Act, Why>,
    leads: Leads,
) -> El<Do> {
    drawn(app, id, view, stop, leads, true)
}

/// One that has a sheet to itself, and so no card of its own.
pub fn in_sheet(app: &FromApp, id: &ChatId, view: &AsksView, leads: Leads) -> El<Do> {
    drawn(app, id, view, &Offered::Hidden, leads, false)
}

fn drawn(
    app: &FromApp,
    id: &ChatId,
    view: &AsksView,
    stop: &Offered<Act, Why>,
    leads: Leads,
    a_card: bool,
) -> El<Do> {
    let look = app.look;
    let ask = Ask {
        look,
        app,
        id,
        view,
        leads,
    };
    let panel = |kids: Vec<El<Do>>| match a_card {
        true => panel(look, kids),
        false => column(kids),
    };
    let card = &view.card;
    let headline = says::headline(&card.body);
    let whole = match card.state {
        CardState::Sending => {
            let said = format!("Sending your answer · {headline}");
            let sent = mark(icons::CIRCLE_ARROW_UP, look.grown(20.0), MUTED).stiff();
            let sending = row([sent, words(span(said, look.detail, INK)).lines(1)]);
            panel(vec![sending.gap(10.0).pad_xy(16.0, 13.0)])
        }
        CardState::NotConfirmed | CardState::Dismissed => {
            let kids = [ask.head(stop), ask.state()];
            panel(vec![column(kids).gap(12.0).pad(16.0)])
        }
        CardState::Open | CardState::Rejected(_) => {
            let around = |what: El<Do>| column([what]).pad_xy(16.0, 0.0);
            let head = around(column([ask.head(stop), ask.state()]).gap(12.0));
            let foot = around(ask.foot(stop));
            // What scrolls goes to the card's edges, so that nothing of it is
            // cut beside them.
            let content = column(ask.content()).gap(12.0).pad_xy(16.0, 0.0);
            let scrolls = |what: El<Do>| scroll("content", what).fades(RAISED);
            let kids = if is_short(app) {
                vec![scrolls(column([head, content, foot]).gap(12.0))]
            } else {
                vec![head, scrolls(content), foot]
            };
            panel(vec![column(kids).gap(12.0).pad_xy(0.0, 16.0).grow_down()])
        }
    };
    let whole = whole.role(Role::Group);
    // Another ask is another card: nothing scrolled in this one is left in it.
    column([whole.id(&card.key).grow_down()]).grow_down()
}

/// What the agent uses of the person's keys just now, over the message.
pub fn keys_in_use(look: &Look, it: &KeyUse) -> El<Do> {
    let line = |icon, said: String, ink, stop: El<Do>| {
        row([
            mark(icon, look.grown(16.0), MUTED).stiff(),
            words(span(said, look.detail, ink)).lines(2).grow(),
            stop,
        ])
        .gap(10.0)
    };
    let doing = it.doing.iter();
    let sending = |said: &String| format!("Sending {said}");
    let doing = doing.map(|said| line(icons::CIRCLE_ARROW_UP, sending(said), MUTED, nothing()));
    let reading = it.reading.iter().map(|said| {
        let stop = words(span("Stop", look.detail.weight(SEMIBOLD), INK))
            .lines(1)
            .pad_xy(8.0, 4.0)
            .round(6.0)
            .press(offer(&it.stop))
            .stiff();
        line(icons::KEY, said.clone(), INK, stop)
    });
    let all = column(doing.chain(reading)).gap(8.0);
    panel(look, [all.pads([10.0, 8.0, 10.0, 14.0])])
}

/// Large words on a small phone, or beside its keyboard, leave next to nothing
/// of what is asked between the card's head and its buttons: all of it scrolls
/// there.
fn is_short(app: &FromApp) -> bool {
    let [top, _, foot, _] = app.around.clear();
    let tall = app.around.height as f32 / app.around.scale;
    tall - top - foot < app.look.grown(SHORT)
}

impl Ask<'_> {
    fn head(&self, stop: &Offered<Act, Why>) -> El<Do> {
        let look = self.look;
        let card = &self.view.card;
        let icon = match &card.body {
            AskBody::Question(_) => icons::CIRCLE_HELP,
            AskBody::Form { .. } => icons::LIST_CHECKS,
            AskBody::Plan { .. } => icons::LIST,
            AskBody::Link { .. } => icons::LINK,
            AskBody::Access { .. } => icons::LOCK,
            AskBody::Key { .. } => icons::KEY,
            AskBody::Unknown => icons::CIRCLE_ALERT,
            AskBody::SetUp { .. } => icons::SANDBOX,
            _ => icons::SHIELD,
        };
        let item = |name: &str, does| Item::new(name, offer(does));
        let items = [("Reply Instead", &self.view.reply), ("Interrupt", stop)];
        let items = items
            .into_iter()
            .filter(|(_, does)| **does != Offered::Hidden);
        let items: Vec<_> = items.map(|(name, does)| item(name, does)).collect();
        let head = row([
            mark(icon, look.grown(20.0).min(32.0), YOU).stiff(),
            words(span(
                says::headline(&card.body),
                look.body.weight(SEMIBOLD),
                INK,
            ))
            .role(Role::Heading)
            .grow(),
            maybe(says::position(card), |at| {
                words(span(at, look.small_mono, MUTED)).lines(1).stiff()
            }),
            maybe((!items.is_empty()).then_some(items), |items| {
                middle(mark(icons::ELLIPSIS, 17.0, MUTED))
                    .size(28.0, 28.0)
                    .round(14.0)
                    .border(1.0, LINE)
                    .held(HELD)
                    .stiff()
                    .name("More")
                    .menu(items)
            }),
        ])
        .gap(LEADS)
        .cross(Align::Middle);
        // Why it is asked belongs to the question, and stands under it.
        let why = match &card.body {
            AskBody::Key { why, .. } => why,
            AskBody::SetUp { about, .. } => about,
            _ => return head,
        };
        let why = words(span(why.clone(), look.under, MUTED)).selects().pads([
            0.0,
            0.0,
            0.0,
            look.grown(20.0).min(32.0) + LEADS,
        ]);
        column([head, why]).gap(1.0)
    }

    /// What became of the answer that was given.
    fn state(&self) -> El<Do> {
        let said = |said: String, ink| words(span(said, self.look.detail, ink));
        match &self.view.card.state {
            CardState::Open | CardState::Sending => nothing(),
            CardState::Rejected(refusal) => {
                said(format!("Not sent · {}", writing::refusal(refusal)), FAILURE)
            }
            CardState::NotConfirmed => {
                let again = self.answer("Resend", Tone::First, &self.view.resend);
                let drop = self.answer("Discard", Tone::Beside, &self.view.discard);
                let why = said(says::NOT_CONFIRMED.to_owned(), MUTED);
                column([why, answers(self.look, vec![drop, again])]).gap(12.0)
            }
            CardState::Dismissed => {
                let why = "The agent exited before you answered. Resume it to continue.";
                said(why.to_owned(), MUTED)
            }
        }
    }

    fn content(&self) -> Vec<El<Do>> {
        let look = self.look;
        let mut parts = match &self.view.card.body {
            AskBody::Command {
                command,
                cwd,
                reason,
                description,
            } => {
                let said = if description.is_empty() {
                    reason
                } else {
                    description
                };
                let place = (!cwd.is_empty()).then(|| format!("in {cwd}"));
                let said = Some(said.clone()).filter(|said| !said.is_empty());
                let why: Vec<_> = said.into_iter().chain(place).collect();
                vec![self.given(command), self.why(&why.join(" · "))]
            }
            AskBody::Edit {
                path,
                added,
                removed,
                reason,
                patch,
                ..
            } => {
                let lines = patch.iter().any(|file| !file.hunks.is_empty());
                let lines = maybe(lines.then_some(()), |()| self.edit());
                let named = self.file(path, Some(*added), Some(*removed));
                vec![named, lines, self.why(reason)]
            }
            AskBody::SetUp {
                summary,
                path,
                patch,
                added,
                removed,
                adds,
                warning,
                ..
            } => {
                let some = |count: u32| Some(count).filter(|count| *count > 0);
                let named = maybe((!path.is_empty()).then_some(path), |path| {
                    self.file(path, some(*added), some(*removed))
                });
                let warning = maybe((!warning.is_empty()).then_some(warning), |warning| {
                    row([
                        mark(icons::CIRCLE_ALERT, look.grown(16.0), CAUTION).stiff(),
                        line(&look.parts, warning, look.detail, CAUTION).grow(),
                    ])
                    .gap(8.0)
                    .cross(Align::Start)
                });
                let rows = adds.iter().map(|file| {
                    let said = column([
                        words(span(file.path.clone(), look.mono, INK)),
                        line(&look.parts, &file.said, look.detail, MUTED),
                    ]);
                    row([
                        mark(icons::FILE_TEXT, look.grown(16.0), MUTED).stiff(),
                        said.gap(2.0).grow(),
                    ])
                    .gap(10.0)
                });
                let adds = maybe((!adds.is_empty()).then_some(rows), |rows| {
                    column(rows.collect::<Vec<_>>()).gap(10.0)
                });
                let edit = maybe((!patch.is_empty()).then_some(()), |()| self.edit());
                vec![self.why(summary), adds, named, edit, warning]
            }
            AskBody::Tool { arguments, .. } if arguments.is_empty() => Vec::new(),
            AskBody::Tool { arguments, .. } => vec![self.given(arguments)],
            // The plan is the last row over the card.
            AskBody::Question(_) | AskBody::Plan { .. } => Vec::new(),
            AskBody::Form { message, .. } => vec![self.why(message)],
            AskBody::Link {
                message,
                url,
                local_page,
                ..
            } => {
                let only = self
                    .view
                    .link
                    .as_ref()
                    .and_then(|link| link.only_on.as_ref());
                let there = match (only, local_page) {
                    (Some(named), _) => Some(device(named).to_owned()),
                    (None, true) => Some("the agent’s device".to_owned()),
                    (None, false) => None,
                };
                let there = there.map(|there| {
                    format!("This page is on {there}. Open the link in a browser there.")
                });
                let url = words(span(url.clone(), look.mono, INK)).lines(2).selects();
                vec![
                    self.why(message),
                    well(url),
                    self.why(&there.unwrap_or_default()),
                ]
            }
            AskBody::Access {
                reason,
                read,
                write,
                network,
                hosts,
            } => {
                let writes = write.iter().map(|path| ("Write to", path.clone()));
                let reads = read.iter().map(|path| ("Read", path.clone()));
                let network = network.then(|| match &hosts[..] {
                    [] => ("Network access", "Any host".to_owned()),
                    hosts => ("Network access", hosts.join(", ")),
                });
                let facts = writes.chain(reads).chain(network);
                let facts = facts.map(|(what, which)| {
                    row([
                        words(span(what, look.body, INK)).stiff(),
                        space(),
                        words(span(which, look.small_mono, MUTED)).lines(2),
                    ])
                    .gap(8.0)
                });
                vec![self.why(reason), well(column(facts).gap(16.0))]
            }
            AskBody::Key { .. } => {
                vec![maybe(self.view.key.as_ref(), |key| self.key_lines(key))]
            }
            AskBody::Unknown => vec![self.why(UNKNOWN)],
        };
        parts.extend(self.answers());
        parts
    }

    /// What is asked in more than a button: options, switches and fields.
    fn answers(&self) -> Vec<El<Do>> {
        let view = self.view;
        if view.mode == AskMode::ReplyInstead {
            let step = self.step(REPLY, Some(AskField::Reply));
            return vec![step];
        }
        if let (AskMode::DenyNote, Some(note)) = (view.mode, &view.note) {
            let field = note.field.is_some();
            return vec![match field {
                true => self.step(note_wanted(note.required), Some(AskField::Note)),
                false => self.step("", None),
            }];
        }
        if let (AskBody::Question(all), Some(offers)) = (&view.card.body, &view.questions) {
            return self.questions(all, offers);
        }
        let mut parts = Vec::new();
        if let AskBody::Form { fields, .. } = &view.card.body {
            let fields = (0..).zip(fields.iter().zip(&view.form));
            parts.extend(fields.map(|(at, (field, view))| self.field(at, field, view)));
        }
        parts.extend(view.switch.as_ref().map(|turns| self.besides(turns)));
        parts.extend(view.key.iter().flat_map(|key| self.key_entered(key)));
        // A switch is one of them, had with the main answer instead.
        let others = match view.switch {
            Some(_) => &[],
            None => &view.others[..],
        };
        let others = others.iter().map(|it| {
            let (said, detail) = scoped(&it.outcome);
            let icon = match it.outcome {
                ChoiceOutcome::UseSetUpAndOpenPullRequest => icons::GIT_BRANCH,
                ChoiceOutcome::AllowKey { .. }
                | ChoiceOutcome::AllowKeyToRead
                | ChoiceOutcome::SendWithKey
                | ChoiceOutcome::RunWithKey => icons::KEY,
                _ => icons::REPEAT,
            };
            self.offered(icon, said, detail, offer(&it.press))
        });
        let others: Vec<_> = others.collect();
        parts.push(maybe((!others.is_empty()).then_some(others), |others| {
            column(others).gap(8.0)
        }));
        // The other ways on stand together, quieter than the answers.
        let other = view.key.as_ref().and_then(other_key);
        let ways = [self.more("Reply Instead", &view.reply)].into_iter();
        let ways = ways.chain(other.map(|it| self.more(&it.label, &it.turn)));
        parts.push(self.ways(ways.collect()));
        parts
    }

    fn ways(&self, all: Vec<El<Do>>) -> El<Do> {
        let all: Vec<_> = all.into_iter().filter(|it| !it.is_nothing()).collect();
        match (all.is_empty(), self.look.stacks()) {
            (true, _) => nothing(),
            (_, true) => column(all).cross(Align::Start),
            (_, false) => row(all).gap(18.0),
        }
    }

    /// The buttons under it all, which stay as the rest scrolls.
    fn foot(&self, stop: &Offered<Act, Why>) -> El<Do> {
        let (look, view) = (self.look, self.view);
        if let Some(reply) = &view.replying {
            return self.answer("Send Reply", Tone::First, &reply.send);
        }
        if let (AskMode::DenyNote, Some(note)) = (view.mode, &view.note) {
            return self.refusals(note);
        }
        if let (AskBody::Question(all), Some(offers)) = (&view.card.body, &view.questions) {
            return self.question_foot(all, offers);
        }
        let main = |tone| {
            maybe(view.main.as_ref(), |main| {
                let name = match (&view.card.body, &view.switch) {
                    (AskBody::Plan { .. }, _) => "Approve".to_owned(),
                    (AskBody::Access { .. }, _) => "Grant".to_owned(),
                    _ => answer(&main.outcome),
                };
                self.answer(&name, tone, &main.press)
            })
        };
        let refuses = || match (&view.refuse, &view.card.body) {
            (Offered::Hidden, _) => {
                let each = view.refusals.iter();
                let each =
                    each.map(|it| self.answer(&self.named(&it.outcome), Tone::Beside, &it.press));
                each.collect()
            }
            (refuse, AskBody::Plan { .. }) => {
                vec![self.answer("Send Back…", Tone::Beside, refuse)]
            }
            (refuse, _) => vec![self.answer("Deny…", Tone::Beside, refuse)],
        };
        let all = |main: El<Do>| {
            let refuses: Vec<_> = refuses();
            answers(look, refuses.into_iter().rev().chain([main]).collect())
        };
        match (&view.card.body, &view.link) {
            (AskBody::Unknown, _) => self.answer("Interrupt", Tone::Beside, stop),
            (AskBody::Link { .. }, Some(link)) if !link.opened && link.open != Offered::Hidden => {
                column([
                    self.answer("Open Link", Tone::First, &link.open),
                    all(main(Tone::Beside)),
                ])
                .gap(8.0)
            }
            _ => all(main(Tone::First)),
        }
    }

    fn answer(&self, name: &str, tone: Tone, does: &Offered<Act, Why>) -> El<Do> {
        button(self.look, name, tone, offer(does))
    }

    /// A file an ask is about, and how many lines of it change.
    fn file(&self, path: &str, added: Option<u32>, removed: Option<u32>) -> El<Do> {
        let look = self.look;
        let count = |sign: &str, count: Option<u32>, ink| {
            maybe(count, |count| {
                let said = format!("{sign}{count}");
                words(span(said, look.small_mono, ink)).lines(1).stiff()
            })
        };
        let path = words(span(path.to_owned(), look.mono, INK));
        let named = row([
            path.cut_middle().grow(),
            count("+", added, ADDED),
            count("−", removed, REMOVED),
        ]);
        well(named.gap(6.0))
    }

    /// What an edit changes: its start, and all of it once that is asked for.
    fn edit(&self) -> El<Do> {
        let look = self.look;
        let name = format!("diff {}", self.view.card.key);
        let all = self.app.unfolded.contains(&name);
        let most = if all { DIFF_MOST } else { DIFF_START };
        let patches = &self.app.drawn.patches;
        let (lines, more) = patches.start(&look.parts, most);
        let said = match (all, &self.view.card.body) {
            (true, _) => "Show less",
            (false, AskBody::SetUp { changes: false, .. }) => "Show all of it",
            (false, _) => "Show the whole diff",
        };
        let turn = self.leads(said, Offer::Ready(Do::Fold(name)));
        column([lines, maybe((more || all).then_some(turn), |turn| turn)]).gap(8.0)
    }

    /// An answer as its button has it: one that asks for a note first says
    /// that there is more to come.
    fn named(&self, outcome: &ChoiceOutcome) -> String {
        let mut choices = self.view.card.choices.iter();
        let choice = choices.find(|choice| choice.outcome == *outcome);
        let more = choice.is_some_and(|choice| choice.takes_note);
        let said = answer(outcome);
        if more { format!("{said}…") } else { said }
    }

    fn refusals(&self, note: &NoteView) -> El<Do> {
        let of = |it: &app_core::asks::AnswerOffer, tone| {
            self.answer(&answer(&it.outcome), tone, &it.press)
        };
        let others = note.others.iter().map(|it| of(it, Tone::Beside));
        let all = others.rev().chain([of(&note.send, Tone::First)]);
        answers(self.look, all.collect())
    }

    fn why(&self, said: &str) -> El<Do> {
        maybe((!said.is_empty()).then_some(said), |said| {
            words(span(said.to_owned(), self.look.detail, MUTED)).selects()
        })
    }

    /// What the agent would run, or give a tool. Nothing of it is out of
    /// sight to the side: a line too long goes on under itself.
    fn given(&self, text: &str) -> El<Do> {
        let shown = code(text.to_owned(), self.look.mono, INK);
        well(shown.leading(3.0).wraps().el("given")).selects()
    }

    /// Something else to press than the buttons, on a line of its own.
    fn more(&self, said: &str, does: &Offered<Act, Why>) -> El<Do> {
        if *does == Offered::Hidden {
            return nothing();
        }
        let said = span(said.to_owned(), self.look.detail.weight(MEDIUM), MUTED);
        words(said)
            .lines(1)
            .pad_xy(0.0, 7.0)
            .round(6.0)
            .press(offer(does))
            .stiff()
    }

    /// Words at the start of a line that go somewhere when pressed.
    fn leads(&self, said: &str, does: Offer<Do>) -> El<Do> {
        let look = self.look;
        let said = span(said.to_owned(), look.body.weight(SEMIBOLD), INK);
        let shown = row([
            words(said).lines(1),
            mark(icons::CHEVRON_RIGHT, look.grown(14.0), MUTED).stiff(),
        ])
        .gap(5.0)
        .least(0.0, look.least())
        .round(6.0)
        .press(does);
        row([shown, space()])
    }

    /// An answer besides the main one: what it allows, and how far.
    fn offered(
        &self,
        icon: Drawing,
        said: String,
        detail: Option<String>,
        does: Offer<Do>,
    ) -> El<Do> {
        let look = self.look;
        row([
            mark(icon, look.grown(17.0), MUTED).stiff(),
            column([
                words(span(said, look.body, INK)),
                maybe(detail, |detail| words(span(detail, look.small_mono, MUTED))),
            ])
            .gap(2.0)
            .grow(),
            mark(icons::CHEVRON_RIGHT, look.grown(16.0), FAINT).stiff(),
        ])
        .gap(12.0)
        .pad_xy(14.0, 10.0)
        .border(1.0, LINE)
        .round(14.0)
        .held(HELD)
        .press(does)
    }

    /// What an approval does besides, to be turned on or off.
    fn besides(&self, turns: &SwitchView) -> El<Do> {
        let look = self.look;
        if turns.with == ChoiceOutcome::GrantForSession {
            let turn = |on: bool| match on {
                // Where it is already there is nothing to turn.
                true => Offer::Off(String::new()),
                false => offer(&turns.turn),
            };
            let choices = [
                ("This Turn", !turns.on, turn(!turns.on)),
                ("This Session", turns.on, turn(turns.on)),
            ];
            return segmented(look, "How long", choices);
        }
        let said = says::besides(&turns.with);
        row([
            column([
                words(span(said.clone(), look.body, INK)),
                words(span("As the work starts", look.small_mono, MUTED)),
            ])
            .gap(1.0)
            // The switch says both.
            .unsaid()
            .grow(),
            switch(look, &said, turns.on, offer(&turns.turn)).help("As the work starts"),
        ])
        .gap(10.0)
    }

    /// What there is to know of a key before it is allowed, each beside its
    /// label, or under it for somebody who reads large words.
    fn key_lines(&self, key: &KeyView) -> El<Do> {
        let look = self.look;
        column(key.lines.iter().map(|it| {
            let label = words(span(it.label.clone(), look.detail, MUTED));
            let said = self.key_line(it);
            match (look.stacks(), it.label.is_empty()) {
                (true, true) => said,
                (true, false) => column([label, said]).gap(2.0),
                (false, _) => row([label.width(look.grown(92.0)).stiff(), said.grow()])
                    .gap(8.0)
                    .cross(Align::Start),
            }
        }))
        .gap(7.0)
    }

    fn key_line(&self, it: &KeyLine) -> El<Do> {
        let look = self.look;
        let (set, ink) = match it.kind {
            KeyLineKind::Words => (look.detail, INK),
            KeyLineKind::Good => (look.detail.weight(SEMIBOLD), GOOD),
            KeyLineKind::Code => (look.small_mono, INK),
        };
        let said = words(span(it.said.clone(), set, ink));
        let said = match it.open {
            Offered::Hidden => said.selects(),
            _ => row([
                said.lines(1),
                mark(icons::EXTERNAL_LINK, look.grown(13.0), MUTED).stiff(),
                space(),
            ])
            .gap(5.0)
            .round(6.0)
            .name(format!("Open {}", it.said))
            .press(offer(&it.open)),
        };
        let aside = maybe((!it.aside.is_empty()).then_some(&it.aside), |aside| {
            words(span(aside.clone(), look.caption, MUTED))
        });
        let sent = maybe((!it.sent.is_empty()).then_some(&it.sent), |sent| {
            self.given(sent)
        });
        column([said, aside, sent]).gap(4.0)
    }

    /// Which key it is to be, or where one is pasted, and what is kept of it.
    fn key_entered(&self, key: &KeyView) -> Vec<El<Do>> {
        let look = self.look;
        let warned = |said: El<Do>| {
            row([
                mark(icons::CIRCLE_ALERT, look.grown(16.0), CAUTION).stiff(),
                said.selects().grow(),
            ])
            .gap(8.0)
            .cross(Align::Start)
        };
        let warning = key.warning.iter();
        let warning = warning.map(|it| warned(words(span(it.clone(), look.detail, CAUTION))));
        let script = key.script.iter().map(|it| {
            let ink = if it.warns { CAUTION } else { MUTED };
            let said = span(format!("{} ", it.said), look.detail, ink);
            // Its two words are pressed as one.
            let label = it.label.replace(' ', "\u{a0}");
            let more = span(label, look.detail, INK).under(FAINT).link(0);
            let said = rich([said, more]).links([Link {
                press: offer(&it.open),
                help: String::new(),
                menu: Vec::new(),
            }]);
            match it.warns {
                true => warned(said),
                false => said.selects(),
            }
        });
        let slots = key.slots.iter().map(|slot| {
            let other = slot.other.as_ref().filter(|_| other_key(key).is_none());
            self.key_slot(slot, other)
        });
        let tick = key.tick.iter().map(|it| {
            let said = words(span(it.label.clone(), look.body, INK));
            let turn = switch(look, &it.label, it.on, offer(&it.turn));
            row([said.unsaid().grow(), turn]).gap(10.0)
        });
        warning.chain(script).chain(slots).chain(tick).collect()
    }

    fn key_slot(&self, slot: &KeySlot, other: Option<&KeyOther>) -> El<Do> {
        let look = self.look;
        let named = maybe((!slot.name.is_empty()).then_some(&slot.name), |name| {
            words(span(name.clone(), look.detail.weight(MEDIUM), INK))
        });
        let picks = slot.picks.iter().map(|it| {
            let about = words(span(it.about.clone(), look.detail, MUTED));
            let said = words(span(it.name.clone(), look.body.weight(SEMIBOLD), INK));
            self.picks(false, it.picked, column([said, about]).gap(2.0))
                .name(format!("{}, {}", it.name, it.about))
                .press(offer(&it.pick))
        });
        let labelled = slot.lines.len() > 1;
        let lines = slot.lines.iter().map(|it| {
            // One that stands alone says what goes in it.
            let label = maybe(labelled.then_some(&it.label), |label| {
                words(span(label.clone(), look.detail, INK)).unsaid()
            });
            let note = maybe(it.note.as_ref(), |note| {
                words(span(note.clone(), look.detail, MUTED))
            });
            let field = self.written(AskField::Key(slot.at, it.line), 1.0, 1.0);
            column([label, field, note]).gap(5.0)
        });
        let other = maybe(other, |other| self.more(&other.label, &other.turn));
        let entered = [named].into_iter().chain(picks).chain(lines);
        column(entered.chain([other])).gap(8.0)
    }

    /// One thing written in place of the answers, and the way back.
    fn step(&self, said: &str, field: Option<AskField>) -> El<Do> {
        let look = self.look;
        let back = words(span("Back", look.detail, MUTED))
            .lines(1)
            .round(6.0)
            .press(offer(&self.view.back));
        let said = words(span(said.to_owned(), look.small_mono, MUTED)).grow();
        let field = maybe(field, |field| self.written(field, 2.0, 6.0));
        // By name: what else may stand here holds no place for what is in this.
        column([row([said, back.stiff()]).gap(6.0), field])
            .gap(10.0)
            .id("step")
    }

    /// The place of a field on the card, from so many lines to so many.
    fn written(&self, which: AskField, least: f32, most: f32) -> El<Do> {
        let line = self.look.grown(20.0);
        let field = FieldId::Ask(self.id.clone(), self.view.card.key.clone(), which);
        // One that opened by a press on the card is what the person goes on
        // to write in.
        let opened = !matches!(which, AskField::Form(_) | AskField::Key(..));
        let number = number(&field);
        let field = hosted(number).takes_keys(opened.then_some(number));
        let field = field.least(0.0, least * line).most_height(most * line);
        let ink = match which {
            AskField::Form(_) | AskField::QuestionNote(_) | AskField::Key(..) => LINE,
            _ => INK,
        };
        row([field])
            .cross(Align::Start)
            .pad_xy(12.0, 11.0)
            .border(1.0, ink)
            .round(CONTROL)
            .leads_to_field()
    }

    fn field(&self, at: u32, field: &FormField, view: &FormFieldView) -> El<Do> {
        let look = self.look;
        let named = match field.required {
            true => format!("{} *", field.title),
            false => field.title.clone(),
        };
        let names: &[String] = match &field.kind {
            FormFieldKind::Choice { options } | FormFieldKind::Many { options, .. } => options,
            _ => &[],
        };
        let over = |named: String| words(span(named, look.detail, MUTED));
        let turns = |name: &str, on, does| {
            let said = words(span(name.to_owned(), look.body, INK));
            let said = said.unsaid().grow();
            row([said, switch(look, name, on, offer(does))]).gap(10.0)
        };
        let mut parts = match &view.entry {
            FormEntry::Toggle { on, turn } => vec![turns(&field.title, *on, turn)],
            FormEntry::OneOf { options, none } => {
                let item = |name: &str, ticked, does| Item::new(name, offer(does)).ticked(ticked);
                let all = || names.iter().zip(options);
                let picked = all().find(|(_, option)| option.picked);
                let shown = picked.map_or("Choose", |(name, _)| name);
                let mut items = vec![item("Choose", picked.is_none(), none)];
                items.extend(all().map(|(name, it)| item(name, it.picked, &it.pick)));
                let opens = row([
                    words(span(shown.to_owned(), look.body, INK)).lines(1),
                    mark(icons::CHEVRON_DOWN, look.grown(13.0), MUTED).stiff(),
                ])
                .gap(4.0)
                .round(6.0)
                .name(format!("{named}: {shown}"))
                .menu(items);
                let said = words(span(named, look.body, INK)).unsaid().grow();
                vec![row([said, opens]).gap(8.0)]
            }
            FormEntry::AnyOf { options } => {
                let each = names.iter().zip(options);
                let each = each.map(|(name, it)| turns(name, it.picked, &it.pick));
                [over(named)].into_iter().chain(each).collect()
            }
            FormEntry::Text(_) => {
                vec![over(named), self.written(AskField::Form(at), 1.0, 1.0)]
            }
        };
        let problem = view.problem.as_ref().map(says::problem);
        parts.extend(problem.map(|it| words(span(it, look.detail, FAILURE))));
        column(parts).gap(4.0)
    }

    fn questions(&self, all: &[QuestionView], offers: &QuestionsView) -> Vec<El<Do>> {
        let mut parts = Vec::new();
        if all.len() > 1 {
            parts.push(self.steps(all, offers));
        }
        let at = offers.step as usize;
        if offers.reviewing {
            parts.extend(
                all.iter()
                    .zip(&offers.each)
                    .map(|(q, o)| self.reviewed(q, o)),
            );
        } else if let (Some(question), Some(offers)) = (all.get(at), offers.each.get(at)) {
            parts.extend(self.question(at as u32, question, offers));
        }
        parts
    }

    /// The questions by name, and all the answers at last.
    fn steps(&self, all: &[QuestionView], offers: &QuestionsView) -> El<Do> {
        let look = self.look;
        let chip = |said: String, here: bool, done: bool, does: Offer<Do>| {
            let ink = match (here, done) {
                (true, _) => GROUND,
                (_, true) => INK,
                _ => MUTED,
            };
            let tick = (done && !here).then_some(());
            let shown = row([
                maybe(tick, |()| mark(icons::CHECK, look.grown(13.0), ink)),
                words(span(said, look.caption.weight(MEDIUM), ink)).lines(1),
            ])
            .gap(5.0)
            .height(look.grown(30.0))
            .pad_xy(11.0, 0.0)
            .round(look.grown(30.0) / 2.0)
            .on(here)
            .role(Role::Tab);
            let shown = match here {
                true => shown.fill(INK),
                false => shown.border(1.0, LINE).held(HELD),
            };
            shown.press(does).stiff()
        };
        let each = (1..).zip(all.iter().zip(&offers.each));
        let each = each.map(|(nth, (question, own))| {
            let said = match &*question.header {
                "" => format!("Question {nth}"),
                header => header.to_owned(),
            };
            let here = !offers.reviewing && nth == offers.step + 1;
            let done = own.summary != QuestionAnswerSummary::Unanswered;
            chip(said, here, done, offer(&own.go))
        });
        let review = (offers.review != Offered::Hidden).then(|| {
            let review = offer(&offers.review);
            chip("Review".to_owned(), offers.reviewing, false, review)
        });
        sideways("steps", row(each.chain(review)).gap(6.0))
    }

    fn question(&self, at: u32, question: &QuestionView, offers: &QuestionOffers) -> Vec<El<Do>> {
        let look = self.look;
        let shown = offers.preview.map(|it| it as usize);
        let has = |it: &usize| {
            question
                .options
                .get(*it)
                .is_some_and(|it| !it.preview.is_empty())
        };
        let shown = shown.filter(has);
        let shown = shown.or_else(|| (0..question.options.len()).find(has));
        let preview = maybe(shown, |shown| {
            let option = &question.options[shown];
            column([
                line(&look.parts, &option.label_runs, look.caption, MUTED),
                well(sideways(
                    ("preview", at, shown),
                    words(span(option.preview.clone(), look.small_mono, INK)).stiff(),
                )),
            ])
            .gap(4.0)
        });
        let many = question.multi_select;
        let options = question.options.iter().zip(&offers.options);
        let options = options.map(|(option, pick)| self.option(many, option, pick));
        let other = match (&offers.other, &offers.something_else) {
            (Some(_), _) => self.written(AskField::Other(at), 1.0, 1.0),
            (None, Offered::Hidden) => nothing(),
            (None, does) => {
                let said = words(span("Something else…", look.body, MUTED));
                self.picks(many, false, said).press(offer(does))
            }
        };
        let note = match &offers.note {
            Some(_) => self.written(AskField::QuestionNote(at), 1.0, 4.0),
            None => self.more("Add a Note", &offers.add_note),
        };
        vec![
            asked(&look.parts, &question.question_runs, &self.leads).selects(),
            preview,
            column(options.chain([other])).gap(6.0),
            note,
        ]
    }

    fn option(&self, many: bool, option: &OptionView, pick: &PickOffer) -> El<Do> {
        let look = self.look;
        let label = line(
            &look.parts,
            &option.label_runs,
            look.body.weight(SEMIBOLD),
            INK,
        );
        let tag = maybe(option.recommended.then_some(()), |()| {
            words(span("RECOMMENDED", look.caption.weight(SEMIBOLD), MUTED))
                .lines(1)
                .pad_xy(5.0, 2.0)
                .border(1.0, LINE)
                .round(5.0)
                .stiff()
        });
        let head = match look.stacks() {
            true => column([label, row([tag, space()])]).gap(2.0),
            false => row([label, tag]).gap(6.0),
        };
        let more = !option.description.is_empty() && option.description != option.label;
        let more = maybe(more.then_some(&option.description_runs), |runs| {
            line(&look.parts, runs, look.detail, MUTED)
        });
        self.picks(many, pick.picked, column([head, more]).gap(2.0))
            .name(option.label.clone())
            .press(offer(&pick.pick))
    }

    /// Something to pick, with its sign before it: one of them, or any.
    fn picks(&self, many: bool, picked: bool, said: El<Do>) -> El<Do> {
        let round = if many { 5.0 } else { 9.0 };
        let sign = middle(maybe(picked.then_some(()), |()| {
            mark(icons::CHECK, 13.0, GROUND)
        }))
        .size(18.0, 18.0)
        .round(round)
        .stiff();
        let sign = match picked {
            true => sign.fill(INK),
            false => sign.border(1.5, FAINT),
        };
        let edge = if picked { INK } else { LINE };
        row([sign, said.grow()])
            .gap(12.0)
            .pad_xy(14.0, 11.0)
            .fill(INSET)
            .border(if picked { 1.5 } else { 1.0 }, edge)
            .round(CONTROL + 1.0)
            .held(HELD)
            .role(if many {
                Role::CheckBox
            } else {
                Role::RadioButton
            })
            .on(picked)
    }

    /// A question with the answer it has, which goes back to it.
    fn reviewed(&self, question: &QuestionView, offers: &QuestionOffers) -> El<Do> {
        let look = self.look;
        let mut runs: Vec<InlineRun> = question.header_runs.clone();
        if !runs.is_empty() {
            runs.push(InlineRun {
                text: " · ".to_owned(),
                ..InlineRun::default()
            });
        }
        runs.extend(question.question_runs.iter().cloned());
        let (said, ink) = match &offers.summary {
            QuestionAnswerSummary::Unanswered => ("Not answered".to_owned(), YOU),
            QuestionAnswerSummary::Skipped => ("Skipped".to_owned(), INK),
            QuestionAnswerSummary::SecretAnswered => ("answered (hidden)".to_owned(), INK),
            QuestionAnswerSummary::Answered { labels, other } => {
                let other = other.as_ref().filter(|it| !it.is_empty());
                let other = other.map(|other| format!("“{other}”"));
                let all: Vec<_> = labels.iter().cloned().chain(other).collect();
                (all.join(", "), INK)
            }
        };
        let note = offers.note.as_ref().map(|it| it.words.text.trim());
        let note = maybe(note.filter(|it| !it.is_empty()), |note| {
            words(span(format!("Note: {note}"), look.detail, MUTED)).lines(2)
        });
        column([
            line(&look.parts, &runs, look.detail, MUTED).lines(2),
            words(span(said, look.body, ink)),
            note,
        ])
        .gap(2.0)
        .round(6.0)
        .press(offer(&offers.go))
    }

    fn question_foot(&self, all: &[QuestionView], offers: &QuestionsView) -> El<Do> {
        let at = offers.step as usize;
        let answers = if offers.reviewing {
            self.answer("Send Answers", Tone::First, &offers.send)
        } else if let (Some(question), Some(own)) = (all.get(at), offers.each.get(at)) {
            let picked = own.options.iter().filter(|it| it.picked).count();
            let next = if all.len() == 1 { "Send" } else { "Next" };
            let next = match question.multi_select && picked > 0 {
                true => format!("{next} · {picked} selected"),
                false => next.to_owned(),
            };
            // Where a pick answers, one still picked was refused, or is gone
            // back to.
            let goes_on = !offers.picking_answers || own.other.is_some() || picked > 0;
            let next = maybe(goes_on.then_some(next), |next| {
                self.answer(&next, Tone::First, &own.next)
            });
            let skip = self.answer("Skip", Tone::Beside, &own.skip);
            answers(self.look, vec![skip, next])
        } else {
            nothing()
        };
        column([answers, self.more("Reply Instead", &self.view.reply)]).gap(12.0)
    }
}

/// The way to another key than the one asked about, which stands with the
/// other ways on. Of several keys each has its own under it.
fn other_key(key: &KeyView) -> Option<&KeyOther> {
    match &key.slots[..] {
        [only] => only.other.as_ref(),
        _ => None,
    }
}

/// Behind what the agent gave as it is.
fn well(what: El<Do>) -> El<Do> {
    layers([what])
        .pad_xy(12.0, 10.0)
        .fill(INSET)
        .border(1.0, LINE)
        .round(CONTROL)
        .clip()
        .slides_whole()
}

/// An answer that lasts, as what it allows and how far that reaches.
fn scoped(outcome: &ChoiceOutcome) -> (String, Option<String>) {
    let reach = |scope: &Scope| match scope {
        Scope::Session => "For this session".to_owned(),
        Scope::Project => "In this project, from now on".to_owned(),
        Scope::ProjectShared => "In this project, for everyone".to_owned(),
        Scope::User => "In every project, from now on".to_owned(),
        Scope::Other(other) => other.clone(),
    };
    match outcome {
        ChoiceOutcome::AllowAlways {
            subjects,
            directories,
            mode,
            mode_name,
            scope,
        } => {
            if !subjects.is_empty() {
                let said = format!("Always allow {}", subjects.join(", "));
                (said, Some(reach(scope)))
            } else if !directories.is_empty() {
                let said = match scope {
                    Scope::Session => "Allow access for this session",
                    _ => "Always allow access",
                };
                let place = format!("in {}", directories.join(", "));
                (said.to_owned(), Some(place))
            } else if !mode.is_empty() {
                let name = if mode_name.is_empty() {
                    mode
                } else {
                    mode_name
                };
                (format!("Switch to {name}"), Some(reach(scope)))
            } else {
                ("Always allow".to_owned(), Some(reach(scope)))
            }
        }
        ChoiceOutcome::AllowSimilar { prefix } => (
            "Allow similar commands".to_owned(),
            Some(format!("Starting with {}", prefix.join(" "))),
        ),
        ChoiceOutcome::AllowNetwork { hosts } if !hosts.is_empty() => (
            "Allow network access".to_owned(),
            Some(format!("To {}", hosts.join(", "))),
        ),
        other => (says::answer(other), None),
    }
}
