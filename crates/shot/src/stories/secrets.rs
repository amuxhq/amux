//! The keys and passwords agents may ask for, on their page.

use app_world::{Secrets, World};
use crossterm::event::KeyCode;
use tui::Theme;
use wire::SecretDevice;

use super::Shown;
use super::world::term;
use crate::seen::Seen;

fn kept(theme: Theme, change: impl FnOnce(&mut Secrets, &[SecretDevice])) -> Seen {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let phone = w.phone("iPhone");
    w.pair(here, phone);
    here.secrets(|at| change(at, &[here.as_opener(), phone.as_opener()]));
    let mut seen = term(w, here, theme);
    seen.send(app_term::TermIntent::Go(app_term::Go::Page(
        app_core::Page::Secrets,
    )));
    seen.draw();
    seen
}

pub fn page(theme: Theme) -> Shown {
    kept(theme, Secrets::in_use).into()
}

pub fn none(theme: Theme) -> Shown {
    kept(theme, |at, opens| at.of(Vec::new(), opens)).into()
}

pub fn stranded(theme: Theme) -> Shown {
    kept(theme, Secrets::stranded).into()
}

pub fn removed(theme: Theme) -> Shown {
    kept(theme, Secrets::after_removing).into()
}

pub fn no_vault(theme: Theme) -> Shown {
    kept(theme, |at, _| at.of(Vec::new(), &[])).into()
}

/// Nobody has said yet whose the Linux computer beside this one is.
pub fn is_it_yours(theme: Theme) -> Shown {
    let mut w = World::new(1);
    let (here, atlas) = (w.machine("studio"), w.machine("atlas"));
    w.pair(here, atlas);
    here.secrets(|at| at.in_use(&[here.as_opener()]));
    here.sandboxes(|at| {
        at.on = true;
        at.said.ask_about_host_ids = vec![atlas.host_id()];
    });
    let mut seen = term(w, here, theme);
    seen.draw();
    seen.into()
}

fn adding(theme: Theme) -> Seen {
    let mut seen = kept(theme, Secrets::in_use);
    seen.click_on("Add a Secret");
    for text in ["Stripe", "sk_test_not_a_key", "Test mode", "stripe"] {
        seen.typed(text);
        seen.code(KeyCode::Down);
    }
    seen
}

pub fn add(theme: Theme) -> Shown {
    adding(theme).into()
}

pub fn add_refused(theme: Theme) -> Shown {
    let mut seen = adding(theme);
    seen.code(KeyCode::Enter);
    seen.into()
}

pub fn replace(theme: Theme) -> Shown {
    let mut seen = kept(theme, Secrets::in_use);
    seen.code(KeyCode::Down);
    seen.code(KeyCode::Enter);
    seen.into()
}

pub fn delete(theme: Theme) -> Shown {
    let mut seen = kept(theme, Secrets::in_use);
    seen.code(KeyCode::Down);
    seen.press('d');
    seen.into()
}
