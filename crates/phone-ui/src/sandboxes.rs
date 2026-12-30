//! Everything about sandboxes but starting one: their page, what is asked
//! about them on a sheet, and what is said where the person is. The core says
//! all of it, in its own words.

use app_core::devices::ReplaceView;
use app_core::sandboxes::{
    Amount, Lacks, ProviderGroup, ProviderRow, RepositoryPage, RepositoryRow, SandboxRow,
    SandboxSheet, SandboxWait, SandboxesPage, SignInRow, UnknownRow,
};
use app_core::{Button, ByteKey, FieldId, Notice};
use gui::code::code;
use gui::color::Shade;
use gui::el::{
    Align, El, Item, Offer, column, hosted, mark, maybe, nothing, rich, row, scroll, space, words,
};
use gui::text::span;
use ui_parts::around::activity;
use ui_parts::look::{MEDIUM, SEMIBOLD};
use ui_parts::marks::provider_mark;
use ui_parts::said::{Now, dated, facts, offer, pressed};
use ui_parts::tile::tile;
use ui_parts::{icons, middle};

use crate::FromApp;
use crate::controls::{Tone, answers, button, panel, tick};
use crate::does::Do;
use crate::fields::{Written, number};
use crate::look::*;
use crate::personal::{self, personal_row};
use crate::rows::*;

pub fn sandboxes(page_of: &SandboxesPage, app: &FromApp) -> El<Do> {
    let look = app.look;
    if page_of.loading {
        return page(app, "sandboxes", [waiting(look, "Loading sandboxes…")]);
    }
    let quiet = |said: &str| words(span(said.to_owned(), look.detail, MUTED));
    let mut parts = Vec::new();
    parts.extend(page_of.about.as_ref().map(|about| margin([quiet(about)])));
    let yours = page_of.yours.iter();
    parts.extend(yours.map(|it| column([notice_panel(look, it)]).pad_xy(FLOATS_IN, 0.0)));
    let part = |title: &str, rows: Vec<El<Do>>, note: El<Do>| {
        column([
            section(look, title, None),
            group(look, AFTER_LEAD, rows),
            note,
        ])
        .gap(8.0)
    };
    let runs = page_of.providers.iter();
    parts.extend(runs.map(|at| providers(look, at, app.now)));
    if !page_of.repositories.is_empty() {
        let rows = page_of.repositories.iter().map(|it| repository(look, it));
        parts.push(
            column([
                section(look, "Repositories", None),
                group(look, PLAIN + side(look) + 12.0, rows),
            ])
            .gap(8.0),
        );
    }
    let rows = page_of.sign_ins.iter().map(|it| signed_in(look, it));
    let rows = rows.chain([personal_row(look, &page_of.personal)]);
    let reads = margin([quiet(&page_of.reads_everything)]);
    parts.push(part("Every Sandbox Has", rows.collect(), reads));
    parts.extend(page_of.unknown.iter().map(|it| {
        let rows = it.rows.iter().map(|it| unknown(look, it));
        let rows = group(look, AFTER_LEAD, rows);
        column([margin([quiet(&it.title)]), rows]).gap(8.0)
    }));
    page(app, "sandboxes", parts)
}

/// One repository's sandboxes, by how they stand.
pub fn of_repository(it: &RepositoryPage, app: &FromApp) -> El<Do> {
    let look = app.look;
    let quiet = |said: &str| margin([words(span(said.to_owned(), look.detail, MUTED))]);
    let groups = it.groups.iter().map(|at| {
        let rows = at.rows.iter().map(|it| sandbox(look, it));
        column([
            section(look, &at.title, None),
            group(look, AFTER_LEAD, rows),
            maybe(at.foot.as_ref(), |foot| quiet(foot)),
        ])
        .gap(8.0)
    });
    let parts: Vec<_> = [quiet(&it.line)].into_iter().chain(groups).collect();
    page(app, "a repository's sandboxes", parts)
}

fn sandbox(look: &Look, it: &SandboxRow) -> El<Do> {
    let large = look.grown(LEAD).min(32.0);
    let program = it.program.as_ref();
    let lead = program.and_then(|program| provider_mark(program, large, INK));
    let row = acts(
        look,
        lead.unwrap_or_else(|| boxed_mark(look)),
        two(look, &it.name, &it.line, MUTED),
        vec![small(look, &it.button, &it.name, INK)],
    );
    match &it.open {
        Some(open) => (row.held(HELD).name(format!("{}, {}", it.name, it.line))).press(offer(open)),
        None => row,
    }
    .id(&it.id.0)
}

/// How large a repository's tile is.
fn side(look: &Look) -> f32 {
    look.grown(32.0).min(48.0)
}

/// A button of the core's at the end of a row.
pub fn small(look: &Look, it: &Button, of: &str, ink: Shade) -> El<Do> {
    let does = offer(&it.act);
    if does == Offer::Hidden {
        return nothing();
    }
    let ink = if matches!(does, Offer::Ready(_)) {
        ink
    } else {
        FAINT
    };
    let word = words(span(it.label.clone(), look.detail.weight(MEDIUM), ink)).lines(1);
    let tall = look.grown(32.0);
    middle(word)
        .height(tall)
        .pad_xy(14.0, 0.0)
        .round(tall / 2.0)
        .fill(SUNKEN)
        .held(HELD)
        .name(format!("{}, {of}", it.label))
        .press(does)
}

/// What something is called and how it stands, with what is done about it at
/// the row's end, or under its words where they need the width.
pub fn acts(look: &Look, lead: El<Do>, what: [El<Do>; 2], does: Vec<El<Do>>) -> El<Do> {
    acts_in(look, PLAIN, lead, what, does)
}

/// [`acts`], its ends `inset` in from what it stands in.
fn acts_in(look: &Look, inset: f32, lead: El<Do>, what: [El<Do>; 2], does: Vec<El<Do>>) -> El<Do> {
    let said = column(what).gap(2.0);
    match look.stacks() || does.len() > 1 {
        true => {
            let does = match look.stacks() {
                true => column(does).cross(Align::Start),
                false => row(does),
            };
            let both = column([said, does.gap(8.0)]).gap(8.0);
            line_in(look, inset, lead, both, nothing())
        }
        false => {
            let trail = does.into_iter().next().unwrap_or_else(nothing);
            line_in(look, inset, lead, said, trail)
        }
    }
}

fn boxed_mark(look: &Look) -> El<Do> {
    lead_mark(look, icons::SANDBOX)
}

fn lead_mark(look: &Look, icon: gui::brush::Drawing) -> El<Do> {
    mark(icon, look.grown(LEAD).min(32.0), MUTED)
}

pub fn two(look: &Look, name: &str, under: &str, ink: Shade) -> [El<Do>; 2] {
    let under = Some(under).filter(|under| !under.is_empty());
    [
        words(span(name.to_owned(), look.body.weight(MEDIUM), INK)),
        maybe(under, |under| {
            words(span(under.to_owned(), look.under, ink))
        }),
    ]
}

/// What sandboxes run on or could, a list for each kind.
pub fn providers(look: &Look, it: &ProviderGroup, now: &Now) -> El<Do> {
    let rows = it.rows.iter().map(|it| provider(look, it, now));
    column([
        section(look, &it.title, None),
        group(look, AFTER_LEAD, rows),
        maybe(it.foot.as_ref(), |foot| {
            margin([words(span(foot.clone(), look.detail, MUTED))])
        }),
    ])
    .gap(8.0)
}

pub fn provider(look: &Look, it: &ProviderRow, now: &Now) -> El<Do> {
    let ink = if it.failed { CAUTION } else { MUTED };
    let icon = it.computer.map_or(icons::CLOUD, ui_parts::devices::icon);
    let [name, stands] = two(look, &it.name, &it.line, ink);
    let stands = match it.at_work {
        true => row([
            dot(MUTED).stiff(),
            words(span(it.line.clone(), look.under, MUTED)),
        ])
        .gap(8.0),
        false => stands,
    };
    let note = maybe(it.note.as_ref(), |note| {
        words(span(note.clone(), look.under, MUTED))
    });
    let row = match it.menu.is_empty() {
        true => acts(
            look,
            lead_mark(look, icon),
            [name, column([stands, note]).gap(2.0)],
            (it.button.iter())
                .map(|button| small(look, button, &it.name, INK))
                .collect(),
        ),
        false => {
            let does = it.menu.iter();
            let does = does.map(|it| Item::new(it.label.clone(), offer(&it.act)));
            line(
                look,
                lead_mark(look, icon),
                column([name, stands]).gap(2.0),
                mark(icons::ELLIPSIS, look.grown(20.0).min(30.0), MUTED),
            )
            .held(HELD)
            .name(format!("{}, {}", it.name, it.line))
            .menu(does.collect())
        }
    };
    let row = match &it.notice {
        Some(notice) => column([
            row,
            column([said(look, &dated(notice, now))]).pads([0.0, 16.0, 14.0, AFTER_LEAD]),
        ]),
        None => row,
    };
    row.id(&it.provider.0)
}

/// The whole row opens the menu of what there is to do with it, the size of
/// its new sandboxes among that.
fn repository(look: &Look, it: &RepositoryRow) -> El<Do> {
    let size = it.sizes.iter().find(|size| size.chosen);
    let gets = size.and(it.new_ones_get.as_ref());
    let more = facts(it.count.iter().chain(gets).cloned());
    let line_of = match (&it.trouble, &it.changed) {
        (Some(trouble), _) => format!("{trouble} {}", it.line),
        (None, Some(changed)) => {
            format!("{} · {} {}", it.line, changed.words, changed.chat.label)
        }
        (None, None) => it.line.clone(),
    };
    let [name, under] = two(look, &it.name, &line_of, MUTED);
    // Only what is wrong is coloured, and not what is said of it.
    let under = match &it.trouble {
        Some(trouble) => rich([
            span(format!("{trouble} "), look.under, CAUTION),
            span(it.line.clone(), look.under, MUTED),
        ]),
        None => under,
    };
    let more_said = maybe(Some(&more).filter(|more| !more.is_empty()), |more| {
        words(span(more.clone(), look.under, MUTED))
    });
    let mut items = Vec::new();
    if let (Some(open), Some(count)) = (&it.open, &it.count) {
        items.push(Item::new(format!("Show {count}"), offer(open)));
    }
    items.extend((it.why.iter()).map(|it| Item::new(it.label.clone(), offer(&it.act))));
    for one in &it.menu {
        if one.apart {
            items.push(Item::Line);
        }
        let does = Item::new(one.button.label.clone(), offer(&one.button.act));
        items.push(does.more(one.said.clone()));
    }
    if !it.sizes.is_empty() {
        items.push(Item::Title("New Sandboxes Get".to_owned()));
        let sizes = it.sizes.iter();
        items.extend(
            sizes.map(|size| Item::new(size.name.clone(), offer(&size.pick)).ticked(size.chosen)),
        );
    }
    let opens = mark(icons::ELLIPSIS, look.grown(20.0).min(30.0), MUTED);
    let head = line(
        look,
        tile(&look.parts, it.mark.as_ref(), false, side(look)),
        column([name, under, more_said]).gap(2.0),
        opens,
    )
    .held(HELD)
    .name(format!("{}, {line_of}, {more}", it.name))
    .menu(items);
    let files = it.files.iter().map(|file| {
        let path = words(span(file.path.clone(), look.small_mono, INK));
        let said = maybe(file.said.as_ref(), |said| {
            words(span(said.clone(), look.caption, MUTED))
        });
        let changed = words(span(file.changed.clone(), look.caption, MUTED));
        let edit = small(look, &file.edit, &file.path, INK);
        match look.stacks() {
            true => column([path, changed, said, row([edit])]).gap(6.0),
            false => row([
                column([path.cut_middle(), changed, said]).gap(2.0).grow(),
                edit.stiff(),
            ])
            .gap(12.0),
        }
    });
    let files: Vec<_> = files.collect();
    let files = match files.is_empty() {
        true => nothing(),
        false => column(files)
            // Room for a finger on each.
            .gap(16.0)
            .pads([8.0, 16.0, 12.0, PLAIN + side(look) + 12.0]),
    };
    column([head, files]).id(&it.address)
}

fn signed_in(look: &Look, it: &SignInRow) -> El<Do> {
    let large = look.grown(LEAD).min(32.0);
    let lead = match it.agent {
        true => provider_mark(&it.program, large, INK),
        false => None,
    };
    let lead = lead.unwrap_or_else(|| mark(icons::GIT_BRANCH, large, MUTED));
    let ink = if it.stopped { CAUTION } else { MUTED };
    acts(
        look,
        lead,
        two(look, &it.name, &it.line, ink),
        [Some(&it.sign_in), it.use_key.as_ref()]
            .into_iter()
            .flatten()
            .map(|does| small(look, does, &it.name, INK))
            .collect(),
    )
}

fn unknown(look: &Look, it: &UnknownRow) -> El<Do> {
    acts(
        look,
        boxed_mark(look),
        two(look, &it.name, &it.line, MUTED),
        vec![
            small(look, &it.recover, &it.name, INK),
            small(look, &it.delete, &it.name, FAILURE),
        ],
    )
    .id(&it.machine)
}

/// Words with code between backticks.
pub fn with_code(look: &Look, said: &str) -> El<Do> {
    rich(coded(look, said, MUTED))
}

/// What is said, with what can be done about it under it. The one to press
/// is at the end, as on every sheet.
fn said(look: &Look, notice: &Notice) -> El<Do> {
    let does = notice.buttons.iter().enumerate().rev().map(|(at, it)| {
        let first = at == 0 && !notice.waits;
        let tone = if first { Tone::First } else { Tone::Beside };
        button(look, &it.label, tone, offer(&it.act))
    });
    let does = match notice.buttons.is_empty() {
        true => nothing(),
        false => column([answers(look, does.collect())]).pads([8.0, 0.0, 0.0, 0.0]),
    };
    column([
        words(span(
            notice.title.clone(),
            look.detail.weight(SEMIBOLD),
            INK,
        ))
        .selects(),
        maybe(notice.detail.as_ref(), |detail| {
            with_code(look, detail).selects()
        }),
        does,
    ])
    .gap(2.0)
}

/// Something wrong, asked or waited for, on a card of its own: over the message in
/// a chat and on the New Agent page.
pub fn notice_panel(look: &Look, notice: &Notice) -> El<Do> {
    let (icon, ink) = match notice {
        Notice { waits: true, .. } => (icons::CLOCK, MUTED),
        Notice { asks: true, .. } => (icons::CIRCLE_HELP, MUTED),
        _ => (icons::TRIANGLE_ALERT, CAUTION),
    };
    let icon = mark(icon, look.grown(18.0).min(28.0), ink).stiff();
    let shown = row([icon, said(look, notice).grow()])
        .gap(10.0)
        .cross(Align::Start)
        .pad(14.0);
    panel(look, [shown])
}

/// What could not be brought to a sandbox that is being set up: all of it
/// leads to where it is added.
pub fn lacks(look: &Look, it: &Lacks) -> El<Do> {
    let mut parts = coded(look, &it.said, MUTED);
    parts.push(span(" ".to_owned(), look.detail, MUTED));
    parts.push(span(it.add.label.clone(), look.detail, INK).under(FAINT));
    parts.push(span(".".to_owned(), look.detail, MUTED));
    rich(parts)
        .pad_xy(0.0, 4.0)
        .held(HELD)
        .name(it.whole().replace('`', ""))
        .press(offer(&it.add.act))
}

/// In place of a tool that has nothing to show before its sandbox is up.
pub fn sandbox_wait(wait: &SandboxWait, app: &FromApp) -> El<Do> {
    let look = app.look;
    let starting = maybe(wait.starting.as_ref(), |it| {
        let (said, clock) = activity(it, app.now.ms());
        let clock = clock.map(|clock| format!("  {clock}")).unwrap_or_default();
        let said = vec![
            span(said, look.detail, MUTED),
            span(clock, look.caption.even_digits(), FAINT),
        ];
        let line = row([dot(MUTED), rich(said).aside()]).gap(8.0);
        column([line.side(Align::Middle)])
    });
    let notice = maybe(wait.notice.as_ref(), |it| {
        notice_panel(look, &dated(it, app.now))
    });
    let all = column([starting, notice]).gap(14.0).pad_xy(MARGIN, 16.0);
    column([
        space().grow_down(),
        scroll("sandbox wait", all),
        space().grow_down(),
    ])
    .pads(app.around.clear())
    .grow_down()
}

/// The field of what is asked.
pub fn written(profile: &ByteKey, sheet: &SandboxSheet) -> Vec<Written> {
    let field = sheet.field.iter().map(|field| {
        let id = field_of(profile, field.secret);
        let mut it = Written::new(id, field.given.clone(), &field.label);
        it.secret = field.secret;
        match (&field.hint, &field.note) {
            (Some(hint), _) => it.hint.clone_from(hint),
            // Its label stands over it.
            (None, Some(_)) => it.hint.clear(),
            (None, None) => {}
        }
        it
    });
    field.chain(personal::written(profile, sheet)).collect()
}

/// A field for a line on a sheet, in the middle of its box, which grows to
/// two.
pub(crate) fn line_box(look: &Look, field: &FieldId) -> El<Do> {
    let place = hosted(number(field))
        .least(0.0, look.grown(22.0))
        .most_height(look.grown(44.0));
    row([place.grow()])
        .least(0.0, look.grown(30.0) + 16.0)
        .pad_xy(12.0, 8.0)
        .border(1.0, LINE)
        .round(CONTROL)
}

/// Around a field of many lines on a sheet.
pub(crate) fn boxed(place: El<Do>) -> El<Do> {
    column([place])
        .pad_xy(12.0, 8.0)
        .border(1.0, LINE)
        .round(CONTROL)
}

fn field_of(profile: &ByteKey, secret: bool) -> FieldId {
    match secret {
        true => FieldId::SandboxKey(profile.clone()),
        false => FieldId::SandboxCode(profile.clone()),
    }
}

/// How much of a computer they may have, and what comes of that much.
fn amount(look: &Look, it: &Amount) -> El<Do> {
    let sizes = it.choices.iter();
    let sizes =
        sizes.map(|size| Item::new(size.name.clone(), offer(&size.pick)).ticked(size.chosen));
    let chosen = words(span(it.chosen().to_owned(), look.body.weight(MEDIUM), INK));
    let name = words(span(it.name.clone(), look.body.weight(MEDIUM), INK));
    let said = words(span(it.said.clone(), look.under, MUTED));
    let (what, end) = match look.stacks() {
        true => (column([name, chosen, said]), chevron(look)),
        false => (
            column([name, said]),
            row([chosen.lines(1), chevron(look)]).gap(6.0),
        ),
    };
    line(look, nothing(), what.gap(2.0), end)
        .held(HELD)
        .name(format!("{}, {}, {}", it.name, it.chosen(), it.said))
        .menu(sizes.collect())
}

/// What is asked about sandboxes, over whatever is on screen.
pub fn asks(profile: &ByteKey, it: &SandboxSheet, app: &FromApp) -> El<Do> {
    let look = app.look;
    let quiet = |said: &String| {
        let parts = pressed(said).map(|(part, named)| match named {
            true => span(part, look.body.weight(MEDIUM), INK),
            false => span(part, look.body, MUTED),
        });
        rich(parts.collect::<Vec<_>>()).selects()
    };
    let mut content = vec![title(look, &it.title)];
    content.extend(it.words.iter().map(quiet));
    content.extend(it.code.as_ref().map(|code| {
        let code = words(span(
            code.clone(),
            look.mono.sized((28.0 * look.text).min(44.0)),
            INK,
        ));
        column([code.lines_stand(Align::Middle).selects()])
            .pad_xy(12.0, 16.0)
            .fill(INSET)
            .border(1.0, LINE)
            .round(CONTROL)
    }));
    if !it.amounts.is_empty() {
        let amounts = it.amounts.iter().map(|it| amount(look, it));
        content.push(
            ruled(look, PAD, amounts)
                .fill(INSET)
                .border(1.0, LINE)
                .round(CONTROL),
        );
        let foot = it.foot.as_ref();
        content.extend(foot.map(|foot| words(span(foot.clone(), look.detail, MUTED))));
    }
    if !it.losses.is_empty() {
        let losses = it.losses.iter().map(|(chat, loses)| {
            line_in(
                look,
                PAD,
                nothing(),
                column(two(look, chat, loses, MUTED)),
                nothing(),
            )
        });
        content.push(
            ruled(look, PAD, losses)
                .fill(INSET)
                .border(1.0, LINE)
                .round(CONTROL),
        );
    }
    content.extend(it.command_words.iter().map(quiet));
    content.extend(it.command.as_ref().map(|command| {
        words(span(command.clone(), look.small_mono, INK))
            .selects()
            .pad_xy(12.0, 12.0)
            .fill(INSET)
            .border(1.0, LINE)
            .round(CONTROL)
    }));
    content.extend(it.files.iter().map(|(path, text)| {
        let text = code(text.clone(), look.small_mono, INK)
            .leading(3.0)
            .wraps();
        let text = column([text.el("script")]).pad_xy(12.0, 12.0);
        column([
            words(span(path.clone(), look.small_mono, MUTED)),
            text.fill(INSET).border(1.0, LINE).round(CONTROL).selects(),
        ])
        .gap(6.0)
    }));
    content.extend(it.ticks.iter().map(|it| {
        let more = it.said.as_deref().unwrap_or_default();
        tick(look, &it.path, more, it.on, offer(&it.turn))
    }));
    if !it.providers.is_empty() {
        let all = it.providers.iter().map(|group| {
            let rows = group.rows.iter().map(|it| provider(look, it, app.now));
            let foot = group.foot.as_ref();
            column([
                words(span(
                    group.title.clone(),
                    look.detail.weight(SEMIBOLD),
                    MUTED,
                )),
                ruled(look, AFTER_LEAD, rows)
                    .border(1.0, LINE)
                    .round(CONTROL),
                maybe(foot, |foot| words(span(foot.clone(), look.detail, MUTED))),
            ])
            .gap(8.0)
        });
        content.push(column(all.collect::<Vec<_>>()).gap(BETWEEN_PARTS));
    }
    content.extend(it.note.as_ref().map(|note| {
        column([
            words(span(note.title.clone(), look.detail.weight(SEMIBOLD), INK)),
            words(span(note.words.clone(), look.detail, MUTED)).selects(),
        ])
        .gap(4.0)
        .pad(14.0)
        // Only to be read, so it doesn't look like the field it stands by.
        .fill(SUNKEN)
        .round(CONTROL)
    }));
    let problem = it.problem.as_ref();
    let problem = problem.map(|said| words(span(said.clone(), look.detail, FAILURE)).selects());
    let working = it.working.as_ref().map(|working| under_way(look, working));
    let away = &it.put_away;
    let away = button(look, &away.label, Tone::Beside, offer(&away.act));
    let mut does = it.buttons.iter().enumerate().map(|(at, one)| {
        let tone = match (at, it.loses) {
            _ if it.waits => Tone::Beside,
            (0, true) => Tone::Destroys,
            (0, false) => Tone::First,
            _ => Tone::Beside,
        };
        button(look, &one.label, tone, offer(&one.act))
    });
    let aside = it.aside.as_ref();
    let aside = aside.map(|one| button(look, &one.label, Tone::Beside, offer(&one.act)));
    if let Some(it) = &it.text {
        content.push(personal::text(profile, it, look));
    }
    let foot = match &it.field {
        // Over the keyboard there is room for little more than what is
        // written in, so the rest goes under what is said, and scrolls.
        Some(field) => {
            let first = does.next().unwrap_or_else(nothing);
            content.extend(does);
            let place = line_box(look, &field_of(profile, field.secret));
            let over = field.note.as_ref().filter(|_| field.hint.is_none());
            let label = over.map(|_| words(span(field.label.clone(), look.detail, INK)).unsaid());
            let mut foot: Vec<_> = label.into_iter().chain([place]).collect();
            foot.extend(
                field
                    .note
                    .as_ref()
                    .map(|note| words(span(note.clone(), look.detail, MUTED))),
            );
            foot.extend(problem);
            foot.extend(working);
            foot.push(answers(look, vec![away, first]));
            foot
        }
        None => {
            content.extend(problem);
            let mut foot: Vec<_> = working.into_iter().chain(does).chain(aside).collect();
            foot.push(away);
            foot
        }
    };
    asking(app, "about sandboxes", content, foot)
}

pub fn title(look: &Look, said: &str) -> El<Do> {
    headline(look, said)
}

/// What a lost device held, each with the way to the page it is replaced on.
pub fn replaces(it: &ReplaceView, app: &FromApp) -> El<Do> {
    let look = app.look;
    let rows = it.things.iter().map(|thing| {
        let open = Button {
            label: "Open Page".to_owned(),
            act: thing.open.clone(),
        };
        let open = small(look, &open, &thing.name, INK);
        let does = if open.is_nothing() {
            Vec::new()
        } else {
            vec![open]
        };
        acts_in(
            look,
            0.0,
            nothing(),
            two(look, &thing.name, &thing.detail, MUTED),
            does,
        )
    });
    let rows = ruled(look, 0.0, rows);
    let content = vec![
        title(look, &it.title),
        words(span(it.detail.clone(), look.body, MUTED)),
        rows,
    ];
    let done = button(look, "Done", Tone::First, offer(&it.done));
    asking(app, "replace", content, vec![done])
}
