//! A message being written: words, and the files among them.
//!
//! A chat's composer holds one, and so does a new agent before there is a
//! chat. A file is placed at once and read, then stored with the agent, in
//! the background; one that fails on the way leaves the words, which say so.

use std::collections::BTreeMap;

use ui_format::AttachmentView;
use wire::attachment::Of;
use wire::{Attachment, BlobRef};

use crate::kit::{ChatId, Cx, Edit, Effect, Field, FileBytes, FileId, Outcome, Words};

/// The largest picture or video drawn from here rather than as a chip.
const DRAWN_LIMIT: usize = 16 * 1024 * 1024;

/// How much of a message a list shows of it.
const BEGINS: usize = 200;

/// What a person does to a message being written. Places are counted in
/// UTF-16 units, as an [`Edit`] counts, and none is the end.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum MessageAct {
    /// The message as it is typed.
    Typed(Edit),
    /// Files picked, dropped or pasted. Nothing of them has been read. So
    /// many units on from there are what they go `over`, which stays where
    /// all of them are refused.
    Attach {
        files: Vec<Picked>,
        at: Option<u32>,
        #[uniffi(default = 0)]
        over: u32,
    },
    /// A paste too long to be words (see [`ui_format::pastes_as_attachment`]).
    AttachText {
        text: String,
        at: Option<u32>,
        #[uniffi(default = 0)]
        over: u32,
    },
    /// A file taken out by its chip, not by an edit of the field's own.
    /// Undo puts it back.
    TakeOut(FileId),
    /// Words being replied to.
    Quote { words: String, at: Option<u32> },
    /// A place in a file, as [`crate::file_reference`] writes it.
    Refer { reference: String, at: Option<u32> },
    /// One of the commands offered, as [`crate::CommandMatch`] fills it
    /// in.
    Fill(String),
    /// Words of the app's own, after whatever is written.
    After(String),
}

/// A file as it was picked: its name, and what the platform finds it by.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Picked {
    /// The platform's own number for it, told back when it is to be read.
    pub source: u64,
    pub name: String,
    pub mime: String,
    /// Zero where the platform has not looked yet.
    pub size: u64,
}

/// Why a file is not in the message.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NotAttached {
    pub name: String,
    pub why: NotAttachedWhy,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NotAttachedWhy {
    /// Over the size every host takes, in megabytes.
    TooLarge { limit_mb: u32 },
    /// The agent takes no images.
    NoImages,
    /// It could not be read here, or stored with the agent.
    Failed(String),
}

impl NotAttachedWhy {
    fn too_large() -> Self {
        let limit_mb = (wire::ATTACHMENT_SIZE_LIMIT / (1024 * 1024)) as u32;
        Self::TooLarge { limit_mb }
    }
}

#[derive(Debug)]
struct Attached {
    attachment: Attachment,
    state: State,
    /// It came back with a message that could not go without it, and stays
    /// until the person takes it out, however often storing it fails.
    came_back: bool,
}

impl Attached {
    /// The file is here. What its bytes say it is goes, whatever its name or
    /// label does: an image of a type the agents' programs read is sent as
    /// one.
    fn read(&mut self, file: FileBytes) {
        if let Some(Of::Image(blob) | Of::File(blob)) = self.attachment.of.take() {
            let native = attachments::native_image(&file.bytes);
            let mime = native.map_or(blob.mime, str::to_owned);
            let blob = attachments::blob_ref(file.hash.clone(), blob.name, mime, &file.bytes);
            self.attachment = blob_attachment(blob, native.is_some());
        }
        self.state = State::Here(file);
    }
}

#[derive(Debug)]
enum State {
    /// The platform is reading it.
    Reading {
        source: u64,
        /// Whether the agent takes images, as it was picked.
        takes_images: bool,
    },
    /// Read, and not with the agent yet.
    Here(FileBytes),
    Storing(Outcome<wire::PutBlobResponse>, FileBytes),
    /// Its agent could not be given it, and the message came back whole:
    /// it is tried again as that is sent.
    Unstored(FileBytes),
    /// With the agent, or words that travel in the message itself.
    Stored,
}

/// A file among the words, as its chip draws it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Chip {
    pub file: FileId,
    pub view: AttachmentView,
    /// Not with the agent yet.
    pub attaching: bool,
}

#[derive(Debug, Default)]
pub struct Message {
    field: Field,
    /// Every file put in since the words were last cleared, the ones taken
    /// out again too: undo puts them back.
    files: BTreeMap<FileId, Attached>,
    /// Files put in over words, in the order they were.
    over: Vec<PutOver>,
    last: u32,
}

/// Files put in over words, which are lost only if one of the files is there
/// in the end.
#[derive(Debug)]
struct PutOver {
    files: Vec<FileId>,
    words: Words,
}

impl Message {
    pub fn field(&self) -> &Field {
        &self.field
    }

    pub fn words(&self) -> &Words {
        self.field.words()
    }

    pub fn is_blank(&self) -> bool {
        self.words().is_blank()
    }

    /// Does what the person did. `takes_images` is what the agent takes;
    /// what it would refuse is refused here, before any of it is read.
    pub fn act(
        &mut self,
        act: MessageAct,
        takes_images: bool,
        cx: &mut Cx<'_>,
    ) -> Option<NotAttached> {
        let mut refused = None;
        match act {
            MessageAct::Typed(edit) => {
                self.field.edit(edit);
                // A chip pasted from a message that is gone names nothing.
                let files = &self.files;
                let known = self.words().without(|file| !files.contains_key(&file));
                if known != *self.words() {
                    self.field.give(known);
                }
            }
            MessageAct::Attach { files, at, over } => {
                let mut placed = Vec::new();
                for picked in files {
                    let image = attachments::native_image_type(&picked.mime);
                    let why = if picked.size > wire::ATTACHMENT_SIZE_LIMIT as u64 {
                        NotAttachedWhy::too_large()
                    } else if image && !takes_images {
                        NotAttachedWhy::NoImages
                    } else {
                        cx.effect(Effect::ReadFile {
                            source: picked.source,
                        });
                        let blob = BlobRef {
                            name: picked.name,
                            mime: picked.mime,
                            size: picked.size,
                            ..Default::default()
                        };
                        let state = State::Reading {
                            source: picked.source,
                            takes_images,
                        };
                        placed.push(self.hold(blob_attachment(blob, image), state));
                        continue;
                    };
                    let name = picked.name;
                    refused.get_or_insert(NotAttached { name, why });
                }
                self.insert_files(placed, at, over);
            }
            MessageAct::AttachText { text, at, over } => {
                let name = format!("pasted-{}", self.last + 1);
                let of = Some(Of::Text(wire::InlineText { name, text }));
                let attachment = Attachment {
                    of,
                    ..Default::default()
                };
                let file = self.hold(attachment, State::Stored);
                self.insert_files(vec![file], at, over);
            }
            MessageAct::TakeOut(id) => {
                let left = self.words().without(|file| file == id);
                self.field.give(left);
            }
            MessageAct::Quote { words, at } => {
                let block = ui_format::quote_block(&self.words().before(at), &words);
                self.field.insert(&Words::plain(block), at);
            }
            MessageAct::Refer { reference, at } => {
                let before = self.words().before(at);
                let space = if ends_in_space(&before) { "" } else { " " };
                let words = Words::plain(format!("{space}{reference} "));
                self.field.insert(&words, at);
            }
            MessageAct::After(text) => {
                let before = self.words().before(None);
                let apart = if before.trim().is_empty() { "" } else { "\n\n" };
                self.field
                    .insert(&Words::plain(format!("{apart}{text}")), None);
            }
            MessageAct::Fill(text) => {
                let files = self.words().files.clone();
                let kept = text.chars().filter(|c| *c == crate::kit::FILE).count();
                self.field
                    .give(Words::placed(&text, files.into_iter().take(kept)));
            }
        }
        refused
    }

    /// Puts in an attachment made elsewhere, such as a terminal's output.
    pub fn add(&mut self, attachment: Attachment) {
        let file = self.hold(attachment, State::Stored);
        let mut words = Words::placed("", [file]);
        if !ends_in_space(&self.words().text) {
            words.text.insert(0, ' ');
        }
        self.field.insert(&words, None);
    }

    fn hold(&mut self, attachment: Attachment, state: State) -> FileId {
        self.last += 1;
        let id = FileId(self.last);
        let came_back = matches!(state, State::Unstored(_));
        let attached = Attached {
            attachment,
            state,
            came_back,
        };
        self.files.insert(id, attached);
        id
    }

    fn insert_files(&mut self, files: Vec<FileId>, at: Option<u32>, over: u32) {
        if files.is_empty() {
            return;
        }
        let words = Words::placed("", files.iter().copied());
        let words = self.field.replace(&words, at, over);
        if !words.is_empty() {
            self.over.push(PutOver { files, words });
        }
    }

    /// The words without the files `gone` picks, given none for one that is
    /// not of this message. Where all that was put in over some words is
    /// gone, those stand there again.
    fn words_without(&self, gone: impl Fn(Option<&Attached>) -> bool) -> Words {
        let gone = |file: FileId| gone(self.files.get(&file));
        let mut words = self.words().clone();
        // The last first: what it was put over may be one before it.
        for put in self.over.iter().rev() {
            let mut stands = put.files.iter().filter(|file| words.files.contains(file));
            if let Some(file) = stands.next().copied()
                && put.files.iter().all(|file| gone(*file))
            {
                words = words.with(file, &put.words);
            }
        }
        words.without(gone)
    }

    /// Takes a file out for good, saying which and why.
    fn drop_file(&mut self, id: FileId, why: NotAttachedWhy) -> Option<NotAttached> {
        let attached = self.files.remove(&id)?;
        // One the person had already taken out goes without a word.
        if !self.words().files.contains(&id) {
            return None;
        }
        let left = self.words_without(|attached| attached.is_none());
        self.field.give(left);
        Some(NotAttached {
            name: name_of(&attached.attachment),
            why,
        })
    }

    /// Bytes of a file currently held in this draft (e.g. a New Agent image
    /// attachment before any chat session exists), by content hash.
    pub fn blob(&self, hash: &[u8]) -> Option<std::sync::Arc<[u8]>> {
        self.files
            .values()
            .find_map(|attached| match &attached.state {
                State::Here(file) | State::Storing(_, file) | State::Unstored(file)
                    if file.hash.as_slice() == hash =>
                {
                    Some(file.bytes.clone())
                }
                _ => None,
            })
    }

    /// Stores what was read with the agent, and hears how that went. With no
    /// agent yet, files wait here.
    pub fn store(&mut self, with: Option<&ChatId>, cx: &mut Cx<'_>) -> Option<NotAttached> {
        self.store_or(false, with, cx)
    }

    /// The same for a message on its way: it keeps a file that could not be
    /// stored, as it goes with that file or not at all.
    pub fn store_whole(&mut self, with: &ChatId, cx: &mut Cx<'_>) -> Option<NotAttached> {
        self.store_or(true, Some(with), cx)
    }

    fn store_or(
        &mut self,
        whole: bool,
        with: Option<&ChatId>,
        cx: &mut Cx<'_>,
    ) -> Option<NotAttached> {
        let mut failed = Vec::new();
        let mut said = None;
        for (id, attached) in &mut self.files {
            if let State::Reading {
                source,
                takes_images,
            } = attached.state
            {
                match cx.file_read(source) {
                    // The platform may not have known, or it grew since.
                    Some(Ok(file)) if file.bytes.len() > wire::ATTACHMENT_SIZE_LIMIT => {
                        failed.push((*id, NotAttachedWhy::too_large()));
                    }
                    Some(Ok(file))
                        if !takes_images && attachments::native_image(&file.bytes).is_some() =>
                    {
                        failed.push((*id, NotAttachedWhy::NoImages));
                    }
                    Some(Ok(file)) => attached.read(file),
                    Some(Err(why)) => failed.push((*id, NotAttachedWhy::Failed(why))),
                    None => {}
                }
            }
            match &mut attached.state {
                State::Here(file) => {
                    let (Some(chat), Some(Of::Image(blob) | Of::File(blob))) =
                        (with, &attached.attachment.of)
                    else {
                        continue;
                    };
                    let put = wire::PutBlobRequest {
                        name: blob.name.clone(),
                        mime: blob.mime.clone(),
                        bytes: file.bytes.to_vec(),
                        ..Default::default()
                    };
                    let drawn = blob.mime.starts_with("image/") || blob.mime.starts_with("video/");
                    if drawn && file.bytes.len() <= DRAWN_LIMIT {
                        cx.keep_blob(chat, file.hash.clone(), file.bytes.clone());
                    }
                    attached.state = State::Storing(cx.agent(chat).change(put), file.clone());
                }
                State::Storing(outcome, file) => match cx.heard(outcome) {
                    Some(Ok(_)) => attached.state = State::Stored,
                    Some(Err(why)) if whole || attached.came_back => {
                        said = Some(NotAttached {
                            name: name_of(&attached.attachment),
                            why: NotAttachedWhy::Failed(why.to_string()),
                        });
                        attached.state = State::Unstored(file.clone());
                    }
                    Some(Err(why)) => {
                        failed.push((*id, NotAttachedWhy::Failed(why.to_string())));
                    }
                    None => {}
                },
                State::Reading { .. } | State::Unstored(_) | State::Stored => {}
            }
        }
        for (id, why) in failed {
            let unattached = self.drop_file(id, why);
            said = said.or(unattached);
        }
        said
    }

    /// Tries again the files that came back with a message.
    pub fn store_again(&mut self, with: &ChatId, cx: &mut Cx<'_>) -> Option<NotAttached> {
        for attached in self.files.values_mut() {
            if let State::Unstored(file) = &attached.state {
                attached.state = State::Here(file.clone());
            }
        }
        self.store(Some(with), cx)
    }

    /// Whether every file among the words is where the agent can read it,
    /// or waits here for an agent that is still being started.
    pub fn attached(&self) -> bool {
        self.placed()
            .all(|attached| !matches!(attached.state, State::Reading { .. } | State::Storing(..)))
    }

    fn all_stored(&self) -> bool {
        self.placed()
            .all(|attached| matches!(attached.state, State::Stored))
    }

    fn placed(&self) -> impl Iterator<Item = &Attached> {
        let files = self.words().files.iter();
        files.filter_map(|file| self.files.get(file))
    }

    /// The message as the agent is sent it.
    pub fn prompt(&self) -> wire::PromptInput {
        let words = self.words().trimmed();
        wire::PromptInput {
            attachments: self.attachments(&words),
            text: words.text,
            experimental: Default::default(),
        }
    }

    /// What this device keeps of it: without the files no agent has yet,
    /// whose bytes are nowhere else.
    pub fn kept(&self) -> wire::Draft {
        let words = self.words_without(|attached| {
            attached.is_none_or(|attached| !matches!(attached.state, State::Stored))
        });
        wire::Draft {
            attachments: self.attachments(&words),
            text: words.text,
        }
    }

    /// All of it, for this device to keep where no agent holds its files: the
    /// message, and the bytes of each file it names. A file still being read
    /// is left out until it is here.
    pub fn whole(&self) -> (wire::Draft, Vec<FileBytes>) {
        let words = self.words_without(|attached| {
            attached.is_none_or(|attached| matches!(attached.state, State::Reading { .. }))
        });
        let files = words.files.iter().filter_map(|file| self.files.get(file));
        let bytes = files.filter_map(|attached| match &attached.state {
            State::Here(file) | State::Storing(_, file) | State::Unstored(file) => {
                Some(file.clone())
            }
            State::Reading { .. } | State::Stored => None,
        });
        let draft = wire::Draft {
            attachments: self.attachments(&words),
            text: words.text.clone(),
        };
        (draft, bytes.collect())
    }

    /// Another of the same, with every file that is only here.
    pub fn copied(&self) -> Self {
        let (draft, files) = self.whole();
        Self::of_whole(draft, |hash| {
            files.iter().find(|file| file.hash == hash).cloned()
        })
    }

    /// A message as [`Message::whole`] gave it. A file whose bytes are gone
    /// is not among the words again.
    pub fn of_whole(draft: wire::Draft, bytes: impl Fn(&[u8]) -> Option<FileBytes>) -> Self {
        let mut message = Self::default();
        let mut gone = Vec::new();
        let files: Vec<FileId> = draft
            .attachments
            .into_iter()
            .map(|attachment| {
                let state = match &attachment.of {
                    Some(Of::Image(blob) | Of::File(blob)) => bytes(&blob.hash).map(State::Here),
                    _ => Some(State::Stored),
                };
                let here = state.is_some();
                let file = message.hold(attachment, state.unwrap_or(State::Stored));
                gone.extend((!here).then_some(file));
                file
            })
            .collect();
        let words = Words::placed(&draft.text, files).without(|file| gone.contains(&file));
        message.field.give(words);
        message
    }

    /// How it begins, on one line with its files by their names, for a list
    /// that says a message waits.
    pub fn begins(&self) -> String {
        let words = self.words();
        let mut files = words.files.iter();
        let mut line = String::new();
        for c in words.text.chars().take(BEGINS) {
            match c {
                crate::kit::FILE => {
                    let file = files.next().and_then(|file| self.files.get(file));
                    let name = file.map_or_else(String::new, |at| name_of(&at.attachment));
                    line.push_str(&format!(" {name} "));
                }
                c => line.push(c),
            }
        }
        line.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn attachments(&self, words: &Words) -> Vec<Attachment> {
        let files = words.files.iter();
        files
            .filter_map(|file| Some(self.files.get(file)?.attachment.clone()))
            .collect()
    }

    /// Puts a message back ahead of what is written, files with their own
    /// words. A review it carried stays where its comments are.
    pub fn put_back(&mut self, text: &str, attachments: &[Attachment]) {
        let mut review = Vec::new();
        let files: Vec<FileId> = attachments
            .iter()
            .map(|attachment| {
                let file = self.hold(attachment.clone(), State::Stored);
                if attachments::sent_review::entry(attachment).is_some() {
                    review.push(file);
                }
                file
            })
            .collect();
        let words = Words::placed(text, files).without(|file| review.contains(&file));
        self.field.put_back(&words);
    }

    /// Puts another message back ahead of this one, with its files as they
    /// stand.
    pub fn put_back_message(&mut self, mut other: Message) {
        let mut renamed = BTreeMap::new();
        for (id, attached) in std::mem::take(&mut other.files) {
            renamed.insert(id, self.hold(attached.attachment, attached.state));
        }
        let rename = |words: &Words| {
            let words = words.without(|file| !renamed.contains_key(&file));
            let files = words.files.iter().map(|file| renamed[file]);
            Words::placed(&words.text, files)
        };
        for put in &other.over {
            let files = put.files.iter().filter_map(|file| renamed.get(file));
            self.over.push(PutOver {
                files: files.copied().collect(),
                words: rename(&put.words),
            });
        }
        self.field.put_back(&rename(other.words()));
    }

    /// Takes the message away to be sent, and starts an empty one.
    pub fn take(&mut self, cx: &mut Cx<'_>) -> Message {
        let placed = self.words().files.clone();
        let files = std::mem::take(&mut self.files);
        let over = std::mem::take(&mut self.over);
        let mut field = Field::default();
        field.give(self.words().clone());
        let mut taken = Message {
            field,
            files: BTreeMap::new(),
            over,
            last: self.last,
        };
        for (id, mut attached) in files {
            if let State::Unstored(file) = attached.state {
                attached.state = State::Here(file);
            }
            if placed.contains(&id) {
                taken.files.insert(id, attached);
            } else if let State::Storing(outcome, _) = attached.state {
                cx.let_go(outcome);
            }
        }
        self.field.clear();
        taken
    }

    /// Nothing more comes of it: no file is waited for.
    pub fn let_go(&mut self, cx: &mut Cx<'_>) {
        for attached in self.files.values_mut() {
            let state = std::mem::replace(&mut attached.state, State::Stored);
            if let State::Storing(outcome, _) = state {
                cx.let_go(outcome);
            }
        }
    }

    /// Whether a file is on its way to the agent, which must be heard of.
    pub fn storing(&self) -> bool {
        self.files
            .values()
            .any(|attached| matches!(attached.state, State::Storing(..)))
    }

    /// Whether leaving now would lose a file: its bytes are only here.
    pub fn holds_files(&self) -> bool {
        !self.all_stored()
    }

    pub(crate) fn field_mut(&mut self) -> &mut Field {
        &mut self.field
    }

    pub fn chips(&self) -> Vec<Chip> {
        let files = self.words().files.iter();
        files
            .filter_map(|file| {
                let attached = self.files.get(file)?;
                Some(Chip {
                    file: *file,
                    view: AttachmentView::of(&attached.attachment, &[]),
                    attaching: matches!(attached.state, State::Reading { .. } | State::Storing(..)),
                })
            })
            .collect()
    }
}

fn ends_in_space(text: &str) -> bool {
    text.is_empty() || text.ends_with(char::is_whitespace)
}

fn blob_attachment(blob: BlobRef, image: bool) -> Attachment {
    let of = if image {
        Of::Image(blob)
    } else {
        Of::File(blob)
    };
    Attachment {
        of: Some(of),
        ..Default::default()
    }
}

fn name_of(attachment: &Attachment) -> String {
    match &attachment.of {
        Some(Of::Image(blob) | Of::File(blob)) => blob.name.clone(),
        Some(Of::Text(text)) => text.name.clone(),
        Some(Of::Page(page)) => page.title.clone(),
        None => String::new(),
    }
}
