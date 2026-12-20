//! Reporting a problem: the screen frozen as it was at the key, rectangles
//! dragged over it with the mouse, a note on each and one overall. The
//! core holds all of it and sends it; the terminal keeps the frozen cells
//! to draw under it, a drag under way, and which note the keys write.

use app_core::reports::{Area, OpenReport, Records, ReportStanding, ReportView, ReportsAct};
use app_core::{Act, FieldId, Offer};
use app_term::TermIntent;
use ratatui::Frame as Paint;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::widgets::Clear;

use super::doc::{Doc, MARGIN};
use super::words::not_taken;
use super::{Fields, Spot};
use crate::report::{highlight, spanned};

#[derive(Debug, Default)]
pub(crate) struct ReportFace {
    /// The screen as it was drawn when the report was asked for.
    pub(super) frozen: Option<Buffer>,
    /// Where a drag started, and where it is now.
    pub(super) drag: Option<(Position, Position)>,
    /// The mark whose note the keys write; none, the report's own.
    pub(super) marking: Option<u32>,
    /// A mark was just drawn: its note takes the keys once it is there.
    pub(super) drawn: bool,
    /// Frozen, and the report not yet begun.
    pub(super) beginning: bool,
}

impl ReportFace {
    /// Keeps up with the report as the core has it.
    pub(super) fn level(&mut self, view: Option<&ReportView>) {
        if view.is_some() {
            self.beginning = false;
        }
        let Some(ReportView::Open(report)) = view else {
            if view.is_none() && !self.beginning {
                *self = Self::default();
            }
            return;
        };
        if self.drawn {
            self.drawn = false;
            self.marking = report.marks.iter().map(|mark| mark.id).max();
        }
        if let Some(id) = self.marking
            && !report.marks.iter().any(|mark| mark.id == id)
        {
            self.marking = None;
        }
    }

    /// The field the keys write in.
    pub(super) fn field(&self) -> FieldId {
        match self.marking {
            Some(id) => FieldId::ReportMark(id),
            None => FieldId::ReportNote,
        }
    }

    /// A drag with the left button marks a rectangle; letting it go asks
    /// for its note. A click with no drag marks the cell under it.
    pub(super) fn press(&mut self, at: Position) {
        self.drag = Some((at, at));
    }

    pub(super) fn drag(&mut self, at: Position) {
        if let Some((_, now)) = &mut self.drag {
            *now = at;
        }
    }

    pub(super) fn let_go(&mut self, at: Position) -> Option<Act> {
        let (from, _) = self.drag.take()?;
        let area = spanned(from, at);
        self.drawn = true;
        Some(Act::Reports(ReportsAct::Mark(Area {
            x: f64::from(area.x),
            y: f64::from(area.y),
            width: f64::from(area.width),
            height: f64::from(area.height),
        })))
    }
}

fn cells(area: &Area) -> Rect {
    let whole = |at: f64| at.max(0.0).round() as u16;
    Rect::new(
        whole(area.x),
        whole(area.y),
        whole(area.width),
        whole(area.height),
    )
}

/// The frozen frame, the marks over it, and the panel at the foot of
/// `area`.
pub(super) fn draw(
    face: &ReportFace,
    view: &ReportView,
    fields: &Fields<'_>,
    paint: &mut Paint<'_>,
    area: Rect,
    theme: crate::theme::Theme,
) -> Vec<Spot> {
    if let Some(frozen) = &face.frozen {
        let buffer = paint.buffer_mut();
        let shared = area.intersection(frozen.area);
        for y in shared.top()..shared.bottom() {
            for x in shared.left()..shared.right() {
                buffer[(x, y)] = frozen[(x, y)].clone();
            }
        }
    }
    let width = usize::from(area.width);
    let mut doc = Doc::new(width, theme);
    match view {
        ReportView::Offered { take, no } => {
            doc.blank();
            doc.line()
                .put("Report a problem with this screen? ", theme.text())
                .offer("report", take)
                .offer("no", no)
                .asks();
        }
        ReportView::Open(report) => {
            let buffer = paint.buffer_mut();
            let drawn = report
                .marks
                .iter()
                .map(|mark| cells(&mark.area))
                .chain(face.drag.map(|(from, to)| spanned(from, to)));
            for mark in drawn {
                highlight(buffer, mark.intersection(area));
            }
            open(&mut doc, face, report, fields);
        }
    }
    let height = u16::try_from(doc.lines.len())
        .unwrap_or(u16::MAX)
        .min(area.height);
    let panel = Rect::new(area.x, area.bottom() - height, area.width, height);
    paint.render_widget(Clear, panel);
    doc.paint(paint, panel, 0)
}

fn open(doc: &mut Doc, face: &ReportFace, report: &OpenReport, fields: &Fields<'_>) {
    let theme = doc.theme;
    let width = doc.width;
    doc.line().put("Report a problem ", theme.emphasis());
    let marks = match report.marks.len() {
        0 => "drag over anything wrong to mark it".to_owned(),
        1 => "1 mark".to_owned(),
        n => format!("{n} marks"),
    };
    doc.put(format!("· {marks} "), theme.faint());
    let fill = width.saturating_sub(doc.at() + MARGIN);
    doc.put("─".repeat(fill), theme.hairline());
    doc.blank();
    let enter = report.send.ready().map(|act| TermIntent::Act(act.clone()));
    match face
        .marking
        .and_then(|id| report.marks.iter().position(|mark| mark.id == id))
    {
        Some(at) => {
            let mark = &report.marks[at];
            doc.line().put(
                format!("Mark {}: what is wrong here?", at + 1),
                theme.muted(),
            );
            doc.line();
            fields.put(doc, FieldId::ReportMark(mark.id), "", None);
            doc.line();
            let hidden = match mark.hidden {
                true => "show it again",
                false => "black it out",
            };
            doc.offer(hidden, &mark.hide)
                .offer("remove the mark", &mark.remove);
        }
        None => {
            doc.line().put("What went wrong?", theme.muted());
            doc.line();
            fields.put(doc, FieldId::ReportNote, "", enter);
        }
    }
    doc.blank();
    if report.of_another.is_some() {
        doc.para(
            "This goes as the account that was in front when the screen froze.",
            MARGIN,
            theme.faint(),
        );
    }
    let records = match report.records {
        Records::OnTheirWay => "This device's records are being gathered to go with it.",
        Records::Here => "This device's records go with it.",
        Records::Missing => {
            "Only the screen goes with it: this device's records could not be gathered."
        }
    };
    doc.para(records, MARGIN, theme.faint());
    match &report.standing {
        ReportStanding::Writing => {}
        ReportStanding::Sending => {
            doc.para("Sending…", MARGIN, theme.muted());
        }
        ReportStanding::NotSent(why) => {
            let words = format!("Not sent: {}. A copy is on this device.", not_taken(why));
            doc.para(&words, MARGIN, theme.warning());
        }
        ReportStanding::Sent { reference } => {
            let words = format!("Sent, as {reference}. Thank you.");
            doc.para(&words, MARGIN, theme.ok());
        }
    }
    if let Some(question) = &report.question {
        doc.line()
            .put("Throw away what you wrote? ", theme.text())
            .offer("throw away", &question.yes)
            .offer("go on writing", &question.no)
            .asks();
        doc.line()
            .put("y/enter throw away   n/esc go on writing", theme.muted());
        return;
    }
    doc.blank();
    doc.line();
    match face.marking {
        Some(_) => {
            doc.put("enter keep the note   esc no note", theme.muted());
        }
        None => {
            let act = |offer: &Offer| offer.ready().cloned().map(TermIntent::Act);
            if report.send.ready().is_some() {
                doc.hint("enter", "send", act(&report.send));
            }
            if report.close.ready().is_some() {
                doc.hint("esc", "close", act(&report.close));
            }
            doc.put("drag to mark", theme.faint());
        }
    }
}
