//! Reporting a problem: the screen as it froze, with what is wrong on it
//! marked and said, and how sending it went.

use app_core::reports::{MarkLine, OpenReport, Records, ReportStanding, ReportView};
use app_core::{FieldId, Offer as Offered};
use gui::el::{El, Offer, column, hosted, layers, maybe, nothing, row, words};
use gui::geom::size;
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::look::{MEDIUM, SEMIBOLD};
use ui_parts::marking::{Marks, badge, extent, marked};
use ui_parts::said::offer;
use ui_parts::{middle, notices};

use crate::FromApp;
use crate::controls::{Tone, button, buttons, cross, panel};
use crate::does::Do;
use crate::fields::{Written, number};
use crate::look::*;
use crate::rows::*;

/// The fields of the report being written.
pub fn written(report: &ReportView) -> Vec<Written> {
    let ReportView::Open(open) = report else {
        return Vec::new();
    };
    if open.question.is_some() || matches!(open.standing, ReportStanding::Sent { .. }) {
        return Vec::new();
    }
    let one = |field: FieldId, given: &app_core::kit::Given, hint: &str| Written {
        number: number(&field),
        field,
        given: given.clone(),
        hint: hint.to_owned(),
        secret: false,
        number_wanted: false,
    };
    let note = one(FieldId::ReportNote, &open.note, "What went wrong?");
    let marks = open.marks.iter().map(|mark| {
        one(
            FieldId::ReportMark(mark.id),
            &mark.note,
            "What is wrong here?",
        )
    });
    std::iter::once(note).chain(marks).collect()
}

/// The offer to report what a screenshot was just taken of, which stands over
/// whatever is on screen.
pub fn offered(take: &Offered, no: &Offered, app: &FromApp) -> El<Do> {
    let look = app.look;
    let [top, right, _, left] = app.around.clear();
    let what = row([
        button(look, "Report a Problem", Tone::Beside, offer(take)).grow(),
        cross(look, "Not Now", offer(no)),
    ])
    .gap(10.0)
    .pad(10.0);
    column([panel(look, [what])]).pads([top + 8.0, right + FLOATS_IN, 0.0, left + FLOATS_IN])
}

pub fn report(open: &OpenReport, app: &FromApp) -> El<Do> {
    if let ReportStanding::Sent { reference } = &open.standing {
        return sent(reference, app);
    }
    let look = app.look;
    if let Some(question) = &open.question {
        let content = vec![
            words(span("Throw away this report?", look.title, INK)).role(Role::Heading),
            words(span("What you wrote isn’t sent.", look.body, MUTED)),
        ];
        let foot = vec![buttons(
            look,
            vec![
                button(look, "Keep Writing", Tone::Beside, offer(&question.no)),
                button(look, "Throw Away", Tone::Undoes, offer(&question.yes)),
            ],
        )];
        return asking(app, "throw away", content, foot);
    }
    let quiet = |said: String, ink| words(span(said, look.caption, ink));
    let mut content = vec![screen(open, app)];
    content.push(words(span(
        "Drag a box around anything wrong. Each box takes a note.",
        look.caption,
        MUTED,
    )));
    let marks = open.marks.iter().enumerate();
    content.extend(marks.map(|(at, mark)| noted(look, at + 1, mark)));

    let records = match open.records {
        Records::OnTheirWay => {
            "Includes this screen and amux’s own logs (gathering…), never your conversations."
        }
        Records::Here => "Includes this screen and amux’s own logs, never your conversations.",
        Records::Missing => "Includes this screen only: amux’s logs couldn’t be gathered.",
    };
    let failed = match &open.standing {
        ReportStanding::NotSent(why) => Some(format!("Not sent: {}", notices::not_taken(why))),
        _ => None,
    };
    let send = match open.standing == ReportStanding::Sending {
        true => waiting(look, "Sending"),
        false => {
            let said = match failed {
                Some(_) => "Retry",
                None => "Send Report",
            };
            button(look, said, Tone::First, offer(&open.send))
        }
    };
    let foot = vec![
        field_box(look, &FieldId::ReportNote, "What went wrong?", (2.0, 3.0)),
        maybe(failed, |failed| quiet(failed, REMOVED)),
        quiet(records.to_owned(), FAINT),
        send,
    ];
    asking(app, "report", content, foot)
}

/// A field in a box of its own, so many lines tall at least and at most.
fn field_box(look: &Look, field: &FieldId, name: &str, (least, most): (f32, f32)) -> El<Do> {
    let typed = hosted(number(field))
        .least(0.0, look.grown(22.0) * least)
        .most_height(look.grown(22.0) * most)
        .name(name);
    column([typed])
        .pad_xy(12.0, 10.0)
        .border(1.0, LINE)
        .round(CONTROL)
}

fn marks_of(look: &Look) -> Marks {
    Marks {
        accent: ACCENT,
        number: look.caption.weight(SEMIBOLD),
        on_accent: ON_ACCENT,
        line: LINE,
        round: CONTROL,
    }
}

/// The frozen screen, as large as leaves the note in sight.
fn screen(open: &OpenReport, app: &FromApp) -> El<Do> {
    let look = app.look;
    let around = app.around;
    let [width, height] = [around.width, around.height].map(|it| it as f32 / around.scale);
    let [top, right, bottom, left] = around.clear();
    let frame = extent(&open.size);
    let tall = height - top - bottom;
    // The note, the words round it and the button stand under the picture, and
    // a sheet is shorter than the screen. Where the text is large enough that
    // they scroll along with it, there is nothing to leave room for.
    let tall = match look.stacks() {
        true => tall * 0.6,
        false => tall - look.grown(400.0),
    };
    let room = size(width - left - right - 2.0 * MARGIN, tall.max(160.0));
    let scale = (room.width / frame.width).min(room.height / frame.height);
    let shown: El<Do> = match app.drawn.frozen() {
        Some(pixels) => marked(open, pixels, scale, &marks_of(look)),
        None => unpictured(look, frame.width * scale, frame.height * scale),
    };
    layers([shown.side(gui::el::Align::Middle)])
}

fn unpictured(look: &Look, wide: f32, tall: f32) -> El<Do> {
    let said = centred("The screen could not be photographed.", look.detail, MUTED);
    middle(column([said]).width((wide - 2.0 * MARGIN).max(0.0)))
        .size(wide, tall)
        .border(look.hair, LINE)
        .round(CONTROL)
}

/// What is wrong in one box, and whether it is seen at all.
fn noted(look: &Look, at: usize, mark: &MarkLine) -> El<Do> {
    let id = mark.id;
    let name = format!("What is wrong in box {at}?");
    let field = field_box(look, &FieldId::ReportMark(id), &name, (1.0, 3.0));
    let hide = match offer(&mark.hide) {
        Offer::Hidden => nothing(),
        does => {
            let (said, called) = match mark.hidden {
                true => ("Show", format!("Show Box {at}")),
                false => ("Hide", format!("Black out Box {at}")),
            };
            link(said, look.detail.weight(MEDIUM))
                .name(called)
                .press(does)
        }
    };
    let number: El<Do> = badge(at, &marks_of(look));
    row([
        number,
        field.grow(),
        hide,
        cross(look, &format!("Remove Box {at}"), offer(&mark.remove)),
    ])
    .gap(10.0)
    .id(("mark", id))
}

fn sent(reference: &str, app: &FromApp) -> El<Do> {
    let look = app.look;
    let copy = button(
        look,
        "Copy Reference",
        Tone::Beside,
        Offer::Ready(Do::Copy(reference.to_owned())),
    );
    let content = vec![
        words(span("Report sent", look.title, INK)).role(Role::Heading),
        words(span(
            format!("Quote {reference} if you write to us about it."),
            look.body,
            MUTED,
        )),
        // As wide as its words, not the page.
        row([copy.stiff()]),
    ];
    asking(app, "sent", content, Vec::new())
}
