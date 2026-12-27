//! The ways to add a device: a code for a phone to scan, and the machines
//! this person reaches over SSH, with how one of those is getting on.

use app_core::devices::{
    AddChoices, AddEnd, AddStepView, AddTick, AddingView, CodeView, DevicesAct, DevicesView,
    SshQuestionView, UnpairQuestion,
};
use app_core::kit::{self, KeysTarget};
use app_core::{Act, AddStepState, ByteKey, FieldId, Offer as Offered, name_taken_words};
use app_desk::DeskScreen;
use gui::el::{Align, El, column, layers, mark, maybe, nothing, row, space, words};
use gui::text::{Type, span};
use gui::window::Key;
use gui::window::accesskit::Role;

use crate::controls::{Tone, button, harmless, line_across, sheet, small_button, spinner};
use crate::fields::{boxed, line_field};
use crate::forms::{
    aside, card, command, group, heading, page, pictured, sheet_head, tick, two_lines,
};
use crate::pairing::{asked_others, ticks_others, under_way};
use crate::qr::qr;
use crate::theme::*;
use crate::tile::device_tile;
use crate::words::{device, devices as said, offer};
use crate::{Do, icons, middle};

pub fn add_page(desk: &DeskScreen, list: &DevicesView) -> El<Do> {
    let phone = match &list.code {
        Some(code) => code_on_show(code, 150.0),
        None => pictured(
            device_tile(icons::PHONE, 28.0),
            two_lines("iPhone or Android", "Gets the app, then pairs"),
            button("Show QR Code", Tone::Quiet, offer(&list.show_code)),
        )
        .pad_xy(14.0, 12.0),
    };
    let machines = list.ssh.iter().map(|machine| {
        let add = button("Add…", Tone::Quiet, offer(&machine.add));
        pictured(
            device_tile(icons::SERVER, 28.0),
            two_lines(machine.name.clone(), said::machine(machine)),
            add.name(format!("Add {}", machine.name)),
        )
        .id(&machine.target)
    });
    let typed = {
        let look = Line {
            field: FieldId::SshTarget(list.profile.clone()),
            given: &list.ssh_typed,
            name: "Another machine",
            hint: "user@host",
            set: ROW,
            enter: &list.add_typed,
        };
        let add = button("Add…", Tone::Quiet, offer(&list.add_typed));
        pictured(
            device_tile(icons::TERMINAL, 28.0),
            look.el(desk, DevicesAct::TargetTyped),
            add.name("Add the machine typed"),
        )
        .id("typed")
    };
    // Come whole: were the field there before the machines above it, they
    // would push it from under the pointer.
    let [over_ssh, reached] = match list.ssh_looking {
        true => [nothing(), nothing()],
        false => [
            group(
                "Add over SSH",
                machines.chain([typed]),
                "Installs amux if it isn’t there, then pairs. From your SSH config and \
                 Tailscale; nothing is contacted until you press Add.",
            ),
            aside(
                "A device running amux on this network, or on your account, is listed under \
                 Ready to pair.",
            ),
        ],
    };
    page(
        "add a device",
        [
            heading("Add a device"),
            group("Your phone", [phone], ""),
            over_ssh,
            reached,
        ],
    )
}

/// A code another device scans to pair, and what scanning it does.
pub fn code_on_show(code: &CodeView, side: f32) -> El<Do> {
    let title = |said: String| words(span(said, ROW.weight(MEDIUM), TEXT));
    let (close, told) = match (&code.paired, &code.joining) {
        (Some(name), _) => {
            let taken = maybe(code.name_taken.then_some(name), |name| {
                words(span(name_taken_words(name), BODY, SECONDARY))
            });
            let told = column([title(said::paired(name, &[])), taken]);
            ("Done", told.gap(4.0))
        }
        (None, Some(name)) => (
            "Hide Code",
            under_way(format!("{} is pairing", device(name))),
        ),
        (None, None) => {
            let detail = "It gets amux if the phone doesn’t have it. If it does, they pair.";
            let told = column([
                title("Scan with the phone’s camera".to_owned()),
                words(span(detail, BODY, SECONDARY)),
            ]);
            (
                "Hide Code",
                column([told.gap(4.0), asked_others(&code.others)]).gap(14.0),
            )
        }
    };
    let beside = column([
        told,
        small_button(close, Tone::Quiet, offer(&code.close)).side(Align::Start),
    ]);
    row([
        code_picture(code, side),
        beside.gap(14.0).grow().most_width(260.0),
    ])
    .gap(24.0)
    .pad(16.0)
}

/// While a phone pairs with it the code has done its work, and scanning it
/// again would not help.
fn code_picture(code: &CodeView, side: f32) -> El<Do> {
    let shown = match (&code.link, &code.joining) {
        (None, _) => middle(spinner("Making a code")).fill(WELL),
        (Some(link), joining) => {
            let margin = 10.0;
            let drawn = layers([qr(link, side - 2.0 * margin)])
                .pad(margin)
                .fill(ON_COLOR)
                .border(1.0, LINE)
                .round(PANEL)
                .fade(if joining.is_some() { 0.3 } else { 1.0 });
            let busy = maybe(joining.as_ref(), |_| {
                middle(spinner("Pairing"))
                    .size(44.0, 44.0)
                    .round(22.0)
                    .fill(RAISED)
                    .shadow(FLOATING)
                    .side(Align::Middle)
                    .level(Align::Middle)
            });
            layers([drawn, busy])
        }
    };
    shown
        .size(side, side)
        .stiff()
        .round(PANEL)
        .role(Role::Image)
        .name("QR code to pair your phone, or get amux from the App Store or Google Play")
}

/// A field of one line in a row of its own, with no frame around it.
struct Line<'a> {
    field: FieldId,
    given: &'a kit::Given,
    name: &'static str,
    hint: &'static str,
    set: Type,
    enter: &'a Offered,
}

impl Line<'_> {
    fn el(self, desk: &DeskScreen, typed: fn(kit::Edit) -> DevicesAct) -> El<Do> {
        let profile = desk.pages.devices.as_ref().map(|it| it.profile.clone());
        let profile = profile.unwrap_or_default();
        let key = (self.name, &profile);
        let to = profile.clone();
        let act = move |edit| Act::Devices(to.clone(), typed(edit));
        let field = line_field(key, self.given, self.set, act)
            .placeholder(self.hint)
            .on(Key::Enter, offer(self.enter).ready().cloned())
            .el([])
            .name(self.name)
            .level(Align::Middle);
        let at = KeysTarget::Field(self.field);
        crate::controls::typed_in(field, at, desk.pages.keys.as_ref())
    }
}

/// How a machine is to be added, asked before anything is contacted.
pub fn choices(desk: &DeskScreen, it: &AddChoices, profile: &ByteKey, mac: bool) -> El<Do> {
    let title = format!("Add {}", it.target);
    let detail = format!(
        "Connects over SSH, installs amux if it isn’t there, and pairs with {}.",
        crate::words::here(mac)
    );
    let fields = [
        (
            Line {
                field: FieldId::SshConnectsAs(profile.clone()),
                given: &it.connects_as,
                name: "Connects as",
                hint: "",
                set: BODY,
                enter: &it.add,
            },
            DevicesAct::ConnectsAsTyped as fn(kit::Edit) -> DevicesAct,
        ),
        (
            Line {
                field: FieldId::SshName(profile.clone()),
                given: &it.name,
                name: "Name",
                hint: "Its own",
                set: BODY,
                enter: &it.add,
            },
            DevicesAct::AddNameTyped,
        ),
    ];
    let fields = fields.map(|(field, typed)| {
        let label = words(span(field.name, BODY, SECONDARY)).lines(1);
        row([label.width(90.0).stiff(), field.el(desk, typed).grow()])
            .gap(12.0)
            .height(36.0)
            .pad_xy(14.0, 0.0)
    });
    let note = "What your devices call it. If amux is already there, it keeps the name it has.";
    let ticked =
        |name: &str, detail: &str, it: &AddTick| tick(name, detail, it.on, offer(&it.turn));
    let account = it.account.as_deref().unwrap_or_default();
    sheet(
        &title,
        column([
            sheet_head(said::icon(it.platform), title.clone(), nothing(), detail),
            column([card(fields), aside(note)]).gap(8.0),
            column([
                maybe(it.sign_in.as_ref(), |it| {
                    ticked("Sign it in to your account", account, it)
                }),
                maybe(it.introduce.as_ref(), |tick| {
                    ticks_others(false, &it.others, tick.on, [&tick.turn; 2])
                }),
                ticked("Start amux when it restarts", "", &it.start_at_boot),
            ])
            .gap(12.0),
            row([
                space(),
                button("Cancel", Tone::Quiet, offer(&it.cancel)),
                button("Add", Tone::Primary, offer(&it.add)).key(Key::Enter),
            ])
            .gap(8.0),
        ])
        .gap(18.0)
        .width(SHEET)
        .pad(20.0),
    )
}

/// A machine being added: each step as it is done, what ssh asks on the
/// way, and how it ended.
pub fn adding_page(desk: &DeskScreen, adding: &AddingView, profile: &ByteKey) -> El<Do> {
    let steps = adding.steps.iter().map(|it| step(it, adding));
    let asks = maybe(adding.question.as_ref(), |it| {
        column([
            column([line_across()]).pad_xy(0.0, 8.0),
            question(desk, it, profile),
        ])
    });
    let steps = column(steps.chain([asks])).pad_xy(0.0, 8.0);
    let end = match &adding.end {
        None => button("Stop", Tone::Quiet, offer(&adding.stop)).side(Align::Start),
        Some(AddEnd::Added { run_there, others }) => {
            let note = "amux is running, but won’t start by itself until you run this there:";
            let by_hand = maybe(Some(run_there).filter(|run| !run.is_empty()), |run| {
                column([
                    words(span(note, BODY, SECONDARY)),
                    command(run).side(Align::Start),
                ])
                .gap(8.0)
            });
            let paired = said::paired(&adding.name, others);
            let taken = maybe(adding.name_taken.as_ref(), |name| {
                words(span(name_taken_words(name), BODY, SECONDARY))
            });
            column([
                column([words(span(paired, BODY, TEXT)), taken, by_hand]).gap(8.0),
                maybe(adding.sandboxes.as_ref(), |set_up| {
                    let can = two_lines(
                        format!("{} can run sandboxes too", device(&adding.name)),
                        "Give an agent a machine of its own there",
                    );
                    let set_up = small_button(&set_up.label, Tone::Quiet, offer(&set_up.act));
                    card([pictured(device_tile(icons::SANDBOX, 28.0), can, set_up)])
                }),
                button("Done", Tone::Primary, offer(&adding.put_away))
                    .key(Key::Enter)
                    .side(Align::Start),
            ])
            .gap(20.0)
        }
        Some(AddEnd::Failed { step, why }) => {
            let why = said::not_added(why, *step, &adding.name);
            column([
                words(span(why, BODY, FAILURE)).selects(),
                row([
                    button("Try Again", Tone::Primary, offer(&adding.again)),
                    button("Back", Tone::Quiet, offer(&adding.put_away)).key(Key::Escape),
                ])
                .gap(8.0),
            ])
            .gap(20.0)
        }
    };
    let title = format!("Adding {}", adding.name);
    page(
        ("adding", &adding.name),
        [column([heading(title), card([steps]), end]).gap(20.0)],
    )
}

fn step(step: &AddStepView, adding: &AddingView) -> El<Do> {
    let (shown, stands, ink) = match step.state {
        AddStepState::Done => (mark(icons::CHECK, 14.0, SECONDARY), "Done", TEXT),
        AddStepState::Now => (spinner(""), "Under way", TEXT),
        AddStepState::Next => {
            let ring = layers([]).size(12.0, 12.0).round(6.0);
            (ring.border(1.0, QUATERNARY), "Not started", TERTIARY)
        }
        AddStepState::Failed => (
            mark(icons::TRIANGLE_ALERT, 14.0, FAILURE),
            "Didn’t work",
            TEXT,
        ),
    };
    let said = said::step(step, adding);
    row([
        middle(shown).size(18.0, 18.0).stiff(),
        words(span(said.clone(), BODY, ink)).grow(),
    ])
    .gap(10.0)
    .least(0.0, 32.0)
    .pad_xy(14.0, 4.0)
    .role(Role::Group)
    .name(format!("{said}, {stands}"))
}

/// What ssh asks, in its own words, and where to answer it.
fn question(desk: &DeskScreen, it: &SshQuestionView, profile: &ByteKey) -> El<Do> {
    let at = FieldId::SshReply(profile.clone());
    let to = profile.clone();
    let typed = move |edit| Act::Devices(to.clone(), DevicesAct::ReplyTyped(edit));
    // Another question starts with a field of its own.
    let mut field = line_field(("ssh asks", profile, &it.text), &it.reply, BODY, typed)
        .placeholder("Answer")
        .on(Key::Enter, offer(&it.send).ready().cloned());
    if it.secret {
        field = field.secret();
    }
    let field = boxed(
        field,
        &it.text,
        KeysTarget::Field(at),
        desk.pages.keys.as_ref(),
    );
    column([
        words(span(it.text.clone(), CODE, TEXT)).selects(),
        row([
            field.grow().most_width(260.0),
            button("Answer", Tone::Quiet, offer(&it.send)).stiff(),
        ])
        .gap(8.0),
    ])
    .gap(10.0)
    .pads([0.0, 14.0, 8.0, 14.0])
}

/// Asked before a device is unpaired, and there until it is gone from the
/// list: somebody who unpairs a lost phone has to know whether it worked.
pub fn unpairs(it: &UnpairQuestion, mac: bool) -> El<Do> {
    let title = format!("Unpair {}?", device(&it.name));
    let working = matches!(&it.unpair, Offered::Disabled(app_core::Why::Working));
    let go = if it.failed.is_some() {
        "Try Again"
    } else {
        "Unpair"
    };
    let more = column([
        maybe(it.sandboxes.as_ref(), |stay| {
            words(span(stay.clone(), BODY, SECONDARY))
        }),
        maybe(it.secrets.as_ref(), |only| {
            words(span(only.clone(), BODY, SECONDARY))
        }),
        ticks_others(true, &it.others, it.others_too, [&it.turn_on, &it.turn_off]),
        maybe(it.failed.as_ref(), |why| {
            words(span(said::still_paired(why), BODY, FAILURE)).selects()
        }),
    ])
    .gap(10.0);
    let losing = said::unpairing(&it.name, it.platform, crate::words::here(mac));
    sheet(
        &title,
        column([
            sheet_head(said::icon(it.platform), title.clone(), more, losing),
            row([
                maybe(working.then_some("Unpairing"), spinner),
                space(),
                harmless("Cancel", offer(&it.cancel)),
                button(go, Tone::Destroys, offer(&it.unpair)),
            ])
            .gap(8.0),
        ])
        .gap(18.0)
        .width(SHEET)
        .pad(20.0),
    )
}
