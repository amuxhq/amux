//! One device: how this one stands with it, what it is, and what there is to
//! do about that. Its agents are in the list of agents.

use app_core::DevicePlace;
use app_core::devices::{DeviceRow, DeviceTool};
use gui::color::Shade;
use gui::el::{El, Item, column, mark, maybe, nothing, row, words};
use gui::text::span;

use crate::composer::with_code;
use crate::controls::{Tone, button, buttons, small_button};
use crate::forms::{copies, group, heading, line, page};
use crate::sandboxes::{can_run, listed, more_for};
use crate::theme::*;
use crate::tile::{device_tile, provider_tile};
use crate::words::{Now, device, devices as said, here, offer};
use crate::{Do, icons};

const TILE: f32 = 28.0;

pub fn device_page(row_of: &DeviceRow, mac: bool, now: &Now) -> El<Do> {
    let name = device(&row_of.name);
    let unpaired = matches!(row_of.place, DevicePlace::Ready | DevicePlace::Ignored);
    let quiet = |words_of: String| words(span(words_of, BODY, SECONDARY));
    let meaning = said::meaning(row_of, here(mac)).filter(|_| !unpaired);
    let last_error = row_of.last_error.as_ref();
    let head = column([
        heading(name),
        row([
            mark(said::icon(row_of.platform), 14.0, SECONDARY),
            quiet(said::summary(row_of, here(mac), now)).selects(),
        ])
        .gap(8.0),
        maybe(meaning, quiet),
        maybe(last_error, |why| {
            quiet(format!("Last try: {why}")).selects()
        }),
    ])
    .gap(8.0);
    let addresses = match &row_of.addresses[..] {
        [] => nothing(),
        all => {
            let title = if all.len() == 1 {
                "Address"
            } else {
                "Addresses"
            };
            group(title, all.iter().map(|it| address(it)), "")
        }
    };
    let does = |name: &str, tone, does| button(name, tone, offer(does));
    let parts = match unpaired {
        true => {
            let pitch = "Pair to see its agents here and start new ones on it.";
            let offered = column([
                words(span(pitch, READING, TEXT)),
                row([
                    does("Pair", Tone::Primary, &row_of.pair),
                    does("Ignore", Tone::Quiet, &row_of.ignore),
                    does("Restore", Tone::Quiet, &row_of.restore),
                ])
                .gap(8.0),
            ])
            .gap(16.0);
            vec![head, offered, addresses]
        }
        false => vec![
            head,
            tools(&row_of.tools),
            maybe(row_of.sandboxes.as_ref(), |it| {
                group("Sandboxes", [can_run(it)], "")
            }),
            facts(row_of, now),
            addresses,
            buttons([
                does("Get Pro", Tone::Primary, &row_of.get_pro),
                does(
                    &format!("New Agent on {name}"),
                    Tone::Primary,
                    &row_of.new_agent,
                ),
                does("Pair Again", Tone::Primary, &row_of.pair),
                does("Remove", Tone::Quiet, &row_of.remove),
                does("Browse Files", Tone::Quiet, &row_of.files),
                does(
                    &format!("Unpair {name}…"),
                    Tone::Destructive,
                    &row_of.unpair,
                ),
            ]),
        ],
    };
    page(("device", &row_of.host), parts)
}

fn plain(said: &str, ink: Shade) -> El<Do> {
    words(span(said.to_owned(), BODY, ink)).lines(1)
}

fn facts(row: &DeviceRow, now: &Now) -> El<Do> {
    let account = row.signed_in.map(|signed_in| match signed_in {
        true => ("Signed in".to_owned(), SECONDARY),
        false => ("Not signed in".to_owned(), TERTIARY),
    });
    let known = [
        (
            "Paired",
            said::paired_on(row, now).map(|it| (it, SECONDARY)),
        ),
        (
            "Last seen",
            said::last_seen(row, now).map(|it| (it, SECONDARY)),
        ),
        ("amux account", account),
    ];
    let known: Vec<_> = known
        .into_iter()
        .filter_map(|(name, fact)| Some((name, fact?)))
        .map(|(name, (fact, ink))| line(plain(name, TEXT), [plain(&fact, ink).selects()]))
        .collect();
    match known.is_empty() {
        true => nothing(),
        false => group("Device", known, ""),
    }
}

fn address(address: &str) -> El<Do> {
    let shown = words(span(address.to_owned(), SMALL_CODE, SECONDARY));
    line(shown.lines(1).selects(), [copies(address, "Copy address")])
}

/// The programs there, each with how it stands and what there is to do about
/// that.
fn tools(tools: &[DeviceTool]) -> El<Do> {
    if tools.is_empty() {
        return nothing();
    }
    group("Coding tools", tools.iter().map(tool), "")
}

fn tool(it: &DeviceTool) -> El<Do> {
    let tile = match &*it.program {
        "github" => device_tile(icons::GIT_BRANCH, TILE),
        program => provider_tile(program, &it.name, TILE),
    };
    let said = column([
        words(span(it.name.clone(), BODY.weight(MEDIUM), TEXT)).lines(1),
        with_code(&it.line).selects(),
    ]);
    let does = it.buttons.iter().map(|does| {
        let named = format!("{} {}", does.label, it.name);
        small_button(&does.label, Tone::Quiet, offer(&does.act)).name(named)
    });
    let does = row(does.collect::<Vec<_>>()).gap(8.0).stiff();
    let menu = maybe((!it.menu.is_empty()).then_some(&it.menu), |menu| {
        let does = menu.iter();
        let does = does.map(|it| Item::new(it.label.clone(), offer(&it.act)));
        more_for(&it.name, does.collect())
    });
    listed(tile, said.gap(2.0), [does, menu])
        .id(&*it.program)
        .name(&*it.name)
}
