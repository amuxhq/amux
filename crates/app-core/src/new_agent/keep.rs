//! What outlives the app: the page as it is being written, the starts
//! waiting behind it, and the agents nobody knows the fate of.
//!
//! One record a profile, and each attached file under a name of its own, so
//! a letter typed does not write a photo again. A file is kept before the
//! record that names it and let go after the one that no longer does, so
//! whatever moment the app dies at, the record finds its files.

use std::collections::{BTreeMap, BTreeSet};

use prost::Message as _;
use ui_state::AgentKey;

use super::starts::{Stage, Start};
use super::{Agent, Device, Folder, NewAgent, Page, WhyNot};
use crate::NewAgentChoices;
use crate::body::Chat;
use crate::kit::{ChatId, Cx, Effect, FileBytes, Ms, ProfileId, Words};
use crate::message::Message;

/// How long after a letter it is kept.
const SAVE_AFTER_MS: Ms = 500;

#[derive(Debug, Default)]
pub(super) struct Keeping {
    reading: Reading,
    /// The record as it was last kept.
    kept: Record,
    files: BTreeSet<Vec<u8>>,
    save_at: Option<Ms>,
}

#[derive(Debug, Default)]
enum Reading {
    #[default]
    NotYet,
    Record,
    /// The files the record names that were not read yet, and those that
    /// were.
    Files(Box<Record>, BTreeSet<Vec<u8>>, BTreeMap<Vec<u8>, FileBytes>),
    Done,
}

#[derive(Clone, PartialEq, prost::Message)]
struct Record {
    #[prost(message, optional, tag = "1")]
    page: Option<KeptPage>,
    #[prost(message, repeated, tag = "2")]
    returned: Vec<KeptPage>,
    #[prost(message, repeated, tag = "3")]
    starts: Vec<KeptStart>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct KeptPage {
    #[prost(message, optional, tag = "1")]
    message: Option<wire::Draft>,
    #[prost(string, tag = "2")]
    name: String,
    #[prost(bytes = "vec", optional, tag = "3")]
    device: Option<Vec<u8>>,
    #[prost(string, optional, tag = "4")]
    folder: Option<String>,
    #[prost(bool, optional, tag = "5")]
    in_repository: Option<bool>,
    #[prost(string, optional, tag = "6")]
    agent: Option<String>,
    #[prost(string, tag = "7")]
    agent_name: String,
    #[prost(bool, tag = "8")]
    agent_picked: bool,
    #[prost(message, optional, tag = "9")]
    chosen: Option<wire::AgentSettings>,
    #[prost(message, optional, tag = "10")]
    copied: Option<wire::AgentSettings>,
    #[prost(bool, tag = "11")]
    new_workspace: bool,
    #[prost(oneof = "KeptWhy", tags = "12, 13, 14, 15")]
    why: Option<KeptWhy>,
    #[prost(message, optional, tag = "16")]
    again: Option<wire::CreateAgentRequest>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
enum KeptWhy {
    #[prost(string, tag = "12")]
    Refused(String),
    /// Empty when the node had no words for it.
    #[prost(string, tag = "13")]
    OutOfReach(String),
    #[prost(bool, tag = "14")]
    Lost(bool),
    #[prost(bool, tag = "15")]
    NotKnown(bool),
}

#[derive(Clone, PartialEq, prost::Message)]
struct KeptStart {
    #[prost(message, optional, tag = "1")]
    page: Option<KeptPage>,
    #[prost(message, optional, tag = "2")]
    request: Option<wire::CreateAgentRequest>,
    #[prost(bytes = "vec", optional, tag = "3")]
    input: Option<Vec<u8>>,
    /// The agent is there, and its message is going to it.
    #[prost(bool, tag = "4")]
    made: bool,
}

fn record_name(profile: &ProfileId) -> String {
    format!("new-agent/drafts/{}", hex(profile))
}

fn file_name(profile: &ProfileId, hash: &[u8]) -> String {
    format!("new-agent/files/{}/{}", hex(profile), hex(hash))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl NewAgent {
    /// Reads what was left here, once.
    pub(super) fn read_kept(
        &mut self,
        profile: &ProfileId,
        chats: &mut BTreeMap<ChatId, Chat>,
        cx: &mut Cx<'_>,
    ) {
        if matches!(self.keeping.reading, Reading::NotYet) {
            cx.effect(Effect::ReadKept {
                name: record_name(profile),
            });
            self.keeping.reading = Reading::Record;
        }
        if matches!(self.keeping.reading, Reading::Record)
            && let Some(kept) = cx.kept(&record_name(profile))
        {
            // One this build cannot read is no loss it can mend.
            let record = kept.and_then(|bytes| Record::decode(bytes.as_slice()).ok());
            let record = record.unwrap_or_default();
            let files = record.files();
            for hash in &files {
                cx.effect(Effect::ReadKept {
                    name: file_name(profile, hash),
                });
            }
            self.keeping.reading = Reading::Files(Box::new(record), files, BTreeMap::new());
        }
        let Reading::Files(_, missing, here) = &mut self.keeping.reading else {
            return;
        };
        missing.retain(|hash| match cx.kept(&file_name(profile, hash)) {
            Some(bytes) => {
                here.extend(bytes.map(|bytes| (hash.clone(), FileBytes::of(bytes))));
                false
            }
            None => true,
        });
        if !missing.is_empty() {
            return;
        }
        if let Reading::Files(record, _, here) =
            std::mem::replace(&mut self.keeping.reading, Reading::Done)
        {
            self.keeping.files = record.files();
            self.keeping.kept = Record::clone(&record);
            self.take_up(profile, *record, &here, chats, cx);
        }
    }

    /// Goes on from what was left.
    fn take_up(
        &mut self,
        profile: &ProfileId,
        record: Record,
        files: &BTreeMap<Vec<u8>, FileBytes>,
        chats: &mut BTreeMap<ChatId, Chat>,
        cx: &mut Cx<'_>,
    ) {
        if let Some(page) = record.page {
            let mut page = page.page(files);
            // Anything typed before it was read came after it.
            let typed = std::mem::take(&mut self.page.message);
            let left = std::mem::replace(&mut page.message, typed);
            page.message.put_back_message(left);
            self.page = page;
        }
        self.returned
            .extend(record.returned.into_iter().map(|page| page.page(files)));
        for start in record.starts {
            let (Some(page), Some(request)) = (start.page, start.request) else {
                continue;
            };
            let mut page = page.page(files);
            let message = std::mem::take(&mut page.message);
            let host = page.device.id().cloned().unwrap_or_default();
            let agent = AgentKey {
                host,
                agent: request.agent_id.clone(),
            };
            let made = start.made;
            let mut start = Start {
                agent,
                page,
                input: start.input,
                request,
                // The answer went with the app, and with it which link to
                // the device it was asked on: only one read coming up from
                // now on can say it was not made.
                stage: Stage::Unknown { links: None },
                again: true,
            };
            if made {
                // Its message may have gone just as the app did: it is in
                // that agent's composer, for the person to look.
                let chat = chats.entry(start.chat(profile)).or_default();
                chat.composer.put_back(message);
                continue;
            }
            start.open(profile, message, chats, cx);
            self.starts.push(start);
        }
    }

    /// Keeps what changed: a letter shortly after it, everything else at
    /// once.
    pub(super) fn keep(
        &mut self,
        profile: &ProfileId,
        chats: &BTreeMap<ChatId, Chat>,
        cx: &mut Cx<'_>,
    ) {
        if !matches!(self.keeping.reading, Reading::Done) {
            return;
        }
        let mut files = BTreeMap::new();
        let record = self.record(profile, chats, &mut files);
        let Keeping {
            kept,
            files: held,
            save_at,
            ..
        } = &mut self.keeping;
        if record == *kept {
            *save_at = None;
            return;
        }
        let only_words = self.shown
            && !cx.facts().leaving()
            && record.page.is_some()
            && record.returned == kept.returned
            && record.starts == kept.starts;
        let at = *save_at.get_or_insert(cx.now + SAVE_AFTER_MS);
        if only_words && at > cx.now {
            cx.wake(at);
            return;
        }
        *save_at = None;
        for (hash, file) in &files {
            if held.insert(hash.clone()) {
                cx.effect(Effect::Keep {
                    name: file_name(profile, hash),
                    bytes: Some(file.bytes.to_vec()),
                });
            }
        }
        let empty = record == Record::default();
        cx.effect(Effect::Keep {
            name: record_name(profile),
            bytes: (!empty).then(|| record.encode_to_vec()),
        });
        held.retain(|hash| {
            let named = files.contains_key(hash);
            if !named {
                cx.effect(Effect::Keep {
                    name: file_name(profile, hash),
                    bytes: None,
                });
            }
            named
        });
        *kept = record;
    }

    fn record(
        &self,
        profile: &ProfileId,
        chats: &BTreeMap<ChatId, Chat>,
        files: &mut BTreeMap<Vec<u8>, FileBytes>,
    ) -> Record {
        let written = !self.page.message.is_blank();
        let mut keep = |page: &Page, message: &Message| KeptPage::of(page, message, files);
        Record {
            page: written.then(|| keep(&self.page, &self.page.message)),
            returned: (self.returned.iter())
                .map(|page| keep(page, &page.message))
                .collect(),
            starts: (self.starts.iter())
                .map(|start| {
                    let chat = chats.get(&start.chat(profile));
                    let parcel = start.input.as_ref().and_then(|input| {
                        let chat = chat?;
                        chat.composer.parcel(input)
                    });
                    // With no first message, what is written for the agent
                    // is in its message box until there is an agent.
                    let drafted = chat.filter(|_| start.input.is_none());
                    let drafted = drafted.map(|chat| chat.composer.written());
                    let message = parcel.or(drafted).unwrap_or(&start.page.message);
                    KeptStart {
                        page: Some(keep(&start.page, message)),
                        request: Some(start.request.clone()),
                        input: start.input.clone(),
                        made: matches!(start.stage, Stage::Made),
                    }
                })
                .collect(),
        }
    }
}

impl Record {
    /// The files its messages name, by their hashes.
    fn files(&self) -> BTreeSet<Vec<u8>> {
        use wire::attachment::Of;
        let starts = self.starts.iter().filter_map(|start| start.page.as_ref());
        let pages = self.page.iter().chain(&self.returned).chain(starts);
        pages
            .filter_map(|page| page.message.as_ref())
            .flat_map(|message| &message.attachments)
            .filter_map(|attachment| match &attachment.of {
                Some(Of::Image(blob) | Of::File(blob)) => Some(blob.hash.clone()),
                _ => None,
            })
            .collect()
    }
}

impl KeptPage {
    fn of(page: &Page, message: &Message, files: &mut BTreeMap<Vec<u8>, FileBytes>) -> Self {
        let (draft, bytes) = message.whole();
        files.extend(bytes.into_iter().map(|file| (file.hash.clone(), file)));
        let folder = page.folder.as_ref();
        let agent = page.agent.as_ref();
        Self {
            message: Some(draft),
            name: page.name.words().text.clone(),
            device: page.device.id().cloned(),
            folder: folder.map(|folder| folder.path.clone()),
            in_repository: folder.and_then(|folder| folder.in_repository),
            agent: agent.map(|agent| agent.id.clone()),
            agent_name: agent.map_or_else(String::new, |agent| agent.name.clone()),
            agent_picked: agent.is_some_and(|agent| agent.picked),
            chosen: Some(wire::AgentSettings {
                model: page.chosen.model.clone(),
                effort: page.chosen.effort.clone(),
                permission: page.chosen.permission.clone(),
                mode: page.chosen.mode.clone(),
            }),
            copied: Some(wire::AgentSettings {
                model: page.copied.0.clone(),
                effort: page.copied.1.clone(),
                permission: page.copied.2.clone(),
                ..wire::AgentSettings::default()
            }),
            new_workspace: page.new_workspace,
            why: page.why.clone().map(|why| match why {
                WhyNot::Refused(words) => KeptWhy::Refused(words),
                WhyNot::OutOfReach(words) => KeptWhy::OutOfReach(words.unwrap_or_default()),
                WhyNot::Lost => KeptWhy::Lost(true),
                WhyNot::NotKnown => KeptWhy::NotKnown(true),
            }),
            again: page.again.clone(),
        }
    }

    fn page(self, files: &BTreeMap<Vec<u8>, FileBytes>) -> Page {
        let chosen = self.chosen.unwrap_or_default();
        let copied = self.copied.unwrap_or_default();
        let in_repository = self.in_repository;
        let mut page = Page {
            message: Message::of_whole(self.message.unwrap_or_default(), |hash| {
                files.get(hash).cloned()
            }),
            device: self.device.map_or(Device::Any, Device::On),
            folder: self.folder.map(|path| Folder {
                path,
                in_repository,
            }),
            agent: self.agent.map(|id| Agent {
                id,
                name: self.agent_name,
                picked: self.agent_picked,
            }),
            chosen: NewAgentChoices {
                model: chosen.model,
                effort: chosen.effort,
                permission: chosen.permission,
                mode: chosen.mode,
            },
            copied: (copied.model, copied.effort, copied.permission),
            new_workspace: self.new_workspace,
            why: self.why.map(|why| match why {
                KeptWhy::Refused(words) => WhyNot::Refused(words),
                KeptWhy::OutOfReach(words) => {
                    WhyNot::OutOfReach((!words.is_empty()).then_some(words))
                }
                KeptWhy::Lost(_) => WhyNot::Lost,
                KeptWhy::NotKnown(_) => WhyNot::NotKnown,
            }),
            again: self.again,
            ..Page::default()
        };
        page.name.give(Words::plain(self.name));
        page
    }
}
