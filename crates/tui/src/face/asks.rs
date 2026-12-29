//! The question a chat's agent asks, drawn where its message would be
//! written. One anatomy for every kind: what it wants and "1 of 3", the
//! subject verbatim, the agent's reason, then the answers stated as
//! outcomes, the expected one first and the way out last.
//!
//! Every answer, field and step is the core's offer; this draws them and
//! keeps only what is the terminal's own: which line the arrows are on, a
//! long subject or patch shown whole, and the answer last pressed, so the
//! line shown while it goes can say what it was.

use app_core::approvals::{KeyLine, KeyLineKind, KeyView};
use app_core::asks::{AnswerOffer, AskField, AsksView, FormEntry, PickOffer, QuestionsView};
use app_core::files::FilesOf;
use app_core::kit::ChatId;
use app_core::{
    Act, AskBody, AskCard, AskMode, CardState, Choice, ChoiceOutcome, FieldId, FieldProblem,
    FileChangeView, FileRow, FormField, Offer, QuestionAnswerSummary, QuestionView,
};
use app_term::TermIntent;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ui_format::LineKind;

use super::doc::Doc;
use super::{Click, Fields};
use crate::text::{self, push, push_right};
use crate::theme::Theme;

/// How many lines of a command or arguments show before "… more".
const SUBJECT_LINES: usize = 6;
/// How many lines of a patch show before "[Full Diff]".
const DIFF_LINES: usize = 7;
/// What an answer's number takes of its line.
const ANSWER_LEAD: usize = "  1. ".len();
/// How many lines of an option's preview show.
const PREVIEW_LINES: usize = 8;
const LOCAL_PAGE: &str = "This page is on the agent’s device; open the link in a browser there.";

/// What the terminal keeps of the ask in front of one chat.
#[derive(Debug, Default)]
pub(crate) struct AskFace {
    /// The ask this is for: another starts afresh.
    key: String,
    /// The subject or patch shown whole.
    pub(super) whole: bool,
    /// How far a patch shown whole is scrolled.
    pub(super) patch_top: usize,
    /// What the answers drawn last would answer, to name the one pressed.
    answers: Vec<(Act, ChoiceOutcome)>,
    /// The answer last pressed, until another ask stands.
    sent: Option<ChoiceOutcome>,
    /// The fields drawn last: one that appears is walked to.
    pub(super) fields: Vec<FieldId>,
    /// What shows each option's preview, by what picks it: walking onto
    /// an option shows its preview.
    pub(super) looks: Vec<(TermIntent, Act)>,
    /// The question's step drawn last, and whether it was the review.
    pub(super) step: Option<(u32, bool)>,
}

impl AskFace {
    /// Forgets what was kept for an ask that is no longer in front.
    pub(super) fn ask(&mut self, key: &str) {
        if self.key != key {
            *self = Self {
                key: key.to_owned(),
                ..Self::default()
            };
        }
    }

    /// Says which answer an act that was pressed gave, where it gave one.
    pub(super) fn pressed(&mut self, act: &Act) {
        if let Some((_, outcome)) = self.answers.iter().find(|(held, _)| held == act) {
            self.sent = Some(outcome.clone());
        }
    }
}

/// The ask drawn inside its box: its lines, its keys' stops in the doc,
/// and what a digit or letter presses.
pub(super) struct Drawn {
    pub(super) doc: Doc,
    pub(super) keys: Vec<(char, TermIntent)>,
}

pub(super) fn boxed(card: &AskCard) -> bool {
    !matches!(card.state, CardState::Dismissed)
}

/// Draws the ask `width` columns wide, in a box with room for `rows` lines.
pub(super) fn draw(
    asks: &AsksView,
    chat: &ChatId,
    fields: &Fields<'_>,
    face: &mut AskFace,
    rows: usize,
    width: usize,
    theme: Theme,
) -> Drawn {
    face.ask(&asks.card.key);
    let mut at = At {
        doc: Doc::new(width, theme),
        keys: Vec::new(),
        answers: Vec::new(),
        looks: Vec::new(),
        asks,
        chat,
        fields,
        face,
        rows,
        width,
        theme,
        numbered: 0,
    };
    at.draw();
    let At {
        doc,
        keys,
        answers,
        looks,
        ..
    } = at;
    face.answers = answers;
    face.looks = looks;
    Drawn { doc, keys }
}

struct At<'a> {
    doc: Doc,
    keys: Vec<(char, TermIntent)>,
    answers: Vec<(Act, ChoiceOutcome)>,
    looks: Vec<(TermIntent, Act)>,
    asks: &'a AsksView,
    chat: &'a ChatId,
    fields: &'a Fields<'a>,
    face: &'a AskFace,
    rows: usize,
    width: usize,
    theme: Theme,
    /// The answers numbered before the agent's own.
    numbered: usize,
}

impl At<'_> {
    fn draw(&mut self) {
        let asks = self.asks;
        let card = &*asks.card;
        let theme = self.theme;
        match &card.state {
            // Answered: one line until the agent confirms.
            CardState::Sending => {
                let words = self.sending(card);
                self.words(&words, theme.faint());
                return;
            }
            // Wrapped, so a narrow box still says all of it.
            CardState::NotConfirmed => {
                self.wrapped("Your answer may not have arrived", theme.warning());
                self.doc.bare();
                self.offer('r', "resend", &asks.resend);
                self.offer('d', "discard", &asks.discard);
                return;
            }
            CardState::Dismissed => return,
            CardState::Open | CardState::Rejected(_) => {}
        }
        match &card.body {
            AskBody::Question(questions) => {
                if let Some(view) = &asks.questions {
                    self.questions(card, questions, view);
                }
                return;
            }
            AskBody::Form {
                server,
                message,
                fields,
            } => {
                self.form(server, message, fields);
                return;
            }
            AskBody::Link {
                server,
                message,
                url,
                ..
            } => {
                self.link(server, message, url);
                return;
            }
            AskBody::Key { title, why } => {
                self.key(card, title, why);
                return;
            }
            AskBody::Unknown => {
                self.head("Can’t answer this here");
                self.doc.bare();
                self.wrapped(
                    "The agent is asking something this version of amux can’t read. Interrupt the turn to move on.",
                    theme.muted(),
                );
                return;
            }
            _ => {}
        }
        self.head(&asking_verb(card));
        self.rejected(card);
        let reason = self.subject(card);
        if !reason.is_empty() {
            self.reason(&reason);
        }
        self.doc.bare();
        self.answers_or_step();
    }

    /// "● Wants to run", with "1 of 3" at the right when asks are queued.
    fn head(&mut self, words: &str) {
        let card = &*self.asks.card;
        let (theme, width) = (self.theme, self.width);
        self.doc.bare();
        self.doc
            .put("● ", theme.attention())
            .put(words, theme.text());
        if card.count > 1 {
            let line = self.doc.lines.last_mut().expect("a line was just made");
            let count = format!("{} of {}", card.position, card.count);
            push_right(line, &count, theme.faint(), width);
        }
    }

    fn rejected(&mut self, card: &AskCard) {
        if let CardState::Rejected(reason) = &card.state {
            let words = format!("Not sent: {}", refusal_words(reason));
            self.words(&words, self.theme.error());
        }
    }

    fn words(&mut self, words: &str, style: Style) {
        self.doc.bare().put(words, style);
    }

    fn wrapped(&mut self, words: &str, style: Style) {
        for part in text::wrap(words, self.width.max(1)) {
            self.words(&part, style);
        }
    }

    /// What a short terminal leaves the subject and the reason, once the
    /// box's own lines and every answer have theirs: the answers are what
    /// the ask is for, so the words give way.
    fn room(&self) -> usize {
        let asks = self.asks;
        let answers = (asks.main.iter())
            .chain(&asks.others)
            .chain(&asks.refusals)
            .map(|offer| {
                let words = answer_words(&asks.card, &offer.outcome);
                text::wrap(&words, self.width.saturating_sub(ANSWER_LEAD).max(1)).len()
            });
        let ways_out = match asks.reply.ready().or(asks.back.ready()) {
            Some(_) => 2,
            None => 0,
        };
        let after = 1 + answers.sum::<usize>() + ways_out;
        (self.rows)
            .saturating_sub(self.doc.lines.len() + after)
            .max(1)
    }

    /// The subject, verbatim in the code colour, and the agent's reason for
    /// it.
    fn subject(&mut self, card: &AskCard) -> String {
        let theme = self.theme;
        match &card.body {
            AskBody::Command {
                command,
                reason,
                description,
                ..
            } => {
                self.capped(command);
                if reason.is_empty() {
                    description.clone()
                } else {
                    reason.clone()
                }
            }
            AskBody::Tool {
                server,
                tool,
                arguments,
            } => {
                self.doc.bare();
                if !server.is_empty() {
                    self.doc.put(format!("{server} "), theme.code());
                }
                self.doc.put(tool, theme.code());
                if !arguments.is_empty() {
                    self.capped(arguments);
                }
                String::new()
            }
            AskBody::Access {
                reason,
                read,
                write,
                network,
                hosts,
            } => {
                self.wrapped(
                    &crate::words::access_words(read, write, *network, hosts),
                    theme.code(),
                );
                reason.clone()
            }
            AskBody::Edit {
                path,
                files,
                patch,
                line,
                reason,
                ..
            } => {
                self.edit(path, *files, *line, reason, patch);
                String::new()
            }
            AskBody::SetUp {
                summary,
                path,
                patch,
                warning,
                ..
            } => {
                let warning: String = warning.iter().map(|run| &*run.text).collect();
                if !warning.is_empty() {
                    self.wrapped(&warning, theme.warning());
                }
                self.edit(path, 1, None, summary, patch);
                String::new()
            }
            _ => String::new(),
        }
    }

    /// Words in the code colour, never cut short without saying so.
    fn capped(&mut self, words: &str) {
        let theme = self.theme;
        let width = self.width.max(1);
        let wrapped: Vec<String> = words.lines().flat_map(|l| text::wrap(l, width)).collect();
        let most = SUBJECT_LINES.min(self.room());
        let cut = !self.face.whole && wrapped.len() > most;
        let take = if cut { most - 1 } else { wrapped.len() };
        for part in wrapped.iter().take(take) {
            self.words(part, theme.code());
        }
        if cut {
            let hidden = wrapped.len() - take;
            let s = if hidden == 1 { "" } else { "s" };
            self.doc
                .bare()
                .put(format!("… {hidden} more line{s} "), theme.faint());
            self.whole("[Show All]");
        }
    }

    /// The path and where in the file, then why, then the patch as the
    /// review draws it. A path too long for the line loses its folders from
    /// the front: the file's name is what the approval is about.
    fn edit(
        &mut self,
        path: &str,
        files: u32,
        first: Option<u32>,
        reason: &str,
        patch: &[app_core::FilePatch],
    ) {
        let (theme, width) = (self.theme, self.width);
        let more = (files > 1).then(|| {
            let others = files - 1;
            let s = if others == 1 { "" } else { "s" };
            format!(" and {others} more file{s}")
        });
        let at = first.map(|line| format!(" · line {line}"));
        let after: usize = more.iter().chain(&at).map(|s| text::str_width(s)).sum();
        if !path.is_empty() {
            self.doc.bare().put(
                text::tail(path, width.saturating_sub(after).max(1)),
                theme.code(),
            );
        }
        for words in more.into_iter().chain(at) {
            self.doc.put(words, theme.faint());
        }
        // The reason leaves the patch its few lines, and is whole with it.
        let mut said = text::wrap(reason, width.max(1));
        said.retain(|part| !part.is_empty());
        if said.is_empty() {
            self.doc.bare();
        }
        let most = self.room().saturating_sub(DIFF_LINES).max(1);
        let long = said.len() > most;
        if long && !self.face.whole {
            said.truncate(most);
            if let Some(last) = said.last_mut() {
                *last = text::ellipsize(&format!("{last}…"), width);
            }
        }
        // A patch of several files names each file where its lines start;
        // each file's code is coloured as that file is.
        let mut lines: Vec<(char, Style, crate::code::Runs)> = Vec::new();
        for part in said {
            match long && self.face.whole {
                true => lines.push((' ', theme.faint(), vec![(part, theme.faint())])),
                false => self.words(&part, theme.faint()),
            }
        }
        for file in patch {
            if let Some(row) = &file.file {
                lines.push((' ', theme.code(), vec![(file_words(row), theme.code())]));
            }
            let named = file.file.as_ref().map_or(path, |row| &row.path);
            let code = crate::code::patch(named, &file.hunks);
            for (line, runs) in file.hunks.iter().flat_map(|hunk| &hunk.lines).zip(code) {
                let (mark, style) = match line.kind {
                    LineKind::Added => ('+', theme.diff_added()),
                    LineKind::Removed => ('-', theme.diff_removed()),
                    LineKind::Context => (' ', theme.diff_context()),
                };
                lines.push((mark, style, crate::code::diff_runs(&runs, style, theme)));
            }
        }
        // On a short screen the patch gives way to the answers; shown whole
        // it fills what the chat leaves and pages.
        let small = self.room().clamp(1, DIFF_LINES);
        // Its mark and the space after it are the line's, too.
        let across = width.saturating_sub(2).max(1);
        let wide = lines
            .iter()
            .any(|(_, _, body)| text::runs_width(body) > across);
        let more = lines.len() > small || wide || long;
        let whole = self.face.whole && more;
        let cut = more && !whole;
        if whole {
            let parts = |(mark, style, body): (char, Style, crate::code::Runs)| {
                let parts = text::wrap_runs(&body, across).into_iter().enumerate();
                parts.map(move |(at, part)| (if at == 0 { mark } else { ' ' }, style, part))
            };
            lines = lines.into_iter().flat_map(parts).collect();
        }
        let fits = self.room().max(small);
        let top = if whole {
            self.face.patch_top.min(lines.len().saturating_sub(fits))
        } else {
            0
        };
        let take = if cut {
            // Its last line says that there is more.
            lines.len().min(small - 1)
        } else if whole {
            fits.min(lines.len())
        } else {
            lines.len()
        };
        for (mark, style, body) in lines.iter().skip(top).take(take) {
            let line = self
                .doc
                .bare()
                .lines
                .last_mut()
                .expect("a line was just made");
            push(line, format!("{mark} "), *style, width);
            text::push_runs(line, body, width);
            text::fill(line, *style, width);
        }
        if cut {
            let said = match lines.len() - take {
                0 => "… cut short ".to_owned(),
                1 => "… 1 more line ".to_owned(),
                hidden => format!("… {hidden} more lines "),
            };
            self.doc.bare().put(said, theme.faint());
            self.whole("[Full Diff]");
        } else if whole {
            self.doc.bare();
            if take < lines.len() {
                let shown = format!(
                    "lines {}–{} of {} · pgup/pgdn  ",
                    top + 1,
                    top + take,
                    lines.len()
                );
                self.doc.put(shown, theme.faint());
            }
            self.whole("[Show Less]");
        }
    }

    /// What shows the subject or patch whole, or cuts it again.
    fn whole(&mut self, words: &str) {
        let from = self.doc.at();
        self.doc.put(words, self.theme.muted());
        let to = self.doc.at();
        self.doc.spot(from, to, Click::Whole(self.chat.clone()));
    }

    /// The agent's reason, in whatever room the subject left, the last line
    /// that fits saying with "…" that there is more.
    fn reason(&mut self, reason: &str) {
        let width = self.width.max(1);
        let mut parts = text::wrap(reason, width);
        let room = self.room();
        if parts.len() > room {
            parts.truncate(room);
            if let Some(last) = parts.last_mut() {
                *last = text::ellipsize(&format!("{last}…"), width);
            }
        }
        for part in parts {
            self.words(&part, self.theme.faint());
        }
    }

    /// The answers, or the step the person opened instead: a refusal's
    /// note, or their own words.
    fn answers_or_step(&mut self) {
        let asks = self.asks;
        match asks.mode {
            AskMode::DenyNote => self.deny_note(),
            AskMode::ReplyInstead => self.replying(),
            AskMode::Normal => {
                self.answers();
                self.switch();
                self.ways_out();
            }
        }
    }

    /// The answers, numbered: the expected one first, the others that let
    /// the agent go on, then the refusals, the plainest of them last. Esc
    /// gives none of them.
    fn answers(&mut self) {
        let asks = self.asks;
        let card = &*asks.card;
        let mut list: Vec<&AnswerOffer> = asks.main.iter().chain(&asks.others).collect();
        if let Some((no, rest)) = asks.refusals.split_first() {
            list.extend(rest.iter().chain([no]));
        }
        for (at, offer) in list.into_iter().enumerate() {
            let label = answer_words(card, &offer.outcome);
            let at = self.numbered + at;
            let shortcut = (!card.default_to_no).then_some(at);
            self.answer(shortcut, at, &label, offer);
        }
    }

    /// One numbered answer: its digit answers at once where the ask allows
    /// that, and a click on its line does.
    fn answer(&mut self, digit: Option<usize>, at: usize, label: &str, offer: &AnswerOffer) {
        let theme = self.theme;
        let ink = match offer.press {
            Offer::Ready(_) => theme.text(),
            _ => theme.faint(),
        };
        self.doc
            .bare()
            .put("  ", theme.attention())
            .put(format!("{}. ", at + 1), ink);
        // A long label (a rule naming a whole command) wraps under its own
        // start rather than losing its end, which says what it covers.
        let lead = self.doc.at();
        let room = self.width.saturating_sub(lead).max(1);
        let mut parts = text::wrap(label, room).into_iter();
        self.doc.put(parts.next().unwrap_or_default(), ink);
        if let Offer::Ready(act) = &offer.press {
            let intent = TermIntent::Act(act.clone());
            self.doc.press_line(intent.clone());
            self.answers.push((act.clone(), offer.outcome.clone()));
            if let Some(digit) = digit.filter(|at| *at < 9) {
                let digit = char::from(b'1' + digit as u8);
                self.keys.push((digit, intent));
            }
        }
        for part in parts {
            self.doc.bare().put(" ".repeat(lead), ink).put(part, ink);
        }
    }

    /// What an approval does besides, as a box to tick.
    fn switch(&mut self) {
        let Some(switch) = &self.asks.switch else {
            return;
        };
        // The terminal numbers every answer: one that already switches is
        // pressed as itself, so the tick would only say it again.
        let asks = self.asks;
        let numbered = asks
            .main
            .iter()
            .chain(&asks.others)
            .any(|answer| answer.outcome == switch.with);
        if numbered {
            return;
        }
        let theme = self.theme;
        let mark = if switch.on { "[x] " } else { "[ ] " };
        let words = format!("{mark}{}", outcome_words(&self.asks.card, &switch.with));
        self.doc.bare().put("  ", theme.muted());
        if let Offer::Ready(act) = &switch.turn {
            self.doc.put(words, theme.text());
            self.doc.press_line(TermIntent::Act(act.clone()));
        } else {
            self.doc.put(words, theme.faint());
        }
    }

    /// Replying in the person's own words, and going back a step.
    fn ways_out(&mut self) {
        let asks = self.asks;
        if asks.reply.ready().is_none() && asks.back.ready().is_none() {
            return;
        }
        self.doc.bare().bare();
        self.offer('w', "reply instead", &asks.reply);
        self.offer('b', "back", &asks.back);
    }

    /// `[words]`, for a click or Enter, and a letter where it has one.
    /// What else can be done, said as its key: the card's own footer, each
    /// pair a click too.
    fn offer(&mut self, letter: char, words: &str, offer: &Offer) {
        let Offer::Ready(act) = offer else {
            return;
        };
        if self.doc.lines.is_empty() {
            self.doc.bare();
        }
        let intent = TermIntent::Act(act.clone());
        self.doc
            .press_hint(&letter.to_string(), words, intent.clone());
        self.keys.push((letter, intent));
    }

    fn field(&mut self, field: AskField, placeholder: &str, enter: &Offer, secret: bool) {
        let id = FieldId::Ask(self.chat.clone(), self.asks.card.key.clone(), field);
        let enter = enter.ready().map(|act| TermIntent::Act(act.clone()));
        match secret {
            true => self.fields.secret(&mut self.doc, id, "", enter),
            false => self.fields.put(&mut self.doc, id, placeholder, enter),
        }
    }

    /// A refusal's note: the refusal it goes with, its field, and the
    /// other refusals.
    fn deny_note(&mut self) {
        let asks = self.asks;
        let Some(note) = &asks.note else {
            return;
        };
        let card = &*asks.card;
        let label = |offer: &AnswerOffer| answer_words(card, &offer.outcome);
        if note.field.is_some() {
            let theme = self.theme;
            let said = if note.required {
                "Why (needed):"
            } else {
                "Why (optional):"
            };
            self.doc.bare().put(said, theme.muted());
            self.doc.bare().put("  ", theme.muted());
            self.field(
                AskField::Note,
                "a note for the agent",
                &note.send.press,
                false,
            );
            self.doc.bare();
        }
        let send = label(&note.send);
        self.answer(None, 0, &send, &note.send);
        for (at, other) in note.others.iter().enumerate() {
            let words = label(other);
            self.answer(None, at + 1, &words, other);
        }
        self.doc.bare().bare();
        self.offer('b', "back", &asks.back);
    }

    fn replying(&mut self) {
        let asks = self.asks;
        let Some(reply) = &asks.replying else {
            return;
        };
        let theme = self.theme;
        self.doc.bare().put("Your reply instead:", theme.muted());
        self.doc.bare().put("  ", theme.muted());
        self.field(AskField::Reply, "what to do instead", &reply.send, false);
        self.doc.bare().bare();
        self.doc.offer("send", &reply.send);
        self.offer('b', "back", &asks.back);
    }

    fn sending(&self, card: &AskCard) -> String {
        match &self.face.sent {
            _ if matches!(
                card.body,
                AskBody::Question(_)
                    | AskBody::Form { .. }
                    | AskBody::Link { .. }
                    | AskBody::SetUp { .. }
                    | AskBody::Key { .. }
            ) =>
            {
                "Sending…".to_owned()
            }
            Some(ChoiceOutcome::Deny | ChoiceOutcome::DenyAndStop) => "Denying…".to_owned(),
            Some(ChoiceOutcome::SendBack) => "Sending the plan back…".to_owned(),
            Some(ChoiceOutcome::ApprovePlan { .. }) => "Approving the plan…".to_owned(),
            Some(_) => format!("Allowing {}…", short_subject(card)),
            None => "Sending…".to_owned(),
        }
    }

    // --- questions ------------------------------------------------------------

    fn questions(&mut self, card: &AskCard, questions: &[QuestionView], view: &QuestionsView) {
        let theme = self.theme;
        let count = questions.len();
        self.rejected(card);
        if count == 1 {
            self.head(&question_name(&questions[0], 0));
        } else {
            self.tabs(questions, view);
        }
        self.doc.bare();
        if self.asks.mode == AskMode::ReplyInstead {
            self.replying();
            return;
        }
        let step = view.step as usize;
        if view.reviewing || step >= count {
            self.review(questions, view);
            return;
        }
        let (question, offers) = (&questions[step], &view.each[step]);
        for part in words_rows(&question.question, self.width, theme.text(), theme) {
            let line = self
                .doc
                .bare()
                .lines
                .last_mut()
                .expect("a line was just made");
            push_spans(line, part, self.width);
        }
        self.doc.bare();
        for (at, (option, pick)) in question.options.iter().zip(&offers.options).enumerate() {
            self.option(at, option, pick, question.multi_select);
        }
        let numbered = question.options.len();
        if offers.other.is_some() {
            self.doc
                .bare()
                .put(format!("  {}. ", numbered + 1), theme.text());
            let other = AskField::Other(step as u32);
            self.field(other, "something else", &offers.next, question.secret);
        } else if let Offer::Ready(act) = &offers.something_else {
            self.doc
                .bare()
                .put(format!("  {}. ", numbered + 1), theme.text())
                .put("Something else…", theme.text());
            let intent = TermIntent::Act(act.clone());
            self.doc.press_line(intent.clone());
            if numbered < 9 {
                self.keys.push((char::from(b'1' + numbered as u8), intent));
            }
        }
        if offers.note.is_some() {
            self.doc.bare().put("  Note: ", theme.muted());
            let note = AskField::QuestionNote(step as u32);
            self.field(note, "a note on this answer", &offers.next, false);
        }
        if let Some(preview) = offers
            .preview
            .and_then(|at| question.options.get(at as usize))
            .map(|option| option.preview.as_str())
            .filter(|preview| !preview.is_empty())
        {
            self.doc.bare();
            for line in preview.lines().take(PREVIEW_LINES) {
                let shown = text::ellipsize(line, self.width.saturating_sub(2));
                self.doc
                    .bare()
                    .put("  ", theme.code())
                    .put(shown, theme.code());
            }
        }
        self.doc.bare().bare();
        if !view.picking_answers || question.multi_select {
            self.offer('n', "next", &offers.next);
        }
        self.offer('s', "skip", &offers.skip);
        self.offer('a', "skip all", &view.skip_all);
        if offers.note.is_none() {
            self.offer('o', "add a note", &offers.add_note);
        }
        let asks = self.asks;
        self.offer('w', "reply instead", &asks.reply);
        self.offer('b', "back", &asks.back);
    }

    /// A tab per question, then Review: the one in front lit, an answered
    /// one ticked, each a click away.
    fn tabs(&mut self, questions: &[QuestionView], view: &QuestionsView) {
        let theme = self.theme;
        let count = questions.len();
        let names: Vec<String> = questions
            .iter()
            .enumerate()
            .map(|(at, question)| question_name(question, at))
            .collect();
        let answered = |at: usize| {
            view.each.get(at).is_some_and(|each| {
                matches!(
                    each.summary,
                    QuestionAnswerSummary::Answered { .. } | QuestionAnswerSummary::SecretAnswered
                )
            })
        };
        let marks = (0..count).filter(|at| answered(*at)).count() * 2;
        let room = self
            .width
            .saturating_sub(2 + 4 + marks + 3 * (names.len() + 1));
        let natural: usize = names.iter().map(|name| text::str_width(name)).sum();
        let cap = if natural <= room {
            usize::MAX
        } else {
            (room / (names.len() + 1)).max(4)
        };
        let chip = theme
            .row_surface()
            .unwrap_or_else(|| theme.user_surface())
            .patch(theme.bright());
        let current = if view.reviewing {
            count
        } else {
            view.step as usize
        };
        self.doc
            .bare()
            .put("● ", theme.attention())
            .put("‹ ", theme.faint());
        for (at, name) in names.iter().enumerate() {
            if at > 0 {
                self.doc.put(" ", theme.faint());
            }
            let style = if at == current {
                chip
            } else if answered(at) {
                theme.faint()
            } else {
                theme.text()
            };
            let mark = if answered(at) { "✓ " } else { "" };
            let words = format!(" {mark}{} ", text::ellipsize(name, cap));
            match view.each[at].go.ready() {
                Some(act) => {
                    self.doc.press(&words, style, TermIntent::Act(act.clone()));
                }
                None => {
                    self.doc.put(words, style);
                }
            }
        }
        let style = if current >= count { chip } else { theme.text() };
        self.doc
            .put(" ", theme.faint())
            .put(" Review ", style)
            .put(" ›", theme.faint());
    }

    fn option(&mut self, at: usize, option: &app_core::OptionView, pick: &PickOffer, many: bool) {
        let theme = self.theme;
        let ink = if pick.picked {
            theme.bright()
        } else {
            theme.text()
        };
        self.doc
            .bare()
            .put("  ", theme.attention())
            .put(format!("{}. ", at + 1), ink);
        if many {
            self.doc.put(if pick.picked { "[x] " } else { "[ ] " }, ink);
        }
        let label = words_line(&option.label, ink, theme);
        let width = self.width;
        let line = self.doc.lines.last_mut().expect("a line was just made");
        push_spans(line, label, width);
        if pick.picked && !many {
            self.doc.put(" ✓", theme.attention());
        }
        if option.recommended {
            self.doc.put("  recommended", theme.faint());
        }
        if !option.description.is_empty() {
            self.doc.put("  ", theme.faint());
            let description = words_line(&option.description, theme.faint(), theme);
            let line = self.doc.lines.last_mut().expect("a line was just made");
            push_spans(line, description, width);
        }
        if let Offer::Ready(act) = &pick.pick {
            let intent = TermIntent::Act(act.clone());
            if let Offer::Ready(look) = &pick.look {
                self.looks.push((intent.clone(), look.clone()));
            }
            self.doc.press_line(intent.clone());
            if at < 9 {
                self.keys.push((char::from(b'1' + at as u8), intent));
            }
        }
    }

    /// Each question as asked, faint, then "→ answer" under it, then the
    /// way to send them.
    fn review(&mut self, questions: &[QuestionView], view: &QuestionsView) {
        let theme = self.theme;
        let width = self.width;
        for (question, each) in questions.iter().zip(&view.each) {
            for part in words_rows(
                &question.question,
                width.saturating_sub(2),
                theme.faint(),
                theme,
            ) {
                let line = self.doc.bare().put("  ", theme.faint()).lines.last_mut();
                push_spans(line.expect("a line was just made"), part, width);
            }
            let (words, ink) = match &each.summary {
                QuestionAnswerSummary::Unanswered => ("not answered".to_owned(), theme.faint()),
                QuestionAnswerSummary::Skipped => ("skipped".to_owned(), theme.faint()),
                QuestionAnswerSummary::SecretAnswered => {
                    ("answered (hidden)".to_owned(), theme.text())
                }
                QuestionAnswerSummary::Answered { labels, other } => {
                    let words: Vec<String> = labels.iter().chain(other).cloned().collect();
                    match words.is_empty() {
                        true => ("nothing picked".to_owned(), theme.text()),
                        false => (words.join(", "), theme.text()),
                    }
                }
            };
            for (i, part) in text::wrap(&words, width.saturating_sub(6).max(1))
                .into_iter()
                .enumerate()
            {
                let lead = if i == 0 { "    → " } else { "      " };
                self.doc.bare().put(lead, theme.faint()).put(part, ink);
                if let Offer::Ready(act) = &each.go {
                    self.doc.press_line(TermIntent::Act(act.clone()));
                }
            }
        }
        self.doc.bare().bare();
        let asks = self.asks;
        self.offer('s', "send answers", &view.send);
        self.offer('w', "reply instead", &asks.reply);
        self.offer('b', "back", &asks.back);
    }

    // --- forms and links -------------------------------------------------------

    fn form(&mut self, server: &str, message: &str, fields: &[FormField]) {
        let theme = self.theme;
        let asks = self.asks;
        self.head(&format!("{server} needs details"));
        self.rejected(&asks.card);
        self.wrapped(message, theme.text());
        let views = &asks.form;
        for (at, (field, view)) in fields.iter().zip(views).enumerate() {
            self.doc.bare();
            self.doc.bare().put(&field.title, theme.bright());
            if field.required {
                self.doc.put(" · required", theme.faint());
            }
            if let Some(problem) = &view.problem {
                self.doc
                    .put(format!("  {}", problem_words(problem)), theme.error());
            }
            if !field.description.is_empty() {
                self.wrapped(&field.description, theme.faint());
            }
            match &view.entry {
                FormEntry::Text(_) => {
                    self.doc.bare().put("  ", theme.muted());
                    let main = asks.main.as_ref().map_or(&Offer::Hidden, |m| &m.press);
                    self.field(AskField::Form(at as u32), "", main, false);
                }
                FormEntry::Toggle { on, turn } => {
                    let mark = if *on { "[x] yes" } else { "[ ] no" };
                    self.doc
                        .bare()
                        .put("  ", theme.muted())
                        .put(mark, theme.text());
                    if let Offer::Ready(act) = turn {
                        self.doc.press_line(TermIntent::Act(act.clone()));
                    }
                }
                FormEntry::OneOf { options, .. } | FormEntry::AnyOf { options } => {
                    let many = matches!(view.entry, FormEntry::AnyOf { .. });
                    let names = match &field.kind {
                        app_core::FormFieldKind::Choice { options }
                        | app_core::FormFieldKind::Many { options, .. } => options.as_slice(),
                        _ => &[],
                    };
                    for (name, pick) in names.iter().zip(options) {
                        let mark = match (many, pick.picked) {
                            (true, true) => "[x] ",
                            (true, false) => "[ ] ",
                            (false, true) => "(•) ",
                            (false, false) => "( ) ",
                        };
                        let ink = if pick.picked {
                            theme.bright()
                        } else {
                            theme.text()
                        };
                        self.doc
                            .bare()
                            .put("  ", theme.muted())
                            .put(format!("{mark}{name}"), ink);
                        if let Offer::Ready(act) = &pick.pick {
                            self.doc.press_line(TermIntent::Act(act.clone()));
                        }
                    }
                }
            }
        }
        self.doc.bare();
        self.answers_or_step();
    }

    /// A key that is asked for: what it is for, which it is to be or where one
    /// is pasted, and the answers.
    fn key(&mut self, card: &AskCard, title: &str, why: &str) {
        let theme = self.theme;
        self.head(title);
        self.rejected(card);
        if !why.is_empty() {
            self.wrapped(why, theme.faint());
        }
        let Some(key) = &self.asks.key else {
            self.doc.bare();
            self.answers_or_step();
            return;
        };
        self.doc.bare();
        let labels = key.lines.iter().map(|it| text::str_width(&it.label));
        let column = labels.max().unwrap_or(0) + 2;
        for it in &key.lines {
            self.key_line(it, column);
        }
        if let Some(warning) = &key.warning {
            self.doc.bare();
            self.wrapped(warning, theme.warning());
        }
        if let Some(script) = &key.script {
            self.doc.bare();
            self.wrapped(&script.said, theme.warning());
            // A terminal looks through no device's own files.
            let open = script.open.ready();
            let open = open.filter(|act| !matches!(act, Act::Files(FilesOf::Device { .. }, _)));
            if let Some(open) = open {
                let press = TermIntent::Act(open.clone());
                self.doc.bare().press(
                    &script.label,
                    theme
                        .text()
                        .add_modifier(ratatui::style::Modifier::UNDERLINED),
                    press,
                );
            }
        }
        if self.asks.mode == AskMode::Normal {
            self.key_entered(key);
        }
        self.doc.bare();
        self.answers_or_step();
    }

    fn key_line(&mut self, it: &KeyLine, column: usize) {
        let theme = self.theme;
        let ink = match it.kind {
            KeyLineKind::Words => theme.text(),
            KeyLineKind::Good => theme.ok(),
            KeyLineKind::Code => theme.code(),
        };
        let room = self.width.saturating_sub(column).max(12);
        let mut parts = text::wrap(&it.said, room).into_iter();
        self.doc.bare().put(&it.label, theme.muted()).pad_to(column);
        let first = parts.next().unwrap_or_default();
        match it.open.ready() {
            Some(act) => {
                self.doc.press(&first, ink, TermIntent::Act(act.clone()));
            }
            None => {
                self.doc.put(first, ink);
            }
        }
        for part in parts {
            self.doc.bare().pad_to(column).put(part, ink);
        }
        for part in text::wrap(&it.aside, room) {
            if !part.is_empty() {
                self.doc.bare().pad_to(column).put(part, theme.faint());
            }
        }
        if !it.sent.is_empty() {
            self.capped(&it.sent);
        }
    }

    fn key_entered(&mut self, key: &KeyView) {
        let theme = self.theme;
        // Return sends nothing to a site the person did not know of.
        let main = self.asks.main.as_ref();
        let main = main.map_or(&Offer::Hidden, |main| &main.press);
        for slot in &key.slots {
            self.doc.bare();
            if !slot.name.is_empty() {
                self.doc.bare().put(&slot.name, theme.bright());
            }
            for pick in &slot.picks {
                let (mark, ink) = match pick.picked {
                    true => ("(•) ", theme.bright()),
                    false => ("( ) ", theme.text()),
                };
                self.doc
                    .bare()
                    .put("  ", theme.muted())
                    .put(format!("{mark}{}", pick.name), ink);
                if let Offer::Ready(act) = &pick.pick {
                    self.doc.press_line(TermIntent::Act(act.clone()));
                }
                let room = self.width.saturating_sub(6).max(12);
                for part in text::wrap(&pick.about, room) {
                    if !part.is_empty() {
                        self.doc.bare().put("      ", ink).put(part, theme.faint());
                    }
                }
            }
            for it in &slot.lines {
                let label = format!("  {}: ", it.label);
                self.doc.bare().put(label, theme.muted());
                self.field(AskField::Key(slot.at, it.line), &it.empty, main, it.hidden);
                if let Some(note) = &it.note {
                    self.wrapped(note, theme.faint());
                }
            }
            if let Some(other) = &slot.other
                && let Offer::Ready(act) = &other.turn
            {
                self.doc.bare().put("  ", theme.muted());
                self.doc.put(&other.label, theme.text());
                self.doc.press_line(TermIntent::Act(act.clone()));
            }
        }
        if let Some(tick) = &key.tick {
            let mark = if tick.on { "[x] " } else { "[ ] " };
            self.doc.bare().put("  ", theme.muted());
            self.doc.put(format!("{mark}{}", tick.label), theme.text());
            if let Offer::Ready(act) = &tick.turn {
                self.doc.press_line(TermIntent::Act(act.clone()));
            }
        }
    }

    fn link(&mut self, server: &str, message: &str, url: &str) {
        let theme = self.theme;
        let asks = self.asks;
        self.head(&format!("{server} sent a link"));
        self.rejected(&asks.card);
        self.doc.bare();
        self.wrapped(message, theme.text());
        let shown = text::ellipsize_middle(url, self.width);
        self.doc.bare();
        let link = asks.link.as_ref();
        match link.and_then(|link| link.open.ready()) {
            Some(act) => {
                self.doc
                    .press(&shown, theme.code(), TermIntent::Act(act.clone()));
            }
            None => {
                self.doc.put(&shown, theme.code());
            }
        }
        if let Some(link) = link {
            if let Some(device) = &link.only_on {
                let words = format!("This page is on {device}; open the link in a browser there.");
                self.wrapped(&words, theme.faint());
            } else if link.open.ready().is_none() {
                self.wrapped(LOCAL_PAGE, theme.faint());
            }
            self.doc.bare();
            if link.open.ready().is_some() {
                let opened = if link.opened {
                    "Open the link again"
                } else {
                    "Open the link"
                };
                let open = AnswerOffer {
                    outcome: ChoiceOutcome::OpenLink,
                    press: link.open.clone(),
                };
                self.answer(Some(0), 0, opened, &open);
                self.numbered = 1;
                self.doc.bare();
            }
        }
        self.answers_or_step();
    }
}

fn choice_of<'a>(card: &'a AskCard, outcome: &ChoiceOutcome) -> Option<&'a Choice> {
    card.choices
        .iter()
        .find(|choice| choice.outcome == *outcome)
}

/// An outcome in words, as the choice the agent offered with it says it.
fn outcome_words(card: &AskCard, outcome: &ChoiceOutcome) -> String {
    choice_of(card, outcome)
        .map(choice_label)
        .unwrap_or_default()
}

/// An answer in the box's words.
fn answer_words(card: &AskCard, outcome: &ChoiceOutcome) -> String {
    choice_of(card, outcome).map(box_label).unwrap_or_default()
}

/// A choice in words: what happens, never rule syntax.
pub(crate) fn choice_label(choice: &Choice) -> String {
    let label = match &choice.outcome {
        ChoiceOutcome::AllowOnce => "Allow once".to_owned(),
        ChoiceOutcome::AllowAlways {
            subjects,
            directories,
            mode,
            mode_name,
            scope,
        } => {
            if !subjects.is_empty() {
                format!(
                    "Always allow {} {}",
                    subjects.join(", "),
                    crate::words::scope_words(scope)
                )
            } else if !directories.is_empty() {
                format!(
                    "Allow access to {} {}",
                    directories.join(", "),
                    crate::words::scope_words(scope)
                )
            } else if !mode.is_empty() {
                format!("Switch to {}", crate::words::named(mode_name, mode))
            } else {
                format!("Always allow {}", crate::words::scope_words(scope))
            }
        }
        ChoiceOutcome::AllowForSession => "Allow for this session".to_owned(),
        ChoiceOutcome::AllowSimilar { prefix } => {
            format!("Allow commands starting with {}", prefix.join(" "))
        }
        ChoiceOutcome::AllowNetwork { hosts } if hosts.is_empty() => {
            "Allow network access".to_owned()
        }
        ChoiceOutcome::AllowNetwork { hosts } => {
            format!("Allow network access to {}", hosts.join(", "))
        }
        ChoiceOutcome::Deny => "Deny".to_owned(),
        ChoiceOutcome::DenyAndStop => "Deny and stop".to_owned(),
        ChoiceOutcome::ApprovePlan { mode, mode_name } if !mode.is_empty() => {
            format!(
                "Approve and switch to {}",
                crate::words::named(mode_name, mode)
            )
        }
        ChoiceOutcome::ApprovePlan { .. } => "Approve".to_owned(),
        ChoiceOutcome::SendBack => "Send back".to_owned(),
        ChoiceOutcome::Offered { name, .. } => name.clone(),
        ChoiceOutcome::Submit => "Submit".to_owned(),
        ChoiceOutcome::Decline => "Decline".to_owned(),
        ChoiceOutcome::OpenLink => "I opened it".to_owned(),
        ChoiceOutcome::GrantForTurn => "Grant for this turn".to_owned(),
        ChoiceOutcome::GrantForSession => "Grant for this session".to_owned(),
        ChoiceOutcome::UseSetUp { changes: false } => "Use this setup".to_owned(),
        ChoiceOutcome::UseSetUp { changes: true } => "Update".to_owned(),
        ChoiceOutcome::UseSetUpAndOpenPullRequest { changes: false } => {
            "Use and open a pull request".to_owned()
        }
        ChoiceOutcome::UseSetUpAndOpenPullRequest { changes: true } => {
            "Update and open a pull request".to_owned()
        }
        ChoiceOutcome::DontUseSetUp { changes: false } => "Don’t use".to_owned(),
        ChoiceOutcome::DontUseSetUp { changes: true } => "Don’t update".to_owned(),
        ChoiceOutcome::AllowKey { label } => label.clone(),
        ChoiceOutcome::AllowKeyToRead => "Allow only reading".to_owned(),
        ChoiceOutcome::SendWithKey => "Send".to_owned(),
        ChoiceOutcome::RunWithKey => "Run".to_owned(),
        ChoiceOutcome::NotNow => "Not now".to_owned(),
    };
    if choice.takes_note {
        format!("{label}…")
    } else {
        label
    }
}

/// A choice in the box, worded as what happens: "Yes", "Yes, and always
/// allow cargo test in this project", "No, and stop".
fn box_label(choice: &Choice) -> String {
    match &choice.outcome {
        ChoiceOutcome::AllowOnce => "Yes".to_owned(),
        ChoiceOutcome::AllowForSession => "Yes, and don’t ask again this session".to_owned(),
        ChoiceOutcome::AllowAlways {
            mode, mode_name, ..
        } if !mode.is_empty() => {
            format!(
                "Yes, and switch to {}",
                crate::words::named(mode_name, mode)
            )
        }
        ChoiceOutcome::DenyAndStop => "No, and stop".to_owned(),
        ChoiceOutcome::Deny => "No".to_owned(),
        ChoiceOutcome::ApprovePlan { mode, mode_name } if !mode.is_empty() => {
            format!(
                "Yes, and switch to {}",
                crate::words::named(mode_name, mode)
            )
        }
        // Approving without switching to another permission: what follows
        // is the plan's work, whatever the agent.
        ChoiceOutcome::ApprovePlan { .. } => "Yes, implement this plan".to_owned(),
        // The agent's own words for an option it offered.
        ChoiceOutcome::Offered { name, .. } => name.clone(),
        ChoiceOutcome::SendBack => "No, keep planning".to_owned(),
        ChoiceOutcome::GrantForTurn => "Allow for this turn".to_owned(),
        ChoiceOutcome::GrantForSession => "Allow for this session".to_owned(),
        ChoiceOutcome::Submit => "Submit".to_owned(),
        ChoiceOutcome::Decline => "Decline".to_owned(),
        ChoiceOutcome::OpenLink => "Done".to_owned(),
        ChoiceOutcome::UseSetUp { .. }
        | ChoiceOutcome::UseSetUpAndOpenPullRequest { .. }
        | ChoiceOutcome::DontUseSetUp { .. }
        | ChoiceOutcome::AllowKey { .. }
        | ChoiceOutcome::AllowKeyToRead
        | ChoiceOutcome::SendWithKey
        | ChoiceOutcome::RunWithKey
        | ChoiceOutcome::NotNow => choice_label(choice),
        _ => {
            let words = choice_label(choice);
            let mut chars = words.chars();
            let first = chars
                .next()
                .map(|c| c.to_lowercase().to_string())
                .unwrap_or_default();
            format!("Yes, and {first}{}", chars.as_str())
        }
    }
}

/// A file of a patch of several, where its lines start: its path and what
/// the patch does to it.
fn file_words(file: &FileRow) -> String {
    match &file.change {
        FileChangeView::Created { .. } | FileChangeView::Writing { .. } => {
            format!("{} (new file)", file.path)
        }
        FileChangeView::Deleted => format!("{} (deleted)", file.path),
        FileChangeView::Moved { to } => format!("{} → {to}", file.path),
        FileChangeView::Edited => file.path.clone(),
    }
}

/// "cargo test -p wire…": the subject short enough for one line.
fn short_subject(card: &AskCard) -> String {
    let subject = match &card.body {
        AskBody::Command { command, .. } => text::first_line(command).to_owned(),
        AskBody::Edit { path, .. } => path.clone(),
        AskBody::Tool { server, tool, .. } => format!("{server} {tool}").trim().to_owned(),
        AskBody::Access {
            read,
            write,
            network,
            hosts,
            ..
        } => crate::words::access_words(read, write, *network, hosts),
        _ => String::new(),
    };
    text::ellipsize(&subject, 48)
}

/// The step's asking verb.
fn asking_verb(card: &AskCard) -> String {
    let said = match &card.body {
        AskBody::Command { .. } => "Wants to run",
        AskBody::Edit {
            created: Some(true),
            ..
        } => "Wants to create",
        AskBody::Edit { created: None, .. } => "Wants to write",
        AskBody::Edit { .. } => "Wants to edit",
        AskBody::Plan { .. } => "Plan ready",
        AskBody::Access { .. } => "Wants access to",
        AskBody::SetUp {
            repository,
            changes,
            ..
        } => {
            return match changes {
                true => format!("Wants to change {repository}’s setup"),
                false => format!("Wants to set up sandboxes for {repository}"),
            };
        }
        _ => "Wants to use",
    };
    said.to_owned()
}

/// A question's name on its tab and in the review: its header, else its
/// place.
fn question_name(question: &QuestionView, at: usize) -> String {
    if question.header.is_empty() {
        format!("Question {}", at + 1)
    } else {
        question.header.clone()
    }
}

/// "needs a whole number", "needs at least 3".
fn problem_words(problem: &FieldProblem) -> String {
    let plural = |n: u32, one: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {one}s")
        }
    };
    match problem {
        FieldProblem::Required => "is required".to_owned(),
        FieldProblem::NotANumber => "needs a number".to_owned(),
        FieldProblem::NotWholeNumber => "needs a whole number".to_owned(),
        FieldProblem::BelowMinimum { minimum } => format!("needs at least {minimum}"),
        FieldProblem::AboveMaximum { maximum } => format!("needs at most {maximum}"),
        FieldProblem::TooShort { min_length } => {
            format!("needs at least {}", plural(*min_length, "character"))
        }
        FieldProblem::TooLong { max_length } => {
            format!("takes at most {}", plural(*max_length, "character"))
        }
        FieldProblem::TooFew { min_items } => format!("needs at least {min_items} picked"),
        FieldProblem::TooMany { max_items } => format!("takes at most {max_items} picked"),
    }
}

pub(crate) fn refusal_words(refusal: &ui_state::Refusal) -> String {
    if let Some(detail) = &refusal.detail {
        return detail.clone();
    }
    match refusal.reason {
        ui_state::RefusalReason::Exited => "it had exited",
        ui_state::RefusalReason::AgentClosed => "it was settled",
        ui_state::RefusalReason::Exiting => "it was exiting",
        ui_state::RefusalReason::Draining => "its device is shutting down",
        ui_state::RefusalReason::HostUnreachable => "its device is away",
        ui_state::RefusalReason::Unsupported => "this agent can’t take it",
        ui_state::RefusalReason::ClosedAsk => "the ask had already closed",
        ui_state::RefusalReason::NotQueued => "it was no longer queued",
        ui_state::RefusalReason::TooLong => "it is longer than the agent takes",
        ui_state::RefusalReason::Unspecified => "it was refused",
    }
    .to_owned()
}

/// An agent's words as markdown wrapped at `width`, its plain words in
/// `ink`; code, emphasis and links keep their own styles.
fn words_rows(source: &str, width: usize, ink: Style, theme: Theme) -> Vec<Vec<Span<'static>>> {
    let body = theme.text();
    let mut rows: Vec<Vec<Span<'static>>> = crate::markdown::markdown_rows(source, width, theme)
        .into_iter()
        .map(|spans| {
            spans
                .into_iter()
                .map(|span| match span.style == body {
                    true => Span::styled(span.content, ink),
                    false => span,
                })
                .collect()
        })
        .collect();
    if rows.is_empty() {
        rows.push(Vec::new());
    }
    rows
}

/// An agent's words on one line, as [`words_rows`] draws them.
fn words_line(source: &str, ink: Style, theme: Theme) -> Vec<Span<'static>> {
    words_rows(source, 4_096, ink, theme).swap_remove(0)
}

/// Pushes spans onto `line`, clipped at `width`.
fn push_spans(line: &mut Line<'static>, spans: Vec<Span<'static>>, width: usize) {
    for span in spans {
        push(line, span.content, span.style, width);
    }
}
