use app_core::composer::ComposerView;
use app_core::feed::FeedView;
use app_core::kit::{ChatId, Given, Handed, RowsMoved, Shared, move_rows, rows_moved};
use app_core::{FieldId, HasFields};
use ui_view::Row;

#[derive(Clone, Debug, PartialEq)]
pub struct DeskScreen {
    pub chat: Option<ChatPane>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatPane {
    pub id: ChatId,
    pub feed: FeedView,
    pub composer: ComposerView,
}

/// What crosses to the native window: only what differs from what it was
/// last handed. Applied in order.
#[derive(Clone, Debug)]
pub enum DeskChange {
    Chat(Option<Box<ChatPane>>),
    /// The same chat's rows. What else stands around them is in `Feed`.
    Rows(RowsMoved<Row>),
    Feed(FeedView),
    Composer(Box<ComposerView>),
}

impl HasFields for DeskScreen {
    fn fields(&self) -> Vec<(FieldId, Given)> {
        let message = self.chat.as_ref().and_then(|chat| {
            let given = chat.composer.field.clone()?;
            Some((FieldId::Message(chat.id.clone()), given))
        });
        message.into_iter().collect()
    }
}

/// The feed with none of its rows, which travel on their own.
fn around(feed: &FeedView) -> FeedView {
    FeedView {
        rows: Shared::default(),
        ..feed.clone()
    }
}

impl Handed for DeskScreen {
    type Change = DeskChange;

    fn since(&self, was: Option<&Self>) -> Vec<DeskChange> {
        let was = was.and_then(|was| was.chat.as_ref());
        let (Some(was), Some(now)) = (was, &self.chat) else {
            return match (was, &self.chat) {
                (None, None) => Vec::new(),
                (_, now) => vec![DeskChange::Chat(now.clone().map(Box::new))],
            };
        };
        if was.id != now.id {
            return vec![DeskChange::Chat(Some(Box::new(now.clone())))];
        }
        let mut changes = Vec::new();
        if !was.feed.rows.is(&now.feed.rows) {
            let moved = rows_moved(&was.feed.rows, &now.feed.rows);
            if !moved.is_empty() {
                changes.push(DeskChange::Rows(moved));
            }
        }
        let feed = around(&now.feed);
        if around(&was.feed) != feed {
            changes.push(DeskChange::Feed(feed));
        }
        if was.composer != now.composer {
            changes.push(DeskChange::Composer(Box::new(now.composer.clone())));
        }
        changes
    }

    fn apply(copy: Option<Self>, changes: Vec<DeskChange>) -> Option<Self> {
        let mut copy = copy.unwrap_or(Self { chat: None });
        for change in changes {
            if let DeskChange::Chat(chat) = change {
                copy.chat = chat.map(|chat| *chat);
                continue;
            }
            let Some(chat) = &mut copy.chat else { continue };
            match change {
                DeskChange::Chat(_) => {}
                DeskChange::Rows(moved) => {
                    let mut rows = (*chat.feed.rows).clone();
                    move_rows(&mut rows, moved);
                    chat.feed.rows = Shared::new(rows);
                }
                DeskChange::Feed(feed) => {
                    let rows = std::mem::take(&mut chat.feed.rows);
                    chat.feed = FeedView { rows, ..feed };
                }
                DeskChange::Composer(composer) => chat.composer = *composer,
            }
        }
        Some(copy)
    }
}
