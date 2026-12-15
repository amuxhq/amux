//! Words dragged over in a chat. In the feed they are held by its rows, so
//! they stay on their words while it streams; in the tool beside it, by the
//! cells it drew, as that scrolls only under the reader's own hand. Letting
//! go hands the words to the core, which copies them or keeps them for `r`
//! and `c`.

use app_core::kit::ChatId;
use ratatui::layout::Rect;

use crate::chat::selection::{FeedSelection, LineText, Place, Point, ScreenCells, ScreenSelection};

/// How often a drag held past the feed's edge scrolls it by a line.
pub(crate) const EDGE_MS: i64 = 50;

#[derive(Debug)]
pub(crate) enum On {
    Feed(ChatId, FeedSelection),
    Tool(ScreenSelection, ScreenCells),
}

#[derive(Debug)]
pub(crate) struct Selection {
    pub on: On,
    /// The button is up: the words are the core's to copy or quote.
    pub let_go: bool,
    /// Let go in the feed, whose words are read at the next layout, which
    /// may draw rows scrolled out of view to read them.
    pub unread: bool,
    /// The core has held the words since they were let go; once it lets
    /// them go, after a key, so does the screen.
    pub held: bool,
    /// Held past the feed's top (-1) or bottom (1), and when it last moved
    /// a line for it.
    pub edge: Option<(isize, i64)>,
}

impl Selection {
    pub fn new(on: On) -> Selection {
        Selection {
            on,
            let_go: false,
            unread: false,
            held: false,
            edge: None,
        }
    }
}

/// Where the feed was drawn, and which row's line each of its screen lines
/// is.
#[derive(Debug, Default)]
pub(crate) struct FeedDrawn {
    pub rect: Rect,
    pub lines: Vec<Option<(Place, usize, LineText)>>,
}

impl FeedDrawn {
    /// The place in the feed at `(x, y)`, held to the feed's own lines: a
    /// blank line or one past an edge takes the nearest drawn line, its end
    /// from below and its start from above.
    pub fn point(&self, (x, y): (u16, u16)) -> Option<Point> {
        let last = self.lines.len().checked_sub(1)?;
        let row = usize::from(y.saturating_sub(self.rect.y)).min(last);
        let col = usize::from(x.saturating_sub(self.rect.x));
        let at = |row: usize, col: usize| {
            let (place, line, _) = self.lines[row]?;
            Some(Point { place, line, col })
        };
        if y >= self.rect.y {
            if let Some(point) = at(row, col) {
                return Some(point);
            }
            if let Some(above) = (0..row).rev().find_map(|row| at(row, usize::MAX)) {
                return Some(above);
            }
        }
        (row..=last).find_map(|row| at(row, 0))
    }
}
