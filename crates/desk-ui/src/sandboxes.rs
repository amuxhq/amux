//! Everything about sandboxes but starting one: the page in the middle of
//! the window, what is asked over it, and what is said where the person is.
//! The core says all of it, in its own words.

use app_core::kit::{Edit, KeysTarget, Offer as Offered};
use app_core::sandboxes::{
    AddsFile, Amount, CanRun, Lacks, ProviderGroup, ProviderRow, RepositoryPage, RepositoryRow,
    SandboxRow, SandboxSheet, SandboxWait, SandboxesAct, SignInRow, UnknownRow,
};
use app_core::{Act, Button, FieldId, Notice, Why};
use app_desk::DeskScreen;
use gui::code::code;
use gui::el::{
    Align, El, Item, Link, by_hand, column, layers, mark, maybe, nothing, rich, row, scroll, space,
    words,
};
use gui::geom::rect;
use gui::text::span;
use gui::window::Key;

use crate::composer::{coded, with_code};
use crate::controls::{
    Controls, Tone, button, buttons, chip, harmless, sheet, small_button, spinner, value, waiting,
};
use crate::does::Shares;
use crate::fields::{boxed, line_field, refused};
use crate::forms::{card, file_tick, group, noted, page as page_of, set_in, titled, two_lines};
use crate::personal::{page_over, personal_page, personal_row, text};
use crate::theme::*;
use crate::tile::{device_tile, provider_tile, tile};
use crate::words::chat::activity;
use crate::words::{Now, dated, offer};
use crate::{Do, icons, middle};

const TILE: f32 = 28.0;
/// The tallest a script is before it scrolls.
const SCRIPT: f32 = 320.0;
/// A sheet that lists everything there is to choose, each with a line of its
/// own and a button.
const WITH_CHOICES: f32 = 560.0;

pub fn sandboxes_middle(desk: &DeskScreen, now: &Now) -> El<Do> {
    let Some(page) = &desk.pages.sandboxes else {
        return nothing();
    };
    if page.loading {
        return waiting("Loading sandboxes").grow();
    }
    if let Some(page) = &page.personal_page {
        return personal_page(desk, page);
    }
    if let Some(page) = &page.repository_page {
        return of_repository(page);
    }
    let mut parts = Vec::new();
    if let Some(about) = &page.about {
        parts.push(words(span(about.clone(), BODY, SECONDARY)).leading(3.0));
    }
    parts.extend(page.yours.iter().map(notice_card));
    parts.extend(page.providers.iter().map(|at| providers(at, now, card)));
    if !page.repositories.is_empty() {
        let rows = page.repositories.iter().map(repository);
        parts.push(group("Repositories", rows, ""));
    }
    let rows = page.sign_ins.iter().map(signed_in);
    let rows = rows.chain([personal_row(&page.personal)]);
    parts.push(group("Every Sandbox Has", rows, &page.reads_everything));
    let unknown = page.unknown.iter();
    parts.extend(unknown.map(|it| group(&it.title, it.rows.iter().map(unknown_row), "")));
    let page = page_of("sandboxes", parts);
    column([page]).grow_down().grow()
}

/// One repository's sandboxes, by how they stand.
fn of_repository(it: &RepositoryPage) -> El<Do> {
    let head = page_over(&it.back, &it.name, &it.line);
    let groups = it.groups.iter().map(|at| {
        let foot = at.foot.as_deref().unwrap_or_default();
        group(&at.title, at.rows.iter().map(sandbox), foot)
    });
    let parts: Vec<_> = [head].into_iter().chain(groups).collect();
    let page = page_of("a repository's sandboxes", parts);
    column([page]).grow_down().grow()
}

fn sandbox(it: &SandboxRow) -> El<Do> {
    let tile = match &it.program {
        Some(program) => provider_tile(program, program, TILE),
        None => device_tile(icons::SANDBOX, TILE),
    };
    let line = listed(
        tile,
        two_lines(it.name.clone(), it.line.clone()),
        [quiet(&it.button).name(format!("{} {}", it.button.label, it.name))],
    );
    match &it.open {
        Some(open) => line.lights().name(&*it.name).press(offer(open)),
        None => line,
    }
    .id(&it.id.0)
}

/// A button of the core's: the label, and what it does.
fn quiet(it: &Button) -> El<Do> {
    small_button(&it.label, Tone::Quiet, offer(&it.act))
}

pub(crate) fn can_run(it: &CanRun) -> El<Do> {
    let said = two_lines(it.title.clone(), it.detail.clone());
    let tile = device_tile(icons::SANDBOX, TILE);
    listed(tile, said, [quiet(&it.set_up)])
}

pub(crate) fn listed(tile: El<Do>, said: El<Do>, end: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    let mut kids = vec![tile, said.grow()];
    kids.extend(end);
    row(kids).gap(12.0).pad_xy(14.0, 10.0)
}

/// What sandboxes run on or could, a card for each kind.
pub(crate) fn providers(
    it: &ProviderGroup,
    now: &Now,
    on: impl FnOnce(Vec<El<Do>>) -> El<Do>,
) -> El<Do> {
    let rows = it.rows.iter().map(|it| provider(it, now));
    let foot = it.foot.as_deref().unwrap_or_default();
    titled(&it.title, on(rows.collect()), foot)
}

pub(crate) fn provider(it: &ProviderRow, now: &Now) -> El<Do> {
    let ink = if it.failed { CAUTION } else { SECONDARY };
    let stands = row([
        maybe(it.at_work.then_some("Getting ready"), |said| {
            spinner(said).stiff()
        }),
        words(span(it.line.clone(), SMALL, ink)),
    ]);
    // One that can't is there to say why, and is nothing to choose.
    let ink = if it.cannot { SECONDARY } else { TEXT };
    let name = words(span(it.name.clone(), BODY.weight(MEDIUM), ink)).lines(1);
    let note = maybe(it.note.as_ref(), |note| {
        words(span(note.clone(), SMALL, SECONDARY))
    });
    let more = maybe((!it.menu.is_empty()).then_some(&it.menu), |menu| {
        let does = menu
            .iter()
            .map(|it| Item::new(it.label.clone(), offer(&it.act)));
        more_for(&it.name, does.collect())
    });
    let button = maybe(it.button.as_ref(), |button| {
        quiet(button).name(format!("{} {}", button.label, it.name))
    });
    let icon = it.computer.map_or(icons::CLOUD, ui_parts::devices::icon);
    let line = listed(
        device_tile(icon, TILE),
        column([name, stands.gap(6.0), note]).gap(2.0),
        [button, more],
    )
    .id(&it.provider.0)
    .name(&*it.name);
    match &it.notice {
        Some(notice) => column([
            line,
            said(&dated(notice, now), SMALL).pads([0.0, 14.0, 12.0, 14.0 + TILE + 12.0]),
        ]),
        None => line,
    }
}

pub(crate) fn more_for(name: &str, does: Vec<Item<Do>>) -> El<Do> {
    middle(mark(icons::ELLIPSIS, 16.0, SECONDARY))
        .size(BUTTON, BUTTON)
        .stiff()
        .round(CONTROL)
        .lights()
        .name(format!("More for {name}"))
        .menu(does)
}

/// How much of a computer they may have, and what comes of that much.
fn amount(it: &Amount) -> El<Do> {
    let sizes = it.choices.iter();
    let sizes =
        sizes.map(|size| Item::new(size.name.clone(), offer(&size.pick)).ticked(size.chosen));
    let chosen = value(it.chosen())
        .name(format!("{}: {}", it.name, it.chosen()))
        .menu(sizes.collect());
    noted(&it.name, &it.said, [chosen.stiff()])
}

fn repository(it: &RepositoryRow) -> El<Do> {
    let said = [Some(&it.line), it.count.as_ref()];
    let said: Vec<_> = said.into_iter().flatten().map(|it| &**it).collect();
    let mut more = vec![span(said.join(" · "), SMALL, SECONDARY)];
    if let Some(trouble) = &it.trouble {
        more.insert(0, span(format!("{trouble} "), SMALL, CAUTION));
    }
    let mut links = Vec::new();
    if let Some(changed) = &it.changed {
        more.push(span(format!(" · {} ", changed.words), SMALL, SECONDARY));
        let to = span(changed.chat.label.clone(), SMALL, SECONDARY);
        more.push(to.link(0));
        links.push(Link {
            press: offer(&changed.chat.act),
            help: "Open its chat".to_owned(),
            menu: Vec::new(),
        });
    }
    let size = it.sizes.iter().find(|size| size.chosen);
    let size = size.zip(it.new_ones_get.as_ref());
    let size = maybe(size, |(size, said)| {
        let sizes = (it.sizes.iter())
            .map(|size| Item::new(size.name.clone(), offer(&size.pick)).ticked(size.chosen));
        chip(None, said, true)
            .name(format!("Size of new sandboxes: {}", size.name))
            .menu(sizes.collect())
    });
    let mut does = Vec::new();
    for one in &it.menu {
        if one.apart {
            does.push(Item::Line);
        }
        let item = Item::new(one.button.label.clone(), offer(&one.button.act));
        does.push(item.more(one.said.clone()));
    }
    let more_does = more_for(&it.name, does);
    let line = listed(
        tile(it.mark.as_ref(), false, TILE),
        column([
            words(span(it.name.clone(), BODY.weight(MEDIUM), TEXT)).lines(1),
            rich(more).links(links),
        ])
        .gap(2.0),
        // What its new sandboxes get is of no use before it can be set up.
        [maybe(it.why.as_ref(), quiet), size.stiff(), more_does],
    );
    let line = match &it.open {
        Some(open) => line.lights().name(&*it.name).press(offer(open)),
        None => line,
    };
    let files = it.files.iter().map(|file| {
        let path = words(span(file.path.clone(), SMALL_CODE, TEXT)).cut_middle();
        let said = maybe(file.said.as_ref(), |said| {
            words(span(said.clone(), SMALL, SECONDARY))
        });
        let changed = words(span(file.changed.clone(), SMALL, SECONDARY));
        row([
            mark(icons::FILE_TEXT, 15.0, SECONDARY).stiff(),
            column([path, changed, said]).gap(1.0),
            space(),
            quiet(&file.edit).name(format!("{} {}", file.edit.label, file.path)),
        ])
        .gap(10.0)
    });
    let files: Vec<_> = files.collect();
    match files.is_empty() {
        true => line,
        false => column([
            line,
            column(files)
                .gap(9.0)
                .pads([0.0, 14.0, 12.0, 14.0 + TILE + 12.0]),
        ]),
    }
    .id(&it.address)
}

/// Asks which other file of the checkout they are to get.
pub fn adds_file(it: Option<&AddsFile>, to: Shares) -> El<Do> {
    maybe(it, |adds| {
        let pick = Do::PickShared(to, adds.root.clone());
        let add = row([
            middle(mark(icons::PLUS, 14.0, SECONDARY)).size(16.0, 16.0),
            words(span("Add a File…", BODY, SECONDARY)).lines(1),
        ]);
        // In line with the boxes over it, and lit as far around as beneath.
        let add = add
            .gap(10.0)
            .height(SMALL_BUTTON)
            .pad_xy(6.0, 0.0)
            .round(CONTROL)
            .lights()
            .press(gui::el::Offer::Ready(pick));
        row([add]).pads([-3.0, 0.0, -3.0, -6.0])
    })
}

fn signed_in(it: &SignInRow) -> El<Do> {
    let ink = if it.stopped { CAUTION } else { SECONDARY };
    let said = column([
        words(span(it.name.clone(), BODY.weight(MEDIUM), TEXT)).lines(1),
        words(span(it.line.clone(), SMALL, ink)).lines(1),
    ]);
    let sign_in = quiet(&it.sign_in).name(format!("{} to {}", it.sign_in.label, it.name));
    let tile = match it.agent {
        true => provider_tile(&it.program, &it.name, TILE),
        false => device_tile(icons::GIT_BRANCH, TILE),
    };
    let use_key = maybe(it.use_key.as_ref(), |does| {
        quiet(does).name(format!("{} for {}", does.label, it.name))
    });
    listed(tile, said.gap(2.0), [use_key, sign_in])
}

fn unknown_row(it: &UnknownRow) -> El<Do> {
    let delete = small_button(&it.delete.label, Tone::Destructive, offer(&it.delete.act));
    listed(
        device_tile(icons::SANDBOX, TILE),
        two_lines(it.name.clone(), it.line.clone()),
        [
            quiet(&it.recover).name(format!("Recover {}", it.name)),
            delete.name(format!("Delete {}", it.name)),
        ],
    )
    .id(&it.machine)
}

/// What is said, with what can be done about it under it.
fn said(notice: &Notice, set: gui::text::Type) -> El<Do> {
    let ink = if notice.waits { SECONDARY } else { TEXT };
    let detail = maybe(notice.detail.as_ref(), |detail| {
        words(span(detail.clone(), SMALL, SECONDARY)).selects()
    });
    let does = notice.buttons.iter().map(quiet);
    let does = match notice.buttons.is_empty() {
        true => nothing(),
        false => column([buttons(does)]).pads([6.0, 0.0, 0.0, 0.0]),
    };
    column([
        words(span(notice.title.clone(), set, ink)).selects(),
        detail,
        does,
    ])
    .gap(3.0)
}

/// Something wrong, or waited for, on a card of its own: over the message in
/// a chat and on the New Agent page, and at the foot of the list of agents.
pub fn notice_card(notice: &Notice) -> El<Do> {
    let (icon, ink) = match notice {
        Notice { waits: true, .. } => (icons::CLOCK, SECONDARY),
        Notice { asks: true, .. } => (icons::CIRCLE_HELP, SECONDARY),
        _ => (icons::CIRCLE_ALERT, CAUTION),
    };
    // Beside its words where there is the room for both, and under them
    // where there is not.
    let words_of = column([
        words(span(notice.title.clone(), BODY.weight(MEDIUM), TEXT)).selects(),
        maybe(notice.detail.as_ref(), |detail| with_code(detail).selects()),
    ])
    .gap(2.0);
    let does = notice.buttons.iter().enumerate().map(|(at, it)| {
        let tone = if at == 0 { Tone::Primary } else { Tone::Quiet };
        let tone = if notice.waits { Tone::Quiet } else { tone };
        small_button(&it.label, tone, offer(&it.act))
    });
    let does: Vec<_> = does.collect();
    let count = does.len();
    let kids = [
        column([mark(icon, 15.0, ink)]).pads([1.0, 0.0, 0.0, 0.0]),
        words_of,
    ];
    by_hand(kids.into_iter().chain(does), move |room| {
        const ICON: f32 = 15.0;
        const APART: f32 = 11.0;
        let said = ICON + APART;
        let buttons = 2..2 + count;
        let wides: Vec<f32> = buttons.clone().map(|at| room.natural(at)).collect();
        let wide = wides.iter().map(|wide| wide + 6.0).sum::<f32>() - 6.0;
        let none = count == 0;
        let beside = room.width - said - wide - 14.0;
        let fits = none || beside >= 230.0;
        let width = match (none, fits) {
            (true, _) | (_, false) => room.width - said,
            (false, true) => beside,
        };
        let tall = room.height_at(1, width);
        room.put(0, rect(0.0, 0.0, ICON, ICON + 1.0));
        if none {
            room.put(1, rect(said, 0.0, width, tall));
            return tall;
        }
        let does = SMALL_BUTTON;
        if fits {
            let all = tall.max(does);
            room.put(1, rect(said, ((all - tall) / 2.0).round(), width, tall));
            room.put(0, rect(0.0, ((all - tall) / 2.0).round(), ICON, ICON + 1.0));
            let y = ((all - does) / 2.0).round();
            // The one to press first is at the end, as in every sheet.
            let mut end = room.width;
            for (at, wide) in buttons.zip(wides) {
                room.put(at, rect(end - wide, y, wide, does));
                end -= wide + 6.0;
            }
            return all;
        }
        room.put(1, rect(said, 0.0, width, tall));
        let mut start = said;
        for (at, wide) in buttons.zip(wides) {
            room.put(at, rect(start, tall + 8.0, wide, does));
            start += wide + 6.0;
        }
        tall + 8.0 + does
    })
    .pad_xy(13.0, 10.0)
    .fill(RAISED)
    .border(1.0, LINE)
    .round(CARD_CORNER)
    .name(&*notice.title)
}

/// In place of a tool that has nothing to show before its sandbox is up.
pub fn sandbox_wait(wait: &SandboxWait, now: &Now) -> El<Do> {
    let starting = maybe(wait.starting.as_ref(), |it| {
        let (said, clock) = activity(it, now.ms());
        let clock = clock.map(|clock| format!("  {clock}")).unwrap_or_default();
        let said = vec![
            span(said, BODY, SECONDARY),
            span(clock, BODY.even_digits(), TERTIARY),
        ];
        row([spinner(""), rich(said).lines(1).aside()])
            .gap(10.0)
            .side(Align::Middle)
    });
    let notice = maybe(wait.notice.as_ref(), |it| notice_card(&dated(it, now)));
    let all = column([starting, notice]).gap(14.0).pad(16.0);
    let all = column([all.grow().most_width(452.0).side(Align::Middle)]);
    column([space().grow_down(), all, space().grow_down()]).grow_down()
}

/// What there is to say wherever the person is, at the foot of the list of
/// agents.
pub fn notices(desk: &DeskScreen) -> El<Do> {
    let notices = &desk.pages.notices;
    maybe(notices.first(), |notice| {
        column([notice_card(notice)]).pads([0.0, 8.0, 8.0, 8.0])
    })
}

/// What is asked over the window.
pub fn asks<'a>(
    desk: &DeskScreen,
    it: &'a SandboxSheet,
    now: &Now,
) -> (&'a Offered<Act, Why>, El<Do>) {
    let profile = desk.pages.agents.as_ref().map(|it| it.profile.clone());
    let profile = profile.unwrap_or_default();
    let away = &it.put_away;
    let plain = |said: &String| {
        let parts = ui_parts::said::pressed(said).map(|(part, named)| match named {
            true => span(part, BODY.weight(MEDIUM), TEXT),
            false => span(part, BODY, SECONDARY),
        });
        rich(parts.collect::<Vec<_>>()).leading(3.0).selects()
    };
    let shown_code = maybe(it.code.as_ref(), |code| {
        // Read across to another window, a character at a time.
        let code = words(span(code.clone(), CODE.sized(26.0).weight(MEDIUM), TEXT));
        column([code.lines_stand(Align::Middle).selects()])
            .pad_xy(12.0, 14.0)
            .fill(INSET)
            .border(1.0, LINE)
            .round(CONTROL)
    });
    let ticks = it.ticks.iter().map(|it| {
        let said = it.said.as_deref().unwrap_or_default();
        file_tick(&it.path, said, it.on, offer(&it.turn))
    });
    let ticks: Vec<_> = ticks.collect();
    let title = maybe(it.ticks_title.as_ref(), |title| {
        words(span(title.clone(), SMALL.weight(SEMIBOLD), TEXT))
    });
    let ticks = match ticks.is_empty() {
        true => nothing(),
        false => column(ticks).gap(10.0),
    };
    let adds = adds_file(it.adds.as_ref(), Shares::Sheet(profile.clone()));
    let ticks = maybe(it.ticks_title.as_ref(), |_| {
        column([title, ticks, adds]).gap(10.0)
    });
    let first = it.buttons.first();
    let field = maybe(it.field.as_ref(), |field| {
        let id = match field.secret {
            true => FieldId::SandboxKey(profile.clone()),
            false => FieldId::SandboxCode(profile.clone()),
        };
        let (secret, to) = (field.secret, profile.clone());
        let typed = move |edit: Edit| {
            let typed = match secret {
                true => SandboxesAct::KeyTyped(edit),
                false => SandboxesAct::AnswerTyped(edit),
            };
            Act::Sandboxes(to.clone(), typed)
        };
        let enter = first.and_then(|it| offer(&it.act).ready().cloned());
        let line = line_field(("sandbox", secret), &field.given, SMALL_CODE, typed)
            .placeholder_set(BODY)
            .placeholder(match (&field.hint, &field.note) {
                (Some(hint), _) => hint,
                (None, Some(_)) => "",
                (None, None) => &field.label,
            })
            .on(Key::Enter, enter);
        // Whoever looks over a shoulder is not to read it.
        let line = if secret { line.secret() } else { line };
        let over = field.note.as_ref().filter(|_| field.hint.is_none());
        let label = maybe(over, |_| {
            words(span(field.label.clone(), BODY, TEXT)).unsaid()
        });
        let note = maybe(field.note.as_ref(), |note| {
            words(span(note.clone(), SMALL, SECONDARY))
        });
        let keys = desk.pages.keys.as_ref();
        let line = boxed(line, &field.label, KeysTarget::Field(id), keys);
        column([label, line, note]).gap(6.0)
    });
    let run = maybe(it.command.as_ref(), |line| {
        let line = words(span(line.clone(), SMALL_CODE, TEXT))
            .selects()
            .pad_xy(10.0, 8.0)
            .fill(INSET)
            .border(1.0, LINE)
            .round(CONTROL);
        column([maybe(it.command_words.as_ref(), plain), line]).gap(8.0)
    });
    let amounts = maybe((!it.amounts.is_empty()).then_some(&it.amounts), |all| {
        let foot = maybe(it.foot.as_ref(), |foot| {
            words(span(foot.clone(), SMALL, SECONDARY))
        });
        column([set_in(all.iter().map(amount)), foot]).gap(8.0)
    });
    let choices = it.providers.iter().map(|at| providers(at, now, set_in));
    let choices: Vec<_> = choices.collect();
    let choices = maybe((!choices.is_empty()).then_some(choices), |all| {
        column(all).gap(18.0)
    });
    let note = maybe(it.note.as_ref(), |note| {
        column([
            words(span(note.title.clone(), SMALL.weight(SEMIBOLD), TEXT)),
            words(span(note.words.clone(), SMALL, SECONDARY))
                .leading(3.0)
                .selects(),
        ])
        .gap(2.0)
        .pad_xy(12.0, 10.0)
        // Only to be read, so it doesn't look like the field it stands by.
        .fill(WELL)
        .round(CONTROL)
    });
    let losses = maybe((!it.losses.is_empty()).then_some(&it.losses), |all| {
        let rows = all.iter();
        set_in(rows.map(|(chat, loses)| two_lines(chat.clone(), loses.clone()).pad_xy(14.0, 10.0)))
    });
    let files = it.files.iter().map(|(path, text)| {
        let text = code(text.clone(), CODE, PROSE).leading(3.0).wraps();
        let text = scroll(
            ("script", path),
            column([text.el("script")]).pad_xy(12.0, 10.0),
        );
        let text = text.read_by_key().fades(INSET).most_height(SCRIPT);
        column([
            words(span(path.clone(), SMALL_CODE, SECONDARY)),
            layers([text])
                .fill(INSET)
                .border(1.0, LINE)
                .round(CONTROL)
                .clip()
                .selects(),
        ])
        .gap(6.0)
    });
    let files = column(files.collect::<Vec<_>>()).gap(12.0);
    let working = maybe(it.working.as_ref(), |working| {
        row([
            spinner(working),
            words(span(working.clone(), BODY, SECONDARY)),
        ])
        .gap(8.0)
    });
    // The one it is for at the end, and the way out before all of them.
    let does = it.buttons.iter().enumerate().rev().map(|(at, one)| {
        let tone = match (at, it.loses) {
            _ if it.waits => Tone::Quiet,
            (0, true) => Tone::Destroys,
            (0, false) => Tone::Primary,
            _ => Tone::Quiet,
        };
        button(&one.label, tone, offer(&one.act))
    });
    let aside = maybe(it.aside.as_ref(), |one| {
        button(&one.label, Tone::Quiet, offer(&one.act))
    });
    let mut end = vec![aside, space(), harmless(&away.label, offer(&away.act))];
    end.extend(does);
    let shown = column([
        column([
            words(span(it.title.clone(), READING.weight(SEMIBOLD), TEXT)),
            maybe((!it.words.is_empty()).then_some(&it.words), |said| {
                column(said.iter().map(plain).collect::<Vec<_>>()).gap(10.0)
            }),
        ])
        .gap(8.0),
        choices,
        shown_code,
        amounts,
        losses,
        run,
        maybe((!it.files.is_empty()).then_some(files), |files| files),
        ticks,
        maybe(it.text.as_ref(), |it| text(desk, &profile, it)),
        field,
        note,
        refused(it.problem.clone()),
        working,
        row(end).gap(8.0),
    ])
    .gap(14.0)
    .width(match it.providers.is_empty() {
        true => SHEET + 40.0,
        false => WITH_CHOICES,
    })
    .pad(20.0);
    (&away.act, sheet(&it.title, shown))
}

/// What could not be brought to a sandbox that is being set up: all of it
/// leads to where it is added.
pub fn lacks(it: &Lacks) -> El<Do> {
    let mut parts: Vec<_> = coded(&it.said).collect();
    parts.push(span(" ".to_owned(), SMALL, SECONDARY));
    parts.push(span(it.add.label.clone(), SMALL, TEXT).under(QUATERNARY));
    parts.push(span(".".to_owned(), SMALL, SECONDARY));
    rich(parts)
        .pads([2.0, 0.0, 2.0, 30.0])
        .name(it.whole().replace('`', ""))
        .press(offer(&it.add.act))
}
