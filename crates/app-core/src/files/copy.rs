//! Files on their way off a device: to a place the person named, or to be
//! shared.

use std::sync::Arc;

use ui_view::FilesProblem;
use wire::ByteKey;
use wire::read_file_response::Part;

use super::page::Read;
use super::{FileContent, FilesAct, FilesOf, problem};
use crate::Offer;
use crate::kit::{CopySaid, CopyStep, Cx, Effect, Listening};

#[derive(Debug)]
pub(super) struct Copying {
    id: ByteKey,
    /// The open file it is a copy of.
    of: u64,
    path: String,
    name: String,
    share: bool,
    /// The whole of it, where that is here already: it is what they see.
    held: Option<(ByteKey, Arc<FileContent>)>,
    at: At,
}

#[derive(Debug)]
enum At {
    /// The person is being asked where it is to go.
    Asking,
    Coming {
        stream: Listening<wire::ReadFileResponse>,
        to: Option<String>,
    },
    /// The platform has all of it.
    Placing,
    Failed(FilesProblem),
    Over,
}

/// A copy that came to nothing.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CopyFailed {
    pub id: ByteKey,
    pub name: String,
    /// It was to be shared, and not saved.
    pub share: bool,
    pub why: FilesProblem,
    pub put_away: Offer,
}

impl Copying {
    pub fn new(of: &FilesOf, file: u64, read: &Read, share: bool, cx: &mut Cx<'_>) -> Self {
        let path = read.head.path.clone();
        let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
        let mut copy = Self {
            id: ByteKey(cx.new_id()),
            of: file,
            name: name.to_owned(),
            share,
            held: read.content().filter(|_| read.whole()).cloned(),
            path,
            at: At::Asking,
        };
        match share {
            true => copy.bring(of, None, cx),
            false => {
                let name = copy.name.clone();
                copy.step(CopyStep::Ask { name }, cx);
            }
        }
        copy
    }

    fn step(&self, step: CopyStep, cx: &mut Cx<'_>) {
        let copy = self.id.clone();
        cx.effect(Effect::CopyOut { copy, step });
    }

    /// Has all of it brought here: to this path, or to be shared.
    fn bring(&mut self, of: &FilesOf, to: Option<String>, cx: &mut Cx<'_>) {
        if let Some((held, _)) = &self.held {
            self.step(CopyStep::Held(held.clone()), cx);
            return self.place(to, cx);
        }
        let path = self.path.clone();
        let device = cx.host(of.profile(), of.host());
        let stream = device.listen(wire::ReadFileRequest { path });
        self.at = At::Coming { stream, to };
    }

    fn place(&mut self, to: Option<String>, cx: &mut Cx<'_>) {
        let name = self.name.clone();
        let step = to.map_or(CopyStep::Share { name }, |to| CopyStep::Save { to });
        self.step(step, cx);
        self.at = At::Placing;
    }

    pub fn settle(&mut self, of: &FilesOf, cx: &mut Cx<'_>) {
        while let Some(said) = cx.copied(&self.id) {
            match said {
                CopySaid::To(path) if matches!(self.at, At::Asking) => {
                    self.bring(of, Some(path), cx);
                }
                CopySaid::To(_) => {}
                CopySaid::Nowhere | CopySaid::Done => self.at = At::Over,
                CopySaid::Failed(reason) => self.at = At::Failed(FilesProblem::Failed { reason }),
            }
        }
        let At::Coming { stream, to } = &mut self.at else {
            return;
        };
        while let Some(part) = cx.next(stream) {
            if let Some(Part::Bytes(bytes)) = part.part {
                let (copy, step) = (self.id.clone(), CopyStep::Bytes(bytes));
                cx.effect(Effect::CopyOut { copy, step });
            }
        }
        match cx.ended(stream) {
            None => {}
            Some(None) => {
                let to = to.take();
                self.place(to, cx);
            }
            Some(Some(why)) => {
                self.step(CopyStep::Drop, cx);
                self.at = At::Failed(problem(&why, false));
            }
        }
    }

    pub fn stop(self, cx: &mut Cx<'_>) {
        if self.going() {
            self.step(CopyStep::Drop, cx);
        }
    }

    pub fn going(&self) -> bool {
        !matches!(self.at, At::Failed(_) | At::Over)
    }

    pub fn is_over(&self) -> bool {
        matches!(self.at, At::Over)
    }

    /// Whether this open file is on its way.
    pub fn is_of(&self, file: u64) -> bool {
        self.of == file && self.going()
    }

    pub fn failed_as(&self, id: &ByteKey) -> bool {
        self.id == *id && matches!(self.at, At::Failed(_))
    }

    pub fn content(&self) -> Option<&(ByteKey, Arc<FileContent>)> {
        self.held.as_ref()
    }

    pub fn failed(&self, of: &FilesOf) -> Option<CopyFailed> {
        let At::Failed(why) = &self.at else {
            return None;
        };
        Some(CopyFailed {
            id: self.id.clone(),
            name: self.name.clone(),
            share: self.share,
            why: why.clone(),
            put_away: Offer::Ready(of.act(FilesAct::PutAway(self.id.clone()))),
        })
    }
}
