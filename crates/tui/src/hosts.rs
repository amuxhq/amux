//! Host words shared by the fleet rows and the hosts overlay: how each host
//! is reached, every trusted host whatever its presence and every candidate
//! discovery sees or a neighbor announces, and the one banner line a
//! reachability problem earns.

use std::collections::HashSet;

use ratatui::text::{Line, Span};
use ui_state::FleetState;
use ui_view::{HostGroup, Offline, Reach};
use wire::{HostEntry, RouteKind};

use crate::text::{self, pad_to};
use crate::theme::Theme;

/// How a trusted host is reached now, in one word: the route while it is
/// online, else whether it is away or offline.
fn route(group: HostGroup) -> &'static str {
    match group {
        HostGroup::ThisDevice => "this device",
        HostGroup::Local => "local",
        HostGroup::Direct => "direct",
        HostGroup::Ssh => "ssh",
        HostGroup::Relayed => "relayed",
        HostGroup::Online => "online",
        HostGroup::Connecting => "connecting",
        HostGroup::Away => "away",
        HostGroup::Offline => "offline",
    }
}

/// The overlay's words for a trusted host: its route, then what stands in
/// its way. A host that said it no longer trusts this machine says that;
/// one offline because this machine is signed out names this machine rather
/// than the host.
pub fn caption(fleet: &FleetState, entry: &HostEntry, local_host: &[u8]) -> String {
    let reach = ui_view::reach(fleet, local_host, entry.host_id());
    // The terminal reads the daemon's own links, which nothing drops while
    // it is not looking, so no host is ever still being dialled here.
    let group = ui_view::host_group(fleet, local_host, &HashSet::new(), entry.host_id());
    let mut parts = vec![format!("·{}", route(group))];
    match reach {
        Reach::Offline(Offline::Revoked) => parts.push("unpaired this device".into()),
        Reach::Offline(Offline::SignedOut) => parts.push("this device is signed out".into()),
        // Why it is away comes before any old error from dialing it
        // directly, which is not the reason.
        Reach::Away => parts.push(crate::words::FREE_PLAN_AWAY.into()),
        // Signing in matters only for reaching a host through the relay.
        Reach::Online(RouteKind::Relay) | Reach::Offline(Offline::Plain)
            if entry.account_signed_in() == Some(false) =>
        {
            parts.push("not signed in".into());
        }
        Reach::Online(_) | Reach::Offline(Offline::Plain) => {}
    }
    if let Some(error) = entry
        .offline()
        .and_then(|offline| offline.last_dial_error.as_ref())
        .filter(|e| !e.is_empty())
    {
        parts.push(error.clone());
    }
    parts.join(" · ")
}

pub(crate) fn shell_target(target: &str) -> String {
    if target
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    {
        target.to_owned()
    } else {
        format!("'{}'", target.replace('\'', "'\\''"))
    }
}

/// Where a host nobody paired was found, then the command that pairs it:
/// nearby, through a paired host that announces it, or only through the
/// relay, which carries a pairing only on a paid plan.
fn candidate_words(entry: &HostEntry, name: &str) -> String {
    let pair = format!("amux pair {}", shell_target(name));
    let Some(candidate) = entry.candidate() else {
        return pair;
    };
    if candidate.nearby() {
        return format!("found nearby · {pair}");
    }
    if let Some(through) = candidate.through_paired().next() {
        return format!("through {} · {pair}", through.name);
    }
    if candidate.relay_only() {
        return format!("on your account · relayed connections need Pro · {pair}");
    }
    pair
}

/// The hosts modal's rows: one line per host, its name (this machine said
/// so), then how it is reached ("direct", "relayed") or why not ("away · not
/// signed in"); the hosts nobody paired, faint, with where they were found
/// and the command that pairs them; and a faint footer on pairing another.
pub fn modal_rows(fleet: &FleetState, local_host: &[u8], theme: Theme) -> Vec<Line<'static>> {
    let hosts = ui_view::devices(fleet, local_host, &HashSet::new());
    let names: Vec<String> = hosts
        .iter()
        .map(|entry| {
            if entry.name().is_empty() {
                "unnamed device".to_owned()
            } else {
                entry.name().to_owned()
            }
        })
        .collect();
    let column = names
        .iter()
        .map(|name| text::str_width(name))
        .max()
        .unwrap_or(0)
        + 3;
    let mut rows = vec![Line::default()];
    if hosts.is_empty() {
        rows.push(Line::from(Span::styled("No devices known", theme.muted())));
    }
    for (entry, name) in hosts.iter().zip(names) {
        let trusted = entry.trusted().is_some();
        let mut line = Line::default();
        let ink = if trusted { theme.text() } else { theme.faint() };
        line.spans.push(Span::styled(name.clone(), ink));
        pad_to(&mut line, column);
        let words = if entry.host_id() == local_host {
            "this device".to_owned()
        } else if trusted {
            caption(fleet, entry, local_host)
                .trim_start_matches('·')
                .to_owned()
        } else {
            candidate_words(entry, &name)
        };
        line.spans.push(Span::styled(
            words,
            if trusted {
                theme.muted()
            } else {
                theme.faint()
            },
        ));
        rows.push(line);
    }
    rows.push(Line::default());
    rows.push(Line::from(vec![
        Span::styled("Pair another device with ", theme.faint()),
        Span::styled("amux pair", theme.code()),
    ]));
    rows.push(Line::from(vec![
        Span::styled("esc", theme.muted()),
        Span::styled(" close", theme.faint()),
    ]));
    rows
}
