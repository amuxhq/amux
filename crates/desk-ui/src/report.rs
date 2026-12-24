//! A report of a problem over the window: what was wrong, the screen as it
//! was with parts of it marked, and how sending it went.

use app_core::kit::KeysTarget;
use app_core::reports::{MarkLine, OpenReport, Records, ReportStanding, ReportView, ReportsAct};
use app_core::{Act, FieldId, Offer as Offered};
use app_desk::DeskScreen;
use gui::el::{
    Align, El, Opens, column, layers, mark, maybe, nothing, row, scroll, space, words,
};
use gui::geom::size;
use gui::text::span;
use gui::window::Key;
use ui_parts::marking::{Marks, badge, extent, marked};

use crate::controls::{
    Controls, Tone, alert, button, field_frame, harmless, sheet, spinner, typed_in,
};
use crate::fields::{boxed, line_field};
use crate::forms::tick;
use crate::rail::called;
use crate::screen::FromApp;
use crate::theme::*;
use crate::words::{here, notices, offer};
use crate::{Do, icons, middle};

/// The narrowest the sheet is inside, and the widest a picture makes it.
const INSIDE: [f32; 2] = [440.0, 680.0];
/// Around the sheet, and between its parts.
const AROUND: f32 = 20.0;
const APART: f32 = 14.0;
/// The room the marks have, from before there are any: a mark made must not
/// move the picture under the pointer. It is two of them, and more scroll.
const MARKS: f32 = 2.0 * MARK + BETWEEN;
const MARK: f32 = 32.0;
const BETWEEN: f32 = 8.0;

fn marks_look() -> Marks {
    Marks {
        accent: ACCENT,
        number: CAPTION.weight(SEMIBOLD),
        on_accent: ON_COLOR,
        line: LINE,
        round: TAG,
    }
}

/// With what putting it away does.
pub fn report<'a>(
    desk: &DeskScreen,
    report: &'a ReportView,
    app: &FromApp,
) -> (&'a Offered, El<Do>) {
    match report {
        ReportView::Offered { take, no } => {
            let detail = "Send the screenshot you just took, with a note of what went wrong.";
            let answers = vec![
                button("Not Now", Tone::Quiet, offer(no)),
                button("Report…", Tone::Primary, offer(take)).key(Key::Enter),
            ];
            (
                no,
                alert("Report a problem?".to_owned(), detail.to_owned(), answers),
            )
        }
        ReportView::Open(open) => (
            &open.close,
            match &open.standing {
                ReportStanding::Sent { reference } => sent(reference, &open.close),
                _ => written(desk, open, app),
            },
        ),
    }
}

fn sent(reference: &str, close: &Offered) -> El<Do> {
    let detail = format!("Thank you. Mention {reference} if you write to us about it.");
    let done = button("Done", Tone::Primary, offer(close)).key(Key::Enter);
    alert("Report sent".to_owned(), detail, vec![done])
}

fn written(desk: &DeskScreen, open: &OpenReport, app: &FromApp) -> El<Do> {
    let around = app.around;
    let [width, height] = [around.width, around.height].map(|it| it as f32 / around.scale);
    let window = size(width, height);
    let wanted = desk.pages.keys.as_ref();
    let note = line_field(("report", open.note.field()), &open.note, BODY, |edit| {
        Act::Reports(ReportsAct::NoteTyped(edit))
    })
    .placeholder("What went wrong?")
    .lines(2, 6)
    .on(Key::Enter, offer(&open.send).ready().cloned())
    .el([])
    .name("What went wrong?");
    let note = typed_in(note, KeysTarget::Field(FieldId::ReportNote), wanted);
    let note = field_frame(layers([note]).pad_xy(10.0, 8.0));

    // As large as leaves what else is on the sheet in sight.
    let frame = extent(&open.size);
    let most = size(
        INSIDE[1].min(window.width - 4.0 * AROUND),
        (window.height * 0.5).min(window.height - 385.0).max(160.0),
    );
    let scale = (most.width / frame.width).min(most.height / frame.height);
    let drawn = size(frame.width * scale, frame.height * scale);
    let inset = |parts: Vec<El<Do>>| column(parts).gap(APART).pad_xy(AROUND, 0.0);
    let screen = maybe(app.frozen, |pixels| {
        let shown = marked(open, pixels, scale, &marks_look()).side(Align::Middle);
        scroll("report", inset(vec![shown])).fades(CARD)
    });
    let marks = maybe(app.frozen, |_| {
        let hint = "Drag across what is wrong to mark it. A mark can also black out what is \
                    in it.";
        let rows = open.marks.iter().enumerate();
        let rows = rows.map(|(at, it)| mark_row(at + 1, it, desk));
        let shown = match open.marks.is_empty() {
            true => words(span(hint, SMALL, SECONDARY)),
            false => column(rows).gap(BETWEEN),
        };
        layers([scroll("marks", inset(vec![shown])).fades(CARD)]).height(MARKS)
    });
    let whose = desk.pages.accounts.as_ref().zip(open.of_another.as_ref());
    let whose = whose.and_then(|(all, of)| all.accounts.iter().find(|it| it.profile == *of));
    let quiet = |said: String| words(span(said, SMALL, SECONDARY));
    let device = here(around.command);
    let records = quiet(match open.records {
        Records::OnTheirWay => {
            format!("amux’s records of {device} are being gathered to go with it.")
        }
        Records::Here => format!(
            "amux’s records of {device} go with it. Never your chats, code, or file names, but \
             for what the picture shows."
        ),
        Records::Missing => {
            "Only the picture goes with it: amux’s records couldn’t be gathered.".to_owned()
        }
    });
    let standing = match &open.standing {
        ReportStanding::NotSent(why) => {
            let why = notices::not_taken(why);
            column([
                words(span(format!("It wasn’t sent: {why}"), BODY, FAILURE)),
                quiet(format!("A copy is kept on {device}.")),
            ])
            .gap(4.0)
            .selects()
        }
        ReportStanding::Writing | ReportStanding::Sending | ReportStanding::Sent { .. } => {
            nothing()
        }
    };
    let sending = open.standing == ReportStanding::Sending;
    let whose = maybe(whose, |it| quiet(format!("It goes as {}.", called(it))));
    let title = "Report a problem";
    let foot = row([
        maybe(sending.then_some("Sending…"), |said| {
            row([spinner(""), words(span(said, BODY, SECONDARY)).lines(1)]).gap(8.0)
        }),
        space(),
        button("Cancel", Tone::Quiet, offer(&open.close)),
        button("Send", Tone::Primary, offer(&open.send)),
    ])
    .gap(8.0);
    let shown = sheet(
        title,
        column([
            inset(vec![
                words(span(title, READING.weight(SEMIBOLD), TEXT)),
                note,
            ]),
            screen,
            marks,
            // What goes with it, and that it did not go, stay in sight.
            inset(vec![records, whose, standing, foot]),
        ])
        .gap(APART)
        .pad_xy(0.0, AROUND)
        .most_height(window.height - 2.0 * AROUND)
        .width(drawn.width.max(INSIDE[0].min(most.width)) + 2.0 * AROUND),
    );
    let Some(question) = &open.question else {
        return shown;
    };
    let answers = vec![
        harmless("Keep Writing", offer(&question.no)),
        button("Throw Away", Tone::Destroys, offer(&question.yes)),
    ];
    let asks = alert(
        "Throw away this report?".to_owned(),
        "What you wrote isn’t sent.".to_owned(),
        answers,
    );
    shown.opens(Opens::Middle, offer(&question.no).ready().cloned(), asks)
}

/// What is wrong in a part of the screen, and whether it is seen at all.
fn mark_row(number: usize, it: &MarkLine, desk: &DeskScreen) -> El<Do> {
    let id = it.id;
    let name = format!("What’s wrong at {number}?");
    let field = line_field(("mark", id, it.note.field()), &it.note, BODY, move |edit| {
        Act::Reports(ReportsAct::MarkTyped { mark: id, edit })
    })
    .placeholder("What’s wrong here?");
    let at = KeysTarget::Field(FieldId::ReportMark(id));
    let away = middle(mark(icons::X, 12.0, TERTIARY))
        .size(20.0, 20.0)
        .round(TAG)
        .name(format!("Remove mark {number}"))
        .help("Remove")
        .pressable(offer(&it.remove));
    row([
        badge(number, &marks_look()),
        boxed(field, &name, at, desk.pages.keys.as_ref()).grow(),
        tick("Black out", "", it.hidden, offer(&it.hide)).stiff(),
        away.stiff(),
    ])
    .gap(10.0)
    .height(MARK)
    .id(("mark", id))
}
