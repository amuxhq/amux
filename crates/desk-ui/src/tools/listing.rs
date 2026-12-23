//! A row of a list of files: a folder, a file, a definition in one, or
//! something a search found.

use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{
    Align, El, Item, Offer, column, layers, mark, maybe, nothing, rich, row, space, words,
};
use gui::text::{Span, Type, span};
use gui::window::{Key, Modifiers};
use ui_format::FoundRun;

use super::counts;
use crate::controls::{Controls, spinner};
use crate::theme::*;
use crate::{Do, icons, middle};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Shape {
    /// The name of what is under it.
    Heading,
    #[default]
    Row,
    /// In the file above it.
    Definition,
    /// A name with where it is under it.
    Found,
    /// A file, over the lines found in it.
    Group,
    /// A line of text with its number.
    Text,
    /// Words about the list itself.
    Note,
}

/// Opens what is under a row, or shuts it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Twist {
    pub open: bool,
    /// By itself, where pressing the row does something else.
    pub does: Option<Do>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Row {
    pub shape: Shape,
    pub depth: usize,
    pub twist: Option<Twist>,
    pub icon: Option<Drawing>,
    /// Before the name: what kind of definition it is.
    pub word: String,
    pub name: Vec<FoundRun>,
    pub place: Vec<FoundRun>,
    pub number: String,
    pub changed: (u32, u32),
    pub comments: u32,
    /// Something under it changed.
    pub dot: bool,
    /// And so done with.
    pub read: bool,
    /// Git ignores it.
    pub quiet: bool,
    /// Deleted.
    pub gone: bool,
    /// Where the reader is.
    pub strong: bool,
    pub lit: bool,
    pub busy: bool,
    /// What a button at its end does, under the pointer.
    pub end: Option<(&'static str, Do)>,
    pub press: Option<Do>,
    /// The same with the key for shortcuts held.
    pub aside: Option<Do>,
    pub menu: Vec<Item<Do>>,
    /// What it is, aloud, and under the pointer where that is no more.
    pub said: String,
    /// Under the pointer.
    pub path: String,
}

const START: f32 = 14.0;
const STEP: f32 = 14.0;

pub(super) fn plain(text: &str) -> Vec<FoundRun> {
    vec![FoundRun {
        text: text.to_owned(),
        lit: false,
    }]
}

impl Row {
    pub fn heading(said: &str) -> Self {
        Self::says(Shape::Heading, said)
    }

    pub fn note(said: &str) -> Self {
        Self::says(Shape::Note, said)
    }

    fn says(shape: Shape, said: &str) -> Self {
        Self {
            shape,
            name: plain(said),
            ..Self::default()
        }
    }

    pub fn el(&self) -> El<Do> {
        let inner = match self.shape {
            Shape::Heading => {
                return row([
                    set(&self.name, CAPTION.weight(MEDIUM), TERTIARY, false).cut_start(),
                    space(),
                    self.numbered(),
                ])
                .gap(8.0)
                .height(28.0)
                .pads([8.0, START, 0.0, START]);
            }
            Shape::Note => {
                let start = START + self.depth as f32 * STEP;
                let busy = maybe(self.busy.then_some("Reading"), |name| {
                    middle(spinner(name)).size(12.0, 12.0).stiff()
                });
                let deep = self.depth > 0 && !self.busy;
                let note = row([busy, set(&self.name, SMALL, TERTIARY, false)])
                    .gap(8.0)
                    .height(28.0)
                    .pads([0.0, START, 0.0, start + if deep { 20.0 } else { 0.0 }]);
                return match &self.press {
                    Some(does) => note.hover_ink(TEXT).press(Offer::Ready(does.clone())),
                    None => note,
                };
            }
            Shape::Row | Shape::Definition => self.named(),
            Shape::Found => self.found(),
            Shape::Group => row([
                set(&self.name, BODY, TEXT, false).stiff(),
                set(&self.place, CAPTION, TERTIARY, false).cut_start(),
                space(),
                self.numbered(),
            ])
            .gap(7.0)
            .height(24.0),
            Shape::Text => row([
                layers([words(span(self.number.clone(), SMALL_CODE, TERTIARY))
                    .lines(1)
                    .side(Align::End)])
                .least(30.0, 0.0)
                .stiff(),
                set(&self.name, SMALL_CODE, SECONDARY, false).grow(),
            ])
            .gap(10.0)
            .height(22.0),
        };
        // The pill of a row stands in from the list's sides, and the whole
        // width takes the press.
        let pill = layers([inner])
            .pads([0.0, START - 8.0, 0.0, START - 8.0])
            .round(TAG);
        let pill = match self.lit {
            true => pill.fill(CHIP),
            false => pill.lights(),
        };
        let does = self.press.clone().map_or(Offer::Hidden, Offer::Ready);
        let mut pill = pill
            .on(self.lit)
            .name(self.said.clone())
            .help(match self.path.as_str() {
                "" => self.said.clone(),
                path => path.to_owned(),
            })
            .hover_group();
        if self.press.is_some() {
            pill = pill.press(does);
        }
        if let Some(aside) = &self.aside {
            pill = pill.press_aside(aside.clone());
        }
        if let Some(twist) = &self.twist
            && let Some(does) = twist.does.clone().or_else(|| self.press.clone())
        {
            let (open, plain) = (twist.open, Modifiers::default());
            pill = pill.keys(move |press| {
                let turns = match press.key {
                    Key::Left => open,
                    Key::Right => !open,
                    _ => false,
                };
                (turns && press.modifiers == plain).then(|| does.clone())
            });
        }
        if !self.menu.is_empty() {
            pill = pill.second_menu(self.menu.clone());
        }
        column([pill]).pad_xy(8.0, 1.0)
    }

    fn numbered(&self) -> El<Do> {
        match &*self.number {
            "" => nothing(),
            number => words(span(number.to_owned(), CAPTION.even_digits(), TERTIARY))
                .lines(1)
                .stiff(),
        }
    }

    fn named(&self) -> El<Do> {
        let definition = self.shape == Shape::Definition;
        let chevron = |open: bool| {
            let icon = match open {
                true => icons::CHEVRON_DOWN,
                false => icons::CHEVRON_RIGHT,
            };
            mark(icon, 11.0, TERTIARY)
        };
        let twist = match &self.twist {
            None => row([]),
            Some(Twist { open, does: None }) => row([chevron(*open)]),
            Some(Twist {
                open,
                does: Some(does),
            }) => row([chevron(*open)])
                .hover_ink(TEXT)
                .height(24.0)
                .name(match open {
                    true => format!("Fold {}", self.said),
                    false => format!("Open {}", self.said),
                })
                .press(Offer::Ready(does.clone())),
        };
        let twist = twist.width(if definition { 18.0 } else { 17.0 }).stiff();
        let ink = match () {
            () if self.read || self.quiet || self.gone && !self.lit => TERTIARY,
            () if definition && !self.strong => SECONDARY,
            () => TEXT,
        };
        let face = if definition { SMALL } else { BODY };
        let weight = if self.strong { MEDIUM } else { REGULAR };
        row([
            twist,
            maybe(self.icon, |icon| {
                row([mark(icon, 14.0, TERTIARY)]).width(20.0).stiff()
            }),
            match &*self.word {
                "" => nothing(),
                word => words(span(word.to_owned(), SMALL, TERTIARY))
                    .lines(1)
                    .pads([0.0, 5.0, 0.0, 0.0])
                    .stiff(),
            },
            set(&self.name, face.weight(weight), ink, self.gone)
                .cut_middle()
                .grow(),
            self.ends(),
        ])
        .height(if definition { 22.0 } else { 24.0 })
        .pads([0.0, 0.0, 0.0, self.depth as f32 * STEP])
    }

    fn found(&self) -> El<Do> {
        let mut name = self.name.clone();
        if !self.word.is_empty() {
            name.insert(
                0,
                FoundRun {
                    text: format!("{} ", self.word),
                    lit: false,
                },
            );
        }
        // At the top there is nowhere to name under it.
        let placed = self.place.iter().any(|run| !run.text.is_empty());
        let icon = maybe(self.icon, |icon| mark(icon, 14.0, TERTIARY).stiff());
        row([
            icon,
            column([
                set(&name, BODY, TEXT, self.gone).cut_middle(),
                match placed {
                    true => set(&self.place, CAPTION, TERTIARY, false),
                    false => nothing(),
                },
            ])
            .gap(1.0)
            .grow(),
            self.ends(),
        ])
        .gap(8.0)
        .height(40.0)
    }

    /// What stands at the row's end.
    fn ends(&self) -> El<Do> {
        let (added, removed) = self.changed;
        let said = row([
            maybe((self.comments > 0).then_some(self.comments), |count| {
                row([
                    mark(icons::MESSAGE_SQUARE_TEXT, 12.0, ACCENT),
                    words(span(count.to_string(), CAPTION.even_digits(), ACCENT)).lines(1),
                ])
                .gap(3.0)
            }),
            maybe(self.dot.then_some(5.0), |side| {
                column([]).size(side, side).round(side / 2.0).fill(TERTIARY)
            }),
            match self.read {
                true => mark(icons::CHECK, 13.0, TERTIARY),
                false => counts(added, removed, CAPTION),
            },
        ])
        .gap(6.0)
        .pads([0.0, 0.0, 0.0, 4.0])
        .stiff();
        let Some((name, does)) = &self.end else {
            return said;
        };
        let does = middle(words(span(*name, CAPTION.weight(MEDIUM), TEXT)).lines(1))
            .height(20.0)
            .pad_xy(8.0, 0.0)
            .stiff()
            .fill(CARD)
            .border(1.0, RULE)
            .round(TAG)
            .on_hover()
            .name(*name)
            .press(Offer::Ready(does.clone()));
        row([said.off_hover(), does]).stiff()
    }
}

/// Words, those that were searched for standing out.
pub(super) fn set(runs: &[FoundRun], face: Type, ink: Shade, struck: bool) -> El<Do> {
    let spans = runs.iter().map(|run| -> Span {
        let said = match run.lit {
            true => span(run.text.clone(), face.weight(SEMIBOLD), ACCENT),
            false => span(run.text.clone(), face, ink),
        };
        if struck { said.through(ink) } else { said }
    });
    rich(spans).lines(1)
}
