//! What an agent changed, read and commented on: every file of the change in
//! one list, each under its head, and over the end of it what is picked, the
//! comment being written, or the way on to the message that sends them.

mod map;
mod rows;

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use app_core::kit::{ChatId, Memo};
use app_core::review::{
    ReviewAct, ReviewPageView, ReviewRoundView, ReviewRows, ReviewShown, ReviewSpot,
    ReviewWritingView, SeatAt, WrittenOf,
};
use app_core::{Act, FieldId, ReviewBanner, ReviewRow, ReviewRowOf, ReviewView};
use app_phone::PhoneScreen;
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{Align, El, Offer, column, hosted, mark, maybe, nothing, row, scroll, words};
use gui::list::{Go, Pick, Reading, RowId, Spot, To, list_of};
use gui::text::span;
use ui_parts::lines::Set;
use ui_parts::notices::not_done;
use ui_parts::said::{count_of, offer};
use ui_parts::{icons, review as say};

use self::rows::{Shown, code_row, is_head, path_of, snippet};
use crate::FromApp;
use crate::controls::{Tone, button, panel, segmented};
use crate::does::Do;
use crate::fields::{Written, number};
use crate::foot::{about, bar, over_foot, send, shuts, whole_bar};
use crate::look::*;

/// The most lines of a comment that show.
const LINES: f32 = 6.0;

fn act(chat: &ChatId, act: ReviewAct) -> Do {
    Act::Review(chat.clone(), act).into()
}

fn does(chat: &ChatId, it: ReviewAct) -> Offer<Do> {
    Offer::Ready(act(chat, it))
}

/// The rows of the review last shown, with what stands above them. A long
/// change's are gone through once for each change of them, not for each frame.
#[derive(Default)]
pub struct Entries(Memo<(ReviewRows, bool), Vec<Entry>>);

#[derive(Clone, Debug, PartialEq)]
enum Entry {
    /// What the page says of the whole change, over its files.
    Above,
    Row(Arc<ReviewRow>),
}

impl Entry {
    fn row(&self) -> Option<&Arc<ReviewRow>> {
        match self {
            Entry::Above => None,
            Entry::Row(row) => Some(row),
        }
    }

    fn id(&self) -> RowId {
        match self {
            Entry::Above => RowId::of("above"),
            Entry::Row(row) => RowId::of(&row.key),
        }
    }
}

/// What stands above the files, and goes with them.
#[derive(Clone, PartialEq)]
struct Above {
    look: Rc<Look>,
    chat: ChatId,
    /// The views there are, and the one shown.
    views: Vec<ReviewView>,
    view: ReviewView,
    banners: Vec<ReviewBanner>,
    refresh: app_core::Offer,
    /// Why there is no change, or that it is being fetched.
    says: Option<&'static str>,
}

#[derive(PartialEq)]
enum Value {
    Above(Rc<Above>),
    Row(Box<Shown>),
}

pub fn review(screen: &PhoneScreen, id: &ChatId, app: &FromApp) -> El<Do> {
    let Some(chat) = screen.chats.get(id) else {
        return nothing();
    };
    match chat.parts.review.as_ref() {
        Some(ReviewShown {
            round: Some(it), ..
        }) => round(id, it, &chat.review, app),
        Some(
            shown @ ReviewShown {
                page: Some(page), ..
            },
        ) => {
            let trouble = shown.trouble.as_ref().map(|it| not_done(&it.why));
            changes(id, page, &chat.review, trouble, app)
        }
        _ => column([words(span(say::OPENING, app.look.body, MUTED))])
            .pads(app.around.clear())
            .pad_xy(MARGIN, 16.0),
    }
}

/// The review whose map is up over it.
pub fn mapped<'a>(screen: &'a PhoneScreen, id: &ChatId) -> Option<&'a ReviewPageView> {
    let shown = screen.chats.get(id)?.parts.review.as_ref()?;
    shown.page.as_ref().filter(|page| page.map)
}

pub fn map(
    screen: &PhoneScreen,
    id: &ChatId,
    page: &ReviewPageView,
    app: &FromApp,
) -> (El<Do>, Vec<Written>) {
    let map = &screen.chats[id].parts.review_map;
    (map::map(id, page, map, app), map::written(id, page))
}

/// The field a comment is written in.
pub fn written(screen: &PhoneScreen, id: &ChatId) -> Vec<Written> {
    let shown = screen.chats.get(id).and_then(|it| it.parts.review.as_ref());
    let writing = shown.and_then(|it| it.page.as_ref()?.writing.as_ref());
    let written = writing.map(|it| {
        let hint = say::comment_on(it.first, it.last);
        Written::new(FieldId::ReviewComment(id.clone()), it.field.clone(), &hint)
    });
    written.into_iter().collect()
}

fn changes(
    id: &ChatId,
    page: &ReviewPageView,
    rows: &ReviewRows,
    trouble: Option<String>,
    app: &FromApp,
) -> El<Do> {
    let look = app.look;
    let foot = match (&page.writing, &page.picked) {
        (Some(writing), _) => Some(editor(look, id, writing, rows)),
        (None, Some(picked)) => {
            let count = say::picked(picked);
            let said = words(span(count, look.body, MUTED)).lines(1);
            let away = shuts(look, "Unselect", does(id, ReviewAct::Unselect));
            Some(bar(look, [away, said], "Comment", offer(&picked.comment)))
        }
        (None, None) => {
            let drafts = page.header.as_ref().map_or(0, |header| header.drafts);
            let to = offer(&page.to_message);
            (drafts > 0 && !matches!(to, Offer::Hidden)).then(|| {
                let said = count_of(drafts, "comment");
                let about = about(look, icons::MESSAGE_SQUARE_TEXT, said);
                bar(look, [about], "Write Message", to)
            })
        }
    };
    let trouble = trouble.map(|said| {
        let said = words(span(said, look.detail, REMOVED)).selects();
        panel(look, [column([said]).pad_xy(16.0, 12.0)])
    });
    let writes = page.writing.is_some();
    over_foot(app, [trouble, foot], writes, |clear| {
        code_rows(id, page, rows, app, clear)
    })
}

/// Which of the page's rows are picked, and how to say where the reader is.
fn code_rows(
    id: &ChatId,
    page: &ReviewPageView,
    rows: &ReviewRows,
    app: &FromApp,
    clear: [f32; 4],
) -> El<Do> {
    let look = app.look;
    let header = page.header.as_ref();
    let views: Vec<ReviewView> = header.map_or(Vec::new(), |header| {
        header.views.iter().map(|tab| tab.view).collect()
    });
    let any = rows.iter().next().is_some();
    let above = Above {
        look: look.clone(),
        chat: id.clone(),
        view: header.map_or(ReviewView::All, |header| header.view),
        views: if views.len() > 1 { views } else { Vec::new() },
        banners: page.banners.clone(),
        refresh: page.refresh.clone(),
        says: match page.empty {
            _ if page.opening => Some(say::OPENING),
            Some(empty) => Some(say::empty(empty)),
            None => None,
        },
    };
    let is_above = !above.views.is_empty() || !above.banners.is_empty() || above.says.is_some();
    let above = Rc::new(above);
    // The rows picked are one stretch of one file.
    let ahead = u32::from(is_above);
    let picked = page.picked.as_ref();
    let picked = picked.map(|it| it.at + ahead..it.at + ahead + it.rows);
    let fresh = page.fresh.as_ref().map(|fresh| {
        let rows: HashSet<String> = fresh.rows.iter().cloned().collect();
        (fresh.n, rows)
    });
    let style = Rc::new(rows::Style {
        look: look.clone(),
        chat: id.clone(),
        set: Set::of(look.parts.numbers, look.code_size, rows.last_line()),
        // In the view of just that, every file is.
        since: header.is_some_and(|it| it.rounds > 0 && it.view == ReviewView::All),
        fixed: false,
    });
    let (here, comments, drawn) = (page.here.clone(), page.comments.clone(), style.clone());
    let value = move |rows: &[Entry], at: usize| {
        let Entry::Row(row) = &rows[at] else {
            return Value::Above(above.clone());
        };
        let mut shown = Shown::of(row.clone(), drawn.clone());
        shown.picked = picked.as_ref().is_some_and(|it| it.contains(&(at as u32)));
        match &row.of {
            ReviewRowOf::File(head) => {
                let here = here.as_ref().filter(|here| here.path == head.path);
                shown.scope = here.and_then(|here| here.scope.last().cloned());
                shown.line = here.and_then(|here| here.line);
            }
            ReviewRowOf::Comment(comment) => {
                shown.offers = comments.iter().find(|it| it.id == comment.id).cloned();
            }
            ReviewRowOf::Line(_) => {
                let fresh = fresh.as_ref();
                let fresh = fresh.filter(|(_, rows)| rows.contains(&row.key));
                shown.fresh = fresh.map(|(n, _)| *n);
            }
            _ => {}
        }
        Value::Row(Box::new(shown))
    };
    let asked = page.jump.as_ref().map(|jump| jump.n);
    let jump = page.jump.as_ref().map(|jump| {
        let to = To::Row {
            row: RowId::of(&jump.row),
            at: match jump.near {
                true => Spot::Near,
                false => Spot::Line(jump.below as f32),
            },
            glides: false,
        };
        Go::once(jump.n, to)
    });
    let about = page.writing.as_ref().and_then(|it| it.under.as_ref());
    let (told, chosen) = (id.clone(), id.clone());
    let mut list = list_of(
        ("review", id),
        entries(app, rows, is_above),
        Entry::id,
        value,
        shown_row,
    )
    .heads(|entry| entry.row().is_some_and(is_head))
    .notices(|entry| *entry == Entry::Above)
    .about(style.set.tall())
    .in_sight(about.map(RowId::of))
    .go(jump)
    .tells(move |reading| vec![act(&told, reads(&reading, asked))]);
    if any {
        list = list.picks(move |pick| Some(act(&chosen, picks(&pick)?)));
    }
    if let Some(jump) = jump {
        list = list.starts(move |_| jump.to);
    }
    let [top, right, bottom, left] = clear;
    let clear = [top + app.around.kept(), right, bottom, left];
    list.el().pads(clear).name("The changes")
}

fn entries(app: &FromApp, rows: &ReviewRows, is_above: bool) -> app_core::kit::Shared<Vec<Entry>> {
    app.kept.review.0.get((rows.clone(), is_above), || {
        let above = is_above.then_some(Entry::Above);
        let rows = rows.shared().cloned().map(Entry::Row);
        above.into_iter().chain(rows).collect()
    })
}

/// Where the reader is, for the core: all of it once they rest, and only
/// the row at the top on the way. `asked` is the jump they were asked to make.
fn reads(reading: &Reading<'_, Entry>, asked: Option<u64>) -> ReviewAct {
    let at = reading.row.and_then(Entry::row);
    if let Some(row) = at.filter(|_| !reading.rests) {
        return ReviewAct::Passing(row.key.clone());
    }
    let mut files: Vec<String> = Vec::new();
    for row in reading.seen.iter().filter_map(Entry::row) {
        if files.last().is_none_or(|last| last != path_of(row)) {
            files.push(path_of(row).to_owned());
        }
    }
    ReviewAct::Reading {
        at: at.map(|row| ReviewSpot {
            row: row.key.clone(),
            below: reading.below.round() as i32,
        }),
        files,
        jump: asked.filter(|n| reading.went_for(n)).unwrap_or(0),
    }
}

/// A tap picks a line, or stretches what is picked to it. A finger that rests
/// on one picks that, and on from there.
fn picks(pick: &Pick<'_, Entry>) -> Option<ReviewAct> {
    let line = |entry: &Entry| {
        let row = entry.row()?;
        matches!(row.of, ReviewRowOf::Line(_)).then(|| row.key.clone())
    };
    let (from, to) = (line(pick.from)?, line(pick.to)?);
    Some(match pick.dragged {
        false => ReviewAct::Tap(to),
        true if from == to => ReviewAct::Select(to),
        true => ReviewAct::Extend(to),
    })
}

fn shown_row(value: &Value) -> El<Do> {
    match value {
        Value::Above(above) => above_files(above),
        Value::Row(shown) => code_row(shown),
    }
}

fn above_files(above: &Above) -> El<Do> {
    let look = &above.look;
    let views = (!above.views.is_empty()).then(|| {
        let views = above.views.iter().map(|view| {
            let does = does(&above.chat, ReviewAct::View(*view));
            (say::view(*view), *view == above.view, does)
        });
        segmented(look, "Shown", views)
    });
    let banners = above.banners.iter();
    let banners = banners.map(|it| banner(look, it, &above.refresh));
    let says = above.says.map(|said| {
        let said = words(span(said, look.body, MUTED));
        said.pad_xy(0.0, 6.0)
    });
    column(
        views
            .into_iter()
            .chain(banners)
            .chain(says)
            .collect::<Vec<_>>(),
    )
    .gap(10.0)
    .pad_xy(MARGIN, 10.0)
}

fn banner_icon(banner: &ReviewBanner) -> Drawing {
    match banner {
        ReviewBanner::ChangedSinceYouStarted | ReviewBanner::ChangedSince => icons::REFRESH_CW,
        ReviewBanner::MovedDrafts { .. } => icons::CORNER_DOWN_RIGHT,
        ReviewBanner::MergeUnderway => icons::GIT_BRANCH,
        ReviewBanner::RoundGone => icons::TRIANGLE_ALERT,
        ReviewBanner::SnapshotFailed { .. } => icons::CIRCLE_ALERT,
        ReviewBanner::Unreachable => icons::OFFLINE,
        ReviewBanner::NotARepository => icons::FOLDER,
    }
}

fn banner(look: &Look, it: &ReviewBanner, refresh: &app_core::Offer) -> El<Do> {
    let does = say::banner_action(it).map(|name| (name, offer(refresh)));
    let does = does.filter(|(_, does)| *does != Offer::Hidden);
    column([
        row([
            mark(banner_icon(it), look.grown(18.0), INK).stiff(),
            words(span(say::banner(it), look.detail, INK))
                .selects()
                .grow(),
        ])
        .gap(10.0)
        .cross(Align::Start),
        maybe(does, |(name, does)| {
            row([button(look, name, Tone::Beside, does)])
        }),
    ])
    .gap(10.0)
    .pad(14.0)
    // On white it needs no ground to be told from the files under it.
    .fill(Shade::hex(0xFFFFFF, 0x1C1C1E))
    .round(CONTROL)
}

/// The words of a comment, over the keyboard. What it is about stays where
/// it is in the list, or is shown here where the list has it no more.
fn editor(look: &Rc<Look>, id: &ChatId, view: &ReviewWritingView, rows: &ReviewRows) -> El<Do> {
    let line = look.grown(22.0);
    let field = hosted(number(&FieldId::ReviewComment(id.clone())))
        .least(0.0, line)
        .most_height(line * LINES)
        .takes_keys(Some((&view.path, view.first, view.last)))
        .name("Comment");
    let changes = view.of != WrittenOf::New;
    let note = say::writing(view);
    let old = (view.at == SeatAt::Changed).then(|| {
        let last = view.last.unwrap_or(0).max(rows.last_line());
        let set = Set::of(look.parts.numbers, look.code_size, last);
        snippet(look, set, &view.code)
    });
    let heading = changes.then(|| {
        let delete = offer(&view.delete);
        let said = match view.of {
            WrittenOf::Sent { .. } => "Sent",
            _ => "Draft",
        };
        row([
            words(span(said, look.caption, MUTED)).lines(1).grow(),
            maybe((delete != Offer::Hidden).then_some(delete), |delete| {
                button(look, "Delete", Tone::Destroys, delete)
                    .border(0.0, LINE)
                    .height(look.grown(32.0))
                    .stiff()
            }),
        ])
        .pads([4.0, 0.0, 0.0, 16.0])
    });
    let about = (!note.is_empty() || old.is_some() || view.failed.is_some()).then(|| {
        column([
            maybe((!note.is_empty()).then_some(note), |note| {
                words(span(note, look.caption, MUTED))
            }),
            maybe(old, |old| old),
            maybe(view.failed.as_ref(), |why| {
                words(span(not_done(why), look.caption, REMOVED)).selects()
            }),
        ])
        .gap(6.0)
        .pads([12.0, 16.0, 0.0, 16.0])
    });
    let name = if changes { "Save" } else { "Comment" };
    let writes = row([
        shuts(look, "Cancel", offer(&view.cancel)).level(Align::End),
        column([field]).pad_xy(0.0, 12.0).grow(),
        send(look, name, changes, offer(&view.save)).level(Align::End),
    ])
    .gap(8.0)
    .pads([0.0, 8.0, 0.0, 4.0]);
    let writes = column([
        maybe(heading, |heading| heading),
        maybe(about, |about| about),
        writes,
    ]);
    panel(look, [writes]).leads_to_field()
}

/// A round that was sent, as it was.
fn round(id: &ChatId, round: &ReviewRoundView, rows: &ReviewRows, app: &FromApp) -> El<Do> {
    let look = app.look;
    let to_review = offer(&round.to_review);
    let foot = (to_review != Offer::Hidden).then(|| whole_bar(look, "Open the Review", to_review));
    over_foot(app, [foot], false, |clear| {
        if let Some(why) = round.why {
            let [top, right, bottom, left] = clear;
            let text = round.text.clone().unwrap_or_default();
            let read = column([
                words(span(say::instead(why), look.detail, MUTED)),
                words(span(text, look.body, INK)).selects(),
            ])
            .gap(12.0)
            .pads([top + 8.0, right + MARGIN, bottom, left + MARGIN]);
            return scroll(("round", id, round.number), read);
        }
        let above = Rc::new(Above {
            look: look.clone(),
            chat: id.clone(),
            views: Vec::new(),
            view: ReviewView::All,
            banners: round.banners.clone(),
            refresh: app_core::Offer::Hidden,
            says: round.opening.then_some(say::OPENING),
        });
        let is_above = !above.banners.is_empty() || above.says.is_some();
        let style = Rc::new(rows::Style {
            look: look.clone(),
            chat: id.clone(),
            set: Set::of(look.parts.numbers, look.code_size, rows.last_line()),
            since: false,
            fixed: true,
        });
        let tall = style.set.tall();
        let value = move |rows: &[Entry], at: usize| match &rows[at] {
            Entry::Above => Value::Above(above.clone()),
            Entry::Row(row) => Value::Row(Box::new(Shown::of(row.clone(), style.clone()))),
        };
        list_of(
            ("round", id, round.number),
            entries(app, rows, is_above),
            Entry::id,
            value,
            shown_row,
        )
        .heads(|entry| entry.row().is_some_and(is_head))
        .about(tall)
        .el()
        .pads(clear)
        .name("The round")
    })
}
