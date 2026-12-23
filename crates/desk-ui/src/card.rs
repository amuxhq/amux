//! The card beside a chat: where the agent works and what it changed, then
//! what it has under way, each part under a heading that folds it.

use app_core::card::{
    AskedOfAgent, CardView, JobLine, NotDoneView, RelatedAgent, Section, SectionLine, StopQuestion,
    Urgent, WorksIn,
};
use app_core::kit::ChatId;
use app_core::{ChatPane, ChildStanding, Offer as Offered, ServerView, TaskLine, TaskMark};
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{
    Align, El, Item, Offer, Opens, column, layers, mark, maybe, nothing, row, scroll, space, words,
};
use gui::text::span;
use gui::window::Time;
use wire::BackgroundKind;

use crate::controls::{Controls, Tone, alert, button, cross_button, harmless, help, popover};
use crate::marks::provider_mark;
use crate::theme::*;
use crate::title::OpensIn;
use crate::words::composer::not_done;
use crate::words::fleet::{age, name};
use crate::words::{card as said, first_line, offer, plural};
use crate::{Do, icons, middle};

const ROW: f32 = 30.0;
const HEAD: f32 = 26.0;
/// How long the pointer rests on what has more to say before it is said.
const RESTS: Time = Time::from_millis(250);

pub fn card(
    id: &ChatId,
    view: &CardView,
    chat: &ChatPane,
    opens_in: &OpensIn,
    now_ms: i64,
) -> El<Do> {
    let open = chat.agent.menu.as_ref().map(|menu| &menu.open_folder);
    let open = open.map_or(Offer::Hidden, offer);
    let mut rows = vec![head(&view.works_in, open, opens_in)];
    if view.works_in.reviews {
        // A turn goes on between its steps, and while it waits for an answer:
        // as long as it can be stopped.
        let works = chat.composer.stop != Offered::Hidden;
        rows.push(changes(&view.works_in, works));
    }
    rows.extend(view.parent.as_ref().map(parent));
    // One about a setting is said where the settings are, by the composer.
    let stop_failed = (view.not_done.as_ref()).filter(|it| it.asked == AskedOfAgent::Stop);
    rows.extend(stop_failed.map(not_stopped));
    let stop = line(icons::SQUARE, SECONDARY, [said_in("Stop This Agent", TEXT)]);
    rows.push(opens(stop, "Stop This Agent", offer(&view.stop_agent)));
    let mut folded = false;
    for it in &view.sections {
        // Under another folded heading and folded too, the two read as one
        // list, with no rule between them.
        if !(folded && it.folded) {
            rows.push(rule());
        }
        folded = it.folded;
        rows.push(heading(it, view));
        if !it.folded {
            section(it.section, view, now_ms, &mut rows);
        }
    }
    let rows = column(rows).pad(4.0);
    layers([scroll(("card", id), rows)])
        .fill(CARD)
        .border(1.0, LINE)
        .round(PANEL)
        .clip()
        .shadow(FLOATING)
        .name("About this chat")
}

/// Whether to stop what it runs, or the agent itself, which cannot be had
/// back.
pub fn stops(question: &StopQuestion, agent: &str) -> El<Do> {
    let title = format!("Stop {}?", question.job.as_deref().unwrap_or(agent));
    let answers = vec![
        harmless("Cancel", offer(&question.keep)),
        button("Stop", Tone::Destroys, offer(&question.stop)),
    ];
    let leaves = match question.job {
        Some(_) => "The agent keeps running.",
        None => "The agent that started it carries on without it.",
    };
    alert(title, leaves.to_owned(), answers)
}

/// A row: an icon in the column every row's stands in, and words.
fn line<const N: usize>(icon: Drawing, ink: Shade, kids: [El<Do>; N]) -> El<Do> {
    let icon = mark(icon, 14.0, ink).stiff();
    row([icon].into_iter().chain(kids))
        .gap(8.0)
        .height(ROW)
        .pad_xy(8.0, 0.0)
}

fn said_in(words_: &str, ink: Shade) -> El<Do> {
    words(span(words_.to_owned(), BODY, ink)).lines(1)
}

/// A row that opens something, lit under the pointer.
fn opens(row: El<Do>, name: &str, does: Offer<Do>) -> El<Do> {
    row.round(CONTROL).lights().name(name).press(does)
}

fn rule() -> El<Do> {
    column([column([]).height(1.0).fill(LINE)]).pad_xy(8.0, 4.0)
}

fn head(at: &WorksIn, open: Offer<Do>, opens: &OpensIn) -> El<Do> {
    let folder_open = maybe(Some(open).filter(|it| *it != Offer::Hidden), |open| {
        folder_button(at, open, opens)
    });
    if !at.repository {
        let mut parts = at.folder.split(['/', '\\']);
        let last = parts.rfind(|part| !part.is_empty());
        let here = said_in(last.unwrap_or(&at.folder), TEXT)
            .cut_middle()
            .help(&*at.folder);
        return line(icons::FOLDER, SECONDARY, [here, space(), folder_open]);
    }
    let branch = match &at.branch {
        Some(branch) => said_in(branch, TEXT).cut_middle().help(&**branch),
        None => said_in("No branch", TERTIARY).help(said::DETACHED),
    };
    let base = maybe(at.base.as_ref(), |base| {
        said_in(&format!("from {base}"), TERTIARY)
    });
    line(
        icons::GIT_BRANCH,
        SECONDARY,
        [branch, base, space(), folder_open],
    )
}

/// Opens the agent's folder, with the other apps it can be opened in and what
/// else can be done with where it is.
fn folder_button(at: &WorksIn, open: Offer<Do>, opens: &OpensIn) -> El<Do> {
    let menu = folder_menu(at, &open, opens);
    let keys = if opens.mac { "⌘O" } else { "Ctrl+O" };
    let what = middle(mark(icons::EXTERNAL_LINK, 13.0, SECONDARY))
        .size(24.0, 22.0)
        .held(PRESSED)
        .name(opens.said())
        .help(help(&opens.said(), keys, &open))
        .press(open);
    let more = middle(mark(icons::CHEVRON_DOWN, 10.0, TERTIARY))
        .size(16.0, 22.0)
        // Half of a split button, which lights as a whole.
        .held(PRESSED)
        .name("Open in another app")
        .help("Open in another app")
        .menu(menu);
    row([what, more]).round(6.0).clip().hover(HOVER).stiff()
}

/// The app picked is the one folders open in from then on.
fn folder_menu(at: &WorksIn, open: &Offer<Do>, opens: &OpensIn) -> Vec<Item<Do>> {
    let chosen = opens.chosen();
    let editors = opens.editors.iter().map(|editor| Item::Do {
        name: editor.name.clone(),
        offer: match open {
            Offer::Ready(open) => {
                Offer::Ready(Do::OpenIn(editor.id.clone(), Box::new(open.clone())))
            }
            other => other.clone(),
        },
        ticked: Some(editor) == chosen,
        shortcut: None,
    });
    let copies = |name: &str, what: &str| Item::Do {
        name: name.to_owned(),
        offer: Offer::Ready(Do::Copy(what.to_owned())),
        ticked: false,
        shortcut: None,
    };
    let branch = at.branch.as_deref();
    let branch = branch.map(|branch| copies("Copy Branch Name", branch));
    let folder = copies("Copy Folder Path", &at.folder);
    let copies = branch.into_iter().chain([folder]);
    editors.chain([Item::Line]).chain(copies).collect()
}

/// What differs in the whole folder, whoever changed it, as it was when a turn
/// last ended there.
fn changes(at: &WorksIn, works: bool) -> El<Do> {
    let Some(changes) = &at.changes else {
        let none = match works {
            true => "Changes show after this turn",
            false => "No changes yet",
        };
        return line(icons::REVIEW, SECONDARY, [said_in(none, TERTIARY)]);
    };
    let files = plural(changes.files as usize, "file changed", "files changed");
    let count = |sign: &str, count: u32, ink| {
        maybe((count > 0).then_some(count), |count| {
            words(span(format!("{sign}{count}"), BODY.even_digits(), ink)).stiff()
        })
    };
    let kids = [
        said_in(&files, TEXT),
        space(),
        row([
            count("+", changes.added, ADDED),
            count("−", changes.removed, REMOVED),
        ])
        .gap(4.0)
        .stiff(),
    ];
    opens(
        line(icons::REVIEW, SECONDARY, kids),
        &files,
        offer(&at.review),
    )
    .help("Review every change in this folder, whoever made it")
}

fn parent(parent: &RelatedAgent) -> El<Do> {
    let by = said_in("Started by", SECONDARY).stiff();
    let it = said_in(name(&parent.card), TEXT);
    let named = format!("Started by {}", name(&parent.card));
    opens(
        line(icons::ARROW_UP_LEFT, SECONDARY, [by, it]),
        &named,
        offer(&parent.go),
    )
    .help(said::OPENS_PARENT)
}

/// The agent, or what it runs, was to stop and did not, until put away.
fn not_stopped(view: &NotDoneView) -> El<Do> {
    row([
        mark(icons::TRIANGLE_ALERT, 13.0, CAUTION)
            .stiff()
            .pads([1.0, 0.0, 0.0, 0.0]),
        words(span(not_done(view), SMALL, TEXT)).grow(),
        cross_button("Dismiss", offer(&view.put_away)).size(18.0, 18.0),
    ])
    .cross(Align::Start)
    .gap(8.0)
    .pad_xy(8.0, 6.0)
}

fn heading(it: &SectionLine, view: &CardView) -> El<Do> {
    let tasks = view.tasks.as_ref().filter(|_| it.section == Section::Tasks);
    let count = match tasks {
        Some(tasks) => format!("{}/{}", it.count, tasks.total),
        None => it.count.to_string(),
    };
    let urgent = it.urgent.filter(|_| it.folded);
    let urgent = maybe(urgent, |urgent| {
        let (icon, ink) = match urgent {
            Urgent::Waiting => (icons::NEEDS_YOU, YOU),
            Urgent::Failed => (icons::FAILED, FAILURE),
            Urgent::Server => (icons::TRIANGLE_ALERT, FAILURE),
        };
        let said = said::urgent(urgent);
        mark(icon, 13.0, ink).stiff().name(said).help(said)
    });
    let current = tasks.map(|tasks| tasks.current.as_str());
    let current = current.filter(|now| it.folded && !now.is_empty());
    let title = said::section(it.section);
    let named = format!("{title}, {count}");
    let chevron = match it.folded {
        true => icons::CHEVRON_RIGHT,
        false => icons::CHEVRON_DOWN,
    };
    let title = words(span(title, SMALL.weight(MEDIUM), TERTIARY)).lines(1);
    let head = row([
        title.stiff(),
        space(),
        urgent,
        maybe(current, |now| {
            words(span(now.to_owned(), SMALL, SECONDARY)).lines(1)
        }),
        words(span(count, SMALL.even_digits(), TERTIARY)).stiff(),
        mark(chevron, 11.0, QUATERNARY).stiff(),
    ]);
    let head = head.gap(6.0).height(HEAD).pad_xy(8.0, 0.0);
    opens(head, &named, offer(&it.fold)).on(!it.folded)
}

fn section(of: Section, view: &CardView, now_ms: i64, rows: &mut Vec<El<Do>>) {
    match of {
        Section::Tasks => {
            let tasks = view.tasks.iter();
            rows.extend(tasks.flat_map(|all| all.entries.iter().map(|it| task(it, &all.current))));
        }
        Section::Background => {
            rows.extend(view.servers.iter().map(server));
            rows.extend(view.jobs.iter().map(|it| job(it, now_ms)));
        }
        Section::Subagents => {
            rows.extend(view.subagents.iter().map(subagent));
            if !view.over.is_empty() {
                rows.push(over(&view.over));
            }
        }
    }
}

/// Wraps rather than being cut: its words are all the row has to say.
fn task(task: &TaskLine, current: &str) -> El<Do> {
    let (icon, icon_ink, ink, state) = match task.mark {
        TaskMark::Done => (icons::CIRCLE_CHECK, TERTIARY, TERTIARY, "Done"),
        TaskMark::Current => (icons::CIRCLE_DOT, TEXT, TEXT, "Under way"),
        TaskMark::Todo => (icons::CIRCLE, QUATERNARY, SECONDARY, "To do"),
    };
    let now = task.mark == TaskMark::Current;
    let said = match now && !current.is_empty() {
        true => current,
        false => &task.subject,
    };
    let weight = if now { MEDIUM } else { REGULAR };
    let icon = mark(icon, 14.0, icon_ink).stiff().name(state);
    row([
        column([icon]).pads([1.5, 0.0, 0.0, 0.0]).stiff(),
        words(span(said.to_owned(), BODY.weight(weight), ink)).grow(),
    ])
    .cross(Align::Start)
    .gap(8.0)
    .pad_xy(8.0, 5.0)
}

/// A tool server the agent is without; what its provider said of it comes
/// beside it.
fn server(it: &ServerView) -> El<Do> {
    let (icon, icon_ink, ink) = match it.needs_auth {
        true => (icons::LOCK, SECONDARY, TEXT),
        false => (icons::TRIANGLE_ALERT, FAILURE, FAILURE),
    };
    let named = said::server(it);
    let shown = said_in(&named, ink);
    if it.error.is_empty() {
        return line(icon, icon_ink, [shown]);
    }
    let more = said_in("Details", TERTIARY).stiff();
    let error = words(span(it.error.clone(), SMALL_CODE, TEXT)).selects();
    let error = scroll(("server", &it.name, &it.error), error.pad(14.0));
    let error = popover(&named, error).width(360.0).most_height(320.0);
    line(icon, icon_ink, [shown, space(), more])
        .round(CONTROL)
        .hover(HOVER)
        .name(format!("{named}: {}", it.error))
        .glances(Opens::After(Align::Start), RESTS, error)
}

/// A command the agent left running, or a watch its provider keeps, and how
/// long it has run; under the pointer, Stop, which ends it alone.
fn job(it: &JobLine, now_ms: i64) -> El<Do> {
    let command = matches!(it.kind, BackgroundKind::Shell | BackgroundKind::Unspecified);
    let ink = if it.stopping { TERTIARY } else { TEXT };
    let set = if command { SMALL_CODE } else { BODY };
    let first = first_line(&it.words).to_owned();
    let shown = words(span(first.clone(), set, ink))
        .lines(1)
        .help(&*it.words);
    let ran = age(now_ms - it.started_at_ms);
    let ran = words(span(ran, BODY.even_digits(), TERTIARY)).lines(1);
    let end = match (it.stopping, &it.stop) {
        (true, _) => said_in(said::STOPPING, TERTIARY),
        (false, Offered::Hidden) => ran,
        (false, stop) => {
            let stop = row([
                mark(icons::SQUARE, 10.0, TEXT),
                words(span("Stop", SMALL, TEXT)),
            ])
            .gap(4.0)
            .height(22.0)
            .pad_xy(6.0, 0.0)
            .round(6.0)
            .fill(WELL)
            // On a ground of its own, so it goes a step darker.
            .hover(PRESSED)
            .name("Stop")
            .help(said::KEEPS_RUNNING)
            .press(offer(stop));
            let ran = ran.side(Align::End).level(Align::Middle);
            layers([ran.off_hover(), stop.on_hover()])
        }
    };
    let icon = match it.kind {
        BackgroundKind::Monitor => icons::EYE,
        _ => icons::TERMINAL,
    };
    let refused = maybe(it.refused.as_ref(), |why| {
        words(span(first_line(why).to_owned(), SMALL, FAILURE))
            .lines(2)
            .pads([0.0, 8.0, 6.0, 30.0])
    });
    let shown = column([
        line(icon, SECONDARY, [shown, space(), end.stiff()]),
        refused,
    ]);
    let shown = shown.round(CONTROL).hover(HOVER).hover_group();
    match offer(&it.show) {
        // The step that started it is no longer there to go to.
        Offer::Hidden => shown,
        show => opens(shown, &first, show),
    }
}

/// An agent this one started. One simply running carries no mark.
fn subagent(it: &RelatedAgent) -> El<Do> {
    let icon = provider_mark(&it.card.provider, 12.0, TEXT);
    let icon = icon.unwrap_or_else(|| mark(icons::AGENT, 13.0, SECONDARY));
    let end = match it.standing {
        Some(ChildStanding::Waiting) => middle(mark(icons::NEEDS_YOU, 14.0, YOU))
            .size(22.0, 22.0)
            .round(11.0)
            .fill(YOU.faded(0.14)),
        Some(ChildStanding::Failed) => mark(icons::FAILED, 14.0, FAILURE),
        Some(ChildStanding::Away) => mark(icons::OFFLINE, 14.0, TERTIARY),
        Some(ChildStanding::Running | ChildStanding::Over) | None => nothing(),
    };
    let standing = said::standing(it.standing);
    let named = name(&it.card);
    // The mark is round, so its edge sits further out than a glyph's.
    let right = match it.standing {
        Some(ChildStanding::Waiting) => 4.0,
        _ => 8.0,
    };
    let shown = row([
        middle(icon).size(14.0, 14.0).stiff(),
        said_in(named, TEXT),
        space(),
        end.stiff(),
    ])
    .gap(8.0)
    .height(ROW)
    .pads([0.0, right, 0.0, 8.0]);
    let named = format!("{named}, {standing}");
    opens(shown, &named, offer(&it.go)).help(standing)
}

/// The agents it started that are over: one line between them, each opened
/// from its menu.
fn over(all: &[RelatedAgent]) -> El<Do> {
    let title = format!("{} finished", all.len());
    let menu = all.iter().map(|it| Item::Do {
        name: name(&it.card).to_owned(),
        offer: offer(&it.go),
        ticked: false,
        shortcut: None,
    });
    line(icons::CIRCLE_CHECK, SECONDARY, [said_in(&title, SECONDARY)])
        .round(CONTROL)
        .lights()
        .name(title)
        .menu(menu.collect())
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::title::Editor;

    #[test]
    fn a_folders_menu_opens_it_in_any_app_here_and_keeps_to_the_one_picked() {
        let editor = |name: &str| Editor {
            id: name.to_lowercase(),
            name: name.into(),
            files: name == "Finder",
        };
        let mut opens = OpensIn {
            editors: Rc::new([editor("Cursor"), editor("Zed"), editor("Finder")]),
            picked: None,
            mac: true,
        };
        assert_eq!(opens.said(), "Open in Cursor", "the likeliest");
        opens.picked = Some("zed".into());
        assert_eq!(opens.said(), "Open in Zed");
        let at = WorksIn {
            folder: "/home/tides".to_owned(),
            here: true,
            repository: true,
            branch: Some("main".to_owned()),
            base: None,
            reviews: false,
            changes: None,
            review: Offered::Hidden,
        };
        let open = Do::Open("the folder".to_owned());
        let menu = folder_menu(&at, &Offer::Ready(open.clone()), &opens);
        let apps: Vec<_> = menu
            .iter()
            .map_while(|item| match item {
                Item::Do {
                    name,
                    offer: Offer::Ready(Do::OpenIn(id, then)),
                    ticked,
                    ..
                } => {
                    assert_eq!(**then, open);
                    Some((name.as_str(), id.as_str(), *ticked))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            apps,
            [
                ("Cursor", "cursor", false),
                ("Zed", "zed", true),
                ("Finder", "finder", false),
            ]
        );
        opens.picked = Some("gone".into());
        assert_eq!(opens.said(), "Open in Cursor", "that app is gone");
    }
}
