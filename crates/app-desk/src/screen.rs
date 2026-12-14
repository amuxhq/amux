use app_core::composer::ComposerView;
use app_core::feed::{FeedMoved, FeedRows, FeedView, RulerView};
use app_core::kit::{ChatId, Given, Handed, Shared, move_rows, rows_moved};
use app_core::{FieldId, Gone};

#[derive(Clone, Debug, PartialEq)]
pub struct DeskScreen {
    pub chat: Option<ChatPane>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatPane {
    pub id: ChatId,
    pub rows: FeedRows,
    pub feed: FeedView,
    pub ruler: RulerView,
    /// Why it can no longer be served, if it cannot.
    pub gone: Option<Gone>,
    pub composer: ComposerView,
}

/// A chat come on screen, its rows following on their own.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatOpened {
    pub id: ChatId,
    pub feed: FeedView,
    pub ruler: RulerView,
    /// Why it can no longer be served, if it cannot.
    pub gone: Option<Gone>,
    pub composer: ComposerView,
}

/// What crosses to the native window: only what differs from what it was
/// last handed, applied in order.
#[expect(clippy::large_enum_variant, reason = "made, carried and drawn once")]
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DeskChange {
    /// Another chat, with no rows yet, or none.
    Chat(Option<ChatOpened>),
    Rows(FeedMoved),
    Feed(FeedView),
    Ruler(RulerView),
    Gone(Option<Gone>),
    Composer(ComposerView),
}

impl Handed for DeskScreen {
    type Change = DeskChange;

    fn since(&self, was: Option<&Self>) -> Vec<DeskChange> {
        let was = was.and_then(|was| was.chat.as_ref());
        let Some(now) = &self.chat else {
            return was.map(|_| DeskChange::Chat(None)).into_iter().collect();
        };
        let mut changes = Vec::new();
        let nothing = FeedRows::default();
        let same = was.filter(|was| was.id == now.id);
        let rows = same.map_or(&nothing, |was| &was.rows);
        match same {
            None => changes.push(DeskChange::Chat(Some(ChatOpened {
                id: now.id.clone(),
                feed: now.feed.clone(),
                ruler: now.ruler.clone(),
                gone: now.gone,
                composer: now.composer.clone(),
            }))),
            Some(was) => {
                if was.feed != now.feed {
                    changes.push(DeskChange::Feed(now.feed.clone()));
                }
                if was.ruler != now.ruler {
                    changes.push(DeskChange::Ruler(now.ruler.clone()));
                }
                if was.gone != now.gone {
                    changes.push(DeskChange::Gone(now.gone));
                }
                if was.composer != now.composer {
                    changes.push(DeskChange::Composer(now.composer.clone()));
                }
            }
        }
        if !rows.is(&now.rows) {
            let moved = rows_moved(rows, &now.rows);
            if !moved.is_empty() {
                changes.push(DeskChange::Rows(moved));
            }
        }
        changes
    }

    fn apply(copy: Option<Self>, changes: Vec<DeskChange>) -> Option<Self> {
        let mut copy = copy.unwrap_or(Self { chat: None });
        for change in changes {
            match (change, &mut copy.chat) {
                (DeskChange::Chat(opened), chat) => {
                    *chat = opened.map(|opened| ChatPane {
                        id: opened.id,
                        rows: FeedRows::default(),
                        feed: opened.feed,
                        ruler: opened.ruler,
                        gone: opened.gone,
                        composer: opened.composer,
                    });
                }
                (DeskChange::Rows(moved), Some(chat)) => {
                    let mut rows = (*chat.rows).clone();
                    move_rows(&mut rows, moved);
                    chat.rows = Shared::new(rows);
                }
                (DeskChange::Feed(feed), Some(chat)) => chat.feed = feed,
                (DeskChange::Ruler(ruler), Some(chat)) => chat.ruler = ruler,
                (DeskChange::Gone(gone), Some(chat)) => chat.gone = gone,
                (DeskChange::Composer(composer), Some(chat)) => chat.composer = composer,
                (_, None) => {}
            }
        }
        Some(copy)
    }

    fn fields(&self) -> Vec<(FieldId, Given)> {
        let message = self.chat.as_ref().and_then(|chat| {
            let given = chat.composer.field.clone()?;
            Some((FieldId::Message(chat.id.clone()), given))
        });
        message.into_iter().collect()
    }
}
