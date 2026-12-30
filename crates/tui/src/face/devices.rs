//! The devices window over home: the paired devices, the ones ready to
//! pair, the machines SSH reaches, and what is being done to any of them,
//! each a click (or the arrows and Enter) away.

use app_core::devices::{
    AddChoices, AddEnd, AddFailed, AddStep, AddTick, AskView, CodeView, DeviceRow, DevicesAround,
    DevicesView, Others, PairingStage,
};
use app_core::{AddStepState, DeviceLine, DevicePlace, FieldId};
use app_term::TermIntent;
use wire::ByteKey;

use super::doc::{Doc, MARGIN};

fn name(row: &DeviceRow) -> String {
    match row.name.as_str() {
        "" => "unnamed device".to_owned(),
        name => name.to_owned(),
    }
}

/// How a device is connected, or why it is not, as its row says it.
fn line_words(row: &DeviceRow, now_ms: i64) -> String {
    let words = match &row.line {
        DeviceLine::ThisDevice => "this device".to_owned(),
        DeviceLine::Local => "local".to_owned(),
        DeviceLine::Direct => "direct".to_owned(),
        DeviceLine::Ssh => "ssh".to_owned(),
        DeviceLine::Relayed => "relayed".to_owned(),
        DeviceLine::Online => "online".to_owned(),
        DeviceLine::Connecting => "connecting".to_owned(),
        DeviceLine::Away => format!("away · {}", app_core::FREE_PLAN_AWAY),
        DeviceLine::NotYet => "hasn’t connected yet".to_owned(),
        DeviceLine::SignedOut => "offline · this device is signed out".to_owned(),
        DeviceLine::Unpaired => "unpaired this device".to_owned(),
        DeviceLine::Offline => match row.last_seen_ms {
            Some(at) => format!("offline · seen {}", day(at, now_ms)),
            None => "offline".to_owned(),
        },
        DeviceLine::OnAccount => "on your account".to_owned(),
        DeviceLine::Nearby => "nearby".to_owned(),
        DeviceLine::Through { name } => format!("through {name}"),
        DeviceLine::NeedsPro => "needs Pro".to_owned(),
        DeviceLine::NotAround => "not around".to_owned(),
    };
    match &row.introduced_by {
        Some(name) if row.new && !name.is_empty() => format!("added by {name} · {words}"),
        _ => words,
    }
}

pub(super) fn draw(
    doc: &mut Doc,
    view: &DevicesView,
    around: &DevicesAround,
    fields: &super::Fields<'_>,
    now_ms: i64,
) {
    let theme = doc.theme;
    doc.blank().line().put("Devices", theme.emphasis());
    if view.loading {
        doc.blank()
            .para("Reading the devices…", MARGIN, theme.faint());
    }
    let shown_ask = match view.pairing.as_ref().map(|pairing| &pairing.stage) {
        Some(PairingStage::Asked(ask)) => Some(&ask.token),
        _ => None,
    };
    let incoming: Vec<&AskView> = around
        .asks
        .iter()
        .filter(|ask| Some(&ask.token) != shown_ask)
        .collect();
    if !incoming.is_empty() {
        doc.heading("Asking to pair");
        for ask in incoming {
            self::ask(doc, ask);
        }
    }
    for failed in &around.failed {
        doc.blank()
            .para(&failed.why.words(&failed.name), MARGIN, theme.warning());
        doc.line().offer("ok", &failed.put_away);
    }
    let column = view
        .rows
        .iter()
        .map(|row| crate::text::str_width(&name(row)))
        .chain(view.ssh.iter().map(|one| crate::text::str_width(&one.name)))
        .max()
        .unwrap_or(0)
        + MARGIN
        + 5;
    let opened = |row: &DeviceRow| view.open.as_ref() == Some(&row.host);
    let placed = |place: DevicePlace| view.rows.iter().filter(move |row| row.place == place);
    doc.blank();
    for row in placed(DevicePlace::ThisDevice).chain(placed(DevicePlace::Paired)) {
        device(doc, row, opened(row), column, now_ms);
    }
    if placed(DevicePlace::Ready).next().is_some() {
        doc.heading("Ready to pair");
        for row in placed(DevicePlace::Ready) {
            device(doc, row, opened(row), column, now_ms);
        }
    }
    doc.heading("Add over SSH");
    for one in &view.ssh {
        let machine = wire::SshMachine {
            target: one.target.clone(),
            name: one.name.clone(),
            user: one.user.clone(),
            platform: one.platform.into(),
            on_tailnet: one.on_tailnet,
        };
        doc.line()
            .put(&one.name, theme.text())
            .pad_to(column)
            .put(app_core::ssh_words(&machine), theme.muted())
            .put("  ", theme.muted())
            .offer("add", &one.add);
    }
    doc.line()
        .put("Other machine", theme.muted())
        .put("  ", theme.muted());
    let add_typed = view.add_typed.ready().cloned().map(TermIntent::Act);
    fields.put(
        doc,
        FieldId::SshTarget(view.profile.clone()),
        "user@host",
        add_typed,
    );
    if placed(DevicePlace::Ignored).next().is_some() {
        doc.heading("Ignored");
        for row in placed(DevicePlace::Ignored) {
            device(doc, row, opened(row), column, now_ms);
        }
    }
    doc.blank()
        .line()
        .offer("add another device", &view.show_code);
    if let Some(problem) = &view.problem {
        let what = match problem.change {
            app_core::devices::ListChange::Ignore => "ignore",
            app_core::devices::ListChange::Restore => "restore",
            app_core::devices::ListChange::Remove => "remove",
        };
        doc.blank().para(
            &format!(
                "Could not {what} {}: {}",
                problem.name,
                super::words::not_taken(&problem.why)
            ),
            MARGIN,
            theme.warning(),
        );
        doc.line().offer("ok", &problem.put_away);
    }
    if let Some(question) = &view.unpair {
        doc.blank().para(
            &format!(
                "Unpair {}? It can no longer reach this device.",
                question.name
            ),
            MARGIN,
            theme.warning(),
        );
        for said in question.sandboxes.iter().chain(&question.secrets) {
            doc.para(said, MARGIN, theme.muted());
        }
        if !question.others.is_empty() {
            let flip = if question.others_too {
                &question.turn_off
            } else {
                &question.turn_on
            };
            let mark = if question.others_too { "[x]" } else { "[ ]" };
            doc.line();
            if let Some(act) = flip.ready() {
                doc.press(mark, theme.attention(), TermIntent::Act(act.clone()));
            }
            doc.put(
                format!(" {} forget it too", question.others.join(", ")),
                theme.text(),
            );
        }
        if let Some(failed) = &question.failed {
            let said = match failed {
                app_core::NotTaken::Lost => {
                    "No answer came, so it may be unpaired already.".to_owned()
                }
                why => format!("It is still paired: {}", super::words::not_taken(why)),
            };
            doc.para(&said, MARGIN, theme.warning());
        }
        doc.line()
            .offer("unpair", &question.unpair)
            .offer("cancel", &question.cancel)
            .asks();
    }
    if let Some(replace) = &view.replace {
        super::sandboxes::replaces(doc, replace);
    }
    if let Some(pairing) = &view.pairing {
        doc.heading(&format!("Pairing with {}", pairing.name));
        stage(doc, &pairing.name, &pairing.stage);
        name_taken(doc, pairing.name_taken, &pairing.name);
        doc.line().offer("close", &pairing.put_away);
    }
    if let Some(code) = &view.code {
        self::code(doc, code);
    }
    if let Some(choices) = &view.choosing {
        add_choices(doc, &view.profile, choices, fields);
    }
    if let Some(adding) = &view.adding {
        doc.heading(&format!("Adding {}", adding.name));
        for step in &adding.steps {
            let (mark, ink) = match step.state {
                AddStepState::Done => ("✓", theme.ok()),
                AddStepState::Now => ("…", theme.attention()),
                AddStepState::Failed => ("✗", theme.error()),
                _ => ("·", theme.faint()),
            };
            doc.line()
                .put(mark, ink)
                .put(format!(" {}", step_words(step.step)), theme.text());
        }
        if let Some(found) = &adding.found {
            let how = if found.installed {
                "installed"
            } else {
                "found"
            };
            doc.para(
                &format!("amux {} {how} there", found.version),
                MARGIN,
                theme.muted(),
            );
        }
        if let Some(account) = &adding.own_account {
            doc.para(
                &format!("It stays signed in to {account}."),
                MARGIN,
                theme.muted(),
            );
        }
        if let Some(question) = &adding.question {
            doc.para(&question.text, MARGIN, theme.text());
            doc.line();
            let send = question.send.ready().cloned().map(TermIntent::Act);
            let id = FieldId::SshReply(view.profile.clone());
            match question.secret {
                true => fields.secret(doc, id, "", send),
                false => fields.put(doc, id, "", send),
            }
            doc.put("  ", theme.muted()).offer("send", &question.send);
        }
        match &adding.end {
            Some(AddEnd::Added { run_there, others }) => {
                doc.para(&format!("{} was added.", adding.name), MARGIN, theme.ok());
                if let Some(name) = &adding.name_taken {
                    name_taken(doc, true, name);
                }
                if !others.is_empty() {
                    doc.para(
                        &format!("It pairs with {} too.", others.join(", ")),
                        MARGIN,
                        theme.muted(),
                    );
                }
                if !run_there.is_empty() {
                    doc.para(
                        "To start it when the machine restarts, run there:",
                        MARGIN,
                        theme.muted(),
                    );
                    doc.para(run_there, MARGIN + 2, theme.code());
                }
                if let Some(can) = &adding.sandboxes {
                    super::sandboxes::can_run(doc, can);
                }
            }
            Some(AddEnd::Failed { step, why }) => {
                let why = match why {
                    AddFailed::TooOld => "the amux there is too old to be added".to_owned(),
                    AddFailed::ThisDevice => "that is this device".to_owned(),
                    AddFailed::Said(words) => words.clone(),
                };
                doc.para(
                    &format!("Could not {}: {why}", step_words(*step).to_lowercase()),
                    MARGIN,
                    theme.warning(),
                );
            }
            None => {}
        }
        doc.line()
            .offer("stop", &adding.stop)
            .offer("try again", &adding.again)
            .offer("close", &adding.put_away);
        // Once it has failed, trying again is the question it leaves.
        if adding.stop.ready().is_none() && adding.again.ready().is_some() {
            doc.asks();
        }
    }
}

fn device(doc: &mut Doc, row: &DeviceRow, open: bool, column: usize, now_ms: i64) {
    let theme = doc.theme;
    let ink = match row.place {
        DevicePlace::Ignored => theme.faint(),
        _ => theme.text(),
    };
    doc.line().put(name(row), ink);
    if row.new {
        doc.put(" •", theme.attention());
    }
    doc.pad_to(column)
        .put(line_words(row, now_ms), theme.muted())
        .put("  ", theme.muted())
        .offer("pair", &row.pair)
        .offer("ignore", &row.ignore)
        .offer("restore", &row.restore)
        .careful("unpair", &row.unpair)
        .careful("remove", &row.remove);
    if row.tools.is_empty() && row.sandboxes.is_none() {
        return;
    }
    // Looking at them has the device look too, so it waits for being asked.
    if !open {
        doc.offer("tools", &row.open);
        return;
    }
    let names = row.tools.iter();
    let names = names.map(|tool| crate::text::str_width(&tool.name)).max();
    let column = column.max(names.unwrap_or(0) + 2 * MARGIN + 2);
    for tool in &row.tools {
        doc.line()
            .put(format!("  {}", tool.name), theme.muted())
            .pad_to(column);
        super::sandboxes::coded(doc, &tool.line);
        for does in tool.buttons.iter().chain(&tool.menu) {
            doc.offer(&super::sandboxes::verb(does), &does.act);
        }
    }
    if let Some(can) = &row.sandboxes {
        super::sandboxes::can_run(doc, can);
    }
}

fn add_choices(doc: &mut Doc, profile: &ByteKey, choices: &AddChoices, fields: &super::Fields<'_>) {
    let theme = doc.theme;
    doc.heading(&format!("Add {} over SSH", choices.target));
    let confirm = choices.add.ready().cloned().map(TermIntent::Act);
    doc.line()
        .put("Connect as", theme.muted())
        .pad_to(MARGIN + 14);
    fields.put(
        doc,
        FieldId::SshConnectsAs(profile.clone()),
        "user@host",
        confirm.clone(),
    );
    doc.line().put("Name", theme.muted()).pad_to(MARGIN + 14);
    fields.put(
        doc,
        FieldId::SshName(profile.clone()),
        "machine’s own name",
        confirm,
    );
    if let Some(sign_in) = &choices.sign_in {
        let words = match choices
            .account
            .as_deref()
            .filter(|account| !account.is_empty())
        {
            Some(account) => format!("Sign in to {account}"),
            None => "Sign in to your account".to_owned(),
        };
        add_tick(doc, sign_in, &words);
    }
    if let Some(introduce) = &choices.introduce {
        let words = format!("Pair it with {} too", choices.others.join(", "));
        add_tick(doc, introduce, &words);
    }
    add_tick(
        doc,
        &choices.start_at_boot,
        "Start amux when the machine restarts",
    );
    doc.line()
        .offer("add device", &choices.add)
        .offer("cancel", &choices.cancel)
        .asks();
}

fn add_tick(doc: &mut Doc, tick: &AddTick, words: &str) {
    let theme = doc.theme;
    let mark = if tick.on { "[x] " } else { "[ ] " };
    doc.line();
    match tick.turn.ready() {
        Some(act) => {
            doc.press(
                &format!("{mark}{words}"),
                theme.text(),
                TermIntent::Act(act.clone()),
            );
        }
        None => {
            doc.put(format!("{mark}{words}"), theme.faint());
        }
    }
}

fn step_words(step: AddStep) -> &'static str {
    match step {
        AddStep::Connect => "Connect",
        AddStep::Install => "Install amux",
        AddStep::Start => "Start amux",
        AddStep::Pair => "Pair",
        AddStep::SignIn => "Sign in",
    }
}

fn others(doc: &mut Doc, others: &Others) {
    let theme = doc.theme;
    if others.names.is_empty() {
        return;
    }
    let flip = if others.on {
        &others.turn_off
    } else {
        &others.turn_on
    };
    let mark = if others.on { "[x]" } else { "[ ]" };
    doc.line();
    match flip.ready() {
        Some(act) => {
            doc.press(mark, theme.attention(), TermIntent::Act(act.clone()));
        }
        None => {
            doc.put(mark, theme.faint());
        }
    }
    doc.put(
        format!(" pair it with {} too", others.names.join(", ")),
        theme.text(),
    );
}

fn stage(doc: &mut Doc, name: &str, stage: &PairingStage) {
    let theme = doc.theme;
    match stage {
        PairingStage::Asking => {
            doc.para(
                &format!("Waiting for {name} to answer…"),
                MARGIN,
                theme.muted(),
            );
        }
        PairingStage::Compare {
            number,
            others: with,
            yes,
            no,
        } => {
            if let Some(number) = number {
                doc.para(&format!("Does {name} show {number}?"), MARGIN, theme.text());
            }
            others(doc, with);
            doc.line().offer("they match", yes).offer("no", no).asks();
        }
        PairingStage::Waiting { number } => {
            if let Some(number) = number {
                doc.para(&format!("{name} shows {number}."), MARGIN, theme.text());
            }
            doc.para(
                &format!("Waiting for {name} to say they match…"),
                MARGIN,
                theme.muted(),
            );
        }
        PairingStage::Asked(ask) => self::ask(doc, ask),
        PairingStage::Paired => {
            doc.para(&format!("Paired with {name}."), MARGIN, theme.ok());
        }
        PairingStage::Ended {
            why,
            try_again,
            get_pro,
            add_over_ssh,
        } => {
            doc.para(&why.words(name), MARGIN, theme.warning());
            doc.line()
                .offer("try again", try_again)
                .offer("get Pro", get_pro)
                .offer("add over SSH", add_over_ssh)
                .asks();
        }
    }
}

fn name_taken(doc: &mut Doc, taken: bool, name: &str) {
    if taken {
        let theme = doc.theme;
        doc.para(&app_core::name_taken_words(name), MARGIN, theme.muted());
    }
}

/// A device asking to pair, wherever it is shown.
pub(super) fn ask(doc: &mut Doc, ask: &AskView) {
    let theme = doc.theme;
    let to = ask
        .other_profile
        .as_ref()
        .map_or_else(String::new, |profile| format!(" with {profile}"));
    doc.para(
        &format!(
            "{} asks to pair{to}. Does it show {}?",
            ask.name, ask.number
        ),
        MARGIN,
        theme.text(),
    );
    answers(doc, ask);
}

/// Setup's ask to pair: the page's title asks the question, so the number
/// stands alone, large enough to compare at a glance.
pub(super) fn ask_number(doc: &mut Doc, ask: &AskView) {
    let theme = doc.theme;
    doc.blank();
    doc.line()
        .put(format!("   {}", ask.number), theme.emphasis());
    doc.blank();
    doc.para(
        "Paired, it can run agents on this computer as you.",
        MARGIN,
        theme.muted(),
    );
    answers(doc, ask);
}

fn answers(doc: &mut Doc, ask: &AskView) {
    let theme = doc.theme;
    others(doc, &ask.others);
    if ask.waiting {
        doc.para(&format!("Waiting for {}…", ask.name), MARGIN, theme.muted());
    }
    doc.line()
        .offer("pair", &ask.yes)
        .offer("not now", &ask.no)
        .offer("ignore", &ask.ignore)
        .asks();
}

fn code(doc: &mut Doc, code: &CodeView) {
    let theme = doc.theme;
    doc.heading("Add another device");
    match &code.link {
        Some(link) => {
            doc.para(
                "Scan this with the amux app on the other device:",
                MARGIN,
                theme.text(),
            );
            if let Some(qr) = crate::qr::Code::encode(link) {
                let dark = crate::theme::luminance(theme.tokens.background.rgb) < 0.18;
                for line in qr.lines(dark, theme.text()) {
                    let mut indented = ratatui::text::Line::from(" ".repeat(MARGIN));
                    indented.spans.extend(line.spans);
                    doc.lines.push(indented);
                }
            }
            doc.para(link, MARGIN, theme.faint());
        }
        None => {
            doc.para("Making a code…", MARGIN, theme.faint());
        }
    }
    if let Some(joining) = &code.joining {
        doc.para(&format!("{joining} is confirming…"), MARGIN, theme.muted());
    }
    if let Some(paired) = &code.paired {
        doc.para(&format!("Paired with {paired}."), MARGIN, theme.ok());
        name_taken(doc, code.name_taken, paired);
    }
    others(doc, &code.others);
    doc.line().offer("close", &code.close);
}

/// The day a device was last seen, as the list says it.
fn day(at_ms: i64, now_ms: i64) -> String {
    let zone = jiff::tz::TimeZone::system();
    let now = jiff::Timestamp::from_millisecond(now_ms)
        .unwrap_or_else(|_| jiff::Timestamp::now())
        .to_zoned(zone);
    app_core::day_words(at_ms, &now).unwrap_or_default()
}
