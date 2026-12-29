//! Setting up, the first time amux runs on a device.

use app_core::SetupStep;
use app_core::accounts::SignInOfferView;
use app_core::setup::SetupScreen;
use crossterm::event::KeyCode;
use tui::Theme;

use super::Shown;
use super::world::{ADA, first_run, press, step, walk_home, walk_to, with_phone};
use crate::seen::Seen;

pub fn welcome(theme: Theme) -> Shown {
    first_run(theme).into()
}

pub fn welcome_rename(theme: Theme) -> Shown {
    let mut seen = first_run(theme);
    for _ in 0.."studio".len() {
        seen.code(KeyCode::Backspace);
    }
    seen.typed("attic");
    seen.into()
}

pub fn pair(theme: Theme) -> Shown {
    let (mut seen, phone) = with_phone(theme, None, None);
    walk_to(&mut seen, SetupStep::PairPhone);
    Shown::from(seen).keeping(phone.app)
}

pub fn pair_cant_find(theme: Theme) -> Shown {
    let (mut seen, phone) = with_phone(theme, None, None);
    walk_to(&mut seen, SetupStep::PairPhone);
    seen.w.advance(30_000);
    Shown::from(seen).keeping(phone.app)
}

/// Presses the way round the code: pairing through the account.
fn through_account(seen: &mut Seen) {
    if let Some(SetupScreen::PairPhone(pairing)) = step(seen).map(|step| step.screen) {
        press(seen, &pairing.through_account);
    }
}

/// Signed in on Pro: the phone pairs through the account.
pub fn pair_through_account(theme: Theme) -> Shown {
    let (mut seen, phone) = with_phone(theme, Some(ADA), None);
    seen.w.at_account(ADA, |account| account.pays = true);
    walk_to(&mut seen, SetupStep::PairPhone);
    through_account(&mut seen);
    Shown::from(seen).keeping(phone.app)
}

/// The terminal cannot tell that Tailscale reaches the phone: the nearest
/// is pairing through the account, signed in first.
pub fn pair_account_first_tailscale(theme: Theme) -> Shown {
    pair_through_account(theme)
}

pub fn pair_free_plan(theme: Theme) -> Shown {
    let (mut seen, phone) = with_phone(theme, Some(ADA), None);
    walk_to(&mut seen, SetupStep::PairPhone);
    through_account(&mut seen);
    Shown::from(seen).keeping(phone.app)
}

/// The account put off on the way round: the code, for a phone on this
/// network, which is what over SSH comes to.
pub fn pair_over_ssh(theme: Theme) -> Shown {
    let (mut seen, phone) = with_phone(theme, None, None);
    walk_to(&mut seen, SetupStep::PairPhone);
    through_account(&mut seen);
    seen.code(KeyCode::Esc);
    Shown::from(seen).keeping(phone.app)
}

pub fn pairing(theme: Theme) -> Shown {
    let (mut seen, mut phone) = with_phone(theme, None, None);
    walk_to(&mut seen, SetupStep::PairPhone);
    phone.scans(&mut seen);
    Shown::from(seen).keeping(phone.app)
}

pub fn pair_asked(theme: Theme) -> Shown {
    let (mut seen, mut phone) = with_phone(theme, None, None);
    walk_to(&mut seen, SetupStep::PairPhone);
    phone.asks(&mut seen);
    Shown::from(seen).keeping(phone.app)
}

pub fn paired(theme: Theme) -> Shown {
    let (mut seen, mut phone) = with_phone(theme, None, None);
    walk_to(&mut seen, SetupStep::PairPhone);
    phone.pairs(&mut seen);
    Shown::from(seen).keeping(phone.app)
}

pub fn sign_in(theme: Theme) -> Shown {
    let (mut seen, mut phone) = with_phone(theme, None, None);
    walk_to(&mut seen, SetupStep::PairPhone);
    phone.pairs(&mut seen);
    if let Some(next) = step(&seen).map(|step| step.next) {
        press(&mut seen, &next);
    }
    Shown::from(seen).keeping(phone.app)
}

/// The sign-in under way, waiting on the browser's page.
pub fn sign_in_waiting(theme: Theme) -> Shown {
    let mut seen = first_run(theme);
    walk_to(&mut seen, SetupStep::SignIn);
    seen.code(KeyCode::Enter);
    seen.into()
}

/// The terminal opens no browser of its own, so the address and the code
/// are what it always shows: the same screen as waiting.
pub fn sign_in_unopened(theme: Theme) -> Shown {
    sign_in_waiting(theme)
}

/// Welcome reads the same over SSH: the terminal says "this computer"
/// wherever it runs.
pub fn welcome_over_ssh(theme: Theme) -> Shown {
    welcome(theme)
}

/// The account's step, as over SSH it is the next one.
pub fn account_over_ssh(theme: Theme) -> Shown {
    let mut seen = first_run(theme);
    walk_to(&mut seen, SetupStep::SignIn);
    seen.into()
}

pub fn sign_in_over_ssh(theme: Theme) -> Shown {
    sign_in_waiting(theme)
}

/// The phone signed in first and offers its account once paired.
pub fn sign_in_offer(theme: Theme) -> Shown {
    let (mut seen, mut phone) = with_phone(theme, None, Some(ADA));
    walk_to(&mut seen, SetupStep::PairPhone);
    phone.pairs(&mut seen);
    let offer = phone
        .app
        .screen()
        .pages
        .account
        .as_ref()
        .and_then(|account| account.offer.clone());
    if let Some(SignInOfferView::MayMake { make, .. }) = offer {
        phone.app.press(&make);
        seen.w.settle();
    }
    walk_to(&mut seen, SetupStep::SignIn);
    Shown::from(seen).keeping(phone.app)
}

/// Signed in here, with the phone just paired signed out.
pub fn sign_in_phone(theme: Theme) -> Shown {
    let (mut seen, mut phone) = with_phone(theme, Some(ADA), None);
    walk_to(&mut seen, SetupStep::PairPhone);
    phone.pairs(&mut seen);
    walk_to(&mut seen, SetupStep::SignIn);
    Shown::from(seen).keeping(phone.app)
}

/// Folders Claude Code and Codex ran in outside amux, one unticked.
pub fn repositories(theme: Theme) -> Shown {
    let mut seen = first_run(theme);
    for folder in ["src/amux", "src/site", "notes"] {
        seen.here.write(&format!("{folder}/README.md"), "hello");
        seen.here.used_outside(folder);
    }
    let can = app_world::shown::offered("ada", wire::RootAccess::Free, "");
    seen.here.says_of_sandboxes(Some(can));
    seen.w.settle();
    walk_to(&mut seen, SetupStep::Repositories);
    if let Some(SetupScreen::Repositories(repositories)) = step(&seen).map(|step| step.screen)
        && let Some(last) = repositories.rows.last()
    {
        press(&mut seen, &last.tick.turn);
    }
    seen.into()
}

/// The terminal's repositories step has no folder to type: the nearest is
/// the step with what was found.
pub fn repositories_add(theme: Theme) -> Shown {
    repositories(theme)
}

/// Home after setting up with a phone just paired, on the free plan with
/// a trial to start.
pub fn home_cards(theme: Theme) -> Shown {
    let (mut seen, mut phone) = with_phone(theme, Some(ADA), None);
    seen.w
        .at_account(ADA, |account| account.trial_days = Some(7));
    walk_to(&mut seen, SetupStep::PairPhone);
    phone.pairs(&mut seen);
    walk_home(&mut seen);
    let agent = seen.agent("fix-login");
    seen.here.agent_says(&agent, "Done.");
    seen.w.settle();
    Shown::from(seen).keeping(phone.app)
}
