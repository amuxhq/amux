//! Telling the people who make amux that something is wrong: the screen as
//! it was when the person asked, what they mark on it and write about it,
//! and what the device's own records hold.
//!
//! What was frozen stays until it is sent or put away. It goes as the
//! profile that was in front when the screen was frozen, whichever is in
//! front by then.

use serde_json::{Value, json};
use wire::{ByteKey, DumpFile, DumpResponse, SubmitReportResponse};

use crate::kit::{Cx, Edit, Effect, Failure, Field, Given, Ms, Outcome, ProfileId};
use crate::{Act, NotTaken, Offer, Why};

/// How long after Send the device's records are waited for. The report goes
/// without them then, and says so.
const GATHER_WITHIN_MS: Ms = 30_000;

/// What a person does to it. What is on screen is frozen by the platform as
/// they ask, so it is in the act.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ReportsAct {
    /// They took a screenshot: a report of it is offered.
    Offer(Frozen),
    /// They asked to report a problem.
    Begin(Frozen),
    TakeOffer,
    NoteTyped(Edit),
    /// Drew round something wrong.
    Mark(Area),
    MarkTyped {
        mark: u32,
        edit: Edit,
    },
    /// Black out what a mark is round, or show it again.
    Hide {
        mark: u32,
        hidden: bool,
    },
    Unmark(u32),
    Send,
    /// Turn the offer down, or put the report away.
    Close,
    /// Yes, with what was written.
    ThrowAway,
    /// No, go on writing.
    GoOn,
    /// Write this device's records to a file to share.
    Export,
}

/// The screen as it was.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Frozen {
    pub size: FrameSize,
    /// The files that hold it, by the platform's own numbers.
    pub pictures: Vec<Picture>,
    /// Where the person was and what was wrong with the app itself, for the
    /// people who read it.
    pub detail: Option<String>,
    /// This build, as a report names it, and the commit it was made of where
    /// the app knows.
    pub build: String,
    pub git_sha: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FrameSize {
    Cells { width: u32, height: u32 },
    Points { width: f64, height: f64, scale: u32 },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Picture {
    /// What the report calls it, such as `frame.png`.
    pub name: String,
    pub source: u64,
}

/// A rectangle in the frame's own unit.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The report on screen.
#[expect(clippy::large_enum_variant, reason = "made, carried and drawn once")]
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ReportView {
    Offered { take: Offer, no: Offer },
    Open(OpenReport),
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct OpenReport {
    /// The screen as it froze, which the marks are drawn on: its size, in
    /// the unit of their areas, and the pictures the platform holds of it.
    pub size: FrameSize,
    pub pictures: Vec<Picture>,
    pub note: Given,
    pub marks: Vec<MarkLine>,
    /// Whose it is, where another profile has come in front since.
    pub of_another: Option<ByteKey>,
    /// Whether the device's records go with it, as far as is known.
    pub records: Records,
    pub standing: ReportStanding,
    pub send: Offer,
    pub close: Offer,
    /// Closing would throw away what was written.
    pub question: Option<ThrowAwayQuestion>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MarkLine {
    pub id: u32,
    pub area: Area,
    pub note: Given,
    pub hidden: bool,
    pub hide: Offer,
    pub remove: Offer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Records {
    OnTheirWay,
    Here,
    /// The report carries only the screen.
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ReportStanding {
    Writing,
    Sending,
    /// A copy is on the device, and everything written is still here.
    NotSent(NotTaken),
    /// What to call it when asking about it later.
    Sent {
        reference: String,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ThrowAwayQuestion {
    pub yes: Offer,
    pub no: Offer,
}

/// Writing the device's records to a file.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExportView {
    pub export: Offer,
    pub failed: Option<NotTaken>,
}

#[derive(Debug, Default)]
pub struct Reports {
    report: Option<Report>,
    /// Marks ever drawn, so each has a number of its own.
    marked: u32,
    exporting: Option<Outcome<DumpResponse>>,
    not_exported: Option<NotTaken>,
}

#[derive(Debug)]
struct Report {
    /// None until one is in front, where none was when the screen froze.
    of: Option<ProfileId>,
    frozen: Frozen,
    at: Ms,
    note: Field,
    marks: Vec<Mark>,
    records: Dump,
    /// Where the device keeps it since the first try, which names it when it
    /// is sent again.
    kept_at: Option<String>,
    /// What the pictures held, once they were asked for.
    pictures: Vec<Option<Result<Vec<u8>, String>>>,
    stage: Stage,
    /// Closing it is being asked about.
    closing: bool,
}

#[derive(Debug)]
struct Mark {
    id: u32,
    area: Area,
    note: Field,
    hidden: bool,
}

#[derive(Debug)]
enum Dump {
    OnItsWay(Option<Outcome<DumpResponse>>),
    /// Their folder.
    At(String),
    None(String),
}

#[derive(Debug)]
enum Stage {
    Offered,
    Writing,
    /// Everything that goes with it is being read.
    Gathering {
        until: Ms,
    },
    Sending(Option<Outcome<SubmitReportResponse>>),
    NotSent(NotTaken),
    Sent {
        reference: String,
    },
}

impl Report {
    /// Closing it would lose something the person made.
    fn written(&self) -> bool {
        !self.note.words().is_blank() || !self.marks.is_empty()
    }

    /// The person can write in it and send it.
    fn is_theirs(&self) -> bool {
        matches!(self.stage, Stage::Writing | Stage::NotSent(_))
    }

    fn let_go(self, cx: &mut Cx<'_>) {
        if let Dump::OnItsWay(Some(outcome)) = self.records {
            cx.let_go(outcome);
        }
        if let Stage::Sending(Some(outcome)) = self.stage {
            cx.let_go(outcome);
        }
    }
}

impl Reports {
    /// `front` is the profile in front.
    pub fn act(&mut self, act: ReportsAct, front: Option<&ProfileId>, cx: &mut Cx<'_>) {
        match act {
            ReportsAct::Offer(frozen) => {
                if self.report.is_none() {
                    self.report = Some(freeze(frozen, Stage::Offered, front, cx));
                }
            }
            ReportsAct::Begin(frozen) => {
                let offered = |one: &mut Report| matches!(one.stage, Stage::Offered);
                if let Some(offered) = self.report.take_if(offered) {
                    offered.let_go(cx);
                }
                if self.report.is_none() {
                    self.report = Some(freeze(frozen, Stage::Writing, front, cx));
                }
            }
            ReportsAct::Export => {
                if let Some(front) = front
                    && self.exporting.is_none()
                {
                    self.not_exported = None;
                    self.exporting = Some(dump(front, "exported from the app", cx));
                }
            }
            ReportsAct::Close => {
                let Some(report) = &mut self.report else {
                    return;
                };
                let going = matches!(report.stage, Stage::Sending(_) | Stage::Sent { .. });
                if report.written() && !going {
                    report.closing = true;
                } else {
                    self.put_away(cx);
                }
            }
            ReportsAct::ThrowAway => {
                if self.report.as_ref().is_some_and(|report| report.closing) {
                    self.put_away(cx);
                }
            }
            act => {
                if let Some(report) = &mut self.report {
                    self.marked += u32::from(matches!(act, ReportsAct::Mark(_)));
                    report.act(act, self.marked, cx);
                }
            }
        }
    }

    fn put_away(&mut self, cx: &mut Cx<'_>) {
        if let Some(report) = self.report.take() {
            report.let_go(cx);
        }
    }

    /// The part of the screen marked last, while the report can be written in.
    pub fn last_mark(&self) -> Option<u32> {
        let report = self.report.as_ref().filter(|report| report.is_theirs())?;
        Some(report.marks.last()?.id)
    }

    /// Something written here that a restart would lose.
    pub fn half_written(&self) -> bool {
        let report = self.report.as_ref();
        report.is_some_and(|report| report.written() && !matches!(report.stage, Stage::Sent { .. }))
    }

    pub fn settle(&mut self, front: Option<&ProfileId>, cx: &mut Cx<'_>) {
        if let Some(landed) = cx.landed(&mut self.exporting) {
            match landed {
                Ok(at) => cx.effect(Effect::Share(at.report_path)),
                Err(why) => self.not_exported = Some(why.into()),
            }
        }
        if let Some(report) = &mut self.report {
            if report.of.is_none() {
                report.of = front.cloned();
            }
            report.settle(cx);
        }
    }

    pub fn view(&self, front: Option<&ProfileId>) -> Option<ReportView> {
        let report = self.report.as_ref()?;
        let of = |act| Offer::Ready(Act::Reports(act));
        if matches!(report.stage, Stage::Offered) {
            return Some(ReportView::Offered {
                take: of(ReportsAct::TakeOffer),
                no: of(ReportsAct::Close),
            });
        }
        let (standing, send) = match &report.stage {
            Stage::Offered | Stage::Writing => (ReportStanding::Writing, of(ReportsAct::Send)),
            Stage::Gathering { .. } | Stage::Sending(_) => {
                (ReportStanding::Sending, Offer::Disabled(Why::Working))
            }
            Stage::NotSent(why) => (ReportStanding::NotSent(why.clone()), of(ReportsAct::Send)),
            Stage::Sent { reference } => {
                let reference = reference.clone();
                (ReportStanding::Sent { reference }, Offer::Hidden)
            }
        };
        let marks = report.marks.iter().map(|mark| MarkLine {
            id: mark.id,
            area: mark.area,
            note: mark.note.given(),
            hidden: mark.hidden,
            hide: of(ReportsAct::Hide {
                mark: mark.id,
                hidden: !mark.hidden,
            }),
            remove: of(ReportsAct::Unmark(mark.id)),
        });
        let another = report.of.as_ref().filter(|of| front != Some(of));
        Some(ReportView::Open(OpenReport {
            size: report.frozen.size.clone(),
            pictures: report.frozen.pictures.clone(),
            note: report.note.given(),
            marks: marks.collect(),
            of_another: another.cloned().map(ByteKey),
            records: match &report.records {
                Dump::OnItsWay(_) => Records::OnTheirWay,
                Dump::At(_) => Records::Here,
                Dump::None(_) => Records::Missing,
            },
            standing,
            send: match report.of.is_some() {
                true => send,
                false => Offer::Disabled(Why::NotRunning),
            },
            close: of(ReportsAct::Close),
            question: report.closing.then(|| ThrowAwayQuestion {
                yes: of(ReportsAct::ThrowAway),
                no: of(ReportsAct::GoOn),
            }),
        }))
    }

    /// Beside the settings of an app that can share a file.
    pub fn export(&self, front: Option<&ProfileId>) -> ExportView {
        ExportView {
            export: match (front, &self.exporting) {
                (None, _) => Offer::Disabled(Why::NotRunning),
                (_, Some(_)) => Offer::Disabled(Why::Working),
                (_, None) => Offer::Ready(Act::Reports(ReportsAct::Export)),
            },
            failed: self.not_exported.clone(),
        }
    }
}

impl Report {
    fn act(&mut self, act: ReportsAct, new: u32, cx: &mut Cx<'_>) {
        match act {
            ReportsAct::TakeOffer => {
                if matches!(self.stage, Stage::Offered) {
                    self.stage = Stage::Writing;
                }
            }
            ReportsAct::GoOn => self.closing = false,
            _ if !self.is_theirs() => {}
            ReportsAct::NoteTyped(edit) => self.note.edit(edit),
            ReportsAct::Mark(area) => self.marks.push(Mark {
                id: new,
                area,
                note: Field::default(),
                hidden: false,
            }),
            ReportsAct::MarkTyped { mark, edit } => {
                if let Some(mark) = self.mark(mark) {
                    mark.note.edit(edit);
                }
            }
            ReportsAct::Hide { mark, hidden } => {
                if let Some(mark) = self.mark(mark) {
                    mark.hidden = hidden;
                }
            }
            ReportsAct::Unmark(id) => self.marks.retain(|mark| mark.id != id),
            ReportsAct::Send => {
                if self.of.is_none() {
                    return;
                }
                let hidden: Vec<Area> = self
                    .marks
                    .iter()
                    .filter(|mark| mark.hidden)
                    .map(|mark| mark.area)
                    .collect();
                self.pictures = vec![None; self.frozen.pictures.len()];
                for picture in &self.frozen.pictures {
                    cx.effect(Effect::ReadPicture {
                        source: picture.source,
                        hidden: hidden.clone(),
                    });
                }
                self.stage = Stage::Gathering {
                    until: cx.now + GATHER_WITHIN_MS,
                };
            }
            ReportsAct::Offer(_)
            | ReportsAct::Begin(_)
            | ReportsAct::Close
            | ReportsAct::ThrowAway
            | ReportsAct::Export => {}
        }
    }

    fn mark(&mut self, id: u32) -> Option<&mut Mark> {
        self.marks.iter_mut().find(|mark| mark.id == id)
    }

    fn settle(&mut self, cx: &mut Cx<'_>) {
        if let Dump::OnItsWay(call) = &mut self.records
            && let Some(landed) = cx.landed(call)
        {
            self.records = match landed {
                Ok(at) => Dump::At(at.report_path),
                Err(why) => Dump::None(why.to_string()),
            };
        }
        match &mut self.stage {
            Stage::Gathering { until } => {
                let until = *until;
                self.gather(until, cx);
            }
            Stage::Sending(call) => {
                let Some(landed) = cx.landed(call) else {
                    return;
                };
                self.stage = match landed {
                    Ok(sent) => {
                        self.kept_at = Some(sent.report_path);
                        match sent.not_sent.is_empty() {
                            true => Stage::Sent { reference: sent.id },
                            false => Stage::NotSent(NotTaken::Said(sent.not_sent)),
                        }
                    }
                    Err(why) => {
                        // The device may have moved the records into a report
                        // it could not name.
                        if matches!(why, Failure::Unsure(_)) && self.kept_at.is_none() {
                            let lost = "they went with a try that was lost".to_owned();
                            self.records = Dump::None(lost);
                        }
                        Stage::NotSent(why.into())
                    }
                };
            }
            Stage::Offered | Stage::Writing | Stage::NotSent(_) | Stage::Sent { .. } => {}
        }
    }

    /// Sends it once everything that goes with it is here, or has had its
    /// time.
    fn gather(&mut self, until: Ms, cx: &mut Cx<'_>) {
        for (picture, held) in self.frozen.pictures.iter().zip(&mut self.pictures) {
            if let Some(read) = cx.file_read(picture.source) {
                *held = Some(read.map(|file| file.bytes.to_vec()));
            }
        }
        if self.closing {
            return;
        }
        let late = cx.now >= until;
        if let Dump::OnItsWay(call) = &mut self.records {
            if !late {
                cx.wake(until);
                return;
            }
            if let Some(call) = call.take() {
                cx.let_go(call);
            }
            self.records = Dump::None("the records took too long to gather".to_owned());
        }
        if self.pictures.iter().any(Option::is_none) {
            return;
        }
        let profile = self.of.clone().expect("it is sent as somebody");
        let request = self.assemble();
        self.stage = Stage::Sending(Some(cx.profile(&profile).change(request)));
    }

    fn assemble(&mut self) -> wire::SubmitReportRequest {
        let mut files = Vec::new();
        let mut frame = json!("present");
        for (picture, held) in self.frozen.pictures.iter().zip(self.pictures.drain(..)) {
            match held.expect("every picture was read") {
                Ok(contents) => files.push(DumpFile {
                    name: picture.name.clone(),
                    contents,
                }),
                Err(why) => frame = absent(&why),
            }
        }
        if self.frozen.pictures.is_empty() {
            frame = absent("the screen could not be photographed");
        }
        let mut header = self.header(frame);
        let records = match &self.records {
            Dump::At(path) => path.clone(),
            Dump::OnItsWay(_) => unreachable!("they were waited for"),
            Dump::None(why) => {
                header["parts"]["dump"] = absent(why);
                String::new()
            }
        };
        let dump_path = self.kept_at.clone().unwrap_or(records);
        files.push(DumpFile {
            name: "report.json".to_owned(),
            contents: serde_json::to_vec_pretty(&header).expect("JSON writes"),
        });
        wire::SubmitReportRequest { dump_path, files }
    }

    /// `report.json`, whose names the account service reads. The daemon adds
    /// the schema, and declares the records where it holds them.
    fn header(&self, frame: Value) -> Value {
        let marks: Vec<Value> = self.marks.iter().map(Mark::to_json).collect();
        let at = jiff::Timestamp::from_millisecond(self.at).unwrap_or_default();
        let mut header = json!({
            "build": self.frozen.build,
            "git_sha": self.frozen.git_sha,
            "created_at": format!("{at:.3}"),
            "detail": self.frozen.detail,
            "note": self.note.words().trimmed().text,
            "marks": marks,
            "parts": {
                "frame": frame,
                "trace": absent("the app records none; what its chats were told is in the dump"),
            },
        });
        match &self.frozen.size {
            FrameSize::Cells { width, height } => header["viewport"] = json!([width, height]),
            FrameSize::Points {
                width,
                height,
                scale,
            } => {
                header["image_frame"] = json!({
                    "width_pt": width, "height_pt": height, "scale": scale,
                });
            }
        }
        header
    }
}

impl Mark {
    fn to_json(&self) -> Value {
        // Cells are whole, and read as whole numbers.
        let number = |value: f64| match value.fract() == 0.0 {
            true => json!(value as i64),
            false => json!(value),
        };
        json!({
            "x": number(self.area.x),
            "y": number(self.area.y),
            "width": number(self.area.width),
            "height": number(self.area.height),
            "note": self.note.words().text,
            "redact": self.hidden,
        })
    }
}

fn freeze(frozen: Frozen, stage: Stage, front: Option<&ProfileId>, cx: &mut Cx<'_>) -> Report {
    Report {
        of: front.cloned(),
        frozen,
        at: cx.now,
        note: Field::default(),
        marks: Vec::new(),
        // Started as the screen froze, so that it tells of the same moment.
        records: match front {
            Some(front) => Dump::OnItsWay(Some(dump(front, "report a problem", cx))),
            None => Dump::None("nothing was running to gather them from".to_owned()),
        },
        kept_at: None,
        pictures: Vec::new(),
        stage,
        closing: false,
    }
}

/// Asks the device for its records, with those of the chats this app follows
/// as their shape and nothing anybody wrote.
fn dump(profile: &ProfileId, reason: &str, cx: &mut Cx<'_>) -> Outcome<DumpResponse> {
    let request = wire::DumpRequest {
        reason: reason.to_owned(),
        sessions: cx.told().records(profile),
        ..wire::DumpRequest::default()
    };
    cx.profile(profile).change(request)
}

fn absent(why: &str) -> Value {
    json!({ "absent": { "reason": why } })
}
