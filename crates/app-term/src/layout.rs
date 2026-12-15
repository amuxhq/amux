//! How this device lays the terminal out, kept between runs: whether words
//! dragged over are copied as they are let go, and which chats have their
//! overview open. A person's preference, shared by every terminal on the
//! device and by no other kind of app.
//!
//! Kept as lines of text: `copy off`, then one line a chat whose overview
//! is open, `<profile> <host> <agent> <when>` in hex and milliseconds.

use std::collections::BTreeMap;

use app_core::AgentKey;
use app_core::kit::{ChatId, Cx, Effect, Ms};

const NAME: &str = "term/layout";
/// How many chats' overviews are remembered: a chat deleted elsewhere is
/// never named to this device, so the list is bounded by age instead.
pub const CHATS_KEPT: usize = 200;

#[derive(Debug)]
pub struct Layout {
    pub copy_on_select: bool,
    /// Each chat whose overview is open, with when that was last changed.
    overviews: BTreeMap<ChatId, Ms>,
    read: Read,
}

#[derive(Debug, PartialEq, Eq)]
enum Read {
    NotAsked,
    Asked,
    Done,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            copy_on_select: true,
            overviews: BTreeMap::new(),
            read: Read::NotAsked,
        }
    }
}

impl Layout {
    pub fn overview(&self, chat: &ChatId) -> bool {
        self.overviews.contains_key(chat)
    }

    pub fn set_overview(&mut self, chat: &ChatId, open: bool, cx: &mut Cx<'_>) {
        match open {
            true => self.overviews.insert(chat.clone(), cx.now),
            false => self.overviews.remove(chat),
        };
        self.keep(cx);
    }

    pub fn keep(&mut self, cx: &mut Cx<'_>) {
        if self.overviews.len() > CHATS_KEPT {
            let mut ages: Vec<Ms> = self.overviews.values().copied().collect();
            ages.sort_unstable_by(|a, b| b.cmp(a));
            let oldest = ages[CHATS_KEPT - 1];
            self.overviews.retain(|_, at| *at >= oldest);
        }
        let mut text = String::new();
        if !self.copy_on_select {
            text.push_str("copy off\n");
        }
        for (chat, at) in &self.overviews {
            let line = [&chat.profile, &chat.agent.host, &chat.agent.agent].map(|b| hex(b));
            text.push_str(&format!("{} {} {} {at}\n", line[0], line[1], line[2]));
        }
        cx.effect(Effect::Keep {
            name: NAME.to_owned(),
            bytes: Some(text.into_bytes()),
        });
    }

    /// Reads what was kept, once, as the app starts.
    pub fn settle(&mut self, cx: &mut Cx<'_>) {
        match self.read {
            Read::NotAsked => {
                self.read = Read::Asked;
                cx.effect(Effect::ReadKept {
                    name: NAME.to_owned(),
                });
            }
            Read::Asked => {
                if let Some(bytes) = cx.kept(NAME) {
                    self.read = Read::Done;
                    self.load(&String::from_utf8_lossy(&bytes.unwrap_or_default()));
                }
            }
            Read::Done => {}
        }
    }

    fn load(&mut self, text: &str) {
        for line in text.lines() {
            if line == "copy off" {
                self.copy_on_select = false;
                continue;
            }
            let parts: Vec<&str> = line.split(' ').collect();
            let [profile, host, agent, at] = parts[..] else {
                continue;
            };
            let (Some(profile), Some(host), Some(agent), Ok(at)) =
                (unhex(profile), unhex(host), unhex(agent), at.parse())
            else {
                continue;
            };
            let chat = ChatId {
                profile,
                agent: AgentKey { host, agent },
            };
            self.overviews.entry(chat).or_insert(at);
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}
