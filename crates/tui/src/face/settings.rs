//! The settings page: this device's settings as the core holds them, each
//! a click (or the arrows and Enter) away from changing.

use app_core::accounts::{AccountView, Standing};
use app_core::settings::{Setting, SettingLines, SettingsAct, SettingsPage, SwitchLine};
use app_core::{Act, FieldId, Offer};
use app_term::{Go, TermIntent};

use super::doc::{Doc, MARGIN};

/// Where a row's value starts: clear of the longest label, "Keep this
/// computer awake while it's plugged in", by three columns.
const VALUE: usize = 51;

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// An experiment's name as a row's label: "workspaces" as "Workspaces".
fn capitalized(name: &str) -> String {
    let mut letters = name.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

fn switch(doc: &mut Doc, label: &str, line: &SwitchLine, value: Option<&str>) {
    let theme = doc.theme;
    doc.line().put(label, theme.text()).pad_to(VALUE);
    let words = value.unwrap_or(on_off(line.on));
    match &line.flip {
        Offer::Ready(act) => {
            doc.press(words, theme.bright(), TermIntent::Act(act.clone()));
        }
        Offer::Disabled(_) | Offer::Hidden => {
            doc.put(words, theme.muted());
        }
    }
}

fn under(doc: &mut Doc, words: &str) {
    let theme = doc.theme;
    doc.para(words, MARGIN + 2, theme.faint());
}

pub(super) fn draw(
    doc: &mut Doc,
    page: &SettingsPage,
    account: Option<&AccountView>,
    fields: &super::Fields<'_>,
    copy_on_select: bool,
    [sandboxes, secrets]: [bool; 2],
) {
    let theme = doc.theme;
    doc.blank().line().put("Settings", theme.emphasis());
    if page.unread {
        doc.blank().para(
            "amux does not answer, so these may be out of date.",
            MARGIN,
            theme.warning(),
        );
    }
    let Some(lines) = &page.settings else {
        doc.blank()
            .para("Reading the settings…", MARGIN, theme.faint());
        return;
    };
    this_device(doc, lines, fields);
    repositories(doc, lines, fields);
    if sandboxes {
        doc.heading("Sandboxes");
        doc.line()
            .put(
                "What they run on, their repositories and sign-ins",
                theme.text(),
            )
            .action("open", TermIntent::Go(Go::Page(app_core::Page::Sandboxes)));
    }
    if secrets {
        doc.heading("Secrets");
        doc.line()
            .put("The keys and passwords agents may ask for", theme.text())
            .action("open", TermIntent::Go(Go::Page(app_core::Page::Secrets)));
    }
    doc.heading("Chats");
    doc.line()
        .put("Copy text when you select it", theme.text())
        .pad_to(VALUE)
        .press(
            on_off(copy_on_select),
            theme.bright(),
            TermIntent::Go(Go::CopyOnSelect(!copy_on_select)),
        );
    improve(doc, lines, page);
    if let Some(account) = account {
        self::account(doc, account);
    }
    if !lines.experiments.is_empty() {
        doc.heading("Experiments");
        for one in &lines.experiments {
            let value = one.applying.then_some("applying…");
            switch(doc, &capitalized(&one.name), &one.switch, value);
            under(doc, &one.description);
            if one.applying {
                doc.para(
                    "amux restarts to apply it. Agents keep running.",
                    MARGIN + 2,
                    theme.muted(),
                );
            }
        }
    }
    if let Some(problem) = &page.problem {
        let what = match problem.setting {
            Setting::Name => "rename this device",
            Setting::Repository(_) => "change the repositories",
            Setting::Switch(_) | Setting::Experiment(_) => "change that setting",
        };
        doc.blank().para(
            &format!(
                "Could not {what}: {}",
                super::words::not_taken(&problem.why)
            ),
            MARGIN,
            theme.warning(),
        );
        doc.line().offer("ok", &problem.put_away);
    }
}

fn this_device(doc: &mut Doc, lines: &SettingLines, fields: &super::Fields<'_>) {
    let theme = doc.theme;
    doc.heading("This device");
    doc.line()
        .put("This device’s name", theme.text())
        .pad_to(VALUE);
    let take = Some(TermIntent::Act(Act::Settings(SettingsAct::TakeName)));
    fields.put(doc, FieldId::DeviceName, "", take);
    if let Some(start) = &lines.start_at_login {
        switch(doc, "Start amux when you log in", start, None);
    }
    switch(
        doc,
        "Keep this computer awake while it’s plugged in",
        &lines.keep_awake,
        None,
    );
    under(doc, "On battery it stays awake only while an agent works.");
}

fn repositories(doc: &mut Doc, lines: &SettingLines, fields: &super::Fields<'_>) {
    let theme = doc.theme;
    doc.heading("Repositories");
    for one in &lines.repositories {
        doc.line()
            .put(crate::text::tilde(&one.path), theme.text())
            .put("  ", theme.muted())
            .offer("remove", &one.remove);
    }
    for path in &lines.adding {
        doc.line()
            .put(crate::text::tilde(path), theme.muted())
            .put("  adding…", theme.faint());
    }
    doc.line()
        .put("Add a repository", theme.muted())
        .pad_to(VALUE.min(24));
    let add = lines.add_repository.ready().cloned().map(TermIntent::Act);
    // Enter in the field adds it.
    fields.put(doc, FieldId::NewRepository, "a folder", add);
}

fn improve(doc: &mut Doc, lines: &SettingLines, page: &SettingsPage) {
    let theme = doc.theme;
    doc.heading("Help improve amux");
    let nightly_on = lines.nightly.on;
    let for_nightly = nightly_on.then_some("on, for nightly");
    switch(doc, "Send usage counts", &lines.telemetry, for_nightly);
    under(
        doc,
        "Counts and choices. Never your chats, code, or file names.",
    );
    switch(
        doc,
        "Send reports automatically",
        &lines.auto_reports,
        for_nightly,
    );
    switch(doc, "Nightly builds", &lines.nightly, None);
    match &page.nightly_question {
        Some(question) => {
            doc.para(
                "Nightly builds send usage counts and reports automatically, so both turn \
                 on. Turn on nightly builds?",
                MARGIN + 2,
                theme.text(),
            );
            doc.line()
                .put("  ", theme.muted())
                .offer("turn on", &question.yes)
                .offer("cancel", &question.no);
        }
        None if nightly_on => under(
            doc,
            "Newer builds every few hours. Usage counts and reports stay on while you get them.",
        ),
        None => under(
            doc,
            "Newer builds every few hours, ahead of stable. They send usage counts and reports.",
        ),
    }
}

fn account(doc: &mut Doc, view: &AccountView) {
    let theme = doc.theme;
    let line = &view.account;
    doc.heading("Account");
    let signed_in = !matches!(line.standing, Standing::NoAccount | Standing::SignedOut);
    let who = [&line.email, &line.name]
        .into_iter()
        .find(|who| !who.is_empty())
        .cloned()
        .unwrap_or_else(|| "your account".to_owned());
    doc.line();
    if signed_in {
        doc.put(format!("Signed in as {who}"), theme.text());
    } else {
        doc.put("Not signed in", theme.text());
    }
    let plan = match line.standing {
        Standing::Pro => "Pro",
        Standing::Free => "Free",
        _ => "",
    };
    if !plan.is_empty() {
        doc.pad_to(VALUE).put(plan, theme.muted());
    }
    doc.action(
        "accounts",
        TermIntent::Go(Go::Page(app_core::Page::Accounts)),
    )
    .offer("sign in", &line.sign_in)
    .offer("get Pro", &line.get_pro)
    .careful("sign out", &line.sign_out);
    if let Some(signing) = &view.signing_in {
        match &signing.code {
            Some(code) => {
                doc.para(
                    &format!(
                        "Approve amux in your browser. It should show {}.",
                        code.code
                    ),
                    MARGIN + 2,
                    theme.text(),
                );
                doc.para(&format!("Or open {}", code.page), MARGIN + 2, theme.muted());
            }
            None => under(doc, "Starting sign-in…"),
        }
        doc.line()
            .put("  ", theme.muted())
            .offer("cancel", &signing.cancel);
    }
    if let Some(end) = &view.end {
        match end {
            app_core::accounts::SignInEnd::Failed {
                why,
                try_again,
                put_away,
            } => {
                doc.para(
                    &format!("Could not sign in: {}", super::words::not_taken(why)),
                    MARGIN + 2,
                    theme.warning(),
                );
                doc.line()
                    .put("  ", theme.muted())
                    .offer("try again", try_again)
                    .offer("ok", put_away);
            }
            app_core::accounts::SignInEnd::SomebodyElse {
                wanted,
                came,
                keep,
                let_go,
            } => {
                doc.para(
                    &format!("You signed in as {came}, not {wanted}."),
                    MARGIN + 2,
                    theme.warning(),
                );
                doc.line()
                    .put("  ", theme.muted())
                    .offer(&format!("keep {came}"), keep)
                    .offer("sign out", let_go);
            }
        }
    }
    if let Some(problem) = &view.problem {
        doc.para(
            &format!(
                "{}: {}",
                problem.email,
                super::words::not_taken(&problem.why)
            ),
            MARGIN + 2,
            theme.warning(),
        );
        doc.line()
            .put("  ", theme.muted())
            .offer("ok", &problem.put_away);
    }
}
