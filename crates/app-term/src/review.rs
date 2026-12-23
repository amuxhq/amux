//! The review's own keys, while it has them: walking its lines, gaps and
//! comments, commenting on the one walked to, and what its header offers.

use app_core::kit::{ChatId, Cx};
use app_core::review::{ReviewAct, ReviewQuestion, ReviewRow, ReviewRowOf};
use app_core::{Act, Body, Offer, ReviewCommentAt, ReviewCommentState};

use crate::keys::{Code, Key};

/// What a key does in a chat's review; false where it is not the review's,
/// for the tool's own keys to have.
pub(crate) fn key(
    body: &mut Body,
    chat: &ChatId,
    focus: &mut Option<String>,
    marking: &mut bool,
    key: Key,
    cx: &mut Cx<'_>,
) -> bool {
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
            }
            | ReviewQuestion::Delete { confirm, cancel } => (confirm, cancel),
        };
        match key.code {
            Code::Enter | Code::Char('y') => press(body, confirm, cx),
            Code::Esc | Code::Char('n') => press(body, cancel, cx),
            _ => {}
        }
        return true;
    }
    let Some(page) = shown.page else {
        // A sent round, read only: R goes back to the review as it is now.
        if key.code == Code::Char('R')
            && let Some(round) = &shown.round
        {
            press(body, &round.to_review, cx);
            return true;
        }
        return false;
    };
    if page.picked.is_none() || focus.is_some() {
        *marking = false;
    }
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
    if focus
        .as_deref()
        .is_some_and(|key| !rows.iter().any(|row| row.key == key))
    {
        *focus = None;
    }
    let at = focus
        .as_deref()
        .and_then(|key| rows.iter().position(|row| row.key == key))
        .or_else(|| {
            page.picked
                .as_ref()
                .and_then(|picked| rows.iter().position(|row| row.key == picked.last))
        });
    let walk = |forward: bool, to: fn(&&ReviewRow) -> bool| -> Option<usize> {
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
        next(from)
    };
    let picked_file = at.and_then(|at| {
        rows[..=at].iter().rev().find_map(|row| match &row.of {
            ReviewRowOf::File(file) => Some(file.clone()),
            _ => None,
        })
    });
    match key.code {
        // While marking, the arrows stretch what is picked over lines.
        Code::Down | Code::Char('j') | Code::Up | Code::Char('k') if *marking => {
            let forward = matches!(key.code, Code::Down | Code::Char('j'));
            if let Some(to) = walk(forward, |row| matches!(row.of, ReviewRowOf::Line(_))) {
                body.act(act(ReviewAct::Extend(rows[to].key.clone())), cx);
            }
            return true;
        }
        Code::Char('v') => {
            if page.picked.is_some() && focus.is_none() {
                *marking = !*marking;
            }
            return true;
        }
        Code::Down | Code::Char('j') | Code::Up | Code::Char('k') => {
            let forward = matches!(key.code, Code::Down | Code::Char('j'));
            if let Some(to) = walk(forward, walkable) {
                let target = rows[to];
                if matches!(target.of, ReviewRowOf::Line(_) | ReviewRowOf::File(_)) {
                    *focus = None;
                    body.act(act(ReviewAct::Select(target.key.clone())), cx);
                } else {
                    *focus = Some(target.key.clone());
                    if page.picked.is_some() {
                        body.act(act(ReviewAct::Unselect), cx);
                    }
                }
            }
            return true;
        }
        Code::Char(']') | Code::Char('[') => {
            let forward = key.code == Code::Char(']');
            if let Some(to) = walk(forward, head) {
                *focus = None;
                body.act(act(ReviewAct::Select(rows[to].key.clone())), cx);
            }
            return true;
        }
        Code::Char('e') => {
            if let Some(ReviewRowOf::Comment(comment)) = at.map(|at| &rows[at].of)
                && let Some(offers) = page.comments.iter().find(|one| one.id == comment.id)
            {
                *focus = None;
                press(body, &offers.edit, cx);
            }
            return true;
        }
        Code::Char('d') | Code::Backspace | Code::Delete => {
            if let Some(ReviewRowOf::Comment(comment)) = at.map(|at| &rows[at].of)
                && let Some(offers) = page.comments.iter().find(|one| one.id == comment.id)
            {
                *focus = None;
                press(body, &offers.delete, cx);
            }
            return true;
        }
        _ => {}
    }
    let to = match key.code {
        Code::Char('J') => {
            *focus = None;
            Some(ReviewAct::NextChange)
        }
        Code::Char('K') => {
            *focus = None;
            Some(ReviewAct::PreviousChange)
        }
        Code::Char('c') => {
            *marking = false;
            page.picked.as_ref().map(|_| ReviewAct::Comment)
        }
        // On a file's head Enter folds or opens it; on a gap it expands it;
        // on a comment it edits a draft or toggles a folded/outdated one;
        // on a line it comments.
        Code::Enter => match at.map(|at| &rows[at].of) {
            Some(ReviewRowOf::File(file)) => {
                *focus = None;
                Some(ReviewAct::Fold {
                    path: file.path.clone(),
                    folded: !file.folded,
                })
            }
            Some(ReviewRowOf::Line(_)) => Some(ReviewAct::Comment),
            Some(ReviewRowOf::Break(gap)) => {
                let lines = gap
                    .all
                    .as_ref()
                    .or_else(|| gap.whole.as_ref().map(|whole| &whole.lines))
                    .or(gap.up.as_ref())
                    .or(gap.down.as_ref());
                lines.map(|lines| {
                    *focus = None;
                    ReviewAct::Lines {
                        path: gap.path.clone(),
                        start: lines.start,
                        end: lines.end,
                    }
                })
            }
            Some(ReviewRowOf::Comment(comment)) => {
                if comment.folded {
                    Some(ReviewAct::Toggle(comment.id.clone()))
                } else if comment.state == ReviewCommentState::Draft {
                    if let Some(offers) = page.comments.iter().find(|one| one.id == comment.id) {
                        *focus = None;
                        press(body, &offers.edit, cx);
                    }
                    return true;
                } else if matches!(comment.at, ReviewCommentAt::Outdated) {
                    Some(ReviewAct::Toggle(comment.id.clone()))
                } else {
                    None
                }
            }
            _ => None,
        },
        // A few lines at both ends of hidden ones.
        Code::Char('+') => {
            if let Some(ReviewRowOf::Break(gap)) = at.map(|at| &rows[at].of) {
                let ends = [gap.up.as_ref(), gap.down.as_ref()];
                let lines: Vec<_> = match ends.iter().flatten().count() {
                    0 => gap.all.iter().collect(),
                    _ => ends.into_iter().flatten().collect(),
                };
                for lines in lines {
                    body.act(
                        act(ReviewAct::Lines {
                            path: gap.path.clone(),
                            start: lines.start,
                            end: lines.end,
                        }),
                        cx,
                    );
                }
            }
            return true;
        }
        // Only the file's changes again.
        Code::Char('-') => match at.map(|at| &rows[at].of) {
            Some(ReviewRowOf::Break(gap)) => Some(ReviewAct::OnlyChanges(gap.path.clone())),
            _ => picked_file.map(|file| ReviewAct::OnlyChanges(file.path)),
        },
        Code::Char('x') => picked_file.map(|file| ReviewAct::Read {
            path: file.path,
            read: !file.read,
        }),
        Code::Char('s') => {
            let header = page.header.as_ref();
            let other =
                header.and_then(|header| (header.views.iter()).find(|tab| tab.view != header.view));
            other.map(|tab| ReviewAct::View(tab.view))
        }
        Code::Char('w') => return pressed(body, &page.to_message, cx),
        Code::Char('r') => return pressed(body, &page.refresh, cx),
        Code::Char('S') => return pressed(body, &page.start_over, cx),
        Code::Char('D') => return pressed(body, &shown.discard, cx),
        Code::Esc if focus.take().is_some() => return true,
        Code::Esc if *marking => {
            *marking = false;
            Some(ReviewAct::Unselect)
        }
        Code::Esc if page.picked.is_some() => Some(ReviewAct::Unselect),
        _ => return false,
    };
    if let Some(to) = to {
        body.act(act(to), cx);
    }
    true
}

/// A line of code, a file's head, a hidden-lines break, or a comment:
/// everything the arrows walk in the review.
fn walkable(row: &&ReviewRow) -> bool {
    matches!(
        row.of,
        ReviewRowOf::Line(_)
            | ReviewRowOf::File(_)
            | ReviewRowOf::Break(_)
            | ReviewRowOf::Comment(_)
    )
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

/// Goes to the first thing the review's search found: a file by its name,
/// then a function or type, then a changed line.
pub(crate) fn first_found(body: &mut Body, chat: &ChatId, cx: &mut Cx<'_>) {
    let Some(pane) = body.pane(chat, cx.told()) else {
        return;
    };
    let Some(page) = pane
        .parts
        .review
        .as_ref()
        .and_then(|shown| shown.page.as_ref())
    else {
        return;
    };
    let found = &page.found;
    let to = found
        .files
        .first()
        .map(|file| (file.path.clone(), None))
        .or_else(|| {
            found.definitions.first().map(|found| {
                (
                    found.path.clone(),
                    Some(found.target.clone()).filter(|t| !t.is_empty()),
                )
            })
        })
        .or_else(|| {
            found.lines.first().map(|found| {
                (
                    found.path.clone(),
                    Some(found.target.clone()).filter(|t| !t.is_empty()),
                )
            })
        });
    if let Some((path, row)) = to {
        body.act(Act::Review(chat.clone(), ReviewAct::GoTo { path, row }), cx);
    }
}
