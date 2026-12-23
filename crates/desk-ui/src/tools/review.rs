//! What an agent changed, read and commented on.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use app_core::files::FilesAct;
use app_core::kit::{ChatId, KeysTarget, KeysWanted, Offer as Offered};
use app_core::review::{
    ReviewAct, ReviewCommentOffers, ReviewPageView, ReviewQuestion, ReviewRoundView, ReviewRows,
    ReviewShown, ReviewSpot, ReviewWritingView, SeatAt, WrittenOf,
};
use app_core::{
    Act, FieldId, FileStatus, ReviewBanner, ReviewBreak, ReviewCodeLine, ReviewCommentAt,
    ReviewCommentRow, ReviewCommentState, ReviewEmpty, ReviewFileHead, ReviewLines, ReviewRow,
    ReviewRowOf, Why,
};
use app_desk::ToolsAct;
use gui::brush::Drawing;
use gui::color::Shade;
use gui::edit::{Given, Text};
use gui::el::{
    Align, El, Item, Offer, by_hand, column, layers, mark, maybe, nothing, row, space, words,
};
use gui::field::{Look, field};
use gui::geom::rect;
use gui::list::{Go, Pick, Reading, RowId, Spot, To, list_of};
use gui::text::span;
use gui::window::{Key, KeyPress, Modifiers};
use ui_format::LineKind;

use super::lines::{AFTER, PICKED, Set, line as numbered, picked as picked_line};
use super::review_files::files;
use super::{Of, bar, centre, counts, foot_bar, list_button, menu_button, note};
use crate::composer::core_edit;
use crate::controls::{
    Controls, Tone, alert, button, harmless, icon_button, line_across, refresh_button,
    small_button, spinner, typed_in, waiting,
};
use crate::theme::*;
use crate::words::notices::not_done;
use crate::words::{offer, review as say};
use crate::{Do, icons};

/// As wide as this, the list of files stands beside the page.
const ROOMY: f32 = 800.0;
const LIST: f32 = 296.0;

const ADDED_WASH: Shade = ADDED.alpha(20, 28);
const REMOVED_WASH: Shade = REMOVED.alpha(18, 31);
const ADDED_MARK: Shade = ADDED.alpha(51, 71);
const REMOVED_MARK: Shade = REMOVED.alpha(46, 77);
const FRESH: Shade = TEXT.alpha(20, 36);

fn act(chat: &ChatId, act: ReviewAct) -> Do {
    Act::Review(chat.clone(), act).into()
}

fn does(chat: &ChatId, it: ReviewAct) -> Offer<Do> {
    Offer::Ready(act(chat, it))
}

pub(super) fn review(of: &Of<'_>) -> El<Do> {
    let shown = of.chat.parts.review.as_ref();
    let page = match shown {
        Some(ReviewShown {
            round: Some(it), ..
        }) => return round(of, it),
        Some(ReviewShown { page: Some(it), .. }) => it,
        _ => return opening(),
    };
    let rows = &of.chat.review;
    let any = rows.iter().next().is_some();
    let lists = page.header.is_some() && any;
    let roomy = of.width >= ROOMY;
    let beside = lists && roomy && (of.tools.list_beside || of.tools.list_over);
    let discard = shown.map(|shown| &shown.discard);
    let banners = page.banners.iter().filter(|_| page.header.is_some());
    let all = || {
        let view = ReviewAct::View(app_core::ReviewView::All);
        ("All changes", does(of.id, view))
    };
    let main = match (&page.header, page.empty) {
        (None, _) if page.opening => opening(),
        (None, _) => {
            let said = page.banners.iter().map(|it| {
                let does = say::banner_action(it).map(|name| (name, offer(&page.refresh)));
                note(banner_icon(it), say::banner(it), does)
            });
            centre(said)
        }
        (Some(_), Some(empty)) if !any => {
            let (icon, act) = match empty {
                ReviewEmpty::Nothing => (icons::CIRCLE_CHECK, None),
                ReviewEmpty::NothingSince => (icons::DIFF, Some(all())),
            };
            centre([note(icon, say::empty(empty).to_owned(), act)])
        }
        // What it does list then are the comments of the rounds before.
        (Some(_), Some(empty)) => column([
            strip(
                icons::DIFF,
                SECONDARY,
                say::empty(empty).to_owned(),
                Some(all()),
            ),
            layers([code_rows(of, page), foot(of, page)]).grow_down(),
        ]),
        _ => layers([code_rows(of, page), foot(of, page)]),
    };
    column([
        top(of, page, discard, lists, roomy),
        column(banners.map(|it| banner(it, Some(&page.refresh)))),
        row([
            column([main.grow_down()]).grow(),
            match beside {
                true => row([column([]).width(1.0).fill(LINE), files(of, page).0.grow()])
                    .cross(Align::Stretch)
                    .width(LIST)
                    .stiff(),
                false => nothing(),
            },
        ])
        .cross(Align::Stretch)
        .grow_down(),
        maybe(shown.and_then(|shown| shown.trouble.as_ref()), |trouble| {
            let why = words(span(not_done(&trouble.why), SMALL, FAILURE));
            column([line_across(), column([why]).pad_xy(12.0, 8.0)])
        }),
    ])
}

fn opening() -> El<Do> {
    centre([column([
        waiting(say::OPENING).height(20.0),
        words(span(say::OPENING, BODY, SECONDARY)).side(Align::Middle),
    ])
    .gap(10.0)])
}

// --- the bar -------------------------------------------------------------

fn top(
    of: &Of<'_>,
    page: &ReviewPageView,
    discard: Option<&app_core::Offer>,
    lists: bool,
    roomy: bool,
) -> El<Do> {
    let working = page.refresh == Offered::Disabled(Why::Working) && !page.opening;
    let busy = maybe(working.then_some("Refreshing"), spinner);
    let refresh = refresh_button("Refresh", offer(&page.refresh));
    let Some(header) = &page.header else {
        let said = match page.opening {
            true => "",
            false => say::unopened(&page.banners),
        };
        return bar([
            words(span(said, BODY, SECONDARY))
                .lines(1)
                .pads([0.0, 0.0, 0.0, 8.0]),
            space(),
            busy,
            refresh,
        ]);
    };
    let view = match &header.views[..] {
        views if views.len() > 1 => {
            let views = views.iter().map(|tab| Item::Do {
                name: format!(
                    "{}  ({})",
                    say::view(tab.view),
                    crate::words::count_of(tab.files, "file")
                ),
                offer: does(of.id, ReviewAct::View(tab.view)),
                ticked: tab.view == header.view,
                shortcut: None,
            });
            titled(say::view(header.view))
                .name(format!("Shown: {}", say::view(header.view)))
                .help("Switch between all changes and what changed since your last review")
                .menu(views.collect())
        }
        _ => words(span(say::against(header), BODY.weight(MEDIUM), TEXT))
            .lines(1)
            .pads([0.0, 0.0, 0.0, 8.0]),
    };
    let read = (header.files > 0).then(|| say::read(header));
    let on = match roomy {
        true => of.tools.list_beside || of.tools.list_over,
        false => of.tools.list_over,
    };
    let toggle = match roomy {
        true => ToolsAct::Beside(!on),
        false => ToolsAct::Over(!on),
    };
    let name = if on {
        "Hide the files"
    } else {
        "Show the files"
    };
    let over = match on && !roomy {
        true => {
            let (files, tall) = files(of, page);
            files.height(tall.min(560.0)).name("Files")
        }
        false => nothing(),
    };
    let away = of.tools_do(ToolsAct::Over(false));
    let list = list_button(name, on, of.tools_do(toggle), away, over);
    let menu = &of.desk.frame.menu;
    let step = |name: &str, it| item(name, offer(it));
    let mut more = vec![
        step("Next Change", &menu.next_change),
        step("Previous Change", &menu.previous_change),
        step("Next File", &menu.next_file),
        step("Previous File", &menu.previous_file),
        Item::Line,
    ];
    more.extend(discard.map(|it| item("Discard Drafts…", offer(it))));
    more.push(item("Start Over…", offer(&page.start_over)));
    let hidden = |it: &Item<Do>| {
        matches!(
            it,
            Item::Do {
                offer: Offer::Hidden,
                ..
            }
        )
    };
    more.retain(|it| !hidden(it));
    if let Some(Item::Line) = more.last() {
        more.pop();
    }
    bar([
        view,
        counts(header.added, header.removed, SMALL)
            .pads([0.0, 0.0, 0.0, 6.0])
            .help(say::counts(header)),
        space(),
        busy,
        maybe(read, |read| {
            words(span(read, SMALL.even_digits(), SECONDARY))
                .lines(1)
                .stiff()
                .pads([0.0, 4.0, 0.0, 0.0])
        }),
        refresh,
        if lists { list } else { nothing() },
        menu_button(icons::ELLIPSIS, "More", more),
    ])
}

/// What the page shows, with a menu of what else it can.
fn titled(name: &str) -> El<Do> {
    row([
        words(span(name.to_owned(), BODY.weight(MEDIUM), TEXT)).lines(1),
        mark(icons::CHEVRON_DOWN, 12.0, TERTIARY).stiff(),
    ])
    .gap(6.0)
    .height(BUTTON)
    .pad_xy(8.0, 0.0)
    .lights()
    .round(CONTROL)
}

fn item(name: &str, offer: Offer<Do>) -> Item<Do> {
    Item::Do {
        name: name.to_owned(),
        offer,
        ticked: false,
        shortcut: None,
    }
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

fn banner(it: &ReviewBanner, refresh: Option<&app_core::Offer>) -> El<Do> {
    let ink = match it {
        ReviewBanner::SnapshotFailed { .. } => FAILURE,
        _ => SECONDARY,
    };
    let does = say::banner_action(it).zip(refresh.map(offer));
    strip(banner_icon(it), ink, say::banner(it), does)
}

/// A line across the page, over what it is about.
fn strip(icon: Drawing, ink: Shade, said: String, does: Option<(&str, Offer<Do>)>) -> El<Do> {
    // The icon and the button are level with the first line, however many
    // there are.
    let above = if does.is_some() { 3.5 } else { 0.0 };
    column([
        row([
            crate::middle(mark(icon, 13.0, ink))
                .height(17.0 + 2.0 * above)
                .stiff(),
            words(span(said, SMALL, SECONDARY))
                .pads([above, 0.0, 0.0, 0.0])
                .grow(),
            maybe(does, |(name, does)| small_button(name, Tone::Quiet, does)),
        ])
        .cross(Align::Start)
        .gap(8.0)
        .pad_xy(12.0, 8.0),
        line_across(),
    ])
    .fill(INSET)
}

// --- the page ------------------------------------------------------------

/// What every row is drawn by.
#[derive(Clone, PartialEq)]
struct Look2 {
    chat: ChatId,
    set: Set,
    /// The page can say what changed since the last round.
    since: bool,
    /// Read, and not changed: a round that was sent.
    fixed: bool,
}

impl Look2 {
    fn of(of: &Of<'_>, rows: &ReviewRows, since: bool, fixed: bool) -> Self {
        Self {
            chat: of.id.clone(),
            set: Set::of(of.desk.frame.code_size as f32, rows.last_line()),
            since,
            fixed,
        }
    }

    fn does(&self, it: ReviewAct) -> Offer<Do> {
        does(&self.chat, it)
    }
}

/// A row with all it shows.
#[derive(PartialEq)]
struct Shown {
    row: Arc<ReviewRow>,
    look: Rc<Look2>,
    picked: bool,
    fresh: Option<u64>,
    /// On the head of the file being read: where in it, and the line to
    /// open the whole of it at.
    scope: Vec<String>,
    line: Option<u32>,
    offers: Option<ReviewCommentOffers>,
    writing: Option<Rc<Writing>>,
}

#[derive(PartialEq)]
struct Writing {
    view: ReviewWritingView,
    wanted: Option<KeysWanted>,
}

/// The file a row is in.
fn path_of(row: &ReviewRow) -> &str {
    match &row.of {
        ReviewRowOf::File(head) => &head.path,
        ReviewRowOf::Comment(comment) => &comment.path,
        ReviewRowOf::Line(line) => &line.path,
        ReviewRowOf::Break(hidden) => &hidden.path,
        ReviewRowOf::Loading { path } | ReviewRowOf::NoLines { path, .. } => path,
    }
}

fn is_head(row: &Arc<ReviewRow>) -> bool {
    matches!(row.of, ReviewRowOf::File(_))
}

fn code_rows(of: &Of<'_>, page: &ReviewPageView) -> El<Do> {
    let header = page.header.as_ref();
    let since = header.is_some_and(|header| header.views.len() > 1);
    let rows = &of.chat.review;
    let look = Rc::new(Look2::of(of, rows, since, false));
    let all = rows.all();
    // The rows picked are one stretch of one file.
    let picked = page.picked.as_ref().map(|it| it.at..it.at + it.rows);
    let fresh = page.fresh.as_ref().map(|fresh| {
        let rows: HashSet<String> = fresh.rows.iter().cloned().collect();
        (fresh.n, rows)
    });
    let writing = page.writing.as_ref().map(|view| {
        let writing = Rc::new(Writing {
            view: view.clone(),
            wanted: of.desk.pages.keys.clone(),
        });
        (view.under.clone(), writing)
    });
    let (here, comments) = (page.here.clone(), page.comments.clone());
    let shared = look.clone();
    let value = move |rows: &[Arc<ReviewRow>], at: usize| {
        let row = rows[at].clone();
        let here = here.as_ref().filter(|here| *here.path == *path_of(&row));
        let mut shown = Shown {
            look: shared.clone(),
            picked: picked.as_ref().is_some_and(|it| it.contains(&(at as u32))),
            fresh: None,
            scope: Vec::new(),
            line: None,
            offers: None,
            writing: None,
            row,
        };
        match &shown.row.of {
            ReviewRowOf::File(_) => {
                shown.scope = here.map_or(Vec::new(), |here| here.scope.clone());
                shown.line = here.and_then(|here| here.line);
            }
            ReviewRowOf::Comment(comment) => {
                shown.offers = comments.iter().find(|it| it.id == comment.id).cloned();
            }
            ReviewRowOf::Line(_) => {
                let fresh = fresh.as_ref();
                let fresh = fresh.filter(|(_, rows)| rows.contains(&shown.row.key));
                shown.fresh = fresh.map(|(n, _)| *n);
            }
            _ => {}
        }
        if let Some((under, writing)) = &writing
            && under.as_ref() == Some(&shown.row.key)
        {
            shown.writing = Some(writing.clone());
        }
        shown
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
    let (told, chosen, keyed, typed) = (of.id.clone(), of.id.clone(), of.id.clone(), of.id.clone());
    let comment = page.picked.as_ref().map(|it| offer(&it.comment));
    let writes = comment.as_ref().is_some_and(|it| it.ready().is_some());
    let mut list = list_of(
        ("review", of.id),
        all,
        |row: &Arc<ReviewRow>| RowId::of(&row.key),
        value,
        shown_row,
    )
    .heads(is_head)
    .about(look.set.tall())
    .pages()
    .covered()
    .go(jump)
    .tells(move |reading| vec![act(&told, reads(&reading, asked))])
    .picks(move |pick| Some(act(&chosen, picks(&pick)?)))
    .keys(move |press| keys(press, &keyed, comment.as_ref()));
    if let Some(jump) = jump {
        list = list.starts(move |_| jump.to);
    }
    let el = typed_in(
        list.el().name("The changes"),
        KeysTarget::Review(of.id.clone()),
        of.desk.pages.keys.as_ref(),
    );
    match writes {
        true => el.types(move |words| Some(act(&typed, ReviewAct::Write(words)))),
        false => el,
    }
}

/// Where the reader is, for the core: all of it once they rest, and only
/// the row at the top on the way. `asked` is the jump they were asked to make.
fn reads(reading: &Reading<'_, Arc<ReviewRow>>, asked: Option<u64>) -> ReviewAct {
    if let Some(row) = reading.row.filter(|_| !reading.rests) {
        return ReviewAct::Passing(row.key.clone());
    }
    let mut files: Vec<String> = Vec::new();
    for row in reading.seen {
        if files.last().is_none_or(|last| last != path_of(row)) {
            files.push(path_of(row).to_owned());
        }
    }
    ReviewAct::Reading {
        at: reading.row.map(|row| ReviewSpot {
            row: row.key.clone(),
            below: reading.below.round() as i32,
        }),
        files,
        jump: asked.filter(|n| reading.went_for(n)).unwrap_or(0),
    }
}

fn picks(pick: &Pick<'_, Arc<ReviewRow>>) -> Option<ReviewAct> {
    let line = |row: &ReviewRow| matches!(row.of, ReviewRowOf::Line(_));
    if !line(pick.from) || !line(pick.to) {
        return None;
    }
    let to = pick.to.key.clone();
    let begins = pick.dragged && pick.from.key == pick.to.key;
    Some(match pick.modifiers.shift {
        true => ReviewAct::Extend(to),
        false if begins => ReviewAct::Select(to),
        false if pick.dragged => ReviewAct::Extend(to),
        false => ReviewAct::Tap(to),
    })
}

fn keys(press: &KeyPress, chat: &ChatId, comment: Option<&Offer<Do>>) -> Option<Do> {
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let stretch = press.modifiers == shift;
    if !stretch && press.modifiers != Modifiers::default() {
        return None;
    }
    let step = |on| Some(act(chat, ReviewAct::Step { on, stretch }));
    match press.key {
        Key::Down => step(true),
        Key::Up => step(false),
        Key::Enter if !stretch => comment?.ready().cloned(),
        _ => None,
    }
}

fn shown_row(shown: &Shown) -> El<Do> {
    let look = &*shown.look;
    let row = match &shown.row.of {
        ReviewRowOf::File(head) => file_head(head, shown),
        ReviewRowOf::Line(line) => {
            let begins = (!look.fixed).then(|| plus(shown));
            let row = code_line(line, look, shown.picked, begins).hover_group();
            match shown.fresh {
                None => row,
                Some(n) => row.flashes(FRESH, ("fresh", &look.chat, n)),
            }
        }
        ReviewRowOf::Break(hidden) => gap(hidden, look),
        ReviewRowOf::Comment(comment) => comment_card(comment, shown.offers.as_ref(), look),
        ReviewRowOf::Loading { .. } => said(look, "Loading…"),
        ReviewRowOf::NoLines { why, .. } => said(look, say::no_lines(*why)),
    };
    match &shown.writing {
        Some(writing) => column([row, editor(&writing.view, writing.wanted.as_ref(), look)]),
        None => row,
    }
}

fn said(look: &Look2, what: &'static str) -> El<Do> {
    row([words(span(what, SMALL, TERTIARY)).lines(1)])
        .height(30.0)
        .pads([0.0, 16.0, 0.0, look.set.gutter])
}

/// Begins a comment on the line the pointer is over, or on all that is picked
/// where that is one of the lines. From the keyboard the arrows pick a line
/// and Return comments on it.
fn plus(shown: &Shown) -> El<Do> {
    const SIDE: f32 = 12.0;
    let (name, begins) = match shown.picked {
        true => (say::COMMENT_ON_PICKED, ReviewAct::Comment),
        false => (
            say::COMMENT_ON_LINE,
            ReviewAct::CommentOn(shown.row.key.clone()),
        ),
    };
    let tall = shown.look.set.tall();
    let button = crate::middle(mark(icons::PLUS, 10.0, ON_COLOR))
        .size(SIDE, SIDE)
        .round(4.0)
        .fill(ACCENT);
    // It is easier to hit than it is large.
    crate::middle(button)
        .size(AFTER + 6.0, tall)
        .pads([0.0, 0.0, 0.0, 6.0])
        .side(Align::End)
        .level(Align::Start)
        .on_hover()
        .for_pointer()
        .name(name)
        .help(name)
        .press(shown.look.does(begins))
}

fn code_line(line: &ReviewCodeLine, look: &Look2, picked: bool, begins: Option<El<Do>>) -> El<Do> {
    let mut inks = Vec::new();
    let mut marks: Vec<(Range<usize>, Shade)> = Vec::new();
    let mut at = 0;
    let marked = match line.kind {
        LineKind::Removed => REMOVED_MARK,
        LineKind::Added | LineKind::Context => ADDED_MARK,
    };
    for (words, kind, changed) in line.run_slices() {
        let here = at..at + words.len();
        at = here.end;
        // One mark over all that changed together, whatever colours it has.
        match marks.last_mut() {
            Some((last, _)) if changed && last.end == here.start => last.end = here.end,
            _ if changed => marks.push((here.clone(), marked)),
            _ => {}
        }
        inks.push((here, crate::code::shade(&LOOK, kind)));
    }
    let number_ink = match line.kind {
        _ if line.commented || picked => ACCENT,
        LineKind::Added => ADDED,
        LineKind::Removed => REMOVED,
        LineKind::Context => TERTIARY,
    };
    let number = line.new_line.or(line.old_line);
    let wash = match line.kind {
        LineKind::Added => Some(ADDED_WASH),
        LineKind::Removed => Some(REMOVED_WASH),
        LineKind::Context => None,
    };
    let row = numbered(
        look.set,
        number.map(|number| (number, number_ink)),
        begins,
        &line.text,
        Arc::new(inks),
        Arc::new(marks),
    )
    .name(format!(
        "{} {}",
        say::side(line.kind),
        line.new_line.or(line.old_line).unwrap_or_default()
    ));
    match (picked, wash) {
        (true, _) => picked_line(row),
        (false, Some(wash)) => row.fill(wash),
        (false, None) => row,
    }
}

/// Lines left out. The arrows read on from either side of them, under the
/// numbers; at the end is what opens all of the function the code is in.
fn gap(hidden: &ReviewBreak, look: &Look2) -> El<Do> {
    let opens = |lines: &ReviewLines| {
        look.does(ReviewAct::Lines {
            path: hidden.path.clone(),
            start: lines.start,
            end: lines.end,
        })
    };
    let end = |said: String| {
        words(span(said, SMALL, SECONDARY))
            .lines(1)
            .hover_ink(TEXT)
            .stiff()
    };
    let whole = |row: El<Do>| row.height(30.0).fill(HOVER);
    if hidden.loading {
        return whole(row([space(), end("Loading…".to_owned())]).pads([0.0, 16.0, 0.0, 0.0]));
    }
    let place = || match &hidden.scope[..] {
        [] => nothing(),
        scope => words(span(
            scope.join(" › "),
            SMALL_CODE.sized(look.set.number()),
            SECONDARY,
        ))
        .cut_start(),
    };
    if let Some(all) = &hidden.all {
        let icon = mark(icons::UNFOLD_VERTICAL, 13.0, TERTIARY);
        return whole(
            row([
                row([icon]).width(look.set.gutter).stiff().pads([
                    0.0,
                    0.0,
                    0.0,
                    look.set.gutter - 27.0,
                ]),
                place(),
                space(),
                end(say::show(hidden)),
            ])
            .gap(0.0)
            .pads([0.0, 16.0, 0.0, 0.0])
            // The rows that unfold lie on a ground of their own, so they go a
            // step darker.
            .hover(PRESSED)
            .holds(RowId::of(&all.hold))
            .press(opens(all)),
        );
    }
    let arrow = |icon, name, lines: &Option<ReviewLines>| {
        maybe(lines.as_ref(), |lines| {
            column([mark(icon, 13.0, TERTIARY)
                .side(Align::Middle)
                .hover_ink(TEXT)])
            .pads([8.5, 0.0, 8.5, 0.0])
            .width(21.0)
            .height(30.0)
            .stiff()
            .hover(PRESSED)
            .name(name)
            .help(name)
            .holds(RowId::of(&lines.hold))
            .press(opens(lines))
        })
    };
    let arrows = row([
        space(),
        arrow(icons::ARROW_DOWN, say::MORE_BELOW, &hidden.down),
        arrow(icons::ARROW_UP, say::MORE_ABOVE, &hidden.up),
    ])
    .width(look.set.gutter - 5.0)
    .stiff();
    let count = crate::words::count_of(hidden.hidden, "line");
    whole(row([
        arrows,
        column([]).width(5.0).stiff(),
        match hidden.scope.is_empty() {
            true => words(span(count, SMALL, TERTIARY)).lines(1),
            false => place(),
        },
        space(),
        maybe(hidden.whole.as_ref(), |it| {
            let count = crate::words::count_of(it.count, "line");
            row([
                end(say::whole(it).to_owned()),
                words(span(count, SMALL, TERTIARY)).lines(1).stiff(),
            ])
            .gap(7.0)
            .height(30.0)
            .pad_xy(16.0, 0.0)
            .stiff()
            .hover(PRESSED)
            .name(say::whole(it))
            .holds(RowId::of(&it.lines.hold))
            .press(opens(&it.lines))
        }),
    ]))
}

// --- a file's head -------------------------------------------------------

fn file_head(head: &ReviewFileHead, shown: &Shown) -> El<Do> {
    let look = &*shown.look;
    let name = named(head, &shown.scope, look.since);
    if look.fixed {
        return head_row([name.grow()], CONTENT);
    }
    let path = head.path.clone();
    let deleted = head.status == FileStatus::Deleted;
    let whole = Offer::Ready(
        Act::Files(
            app_core::files::FilesOf::Agent(look.chat.clone()),
            FilesAct::OpenChanged {
                path: path.clone(),
                line: shown.line,
            },
        )
        .into(),
    );
    let comments = look.does(ReviewAct::CommentOn(shown.row.key.clone()));
    let small = |icon, name: &str, does| {
        crate::middle(mark(icon, 14.0, SECONDARY))
            .size(24.0, 24.0)
            .stiff()
            .round(CONTROL - 2.0)
            .name(name)
            .help(name)
            .pressable(does)
    };
    let twist = match head.folded {
        true => icons::CHEVRON_RIGHT,
        false => icons::CHEVRON_DOWN,
    };
    let folds = look.does(ReviewAct::Fold {
        path: path.clone(),
        folded: !head.folded,
    });
    let row = head_row(
        [
            mark(twist, 12.0, TERTIARY).stiff(),
            name.grow(),
            maybe((head.comments > 0).then_some(head.comments), |count| {
                row([
                    mark(icons::MESSAGE_SQUARE_TEXT, 13.0, ACCENT),
                    words(span(count.to_string(), SMALL, ACCENT)).lines(1),
                ])
                .gap(4.0)
                .stiff()
            }),
            maybe((head.opened && !head.folded).then_some(()), |()| {
                let does = look.does(ReviewAct::OnlyChanges(path.clone()));
                small(icons::FOLD_VERTICAL, say::ONLY_CHANGES, does)
            }),
            counts(head.added, head.removed, SMALL),
            small(
                icons::MESSAGE_SQUARE_PLUS,
                say::COMMENT_ON_FILE,
                comments.clone(),
            ),
            maybe((!deleted).then(|| whole.clone()), |does| {
                small(icons::FILE_TEXT, say::WHOLE_FILE, does)
            }),
            maybe(head.in_change.then_some(head.read), |read| {
                tick(
                    read,
                    look.does(ReviewAct::Read {
                        path: path.clone(),
                        read: !read,
                    }),
                )
            }),
        ],
        if shown.picked { PICKED } else { CLEAR },
    );
    let state = say::state(
        head.status,
        (head.added, head.removed),
        head.comments,
        head.read,
    );
    let mut menu = vec![
        item("Comment on the File", comments),
        item(
            if head.folded { "Show Changes" } else { "Fold" },
            folds.clone(),
        ),
    ];
    if !deleted {
        menu.push(item("Open the Whole File", whole));
    }
    menu.extend([
        Item::Line,
        item("Copy Path", Offer::Ready(Do::Copy(path.clone()))),
    ]);
    // What passes under it as it stands at the top must not show through.
    column([row
        .name(format!("{path}, {state}"))
        .on(!head.folded)
        .second_menu(menu)
        .press(folds)])
    .fill(CONTENT)
}

const CLEAR: Shade = Shade::CLEAR;

fn head_row(kids: impl IntoIterator<Item = El<Do>>, fill: Shade) -> El<Do> {
    column([
        row(kids).gap(7.0).height(35.0).pad_xy(12.0, 0.0),
        line_across(),
    ])
    .fill(fill)
}

/// Marks a file read, or no longer.
fn tick(read: bool, does: Offer<Do>) -> El<Do> {
    // In the text's ink: green is for lines that were added.
    let ring = match read {
        true => crate::middle(mark(icons::CHECK, 12.0, CONTENT)).fill(SECONDARY),
        false => layers([]).border(1.4, TERTIARY),
    };
    crate::middle(ring.size(18.0, 18.0).round(9.0))
        .size(22.0, 22.0)
        .stiff()
        .round(11.0)
        .name(say::mark(read))
        .help(say::mark(read))
        .pressable(does)
}

/// The folder, the name, and where in the file the reader is, or what there
/// is to say of it. The name stays whole for as long as it can; the folder
/// gives way first, from its start.
fn named(head: &ReviewFileHead, scope: &[String], since: bool) -> El<Do> {
    let (folder, name) = match head.path.rsplit_once('/') {
        Some((folder, name)) => (format!("{folder}/"), name),
        None => (String::new(), &*head.path),
    };
    let ink = if head.read { SECONDARY } else { TEXT };
    let name = span(name.to_owned(), BODY.weight(MEDIUM), ink);
    let name = match head.status {
        FileStatus::Deleted => name.through(ink),
        _ => name,
    };
    let place = match scope {
        [] => match &*say::about(head, since) {
            "" => span("", SMALL, TERTIARY),
            about => span(format!("  {about}"), SMALL, TERTIARY),
        },
        scope => span(format!(" › {}", scope.join(" › ")), SMALL, SECONDARY),
    };
    let reads = !scope.is_empty();
    by_hand(
        [
            words(span(folder, SMALL, TERTIARY))
                .cut_start()
                .lines_stand(Align::End),
            words(name).lines(1),
            words(place).lines(1),
        ],
        move |room| {
            let naturals = [0, 1, 2].map(|kid| room.natural(kid));
            let name = naturals[1].min(room.width);
            let left = room.width - name;
            // Where the reader is matters more than the folder, and what
            // else there is to say of the file less.
            let place = match reads {
                true => naturals[2].min(left),
                false if naturals[0] + naturals[2] <= left => naturals[2],
                false => 0.0,
            };
            // A few letters of a folder say nothing.
            let folder = match left - place >= naturals[0].min(24.0) {
                true => naturals[0].min(left - place),
                false => 0.0,
            };
            let mut x = 0.0;
            let heights = [folder, name, place].map(|width| width.max(1.0));
            let tall = [0, 1, 2].map(|kid| room.height_at(kid, heights[kid]));
            let most = tall.iter().fold(0.0_f32, |most, tall| most.max(*tall));
            for (kid, width) in [folder, name, place].into_iter().enumerate() {
                if width > 0.0 {
                    let y = (most - tall[kid]) / 2.0;
                    room.put(kid, rect(x, y, width, tall[kid]));
                }
                x += width;
            }
            most
        },
    )
}

// --- comments ------------------------------------------------------------

fn snippet(lines: &[ReviewCodeLine], look: &Look2) -> El<Do> {
    match lines {
        [] => nothing(),
        lines => column(lines.iter().map(|line| code_line(line, look, false, None)))
            .pad_xy(0.0, 4.0)
            .fill(INSET)
            .round(CONTROL - 2.0)
            .clip(),
    }
}

fn comment_card(
    comment: &ReviewCommentRow,
    offers: Option<&ReviewCommentOffers>,
    look: &Look2,
) -> El<Do> {
    let outdated = comment.at == ReviewCommentAt::Outdated;
    let bubble = match comment.state {
        ReviewCommentState::Draft => ACCENT,
        ReviewCommentState::Sent { .. } => TERTIARY,
    };
    let small = |icon, name, it: &app_core::Offer| {
        icon_button(icon, name, "", offer(it))
            .size(22.0, 22.0)
            .round(TAG)
            .on_hover()
    };
    let heading = row([
        maybe(outdated.then_some(comment.folded), |folded| {
            let icon = match folded {
                true => icons::CHEVRON_RIGHT,
                false => icons::CHEVRON_DOWN,
            };
            mark(icon, 12.0, TERTIARY).stiff()
        }),
        mark(icons::MESSAGE_SQUARE_TEXT, 13.0, bubble).stiff(),
        words(span(say::comment(comment), SMALL, SECONDARY))
            .lines(1)
            .stiff(),
        match comment.folded {
            true => words(span(comment.text.clone(), SMALL, TERTIARY)).lines(1),
            false => nothing(),
        },
        space(),
    ])
    .gap(6.0)
    .height(16.0)
    .grow();
    let heading = match outdated {
        true => {
            let name = match comment.folded {
                true => "Show the comment",
                false => "Fold the comment",
            };
            let does = look.does(ReviewAct::Toggle(comment.id.clone()));
            heading.name(name).help(name).press(does)
        }
        false => heading,
    };
    let heading = row([
        heading,
        maybe(offers, |offers| small(icons::PENCIL, "Edit", &offers.edit)),
        maybe(offers, |offers| {
            small(icons::TRASH_2, "Delete", &offers.delete)
        }),
    ])
    .height(16.0);
    let body = match comment.folded {
        true => vec![heading],
        false => vec![
            heading,
            match &comment.scope[..] {
                [] => nothing(),
                scope => words(span(scope.join(" › "), SMALL_CODE, TERTIARY)).lines(1),
            },
            snippet(&comment.snippet, look),
            words(span(comment.text.clone(), BODY, TEXT)).selects(),
        ],
    };
    let card = column(body)
        .gap(6.0)
        .pad(10.0)
        .fill(RAISED)
        .border(1.0, LINE)
        .round(CONTROL)
        .hover_group();
    column([card]).pad_xy(10.0, 4.0)
}

fn editor(view: &ReviewWritingView, wanted: Option<&KeysWanted>, look: &Look2) -> El<Do> {
    const LOOK: Look = Look {
        set: BODY,
        leading: 3.0,
        ink: TEXT,
        placeholder: TERTIARY,
        caret: TEXT,
    };
    let given = Given {
        rev: view.field.rev,
        text: Text::plain(view.field.words.text.clone()),
    };
    let chat = look.chat.clone();
    let typed = move |edit| act(&chat, ReviewAct::Typed(core_edit(edit)));
    let which = ("comment", &look.chat, view.field.field());
    let written = field(which, given, LOOK, typed)
        .placeholder(say::comment_on(view.first, view.last))
        .lines(1, 8)
        .on(Key::Enter, offer(&view.save).ready().cloned())
        .on(Key::Escape, offer(&view.cancel).ready().cloned())
        .el([])
        .name("Comment");
    let at = KeysTarget::Field(FieldId::ReviewComment(look.chat.clone()));
    let note = say::writing(view);
    let changed = view.at == SeatAt::Changed;
    let save = match view.of {
        WrittenOf::New => "Comment",
        _ => "Save",
    };
    let card = column([
        maybe((!note.is_empty()).then_some(note), |note| {
            words(span(note, SMALL, SECONDARY))
        }),
        match changed {
            true => snippet(&view.code, look),
            false => nothing(),
        },
        typed_in(written, at, wanted),
        maybe(view.failed.as_ref(), |why| {
            words(span(not_done(why), SMALL, FAILURE))
        }),
        row([
            small_button("Delete", Tone::Quiet, offer(&view.delete)),
            space(),
            small_button("Cancel", Tone::Quiet, offer(&view.cancel)),
            small_button(save, Tone::Primary, offer(&view.save)),
        ])
        .gap(6.0),
    ])
    .gap(8.0)
    .pad(12.0)
    .fill(CARD)
    .border(1.0, ACCENT)
    .round(CARD_CORNER);
    column([card]).pad_xy(10.0, 4.0)
}

/// Over the foot of the page: a comment whose lines are not on it, what is
/// picked, or the way back to the message the comments go with.
fn foot(of: &Of<'_>, page: &ReviewPageView) -> El<Do> {
    let shown = match (&page.writing, &page.picked) {
        (Some(writing), _) if writing.under.is_some() => return nothing(),
        (Some(writing), _) => {
            let look = Look2::of(of, &of.chat.review, false, false);
            let editor = editor(writing, of.desk.pages.keys.as_ref(), &look);
            return column([layers([editor])
                .grow()
                .most_width(560.0)
                .side(Align::Middle)
                .pads([0.0, 0.0, 8.0, 0.0])
                .shadow(FLOATING)])
            .level(Align::End);
        }
        (None, Some(picked)) => foot_bar(
            say::picked(picked),
            Some(act(of.id, ReviewAct::Unselect)),
            [small_button(
                "Comment",
                Tone::Primary,
                offer(&picked.comment),
            )],
        ),
        (None, None) => {
            let drafts = page.header.as_ref().map_or(0, |header| header.drafts);
            let to = offer(&page.to_message);
            if !of.tools.wide || drafts == 0 || matches!(to, Offer::Hidden) {
                return nothing();
            }
            let said = crate::words::count_of(drafts, "comment");
            foot_bar(
                said,
                None,
                [small_button("Write Message", Tone::Primary, to)],
            )
        }
    };
    shown.level(Align::End)
}

// --- a round that was sent -----------------------------------------------

fn round(of: &Of<'_>, round: &ReviewRoundView) -> El<Do> {
    let bar = bar([
        row([mark(icons::MESSAGE_SQUARE_TEXT, 15.0, SECONDARY)])
            .pads([0.0, 2.0, 0.0, 4.0])
            .stiff(),
        words(span(say::round(round.number), BODY.weight(MEDIUM), TEXT)).lines(1),
        space(),
        small_button("Open the Review", Tone::Quiet, offer(&round.to_review))
            .help("Show the agent’s changes as they are now"),
    ]);
    if round.opening {
        return column([bar, opening()]);
    }
    if let Some(why) = round.why {
        let text = round.text.clone().unwrap_or_default();
        let read = column([
            words(span(say::instead(why), SMALL, SECONDARY)),
            words(span(text, BODY, TEXT)).selects(),
        ])
        .gap(12.0)
        .pad(16.0);
        return column([bar, gui::el::scroll(("round", of.id, round.number), read)]);
    }
    let rows = &of.chat.review;
    let look = Rc::new(Look2::of(of, rows, false, true));
    let value = move |rows: &[Arc<ReviewRow>], at: usize| Shown {
        row: rows[at].clone(),
        look: look.clone(),
        picked: false,
        fresh: None,
        scope: Vec::new(),
        line: None,
        offers: None,
        writing: None,
    };
    let list = list_of(
        ("round", of.id, round.number),
        rows.all(),
        |row: &Arc<ReviewRow>| RowId::of(&row.key),
        value,
        shown_row,
    );
    column([
        bar,
        column(round.banners.iter().map(|it| banner(it, None))),
        list.heads(is_head).pages().el().name("The round"),
    ])
}

// --- questions -----------------------------------------------------------

/// What is asked before comments go, whether the review is in sight or only
/// the message they were to go with.
pub fn asks(shown: &ReviewShown) -> Option<(&app_core::Offer, El<Do>)> {
    let (title, detail, name, confirm, cancel) = match shown.question.as_ref()? {
        ReviewQuestion::Discard {
            comments,
            confirm,
            cancel,
        } => (
            say::discard(*comments),
            say::DISCARD_DETAIL,
            "Discard Drafts",
            confirm,
            cancel,
        ),
        ReviewQuestion::StartOver {
            confirm, cancel, ..
        } => (
            say::START_OVER.to_owned(),
            say::START_OVER_DETAIL,
            "Start Over",
            confirm,
            cancel,
        ),
        ReviewQuestion::Delete { confirm, cancel } => (
            say::DELETE.to_owned(),
            say::DELETE_DETAIL,
            "Delete",
            confirm,
            cancel,
        ),
    };
    let answers = vec![
        harmless("Cancel", offer(cancel)),
        button(name, Tone::Destroys, offer(confirm)),
    ];
    Some((cancel, alert(title, detail.to_owned(), answers)))
}
