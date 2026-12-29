//! The pages over home: usage, settings and reporting a problem.

use app_core::ActivityRange;
use app_core::kit::{Kind, Ms};
use app_test::START;
use app_world::{Machine, SESSION, WEEK, World};
use tui::Theme;

use super::Shown;
use super::world::{ADA, lonely, press, term};
use crate::seen::Seen;

const HOUR: Ms = 60 * 60 * 1000;
const DAY: Ms = 24 * HOUR;
const WORK: &str = "ada@work.example.com";

// --- usage ------------------------------------------------------------------

/// The studio and the laptop paired, with agents on both that used
/// something this week.
fn using(theme: Theme) -> (Seen, Machine, Machine) {
    with_sandboxes(theme, false)
}

fn with_sandboxes(theme: Theme, on: bool) -> (Seen, Machine, Machine) {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    studio.sandboxes(|at| at.on = on);
    let seen = term(w, studio, theme);
    (seen, studio, laptop)
}

fn worked(
    seen: &mut Seen,
    at: Machine,
    name: &str,
    model: &str,
    tokens: u64,
) -> ui_state::AgentKey {
    let agent = at.agent(name);
    at.say(&agent, "Go on.");
    seen.w.advance(10 * 60 * 1000);
    at.agent_uses(&agent, model, tokens);
    at.agent_says(&agent, "Done.");
    seen.w.settle();
    agent
}

/// Opens usage, and the page of the account under this email if any.
fn usage(seen: &mut Seen, account: Option<&str>) {
    seen.press('u');
    seen.w.settle();
    if let Some(email) = account {
        let page = seen.app.screen().pages.usage.clone();
        let lines = page.map(|page| page.accounts).unwrap_or_default();
        if let Some(line) = lines.iter().find(|line| line.account.email == email) {
            press(seen, &line.open);
        }
    }
    seen.draw();
}

fn pick(seen: &mut Seen, range: ActivityRange) {
    let page = seen.app.screen().pages.usage.clone();
    let ranges = page.map(|page| page.ranges).unwrap_or_default();
    if let Some(line) = ranges.iter().find(|line| line.range == range) {
        press(seen, &line.pick);
    }
    seen.draw();
}

/// Claude nearly out of its week with two resets, Codex well within; a
/// device that did not answer, and a model nobody prices.
fn nearly_out(theme: Theme) -> (Seen, Machine) {
    let (mut seen, studio, laptop) = using(theme);
    seen.w.at_provider("claude", ADA, |account| {
        account.plan = "Max".to_owned();
        account.uses(SESSION, 42.0, START + 3 * HOUR);
        account.uses(WEEK, 91.0, START + 2 * DAY);
        account.gives_reset("first");
        account.gives_reset("second");
    });
    seen.w.at_provider("codex", WORK, |account| {
        account.uses(SESSION, 12.0, START + 4 * HOUR);
        account.uses(WEEK, 30.0, START + 5 * DAY);
    });
    studio.signs_in_to("claude", ADA);
    laptop.signs_in_to("codex", WORK);
    worked(&mut seen, studio, "fix-relay", "claude-opus-5-5", 1_800_000);
    worked(
        &mut seen,
        studio,
        "spec-review",
        "claude-sonnet-5-5",
        640_000,
    );
    let gone = worked(&mut seen, studio, "old-spike", "claude-opus-5-5", 210_000);
    studio.delete(&gone);
    worked(&mut seen, laptop, "api-tests", "gpt-5.2-codex", 420_000);
    worked(
        &mut seen,
        studio,
        "try-local",
        "a-model-nobody-prices",
        90_000,
    );
    (seen, laptop)
}

pub fn usage_overview(theme: Theme) -> Shown {
    let (mut seen, laptop) = nearly_out(theme);
    let held = seen.w.hold_request(&seen.app, Kind::GetActivity, laptop);
    usage(&mut seen, None);
    seen.w.advance(5_000);
    Shown::from(seen).keeping(held)
}

pub fn usage_account(theme: Theme) -> Shown {
    let (mut seen, _) = nearly_out(theme);
    usage(&mut seen, Some(ADA));
    pick(&mut seen, ActivityRange::Month);
    seen.into()
}

/// The companies sandboxes run at, beside this device and a server.
pub fn usage_sandboxes(theme: Theme) -> Shown {
    let (mut seen, studio, laptop) = with_sandboxes(theme, true);
    seen.w.at_provider("claude", ADA, |account| {
        account.plan = "Max".to_owned();
        account.uses(WEEK, 54.0, START + 2 * DAY);
    });
    studio.signs_in_to("claude", ADA);
    worked(&mut seen, studio, "fix-relay", "claude-opus-5-5", 1_800_000);
    studio.sandbox_used(&[1; 16], "fix-totals", "shop", 900_000);
    let now = seen.app.now();
    let (here, server) = (studio.host_id(), laptop.host_id());
    studio.sandboxes(|at| at.charged(here, server, now));
    usage(&mut seen, None);
    seen.into()
}

pub fn usage_today(theme: Theme) -> Shown {
    let (mut seen, studio, laptop) = using(theme);
    seen.w.at_provider("claude", ADA, |account| {
        account.uses(SESSION, 18.0, START + 3 * HOUR);
        account.uses(WEEK, 24.0, START + 4 * DAY);
    });
    seen.w.at_provider("codex", WORK, |account| {
        account.uses(SESSION, 6.0, START + 2 * HOUR);
        account.uses(WEEK, 11.0, START + 6 * DAY);
    });
    studio.signs_in_to("claude", ADA);
    laptop.signs_in_to("codex", WORK);
    for (hours, name) in [(1, "fix-relay"), (3, "spec-review"), (5, "tidy-docs")] {
        worked(&mut seen, studio, name, "claude-opus-5-5", 200_000 * hours);
    }
    usage(&mut seen, None);
    pick(&mut seen, ActivityRange::Today);
    seen.into()
}

pub fn usage_no_limits(theme: Theme) -> Shown {
    let (mut seen, studio, laptop) = using(theme);
    seen.w
        .at_provider("claude", WORK, |account| account.windows.clear());
    seen.w
        .at_provider("codex", WORK, |account| account.windows.clear());
    studio.signs_in_to("claude", WORK);
    laptop.signs_in_to("codex", WORK);
    worked(&mut seen, studio, "fix-relay", "claude-opus-5-5", 900_000);
    usage(&mut seen, None);
    seen.into()
}

pub fn usage_blocked(theme: Theme) -> Shown {
    let (mut seen, studio, _) = using(theme);
    seen.w.at_provider("claude", ADA, |account| {
        account.uses(SESSION, 100.0, START + 2 * HOUR);
        account.uses(WEEK, 64.0, START + 3 * DAY);
        account.windows[0].blocked = true;
    });
    studio.signs_in_to("claude", ADA);
    worked(&mut seen, studio, "fix-relay", "claude-opus-5-5", 2_400_000);
    usage(&mut seen, None);
    seen.into()
}

// --- settings ---------------------------------------------------------------

/// The studio signed in to an account on a Pro trial.
fn signed_in(theme: Theme) -> Seen {
    let mut w = World::new(1);
    let here = w.machine("studio");
    w.at_account(ADA, |account| {
        account.name = Some("Ada Lovelace".to_owned());
        account.trial_days = Some(9);
    });
    here.sign_in(ADA);
    here.repo("src/amux");
    here.repo("src/site");
    term(w, here, theme)
}

fn settings(seen: &mut Seen) {
    seen.press(',');
    seen.w.settle();
    seen.draw();
}

pub fn settings_machine(theme: Theme) -> Shown {
    let mut seen = signed_in(theme);
    settings(&mut seen);
    seen.into()
}

pub fn settings_signed_out(theme: Theme) -> Shown {
    let mut seen = lonely(theme);
    settings(&mut seen);
    seen.into()
}

pub fn settings_nightly(theme: Theme) -> Shown {
    let mut seen = signed_in(theme);
    seen.here.change_settings(&wire::UpdateSettingsRequest {
        auto_reports: Some(true),
        nightly: Some(true),
        ..Default::default()
    });
    seen.w.settle();
    settings(&mut seen);
    seen.into()
}

// --- reporting a problem ------------------------------------------------------

pub fn report_ready(theme: Theme) -> Shown {
    let mut seen = lonely(theme);
    let agent = seen.agent("fix-relay");
    seen.here
        .say(&agent, "Make the relay retry after a dropped link.");
    seen.here
        .agent_says(&agent, "Done: it dials up to three times.");
    seen.w.settle();
    seen.press('b');
    seen.into()
}
