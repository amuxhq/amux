//! Previews: a browser bound to one agent's workspace, where `localhost`
//! means the device the workspace lives on.
//!
//! Apple's web views never send the literal loopback names to a proxy, so a
//! preview loads the workspace's own name under `.localhost` in their place:
//! `<folder>-<4 chars of the workspace id>.localhost`, which keeps the
//! secure context plain HTTP has on `localhost`. Every request for a name
//! under `.localhost` goes through the preview's proxy to the workspace's
//! device; the literal names stay on the viewing device. Everything here is
//! the same on every app, so the apps draw what it says.

use ui_state::FleetState;
use wire::ByteKey;

/// Where an agent's pages are previewed: its workspace, on its device.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PreviewTarget {
    /// The device the workspace lives on, which every connection reaches.
    pub host_id: ByteKey,
    /// That device as the person knows it.
    pub device: String,
    /// The workspace's id, as its device says it: what a preview's web
    /// data (cookies, storage) is kept under.
    pub workspace_id: String,
    /// The workspace's name under `.localhost`, which stands for
    /// `localhost` in its previews: `eager-beaver-x7q2.localhost`.
    pub name: String,
    /// The workspace as an address bar labels it: its folder.
    pub label: String,
}

/// The agent's preview target, when it has one: its row (or, for a
/// provider's subagent, its parent's) has a folder on a device that runs
/// agents. The workspace id is derived deterministically from `(host_id,
/// folder)` so previews need no server-side workspace entry and monorepo
/// subdirectories stay isolated.
pub fn preview_target(fleet: &FleetState, agent: &wire::Agent) -> Option<PreviewTarget> {
    let row = match &agent.native {
        // A provider's subagent works in its parent's workspace.
        Some(_) => agent
            .parent
            .as_ref()
            .and_then(|parent| {
                fleet
                    .agents()
                    .find(|row| row.agent_id == parent.agent_id && row.host_id == parent.host_id)
            })
            .unwrap_or(agent),
        None => agent,
    };
    if row.folder.is_empty() {
        return None;
    }
    let host = fleet.host(&row.host_id)?;
    if host.platform().is_phone() {
        return None;
    }
    let workspace_id = wire::workspace_id(&row.host_id, &row.folder).to_string();
    Some(PreviewTarget {
        host_id: ByteKey(row.host_id.clone()),
        device: fleet.device_name(host),
        name: preview_name(&row.folder, &workspace_id),
        label: folder_of(&row.folder).to_owned(),
        workspace_id,
    })
}

/// Every workspace id a row in the fleet carries, settled rows' too: a
/// preview's web data kept under any other id belongs to no workspace and
/// can go. Only meaningful once the fleet has loaded, so an empty fleet at
/// launch never reads as none.
pub fn preview_workspaces(fleet: &FleetState) -> Vec<String> {
    let mut ids: Vec<String> = fleet
        .agents()
        .filter(|row| !row.folder.is_empty())
        .map(|row| wire::workspace_id(&row.host_id, &row.folder).to_string())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// The longest DNS label: a preview's name is one label under `localhost`.
const LABEL: usize = 63;

/// The last component of `root`, on any device's paths.
fn folder_of(root: &str) -> &str {
    root.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
}

/// The workspace's name under `.localhost`: its folder as lowercase ASCII
/// letters, digits and hyphens, then a hyphen and the first four
/// characters of its id, the whole at most 63 characters. A folder with
/// nothing usable in it is `workspace`.
fn preview_name(root: &str, workspace_id: &str) -> String {
    let suffix: String = workspace_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(4)
        .collect::<String>()
        .to_ascii_lowercase();
    let mut folder = String::new();
    for c in folder_of(root).chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            folder.push(c);
        } else if !folder.is_empty() && !folder.ends_with('-') {
            folder.push('-');
        }
    }
    folder.truncate(LABEL - 1 - suffix.len());
    let folder = folder.trim_end_matches('-');
    let folder = if folder.is_empty() {
        "workspace"
    } else {
        folder
    };
    format!("{folder}-{suffix}.localhost")
}

/// An address split into what a preview rewrites: everything before the
/// host, the host, and everything after it (port, path, query, fragment).
struct Parts<'a> {
    scheme: &'a str,
    userinfo: &'a str,
    host: &'a str,
    rest: &'a str,
}

fn parts(url: &str) -> Option<Parts<'_>> {
    let (scheme, after) = url.split_once("://")?;
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    let authority_end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let authority = &after[..authority_end];
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((userinfo, hostport)) => (&after[..userinfo.len() + 1], hostport),
        None => ("", authority),
    };
    let host = if hostport.starts_with('[') {
        &hostport[..hostport.find(']').map_or(hostport.len(), |end| end + 1)]
    } else {
        hostport.split(':').next().unwrap_or_default()
    };
    let host_start = userinfo.len();
    Some(Parts {
        scheme,
        userinfo,
        host,
        rest: &after[host_start + host.len()..],
    })
}

/// Whether `host` is one of the names every device reads as itself:
/// `localhost`, a loopback address, or the unspecified address a dev
/// server prints when it listens on every interface.
fn literal_loopback(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let bare = bare.trim_end_matches('.').to_ascii_lowercase();
    match bare.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Ok(std::net::IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback())
        }
        Err(_) => bare == "localhost",
    }
}

fn under_localhost(host: &str) -> bool {
    host.trim_end_matches('.')
        .to_ascii_lowercase()
        .ends_with(".localhost")
}

/// Whether a URL names the machine it is opened on, whatever its scheme: a
/// sign-in that runs on the agent's machine sends its browser to
/// `localhost`, which any other device reads as itself.
pub(crate) fn names_the_agents_machine(url: &str) -> bool {
    parts(url).is_some_and(|parts| literal_loopback(parts.host) || under_localhost(parts.host))
}

/// The address a chat link opens at in the preview named `name`, when the
/// link means the agent's machine: the literal loopback names re-pointed to
/// the workspace's name, a name under `.localhost` as written. Any other
/// link is not the agent's machine's: none.
pub fn preview_link(url: &str, name: &str) -> Option<String> {
    let parts = parts(url)?;
    if !matches!(parts.scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return None;
    }
    if under_localhost(parts.host) {
        return Some(url.to_owned());
    }
    if literal_loopback(parts.host) {
        return Some(format!(
            "{}://{}{}{}",
            parts.scheme, parts.userinfo, name, parts.rest
        ));
    }
    None
}

/// What a person typed into a preview's address field.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TypedAddress {
    /// An address on the workspace's device, to open in the preview.
    Preview { url: String },
    /// Anywhere else, opened in the system's browser: a preview is not a
    /// general browser.
    Elsewhere { url: String },
}

/// Reads what a person typed into a preview's address field: a port, with a
/// path or none (`5173`, `:5173/admin`), or an address with or without its
/// scheme. The names that mean the device open in the preview, re-pointed as
/// a chat link is; any other address opens in the system's browser. None for
/// what is neither, however a browser would guess at it: one reads `9201/pop`
/// as the machine 0.0.35.241, and half a name as a machine nearby.
pub fn typed_address(typed: &str, name: &str) -> Option<TypedAddress> {
    let typed = typed.trim();
    if let Some((port, rest)) = typed_port(typed) {
        let rest = if rest.is_empty() { "/" } else { rest };
        return is_port(port).then(|| TypedAddress::Preview {
            url: format!("http://{name}:{port}{rest}"),
        });
    }
    // Only a scheme at the front is one: an address can carry another in
    // its query (`localhost:3000/?next=http://example.com`).
    let schemed = parts(typed).is_some();
    let url = match schemed {
        true => typed.to_owned(),
        false => format!("http://{typed}"),
    };
    let at = parts(&url).filter(names_a_place)?;
    if let Some(url) = preview_link(&url, name) {
        return Some(TypedAddress::Preview { url });
    }
    let web = matches!(at.scheme.to_ascii_lowercase().as_str(), "http" | "https");
    let whole = schemed || at.userinfo.is_empty() && at.host.trim_end_matches('.').contains('.');
    (web && whole).then_some(TypedAddress::Elsewhere { url })
}

/// The port at the front of what was typed, and what follows it, where it is
/// a number on its own or with a path.
pub(super) fn typed_port(typed: &str) -> Option<(&str, &str)> {
    let typed = typed.strip_prefix(':').unwrap_or(typed);
    let digits = typed.find(|c: char| !c.is_ascii_digit());
    let (port, rest) = typed.split_at(digits.unwrap_or(typed.len()));
    let alone = rest.is_empty() || rest.starts_with(['/', '?', '#']);
    (!port.is_empty() && alone).then_some((port, rest))
}

fn is_port(port: &str) -> bool {
    port.parse::<u16>().is_ok_and(|port| port > 0)
}

/// Whether an address has a host that is a name or a whole IP address, and a
/// port that is one if it has any.
fn names_a_place(at: &Parts<'_>) -> bool {
    let port = at.rest.strip_prefix(':').map(|rest| {
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        &rest[..end]
    });
    if port.is_some_and(|port| !is_port(port)) {
        return false;
    }
    if let Some(ip) = at.host.strip_prefix('[') {
        let ip = ip.strip_suffix(']').unwrap_or_default();
        return ip.parse::<std::net::Ipv6Addr>().is_ok();
    }
    let host = at.host.strip_suffix('.').unwrap_or(at.host);
    let in_a_name = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let mut labels = host.split('.');
    if !labels.all(|label| !label.is_empty() && label.chars().all(in_a_name)) {
        return false;
    }
    // A name that ends in a number is read as an IP address, though it be
    // part of one.
    let last = host.rsplit('.').next().unwrap_or_default();
    let number = last.chars().all(|c| c.is_ascii_digit())
        || last
            .get(..2)
            .is_some_and(|it| it.eq_ignore_ascii_case("0x"));
    !number || host.parse::<std::net::Ipv4Addr>().is_ok()
}

/// A preview's address as its address bar shows it: the workspace's name
/// read as the `localhost` it stands for, without the scheme for plain
/// HTTP. The real address is in the menu.
pub fn shown_address(url: &str, name: &str) -> String {
    let Some(parts) = parts(url) else {
        return url.to_owned();
    };
    let host = if parts.host.eq_ignore_ascii_case(name) {
        "localhost"
    } else {
        parts.host
    };
    let rest = parts
        .rest
        .strip_suffix('/')
        .filter(|rest| !rest.contains('/'))
        .unwrap_or(parts.rest);
    let scheme = if parts.scheme.eq_ignore_ascii_case("http") {
        String::new()
    } else {
        format!("{}://", parts.scheme)
    };
    format!("{scheme}{}{host}{rest}", parts.userinfo)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "7c2e9a41-0b6d-5f1e-9a3c-2d4e6f8a0b1c";

    #[test]
    fn a_preview_is_named_for_its_folder_and_id() {
        assert_eq!(
            preview_name("/Users/ada/trees/site/eager-beaver", ID),
            "eager-beaver-7c2e.localhost"
        );
        assert_eq!(preview_name("/src/amux/", ID), "amux-7c2e.localhost");
        assert_eq!(
            preview_name("C:\\src\\My_App.v2", ID),
            "my-app-v2-7c2e.localhost"
        );
        assert_eq!(preview_name("/src/--Odd--", ID), "odd-7c2e.localhost");
        assert_eq!(preview_name("/src/日本語", ID), "workspace-7c2e.localhost");
        assert_eq!(preview_name("/src/___", ID), "workspace-7c2e.localhost");
        let long = format!("/src/{}", "a".repeat(80));
        let name = preview_name(&long, ID);
        let label = name.strip_suffix(".localhost").unwrap();
        assert_eq!(label.len(), 63);
        assert!(label.ends_with("-7c2e"));
        let cut = format!("/src/{}-b{}", "a".repeat(57), "c".repeat(9));
        let label = preview_name(&cut, ID);
        assert!(!label.contains("--"), "{label}");
    }

    #[test]
    fn links_that_mean_the_agents_machine_are_re_pointed() {
        let name = "site-7c2e.localhost";
        let cases = [
            ("http://localhost:5173/", "http://site-7c2e.localhost:5173/"),
            (
                "http://127.0.0.1:8000/admin?x=1#y",
                "http://site-7c2e.localhost:8000/admin?x=1#y",
            ),
            ("http://0.0.0.0:8000", "http://site-7c2e.localhost:8000"),
            (
                "http://[::1]:3000/api",
                "http://site-7c2e.localhost:3000/api",
            ),
            ("http://[::]:4000/", "http://site-7c2e.localhost:4000/"),
            ("https://localhost/", "https://site-7c2e.localhost/"),
            ("http://LOCALHOST:5173", "http://site-7c2e.localhost:5173"),
            (
                "http://user@localhost:1/",
                "http://user@site-7c2e.localhost:1/",
            ),
            ("http://app.localhost:3000/", "http://app.localhost:3000/"),
        ];
        for (link, preview) in cases {
            assert_eq!(preview_link(link, name).as_deref(), Some(preview), "{link}");
        }
        for elsewhere in [
            "https://example.com/",
            "http://192.168.1.4:5173/",
            "mailto:me@localhost",
            "ftp://localhost/",
            "localhost:5173",
        ] {
            assert_eq!(preview_link(elsewhere, name), None, "{elsewhere}");
        }
    }

    #[test]
    fn typed_ports_and_device_names_open_in_the_preview_and_others_elsewhere() {
        let name = "site-7c2e.localhost";
        let preview = |url: &str| {
            Some(TypedAddress::Preview {
                url: url.to_owned(),
            })
        };
        assert_eq!(
            typed_address("5173", name),
            preview("http://site-7c2e.localhost:5173/")
        );
        assert_eq!(
            typed_address(" localhost:3000/api ", name),
            preview("http://site-7c2e.localhost:3000/api")
        );
        assert_eq!(
            typed_address("127.0.0.1:8000", name),
            preview("http://site-7c2e.localhost:8000")
        );
        assert_eq!(
            typed_address("api.localhost:3000", name),
            preview("http://api.localhost:3000")
        );
        assert_eq!(
            typed_address("localhost:3000/in?next=http://example.com/", name),
            preview("http://site-7c2e.localhost:3000/in?next=http://example.com/")
        );
        assert_eq!(
            typed_address("example.com", name),
            Some(TypedAddress::Elsewhere {
                url: "http://example.com".to_owned()
            })
        );
        assert_eq!(typed_address("  ", name), None);
        for (typed, rest) in [
            ("9201/pop", ":9201/pop"),
            (":9201/pop", ":9201/pop"),
            (":9201", ":9201/"),
            ("9201?x=1", ":9201?x=1"),
            ("9201#top", ":9201#top"),
            ("localhost:9201/pop", ":9201/pop"),
            ("[::1]:3000", ":3000"),
        ] {
            let url = format!("http://{name}{rest}");
            assert_eq!(typed_address(typed, name), preview(&url), "{typed}");
        }
        for typed in ["192.168.1.4:8080/x", "http://buildbox/", "https://a.b"] {
            let elsewhere = typed_address(typed, name);
            assert!(
                matches!(elsewhere, Some(TypedAddress::Elsewhere { .. })),
                "{typed}"
            );
        }
    }

    #[test]
    fn what_is_neither_a_port_nor_an_address_opens_nowhere() {
        for typed in [
            "0",
            "99999",
            "99999/pop",
            "5173a",
            "localhost:",
            "localhost:99999",
            "localhost:51x",
            "http://localhost:99999/",
            // Each of these is a machine out in the world to a browser, or
            // this device's own loopback.
            "http://9201/pop",
            "1.2.3",
            "127.1:3000",
            "0x7f.1",
            "10.0.0.256",
            "localhos",
            "locahost:3000",
            "/admin",
            "//localhost:3000",
            "example..com",
            "me@example.com",
            "two words",
            "[::1",
            "http://",
            "file:///etc/passwd",
            "ftp://example.com",
            "javascript:alert(1)",
        ] {
            assert_eq!(typed_address(typed, "site-7c2e.localhost"), None, "{typed}");
        }
    }

    #[test]
    fn the_address_bar_reads_the_workspaces_name_as_localhost() {
        let name = "site-7c2e.localhost";
        assert_eq!(
            shown_address("http://site-7c2e.localhost:5173/", name),
            "localhost:5173"
        );
        assert_eq!(
            shown_address("http://site-7c2e.localhost:5173/admin/x?y=1", name),
            "localhost:5173/admin/x?y=1"
        );
        assert_eq!(
            shown_address("http://api.localhost:3000/", name),
            "api.localhost:3000"
        );
        assert_eq!(
            shown_address("https://site-7c2e.localhost/", name),
            "https://localhost"
        );
    }

    #[test]
    fn preview_targets_derive_from_host_and_folder_without_experiments() {
        let host_id = vec![0x11; 16];
        let phone_id = vec![0x22; 16];
        let mut fleet = FleetState::default();
        let mut desk = wire::HostEntry::trusted_host(
            host_id.clone(),
            "desk",
            wire::trusted::Reach::Here(wire::Here {}),
        );
        desk.host
            .as_mut()
            .unwrap()
            .set_platform(wire::Platform::Macos);
        let mut phone = wire::HostEntry::trusted_host(
            phone_id.clone(),
            "phone",
            wire::trusted::Reach::Here(wire::Here {}),
        );
        phone
            .host
            .as_mut()
            .unwrap()
            .set_platform(wire::Platform::Ios);
        fleet.update(ui_state::FleetMsg::Event(Box::new(wire::InventoryEvent {
            of: Some(wire::inventory_event::Of::Host(desk)),
        })));
        fleet.update(ui_state::FleetMsg::Event(Box::new(wire::InventoryEvent {
            of: Some(wire::inventory_event::Of::Host(phone)),
        })));

        let agent = |id: u8, host: &[u8], folder: &str| wire::Agent {
            agent_id: vec![id; 16],
            host_id: host.to_vec(),
            folder: folder.to_owned(),
            ..Default::default()
        };
        let web_a = agent(1, &host_id, "/src/mono/packages/web");
        let web_b = agent(2, &host_id, "/src/mono/packages/web");
        let api = agent(3, &host_id, "/src/mono/packages/api");
        let empty = agent(4, &host_id, "");
        let on_phone = agent(5, &phone_id, "/tmp");

        let target_a = preview_target(&fleet, &web_a).unwrap();
        let target_b = preview_target(&fleet, &web_b).unwrap();
        let target_api = preview_target(&fleet, &api).unwrap();
        assert_eq!(target_a.workspace_id, target_b.workspace_id);
        assert_ne!(
            target_a.workspace_id, target_api.workspace_id,
            "monorepo subdirectories keep distinct workspace ids"
        );
        assert_eq!(target_a.label, "web");
        assert_eq!(target_api.label, "api");
        assert!(preview_target(&fleet, &empty).is_none());
        assert!(preview_target(&fleet, &on_phone).is_none());
    }
}
