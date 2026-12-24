//! The rows of a change: a file's head, its lines, those left out between
//! them, and the comments on it.

use std::rc::Rc;
use std::sync::Arc;

use app_core::files::{FilesAct, FilesOf};
use app_core::kit::ChatId;
use app_core::review::{ReviewAct, ReviewCommentOffers};
use app_core::{
    Act, FileStatus, ReviewBreak, ReviewCodeLine, ReviewCommentAt, ReviewCommentRow,
    ReviewCommentState, ReviewFileHead, ReviewLines, ReviewRow, ReviewRowOf,
};
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{Align, El, Item, Offer, column, layers, mark, maybe, nothing, row, words};
use gui::list::RowId;
use gui::text::span;
use ui_parts::lines::{Set, changed};
use ui_parts::look::SEMIBOLD;
use ui_parts::said::{count_of, offer};
use ui_parts::{icons, middle, review as say};

use crate::does::Do;
use crate::look::*;

const FRESH: Shade = INK.alpha(20, 36);

/// What every row is drawn by.
#[derive(Clone, PartialEq)]
pub struct Style {
    pub look: Rc<Look>,
    pub chat: ChatId,
    pub set: Set,
    /// The page can say what changed since the last round.
    pub since: bool,
    /// Read, and not changed: a round that was sent.
    pub fixed: bool,
}

impl Style {
    fn does(&self, it: ReviewAct) -> Offer<Do> {
        super::does(&self.chat, it)
    }
}

/// A row with all it shows.
#[derive(PartialEq)]
pub struct Shown {
    row: Arc<ReviewRow>,
    style: Rc<Style>,
    pub picked: bool,
    /// It was just opened, or gone to.
    pub fresh: Option<u64>,
    /// On the head of the file being read: where in it, and the line to
    /// open the whole of it at.
    pub scope: Option<String>,
    pub line: Option<u32>,
    pub offers: Option<ReviewCommentOffers>,
}

impl Shown {
    pub fn of(row: Arc<ReviewRow>, style: Rc<Style>) -> Self {
        Self {
            row,
            style,
            picked: false,
            fresh: None,
            scope: None,
            line: None,
            offers: None,
        }
    }
}

/// The file a row is in.
pub fn path_of(row: &ReviewRow) -> &str {
    match &row.of {
        ReviewRowOf::File(head) => &head.path,
        ReviewRowOf::Comment(comment) => &comment.path,
        ReviewRowOf::Line(line) => &line.path,
        ReviewRowOf::Break(hidden) => &hidden.path,
        ReviewRowOf::Loading { path } | ReviewRowOf::NoLines { path, .. } => path,
    }
}

pub fn is_head(row: &Arc<ReviewRow>) -> bool {
    matches!(row.of, ReviewRowOf::File(_))
}

pub fn code_row(shown: &Shown) -> El<Do> {
    let style = &*shown.style;
    let look = &*style.look;
    let said = |what: &'static str| {
        let what = words(span(what, look.detail, MUTED));
        row([what]).least(0.0, look.grown(44.0)).pad_xy(MARGIN, 6.0)
    };
    match &shown.row.of {
        ReviewRowOf::File(head) => file_head(head, shown),
        ReviewRowOf::Line(line) => {
            let row = changed(&look.parts, style.set, line, shown.picked, None);
            let key = || shown.row.key.clone();
            let row = if style.fixed {
                row
            } else {
                row.by_reader(vec![
                    Item::new("Select Line", style.does(ReviewAct::Tap(key()))),
                    Item::new("Comment", style.does(ReviewAct::CommentOn(key()))),
                ])
            };
            match shown.fresh {
                None => row,
                Some(n) => row.flashes(FRESH, ("fresh", &style.chat, n)),
            }
        }
        ReviewRowOf::Break(hidden) => gap(hidden, style),
        ReviewRowOf::Comment(comment) => comment_card(comment, shown.offers.as_ref(), style),
        ReviewRowOf::Loading { .. } => said("Loading…"),
        ReviewRowOf::NoLines { why, .. } => said(say::no_lines(*why)),
    }
}

// Lines left out.

/// The arrows read on from either side of the lines left out, under the
/// numbers; at the end is what opens all of the function the code is in.
fn gap(hidden: &ReviewBreak, style: &Style) -> El<Do> {
    let look = &*style.look;
    let opens = |lines: &ReviewLines| {
        style.does(ReviewAct::Lines {
            path: hidden.path.clone(),
            start: lines.start,
            end: lines.end,
        })
    };
    let said = |said: String, ink| words(span(said, look.detail, ink)).lines(1);
    let band = |kids: Vec<El<Do>>| {
        row(kids)
            .least(0.0, look.grown(24.0) + 20.0)
            .fill(SUNKEN)
            .gap(8.0)
    };
    if hidden.loading {
        return band(vec![said("Loading…".to_owned(), MUTED)]).pad_xy(MARGIN, 0.0);
    }
    let place = || {
        maybe(hidden.scope.last(), |scope| {
            words(span(scope.clone(), look.small_mono, MUTED)).cut_start()
        })
    };
    if let Some(all) = &hidden.all {
        return band(vec![
            mark(icons::UNFOLD_VERTICAL, look.grown(17.0), MUTED).stiff(),
            said(say::show(hidden), MUTED).stiff(),
            place().grow(),
        ])
        .pad_xy(12.0, 0.0)
        .held(HELD)
        .holds(RowId::of(&all.hold))
        .press(opens(all));
    }
    let arrow = |icon: Drawing, name, lines: &Option<ReviewLines>| {
        maybe(lines.as_ref(), |lines| {
            middle(mark(icon, look.grown(17.0), MUTED))
                .size(look.grown(36.0), look.grown(24.0) + 20.0)
                .stiff()
                .held(HELD)
                .name(name)
                .holds(RowId::of(&lines.hold))
                .press(opens(lines))
        })
    };
    let count = || count_of(hidden.hidden, "line");
    let whole = maybe(hidden.whole.as_ref(), |it| {
        row([
            said(say::whole(it).to_owned(), INK),
            said(count_of(it.count, "line"), MUTED),
        ])
        .gap(6.0)
        .least(0.0, look.grown(24.0) + 20.0)
        .pad_xy(12.0, 0.0)
        .stiff()
        .held(HELD)
        .name(say::whole(it))
        .holds(RowId::of(&it.lines.hold))
        .press(opens(&it.lines))
    });
    let arrows = row([
        arrow(icons::ARROW_DOWN, say::MORE_BELOW, &hidden.down),
        arrow(icons::ARROW_UP, say::MORE_ABOVE, &hidden.up),
    ]);
    let place = match hidden.scope.is_empty() {
        true => said(count(), MUTED),
        false => place(),
    };
    band(vec![arrows.stiff(), place.grow(), whole]).pads([0.0, 0.0, 0.0, 3.0])
}

// A file's head.

fn file_head(head: &ReviewFileHead, shown: &Shown) -> El<Do> {
    let style = &*shown.style;
    let look = &*style.look;
    let tall = look.grown(match look.system {
        System::Iphone => 57.0,
        System::Android => 52.0,
    });
    let whole = |row: El<Do>| {
        let line = column([]).height(look.hair).fill(LINE);
        // What passes under it as it stands at the top must not show through.
        column([row.least(0.0, tall), line]).fill(GROUND)
    };
    if style.fixed {
        return whole(row([named(head, shown).grow()]).pad_xy(MARGIN, 6.0));
    }
    let path = head.path.clone();
    let folds = style.does(ReviewAct::Fold {
        path: path.clone(),
        folded: !head.folded,
    });
    let comments = style.does(ReviewAct::CommentOn(shown.row.key.clone()));
    let opens = (head.status != FileStatus::Deleted).then(|| {
        let open = FilesAct::OpenChanged {
            path: path.clone(),
            line: shown.line,
        };
        let of = FilesOf::Agent(style.chat.clone());
        Offer::Ready(Act::Files(of, open).into())
    });
    // Android's fingers have a cell of 48 to press.
    let (cell, gap, end, chevron) = match look.system {
        System::Iphone => (26.0, 9.0, 14.0, [8.0, 24.0]),
        System::Android => (48.0, 0.0, 0.0, [6.0, 20.0]),
    };
    let small = |icon, name: &str, does| {
        middle(mark(icon, look.grown(19.0).min(30.0), MUTED))
            .size(look.grown(cell).min(48.0), tall - 8.0)
            .stiff()
            .round(CONTROL)
            .held(HELD)
            .name(name)
            .press(does)
    };
    let twist = match head.folded {
        true => icons::CHEVRON_RIGHT,
        false => icons::CHEVRON_DOWN,
    };
    let counts = counts(look, head);
    let beside = !look.stacks();
    let only = (head.opened && !head.folded).then(|| {
        let does = style.does(ReviewAct::OnlyChanges(path.clone()));
        small(icons::FOLD_VERTICAL, say::ONLY_CHANGES, does)
    });
    let (at_end, under) = match beside {
        true => (counts, nothing()),
        false => (nothing(), counts),
    };
    let tick = head.in_change.then(|| {
        let does = style.does(ReviewAct::Read {
            path: path.clone(),
            read: !head.read,
        });
        tick(look, head.read, does).size(look.grown(cell).min(48.0), tall - 8.0)
    });
    let ends = row([
        at_end,
        maybe(only, |it| it),
        maybe(opens.clone(), |does| {
            small(icons::FILE_TEXT, say::WHOLE_FILE, does)
        }),
        maybe(tick, |it| it),
    ])
    .gap(gap)
    .stiff();
    let row = row([
        middle(mark(twist, 16.0, FAINT)).width(chevron[1]).stiff(),
        column([named(head, shown), under]).gap(2.0).grow(),
        ends,
    ])
    .gap(9.0)
    .pads([4.0, end, 4.0, chevron[0]]);
    let state = say::state(
        head.status,
        (head.added, head.removed),
        head.comments,
        head.read,
    );
    let item = |name: &str, offer| Item::new(name, offer);
    let fold = if head.folded { "Show Changes" } else { "Fold" };
    let mut menu = vec![
        item("Comment on the File", comments),
        item(fold, folds.clone()),
    ];
    menu.extend(opens.map(|does| item("Open the Whole File", does)));
    menu.push(item("Copy Path", Offer::Ready(Do::Copy(path.clone()))));
    whole(
        row.name(format!("{path}, {state}"))
            .folds(!head.folded)
            .held(HELD)
            .second_menu(menu)
            .press(folds),
    )
}

/// The file's name, and under it where in the file the reader is, or what
/// else there is to say of it, or its folder.
fn named(head: &ReviewFileHead, shown: &Shown) -> El<Do> {
    let look = &*shown.style.look;
    let (folder, name) = head.path.rsplit_once('/').unwrap_or(("", &head.path));
    let ink = if head.read { MUTED } else { INK };
    let name = span(name.to_owned(), look.body.weight(SEMIBOLD), ink);
    let name = match head.status {
        FileStatus::Deleted => name.through(ink),
        _ => name,
    };
    let about = say::about(head, shown.style.since);
    // Where the reader is, and a folder, are told apart by how they end.
    let (under, ink, ends) = match &shown.scope {
        Some(scope) => (scope.clone(), INK, true),
        None if !about.is_empty() => (about, MUTED, false),
        None => (folder.to_owned(), MUTED, true),
    };
    column([
        words(name).lines(1),
        row([
            match look.system {
                System::Iphone => nothing(),
                System::Android => comments(look, head).stiff(),
            },
            match under.is_empty() {
                true => nothing(),
                false if ends => words(span(under, look.caption, ink)).cut_start(),
                false => words(span(under, look.caption, ink)).lines(1),
            },
        ])
        .gap(4.0),
    ])
    .gap(2.0)
}

/// How many comments a file has.
fn comments(look: &Look, head: &ReviewFileHead) -> El<Do> {
    maybe((head.comments > 0).then_some(head.comments), |count| {
        let set = look.caption.even_digits();
        row([
            mark(icons::MESSAGE_SQUARE_TEXT, look.grown(15.0), ACCENT),
            words(span(count.to_string(), set, ACCENT)).lines(1),
        ])
        .gap(4.0)
    })
}

fn counts(look: &Look, head: &ReviewFileHead) -> El<Do> {
    let set = look.caption.sized(look.caption.size + 1.0).even_digits();
    let one = |sign: &str, count: u32, ink| {
        maybe((count > 0).then_some(count), |count| {
            words(span(format!("{sign}{count}"), set, ink)).lines(1)
        })
    };
    row([
        match look.system {
            System::Iphone => comments(look, head).pads([0.0, 4.0, 0.0, 0.0]),
            System::Android => nothing(),
        },
        one("+", head.added, ADDED),
        one("−", head.removed, REMOVED),
    ])
    .gap(5.0)
}

/// Marks a file read, or no longer.
fn tick(look: &Look, read: bool, does: Offer<Do>) -> El<Do> {
    let side = match look.system {
        System::Iphone => 26.0,
        System::Android => 22.0,
    };
    // In the text's ink: green is for lines that were added.
    let ring = match read {
        true => middle(mark(icons::CHECK, side * 0.6, GROUND)).fill(MUTED),
        false => layers([]).border(1.6, FAINT),
    };
    middle(ring.size(side, side).round(side / 2.0))
        .stiff()
        .round(CONTROL)
        .held(HELD)
        .name(say::mark(read))
        .press(does)
}

// Comments.

/// Lines of code apart from the list, on a ground of their own.
pub fn snippet(look: &Look, set: Set, lines: &[ReviewCodeLine]) -> El<Do> {
    match lines {
        [] => nothing(),
        lines => {
            let lines = lines.iter();
            let lines = lines.map(|line| changed(&look.parts, set, line, false, None));
            column(lines.collect::<Vec<_>>())
                .pad_xy(0.0, 6.0)
                .fill(GROUND)
                .round(8.0)
                .clip()
        }
    }
}

fn comment_card(
    comment: &ReviewCommentRow,
    offers: Option<&ReviewCommentOffers>,
    style: &Style,
) -> El<Do> {
    let look = &*style.look;
    let outdated = comment.at == ReviewCommentAt::Outdated;
    let bar = match comment.state {
        ReviewCommentState::Draft => ACCENT,
        ReviewCommentState::Sent { .. } => MUTED,
    };
    let twist = match comment.folded {
        true => icons::CHEVRON_DOWN,
        false => icons::CHEVRON_UP,
    };
    let heading = row([
        words(span(say::comment(comment), look.caption, MUTED)).grow(),
        maybe((outdated && !style.fixed).then_some(()), |()| {
            mark(twist, look.grown(16.0), FAINT).stiff()
        }),
    ])
    .gap(8.0);
    let said = match comment.folded {
        true => words(span(comment.text.clone(), look.body, MUTED)).lines(1),
        false => words(span(comment.text.clone(), look.body, INK)),
    };
    let code = (!comment.folded && !comment.snippet.is_empty()).then(|| {
        let scope = comment.scope.last();
        column([
            maybe(scope, |scope| {
                words(span(scope.clone(), look.small_mono, MUTED)).cut_start()
            }),
            snippet(look, style.set, &comment.snippet),
        ])
        .gap(4.0)
    });
    let near = (comment.changed_near && !comment.folded).then(|| {
        row([
            mark(icons::CIRCLE_ALERT, look.grown(14.0), MUTED).stiff(),
            words(span(say::NEAR_CHANGED, look.caption, MUTED)),
        ])
        .gap(6.0)
    });
    let parts = [Some(heading), code, Some(said), near];
    let card = column(parts.into_iter().flatten().collect::<Vec<_>>())
        .gap(6.0)
        .pads([8.0, 14.0, 8.0, 10.0])
        .grow();
    let card = row([column([]).width(3.0).fill(bar), card])
        .cross(Align::Stretch)
        .fill(RAISED);
    let edit = offers.map_or(Offer::Hidden, |offers| offer(&offers.edit));
    let card = match (outdated, edit) {
        _ if style.fixed => card,
        (true, _) => {
            let does = style.does(ReviewAct::Toggle(comment.id.clone()));
            card.held(HELD).folds(!comment.folded).press(does)
        }
        (false, Offer::Hidden) => card,
        (false, edit) => card.held(HELD).press(edit),
    };
    let menu = offers.map(|offers| {
        let item = |name: &str, does: &app_core::Offer| Item::new(name, offer(does));
        let edit = (offers.edit != app_core::Offer::Hidden).then(|| item("Edit", &offers.edit));
        let copy = Item::new("Copy", Offer::Ready(Do::Copy(comment.text.clone())));
        let delete = item("Delete", &offers.delete).warns(true);
        edit.into_iter().chain([copy, delete]).collect()
    });
    let card = match menu {
        Some(menu) if !style.fixed => card.second_menu(menu),
        _ => card,
    };
    column([card]).pads([0.0, 0.0, 0.0, MARGIN])
}
