//! Whether words dragged over are copied as they are let go: a person's
//! preference, kept between runs, shared by every terminal on the device and
//! by no other kind of app. Which chats have their overview open is the
//! card's to keep.
//!
//! Kept as text: `copy off`, or nothing.

use app_core::kit::{Cx, Effect};

const NAME: &str = "term/layout";

#[derive(Debug)]
pub struct Layout {
    pub copy_on_select: bool,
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
            read: Read::NotAsked,
        }
    }
}

impl Layout {
    pub fn keep(&mut self, cx: &mut Cx<'_>) {
        let text = match self.copy_on_select {
            true => "",
            false => "copy off\n",
        };
        cx.effect(Effect::Keep {
            name: NAME.to_owned(),
            bytes: Some(text.as_bytes().to_vec()),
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
                    let text = String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned();
                    self.copy_on_select = !text.lines().any(|line| line == "copy off");
                }
            }
            Read::Done => {}
        }
    }
}
