//! The review's own keys, while it has them: walking its lines, commenting
//! on the one walked to, and what its header offers.

use app_core::kit::{ChatId, Cx};
use app_core::review::{ReviewAct, ReviewQuestion};
use app_core::{Act, Body, Offer};
use ui_view::{ReviewRow, ReviewRowOf};

use crate::keys::{Code, Key};

/// What a key does in a chat's review; false where it is not the review's,
/// for the tool's own keys to have.
pub(crate) fn key(body: &mut Body, chat: &ChatId, key: Key, cx: &mut Cx<'_>) -> bool {
    let Some(pane) = body.pane(chat, cx.told()) else {
        return false;
    };
    let Some(shown) = pane.parts.review.clone() else {
        return false;
    };
    let act = |act: ReviewAct| Act::Review(chat.clone(), act);
    if key.ctrl || key.alt {
        return false;
    }
    if let Some(question) = &shown.question {
        let (confirm, cancel) = match question {
            ReviewQuestion::Discard {
                confirm, cancel, ..
            }
            | ReviewQuestion::StartOver {
                confirm, cancel, ..
            } => (confirm, cancel),
        };
        match key.code {
            Code::Enter | Code::Char('y') => press(body, confirm, cx),
            Code::Esc | Code::Char('n') => press(body, cancel, cx),
            _ => {}
        }
        return true;
    }
    let Some(page) = shown.page else {
        return false;
    };
    // A comment being written has every key but these, through its field.
    if page.writing.is_some() {
        match key.code {
            Code::Enter => body.act(act(ReviewAct::Save), cx),
            Code::Esc => body.act(act(ReviewAct::Cancel), cx),
            _ => {}
        }
        return true;
    }
    let rows: Vec<&ReviewRow> = pane.review.iter().collect();
    let at = page
        .picked
        .as_ref()
        .and_then(|picked| rows.iter().position(|row| row.key == picked.last));
    let walk = |forward: bool, to: fn(&&ReviewRow) -> bool| {
        let next = |from: usize| match forward {
            true => rows.iter().skip(from).position(to).map(|by| from + by),
            false => rows[..from].iter().rposition(to),
        };
        let from = match at {
            Some(at) if forward => at + 1,
            Some(at) => at,
            None if forward => 0,
            None => rows.len(),
        };
        next(from).map(|to| rows[to].key.clone())
    };
    let picked_file = at.and_then(|at| {
        rows[..=at].iter().rev().find_map(|row| match &row.of {
            ReviewRowOf::File(file) => Some(file.clone()),
            _ => None,
        })
    });
    let to = match key.code {
        Code::Down | Code::Char('j') => walk(true, walkable).map(ReviewAct::Select),
        Code::Up | Code::Char('k') => walk(false, walkable).map(ReviewAct::Select),
        Code::Char(']') => walk(true, head).map(ReviewAct::Select),
        Code::Char('[') => walk(false, head).map(ReviewAct::Select),
        Code::Char('J') => Some(ReviewAct::NextChange),
        Code::Char('K') => Some(ReviewAct::PreviousChange),
        Code::Char('c') => at.map(|_| ReviewAct::Comment),
        // On a file's head Enter folds or opens it; on a line it comments.
        Code::Enter => match at.map(|at| &rows[at].of) {
            Some(ReviewRowOf::File(file)) => Some(ReviewAct::Fold {
                path: file.path.clone(),
                folded: !file.folded,
            }),
            Some(_) => Some(ReviewAct::Comment),
            None => None,
        },
        Code::Char('x') => picked_file.map(|file| ReviewAct::Read {
            path: file.path,
            read: !file.read,
        }),
        Code::Char('s') => {
            let header = page.header.as_ref();
            let other = header.and_then(|header| {
                (header.views.iter()).find(|tab| tab.view != header.view)
            });
            other.map(|tab| ReviewAct::View(tab.view))
        }
        Code::Char('w') => return pressed(body, &page.to_message, cx),
        Code::Char('r') => return pressed(body, &page.refresh, cx),
        Code::Char('S') => return pressed(body, &page.start_over, cx),
        Code::Char('D') => return pressed(body, &shown.discard, cx),
        Code::Esc if page.picked.is_some() => Some(ReviewAct::Unselect),
        _ => return false,
    };
    if let Some(to) = to {
        body.act(act(to), cx);
    }
    true
}

/// A line of code or a file's head: what can be picked to comment on.
fn walkable(row: &&ReviewRow) -> bool {
    matches!(row.of, ReviewRowOf::Line(_) | ReviewRowOf::File(_))
}

fn head(row: &&ReviewRow) -> bool {
    matches!(row.of, ReviewRowOf::File(_))
}

fn press(body: &mut Body, offer: &Offer, cx: &mut Cx<'_>) {
    if let Offer::Ready(act) = offer {
        body.act(act.clone(), cx);
    }
}

/// Presses what is offered; the key is the review's whether or not it is.
fn pressed(body: &mut Body, offer: &Offer, cx: &mut Cx<'_>) -> bool {
    press(body, offer, cx);
    true
}
