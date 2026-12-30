//! What is pressed, switched and typed into, each made in one place so that
//! it looks and answers the same on every screen. Every one has a name, for
//! somebody who cannot see it and for whoever tests a screen.

use std::time::Duration;

use app_core::kit::{KeysTarget, KeysWanted};
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{Align, El, Offer, by_hand, column, layers, mark, maybe, nothing, row, space, words};
use gui::geom::{Size, rect, size};
use gui::text::{Span, Type, span};
use gui::window::accesskit::Role;

use crate::theme::*;
use crate::{Do, icons, middle};

/// Something typed in that the core gives the keyboard to and wants to know
/// has it: the field itself, not what is around it.
pub fn typed_in(what: El<Do>, at: KeysTarget, wanted: Option<&KeysWanted>) -> El<Do> {
    let wanted = wanted.filter(|wanted| wanted.target == at);
    let asked = wanted.map(|wanted| wanted.asked);
    what.takes_keys(asked).has_keys(Do::KeysAt(Some(at)))
}

/// How long something takes to come over the screen, and to go.
const COMES: Duration = Duration::from_millis(120);
const SWITCHES: Duration = Duration::from_millis(150);
/// How long a column takes to open, and to shut.
pub const SLIDE: Duration = Duration::from_millis(200);

/// How strongly what cannot be pressed now is drawn.
pub const UNUSABLE: f32 = 0.45;

/// The fade of what does this.
pub fn faded(does: &Offer<Do>) -> f32 {
    match does.ready() {
        Some(_) => 1.0,
        None => UNUSABLE,
    }
}

/// How a control answers the pointer.
pub trait Controls {
    /// It lights under the pointer and darkens while held. A row or a chip
    /// that cannot be pressed keeps its ink, since its words still say
    /// something.
    fn lights(self) -> Self;
    /// A button: [`Self::lights`], and faded while it cannot be pressed.
    fn pressable(self, does: Offer<Do>) -> Self;
}

impl Controls for El<Do> {
    fn lights(self) -> Self {
        self.hover(HOVER).held(PRESSED)
    }

    #[track_caller]
    fn pressable(self, does: Offer<Do>) -> Self {
        let shown = self.lights();
        let shown = match does.ready() {
            Some(_) => shown,
            None => shown.fade(UNUSABLE),
        };
        shown.press(does)
    }
}

/// How a button of words stands out from those beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Quiet,
    /// The one to press first.
    Primary,
    Accent,
    /// Takes something away.
    Destructive,
    /// The same, where it is what the sheet was opened for.
    Destroys,
}

/// Its name with its keys, and why it does nothing now.
pub fn help(name: &str, keys: &str, does: &Offer<Do>) -> String {
    let named = match keys {
        "" => name.to_owned(),
        keys => format!("{name} ({keys})"),
    };
    match does {
        Offer::Off(why) if !why.is_empty() => format!("{named} · {why}"),
        _ => named,
    }
}

/// `keys` are those that do the same, as the menu bar has them, or "".
#[track_caller]
pub fn icon_button(icon: Drawing, name: &str, keys: &str, does: Offer<Do>) -> El<Do> {
    icon_button_in(SECONDARY, 16.0, icon, name, keys, does)
}

/// The same in an ink of its own, as where what it opens is open, and with
/// the icon this large: one that fills its square looks larger than others.
#[track_caller]
pub fn icon_button_in(
    ink: Shade,
    side: f32,
    icon: Drawing,
    name: &str,
    keys: &str,
    does: Offer<Do>,
) -> El<Do> {
    middle(mark(icon, side, ink))
        .size(BUTTON, BUTTON)
        .stiff()
        .round(CONTROL)
        .name(name)
        .help(help(name, keys, &does))
        .pressable(does)
}

/// Reads again what is shown.
#[track_caller]
pub fn refresh_button(name: &str, does: Offer<Do>) -> El<Do> {
    icon_button_in(SECONDARY, 14.0, icons::REFRESH_CW, name, "", does)
}

/// Puts away what it stands on, or lets go of it.
#[track_caller]
pub fn cross_button(name: &str, does: Offer<Do>) -> El<Do> {
    icon_button_in(SECONDARY, 12.0, icons::X, name, "", does)
}

#[track_caller]
pub fn button(name: &str, tone: Tone, does: Offer<Do>) -> El<Do> {
    pill(said(name, tone, BODY).lines(1), name, tone, does)
        .height(BUTTON)
        .pad_xy(12.0, 0.0)
        .stiff()
}

/// The key that gives an answer, and whether it does so now: until then its
/// sign is faint.
#[derive(Default)]
pub struct AnswersBy {
    pub key: String,
    pub works: bool,
}

/// An answer to an agent, with the key that gives it. All that it says it
/// does can be read: it goes on below where it has not the width.
#[track_caller]
pub fn answer(name: &str, by: &AnswersBy, tone: Tone, does: Offer<Do>) -> El<Do> {
    let key = maybe(Some(&by.key).filter(|key| !key.is_empty()), |key| {
        let ink = tone.ink().faded(if by.works { 0.6 } else { 0.25 });
        words(span(key.clone(), CAPTION, ink)).lines(1).stiff()
    });
    pill(
        row([said(name, tone, BODY), key]).gap(6.0),
        name,
        tone,
        does,
    )
    .least(0.0, BUTTON)
    .pad_xy(10.0, 5.0)
}

/// Another way on than the buttons beside it: words alone, in line with what
/// is over them, that light as they are pointed at.
#[track_caller]
pub fn aside_button(name: &str, does: Offer<Do>) -> El<Do> {
    const ROOM: f32 = 7.0;
    if matches!(does, Offer::Hidden) {
        return nothing();
    }
    let said = words(span(name.to_owned(), BODY.weight(MEDIUM), SECONDARY)).lines(1);
    let said = middle(said)
        .height(BUTTON)
        .pad_xy(ROOM, 0.0)
        .round(CONTROL)
        .name(name)
        .pressable(does);
    row([said]).pads([0.0, -ROOM, 0.0, -ROOM]).stiff()
}

/// The same beside words, or in a row of a list.
#[track_caller]
pub fn small_button(name: &str, tone: Tone, does: Offer<Do>) -> El<Do> {
    pill(said(name, tone, BODY).cut_middle(), name, tone, does)
        .height(SMALL_BUTTON)
        .pad_xy(11.0, 0.0)
        .stiff()
}

impl Tone {
    fn ink(self) -> Shade {
        match self {
            Tone::Quiet => TEXT,
            Tone::Destructive => FAILURE,
            Tone::Primary => ON_PRIMARY,
            Tone::Accent | Tone::Destroys => ON_COLOR,
        }
    }
}

fn said(name: &str, tone: Tone, set: Type) -> El<Do> {
    words(span(name.to_owned(), set.weight(MEDIUM), tone.ink()))
}

#[track_caller]
fn pill(said: El<Do>, name: &str, tone: Tone, does: Offer<Do>) -> El<Do> {
    let (fill, hover) = match tone {
        Tone::Quiet | Tone::Destructive => (QUIET, QUIET_HOVER),
        Tone::Primary => (PRIMARY, PRIMARY.alpha(217, 217)),
        Tone::Accent => (ACCENT, ACCENT.alpha(217, 217)),
        Tone::Destroys => (FAILURE, FAILURE.alpha(217, 217)),
    };
    // A filled button lights and fades its own ground.
    middle(said)
        .fill(fill)
        .hover(hover)
        .round(CONTROL)
        .fade(faded(&does))
        .name(name)
        .press(does)
}

/// A choice as it stands, to press or to open a menu of others.
#[track_caller]
pub fn chip(icon: Option<Drawing>, name: &str, opens: bool) -> El<Do> {
    chip_in(icon, span(name.to_owned(), BODY, SECONDARY), opens)
}

/// What is set, at the end of a row that says what of: it opens the others.
#[track_caller]
pub fn value(set: &str) -> El<Do> {
    chip_in(None, span(set.to_owned(), BODY.weight(MEDIUM), TEXT), true)
}

#[track_caller]
fn chip_in(icon: Option<Drawing>, said: Span, opens: bool) -> El<Do> {
    row([
        maybe(icon, |icon| mark(icon, 13.0, SECONDARY)),
        words(said).lines(1),
        maybe(opens.then_some(icons::CHEVRON_DOWN), |icon| {
            mark(icon, 11.0, TERTIARY)
        }),
    ])
    .gap(5.0)
    .height(BUTTON)
    .pad_xy(8.0, 0.0)
    .lights()
    .round(CONTROL)
}

/// `name` says what it turns on, which stands beside it.
#[track_caller]
pub fn switch(name: &str, on: bool, does: Offer<Do>) -> El<Do> {
    let (track, knob) = match (on, does.ready().is_some()) {
        (true, true) => (PRIMARY, ON_PRIMARY),
        (true, false) => (PRIMARY.alpha(115, 115), ON_PRIMARY),
        (false, true) => (TEXT.alpha(41, 41), ON_COLOR),
        (false, false) => (TEXT.alpha(18, 18), ON_COLOR),
    };
    let help = help(name, "", &does);
    let knob = layers([]).fill(knob).shadow(KNOB);
    slides(on, size(34.0, 20.0), 16.0, knob)
        .fill(track)
        .name(name)
        .help(help)
        .role(Role::Switch)
        .on(on)
        .press(does)
}

/// A switch small enough to stand among chips. What is around it switches.
pub fn small_switch(on: bool) -> El<Do> {
    let (track, knob, edge) = match on {
        true => (PRIMARY, ON_PRIMARY, PRIMARY),
        false => (WELL, SECONDARY, EDGE),
    };
    slides(on, size(22.0, 13.0), 9.0, layers([]).fill(knob))
        .fill(track)
        .border(1.0, edge)
}

/// The knob of a switch at its end of the track, as wide as `side`.
fn slides(on: bool, track: Size, side: f32, knob: El<Do>) -> El<Do> {
    let edge = (track.height - side) / 2.0;
    let past = if on { track.width - side - edge } else { edge };
    let knob = knob.size(side, side).round(side / 2.0);
    row([layers([]).width(past).eases(SWITCHES), knob])
        .size(track.width, track.height)
        .stiff()
        .round(track.height / 2.0)
}

/// The cross that puts something said away.
pub fn dismiss(away: Offer<Do>) -> El<Do> {
    middle(mark(icons::X, 11.0, SECONDARY))
        .size(20.0, 20.0)
        .stiff()
        .round(4.0)
        .name("Dismiss")
        .help("Dismiss")
        .pressable(away)
}

/// One of a few choices side by side, each as wide as `each`; `name` says
/// what they are of.
#[track_caller]
pub fn segmented<'a>(
    name: &str,
    choices: impl IntoIterator<Item = (&'a str, bool, Offer<Do>)>,
    each: f32,
) -> El<Do> {
    // A line parts two choices that are both not taken.
    let mut after_plain = false;
    let choices = choices.into_iter().map(|(said, picked, does)| {
        let parted = after_plain && !picked;
        after_plain = !picked;
        let part = maybe(parted.then_some(()), |()| {
            row([column([]).size(1.0, 14.0).fill(TEXT.alpha(36, 36))])
                .cross(Align::Middle)
                .height(24.0)
        });
        let shown = layers([
            part,
            middle(words(span(said.to_owned(), BODY, TEXT)).lines(1)),
        ])
        .size(each, 24.0)
        .round(CONTROL - 2.0)
        .name(said)
        .role(Role::RadioButton)
        .on(picked);
        match picked {
            true => shown.fill(THUMB).shadow(KNOB).press(does),
            false => shown.lights().press(does),
        }
    });
    row(choices)
        .pad(2.0)
        .fill(QUIET)
        .round(CONTROL)
        .stiff()
        .role(Role::RadioGroup)
        .name(name)
}

/// A row of a list with a choice in it: the one chosen, `lit`, stands out.
#[track_caller]
pub fn listed(row: El<Do>, lit: bool) -> El<Do> {
    let row = layers([row])
        .round(CONTROL)
        .role(Role::ListBoxOption)
        .on(lit);
    match lit {
        true => row.fill(SELECTION).border(1.0, SELECTION_RING),
        false => row.lights(),
    }
}

/// A press at the foot of a list, leading to what is kept out of it.
#[track_caller]
pub fn foot_row<const N: usize>(kids: [El<Do>; N]) -> El<Do> {
    row(kids)
        .gap(6.0)
        .height(30.0)
        .pad_xy(10.0, 0.0)
        .lights()
        .round(CONTROL)
}

/// Buttons in a row, going on below where they do not all fit.
#[track_caller]
pub fn buttons(all: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    let gap = 8.0;
    let all = all.into_iter().filter(|one| !one.is_nothing());
    by_hand(all.collect::<Vec<_>>(), move |room| {
        let (mut x, mut y) = (0.0, 0.0);
        for one in 0..room.count() {
            let wide = room.natural(one).min(room.width);
            if x > 0.0 && x + wide > room.width {
                (x, y) = (0.0, y + BUTTON + gap);
            }
            room.put(one, rect(x, y, wide, BUTTON));
            x += wide + gap;
        }
        y + BUTTON
    })
}

/// A thin line between what is above and below it.
#[track_caller]
pub fn line_across() -> El<Do> {
    column([]).height(1.0).fill(LINE)
}

/// Something is under way; `name` says what.
#[track_caller]
pub fn spinner(name: &str) -> El<Do> {
    column([])
        .size(6.0, 6.0)
        .round(3.0)
        .fill(SECONDARY)
        .breathes(BREATH)
        .name(name)
}

/// In place of what is not known yet.
#[track_caller]
pub fn waiting(name: &str) -> El<Do> {
    middle(spinner(name)).grow_down()
}

/// The answer that changes nothing, to what is asked before something is
/// ended, sent or given away. It has the keyboard at first, so that a Return
/// meant for what was there before does no harm; the other answer takes one
/// only once somebody goes to it.
#[track_caller]
pub fn harmless(name: &str, does: Offer<Do>) -> El<Do> {
    button(name, Tone::Quiet, does).first()
}

/// Something asked or told over the window, with what can be answered. The
/// answers are in order, the one that goes on last.
#[track_caller]
pub fn alert(title: String, detail: String, answers: Vec<El<Do>>) -> El<Do> {
    let mut end = vec![space()];
    end.extend(answers);
    sheet(
        &title,
        column([
            words(span(title.clone(), READING.weight(SEMIBOLD), TEXT)),
            words(span(detail, BODY, SECONDARY))
                .leading(3.0)
                .pads([7.0, 0.0, 16.0, 0.0]),
            row(end).gap(8.0),
        ])
        .width(SHEET)
        .pad(20.0),
    )
}

/// Around a field to write in.
#[track_caller]
pub fn field_frame(field: El<Do>) -> El<Do> {
    layers([field])
        .fill(RAISED)
        .border(1.0, LINE)
        .focus_border(FOCUSED)
        .round(CONTROL)
}

/// What [opens](El::opens) beside what was pressed. `name` says what for, to
/// somebody who cannot see where it stands.
#[track_caller]
pub fn popover(name: &str, what: El<Do>) -> El<Do> {
    over(name, what).round(CARD_CORNER)
}

/// What [opens](El::opens) in the middle of the window.
#[track_caller]
pub fn sheet(name: &str, what: El<Do>) -> El<Do> {
    over(name, what).round(PANEL)
}

fn over(name: &str, what: El<Do>) -> El<Do> {
    layers([what])
        .fill(RAISED)
        .border(1.0, LINE)
        .clip()
        .shadow(FLOATING)
        .role(Role::Dialog)
        .name(name)
        .comes_and_goes(COMES)
}
