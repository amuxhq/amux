//! The machines a person reaches over SSH: the names in their SSH config
//! and the devices of their own on their tailnet, as one list. Both are
//! read where they are kept and nothing is contacted, so a machine is here
//! because its person set it up, not because SSH works there.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use wire::Platform;

/// How long the Tailscale app has to say what is on its network.
const TAILNET_PATIENCE: Duration = Duration::from_secs(3);
/// How deep an SSH config's includes go, as OpenSSH reads them.
const INCLUDE_DEPTH: usize = 16;
/// Where the Mac's Tailscale app keeps its command, which it puts on no
/// PATH.
const TAILSCALE_APP: &str = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";

/// Hosts that take git over SSH and give nobody a shell.
const CODE_HOSTS: [&str; 8] = [
    "github.com",
    "gitlab.com",
    "bitbucket.org",
    "codeberg.org",
    "dev.azure.com",
    "visualstudio.com",
    "sr.ht",
    "archlinux.org",
];

/// What tells a machine from one that is listed already: this device and
/// the ones it is paired with.
#[derive(Debug, Default)]
pub struct Known {
    /// Names and SSH destinations.
    pub names: Vec<String>,
    pub addrs: Vec<IpAddr>,
}

impl Known {
    /// Whether the name, or the host of the SSH destination, is one of them.
    pub fn has(&self, name: &str) -> bool {
        let name = host_of(name);
        self.names
            .iter()
            .any(|known| host_of(known).eq_ignore_ascii_case(name))
    }
}

/// The host of an SSH destination, without who signs in.
fn host_of(target: &str) -> &str {
    target.rsplit_once('@').map_or(target, |(_, host)| host)
}

/// The machines to offer, by name.
pub(crate) async fn list(known: &Known) -> Vec<wire::SshMachine> {
    let config = os::paths::home_dir().map(|home| read_config(&home));
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    merge(config.unwrap_or_default(), tailnet().await, &user, known)
}

/// One `Host` section: the patterns it is for, and what it says of them.
#[derive(Debug, Default)]
struct Section {
    patterns: Vec<String>,
    host_name: Option<String>,
    user: Option<String>,
}

impl Section {
    /// Whether the section is for `alias`, by OpenSSH's rule: one pattern
    /// matches, and none behind a `!` does.
    fn is_for(&self, alias: &str) -> bool {
        let mut found = false;
        for pattern in &self.patterns {
            match pattern.strip_prefix('!') {
                Some(not) if matches(not, alias) => return false,
                Some(_) => {}
                None => found |= matches(pattern, alias),
            }
        }
        found
    }
}

/// Whether `name` matches `pattern`, where `*` is any run of characters and
/// `?` any one.
fn matches(pattern: &str, name: &str) -> bool {
    fn from(pattern: &[u8], name: &[u8]) -> bool {
        match pattern.split_first() {
            None => name.is_empty(),
            Some((b'*', rest)) => (0..=name.len()).any(|at| from(rest, &name[at..])),
            Some((b'?', rest)) => !name.is_empty() && from(rest, &name[1..]),
            Some((letter, rest)) => name.split_first().is_some_and(|(first, name)| {
                first.eq_ignore_ascii_case(letter) && from(rest, name)
            }),
        }
    }
    from(pattern.as_bytes(), name.as_bytes())
}

fn read_config(home: &Path) -> Vec<Section> {
    let mut sections = Vec::new();
    let folder = home.join(".ssh");
    read_into(&folder.join("config"), home, INCLUDE_DEPTH, &mut sections);
    sections
}

fn read_into(path: &Path, home: &Path, depth: usize, sections: &mut Vec<Section>) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    // What stands before the first `Host` is for every host.
    let mut open = Section {
        patterns: vec!["*".to_owned()],
        ..Section::default()
    };
    for line in text.lines() {
        let Some((keyword, values)) = words(line) else {
            continue;
        };
        match keyword.to_ascii_lowercase().as_str() {
            "host" => {
                sections.push(std::mem::replace(
                    &mut open,
                    Section {
                        patterns: values,
                        ..Section::default()
                    },
                ));
            }
            // What a `Match` is for may take a command to find out.
            "match" => sections.push(std::mem::take(&mut open)),
            "hostname" => {
                open.host_name = open.host_name.take().or(values.into_iter().next());
            }
            "user" => open.user = open.user.take().or(values.into_iter().next()),
            "include" if depth > 0 => {
                // What was said before the include comes before it: the
                // first value a config gives is the one that counts.
                sections.push(Section {
                    patterns: open.patterns.clone(),
                    host_name: open.host_name.take(),
                    user: open.user.take(),
                });
                for value in values {
                    for path in included(&value, home) {
                        read_into(&path, home, depth - 1, sections);
                    }
                }
            }
            _ => {}
        }
    }
    sections.push(open);
}

/// A config line's keyword and its values, with the quotes around a value
/// taken off; none for a comment or an empty line.
fn words(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (keyword, rest) = line.split_at(line.find(|c: char| c.is_whitespace() || c == '=')?);
    let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '=');
    let mut values = Vec::new();
    let mut quoted = false;
    let mut word = String::new();
    for letter in rest.chars().chain([' ']) {
        match letter {
            '"' => quoted = !quoted,
            letter if letter.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    values.push(std::mem::take(&mut word));
                }
            }
            letter => word.push(letter),
        }
    }
    (!values.is_empty()).then(|| (keyword.to_owned(), values))
}

/// The files an `Include` names, relative ones in `~/.ssh`. Wildcards count
/// in the file name, which is where configs split in pieces have them.
fn included(value: &str, home: &Path) -> Vec<PathBuf> {
    let path = match value.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => home.join(".ssh").join(value),
    };
    let Some((folder, name)) = path
        .parent()
        .zip(path.file_name().and_then(OsStr::to_str))
        .filter(|(_, name)| name.contains(['*', '?']))
    else {
        return vec![path];
    };
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|file| {
            let found = file.file_name();
            let found = found.to_string_lossy();
            matches(name, &found) && (name.starts_with('.') || !found.starts_with('.'))
        })
        .map(|file| file.path())
        .collect();
    found.sort_unstable();
    found
}

/// A device on the tailnet that is this person's own.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TailnetDevice {
    /// Its short name there, which SSH finds it by.
    name: String,
    /// Every name and address it answers to.
    aka: Vec<String>,
    addrs: Vec<IpAddr>,
    platform: Platform,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Status {
    #[serde(rename = "Self")]
    own: Option<Node>,
    peer: Option<BTreeMap<String, Node>>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Node {
    #[serde(rename = "DNSName", default)]
    dns_name: String,
    #[serde(rename = "OS", default)]
    os: String,
    #[serde(rename = "UserID")]
    user: i64,
    #[serde(rename = "TailscaleIPs", default)]
    ips: Option<Vec<IpAddr>>,
    /// Shared in from another person's network.
    #[serde(default)]
    sharee_node: bool,
}

/// What `tailscale status --json` says, when Tailscale is here and running.
async fn tailnet() -> Vec<TailnetDevice> {
    // A test's daemons are not on this machine's tailnet.
    #[cfg(any(test, feature = "testing"))]
    if std::env::var_os("AMUX_TEST_DISCOVERY_MODE").is_some() {
        return Vec::new();
    }
    let Some(program) =
        os::paths::find_program(OsStr::new("tailscale"), &os::paths::current_path())
            .or_else(|| Some(PathBuf::from(TAILSCALE_APP)).filter(|app| app.exists()))
    else {
        return Vec::new();
    };
    let mut command = tokio::process::Command::new(program);
    command
        .args(["status", "--json"])
        // The Mac app's program is also the app, and asked by anything but
        // a terminal it would open that instead.
        .env("TAILSCALE_BE_CLI", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let here = std::env::temp_dir();
    os::process::background(&mut command, os::process::Detach::Group, &here);
    match tokio::time::timeout(TAILNET_PATIENCE, command.output()).await {
        Ok(Ok(said)) => read_tailnet(&said.stdout),
        _ => Vec::new(),
    }
}

fn read_tailnet(status: &[u8]) -> Vec<TailnetDevice> {
    let Ok(Status {
        own: Some(own),
        peer: Some(peers),
    }) = serde_json::from_slice(status)
    else {
        return Vec::new();
    };
    peers
        .into_values()
        .filter(|node| node.user == own.user && !node.sharee_node)
        .filter_map(|node| {
            let platform = match node.os.as_str() {
                "linux" => Platform::Linux,
                "macOS" => Platform::Macos,
                "windows" => Platform::Windows,
                // A phone, a television or a system amux has no build for.
                _ => return None,
            };
            let full = node.dns_name.trim_end_matches('.').to_owned();
            let addrs = node.ips.unwrap_or_default();
            let name = match full.split('.').next() {
                Some(name) if !name.is_empty() => name.to_owned(),
                _ => addrs.first()?.to_string(),
            };
            let aka = [name.clone(), full]
                .into_iter()
                .chain(addrs.iter().map(ToString::to_string))
                .collect();
            Some(TailnetDevice {
                name,
                aka,
                addrs,
                platform,
            })
        })
        .collect()
}

/// The two lists as one. A machine in both is called what the config calls
/// it, which is what its person types.
fn merge(
    config: Vec<Section>,
    mut tailnet: Vec<TailnetDevice>,
    user: &str,
    known: &Known,
) -> Vec<wire::SshMachine> {
    let mut machines: Vec<wire::SshMachine> = Vec::new();
    let aliases = config
        .iter()
        .flat_map(|section| &section.patterns)
        .filter(|pattern| !pattern.contains(['*', '?', '!']));
    for alias in aliases {
        if machines.iter().any(|listed| &listed.target == alias) {
            continue;
        }
        let said = |of: fn(&Section) -> &Option<String>| {
            config
                .iter()
                .filter(|section| section.is_for(alias))
                .find_map(|section| of(section).clone())
        };
        let host = said(|section| &section.host_name)
            .map_or_else(|| alias.clone(), |host| host.replace("%h", alias));
        let sign_in = said(|section| &section.user);
        let on_tailnet = tailnet.iter().position(|device| {
            device
                .aka
                .iter()
                .any(|name| name.eq_ignore_ascii_case(alias) || name.eq_ignore_ascii_case(&host))
        });
        // Taken out even when the machine is not offered: it is the same
        // one under its other name.
        let device = on_tailnet.map(|at| tailnet.swap_remove(at));
        let code = |name: &str| {
            let name = name.to_ascii_lowercase();
            CODE_HOSTS.iter().any(|host| {
                name.strip_suffix(host)
                    .is_some_and(|before| before.is_empty() || before.ends_with('.'))
            })
        };
        let paired = known.has(alias)
            || known.has(&host)
            || host.parse().is_ok_and(|addr| known.addrs.contains(&addr))
            || device
                .as_ref()
                .is_some_and(|device| is_known(device, known));
        if code(alias) || code(&host) || sign_in.as_deref() == Some("git") || paired {
            continue;
        }
        machines.push(wire::SshMachine {
            target: alias.clone(),
            name: alias.clone(),
            user: sign_in.unwrap_or_else(|| user.to_owned()),
            in_config: true,
            on_tailnet: device.is_some(),
            platform: device.map_or(Platform::Unspecified, |device| device.platform) as i32,
        });
    }
    for device in tailnet {
        if is_known(&device, known) {
            continue;
        }
        let sign_in = config
            .iter()
            .filter(|section| section.is_for(&device.name))
            .find_map(|section| section.user.clone());
        machines.push(wire::SshMachine {
            target: device.name.clone(),
            name: device.name,
            user: sign_in.unwrap_or_else(|| user.to_owned()),
            in_config: false,
            on_tailnet: true,
            platform: device.platform as i32,
        });
    }
    machines.sort_by_key(|machine| machine.name.to_lowercase());
    machines
}

fn is_known(device: &TailnetDevice, known: &Known) -> bool {
    device.aka.iter().any(|name| known.has(name))
        || device.addrs.iter().any(|addr| known.addrs.contains(addr))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"
Include config.d/*.conf

# Comments, quotes and = are all OpenSSH's.
Host nova nova-*.example !nova-old.example
    HostName 100.64.0.7
    User=ada
host "build box"
    HostName %h.internal
Host github.com work-git
    HostName github.com
Host forge
    HostName git.example.com
    User git
Match host secret exec "true"
    User nobody
Host laptop studio-ssh
Host *
    User everyone
"#;

    const TAILNET: &str = r#"{
        "Self": {"DNSName": "laptop.tail1.ts.net.", "OS": "macOS", "UserID": 7,
                 "TailscaleIPs": ["100.64.0.1"]},
        "Peer": {
            "a": {"DNSName": "nova.tail1.ts.net.", "OS": "linux", "UserID": 7,
                  "TailscaleIPs": ["100.64.0.7", "fd7a:115c::7"]},
            "b": {"DNSName": "winvm.tail1.ts.net.", "OS": "windows", "UserID": 7,
                  "TailscaleIPs": ["100.64.0.8"]},
            "c": {"DNSName": "phone.tail1.ts.net.", "OS": "iOS", "UserID": 7,
                  "TailscaleIPs": ["100.64.0.9"]},
            "d": {"DNSName": "bobs.tail2.ts.net.", "OS": "linux", "UserID": 8,
                  "TailscaleIPs": ["100.64.0.10"]},
            "e": {"DNSName": "studio.tail1.ts.net.", "OS": "macOS", "UserID": 7,
                  "TailscaleIPs": ["100.64.0.11"]},
            "f": {"DNSName": "", "OS": "linux", "UserID": 7,
                  "TailscaleIPs": ["100.64.0.12"]}
        }
    }"#;

    fn offered(known: &Known) -> Vec<(String, String, bool, bool, Platform)> {
        let home = tempfile::tempdir().unwrap();
        let ssh = home.path().join(".ssh");
        std::fs::create_dir_all(ssh.join("config.d")).unwrap();
        std::fs::write(ssh.join("config"), CONFIG).unwrap();
        std::fs::write(
            ssh.join("config.d/mine.conf"),
            "Host attic\nUser eve\nHost attic\nUser late\n",
        )
        .unwrap();
        std::fs::write(ssh.join("config.d/mine.bak"), "Host not-this\n").unwrap();
        merge(
            read_config(home.path()),
            read_tailnet(TAILNET.as_bytes()),
            "me",
            known,
        )
        .into_iter()
        .map(|machine| {
            let platform = machine.platform();
            (
                machine.target,
                machine.user,
                machine.in_config,
                machine.on_tailnet,
                platform,
            )
        })
        .collect()
    }

    #[test]
    fn the_config_and_the_tailnet_make_one_list_of_this_persons_machines() {
        let row = |target: &str, user: &str, config, tailnet, platform| {
            (
                target.to_owned(),
                user.to_owned(),
                config,
                tailnet,
                platform,
            )
        };
        assert_eq!(
            offered(&Known::default()),
            [
                row("100.64.0.12", "everyone", false, true, Platform::Linux),
                row("attic", "eve", true, false, Platform::Unspecified),
                row("build box", "everyone", true, false, Platform::Unspecified),
                row("laptop", "everyone", true, false, Platform::Unspecified),
                row("nova", "ada", true, true, Platform::Linux),
                row("studio", "everyone", false, true, Platform::Macos),
                row("studio-ssh", "everyone", true, false, Platform::Unspecified),
                row("winvm", "everyone", false, true, Platform::Windows),
            ]
        );
    }

    #[test]
    fn a_machine_that_is_listed_already_is_left_out_however_it_is_known() {
        let names = |known: &Known| {
            offered(known)
                .into_iter()
                .map(|machine| machine.0)
                .collect::<Vec<_>>()
        };
        let known = Known {
            // This device, one paired over SSH and one by its name.
            names: vec!["Laptop".into(), "eve@attic".into(), "studio".into()],
            // One paired under another name, by where it answers.
            addrs: vec!["100.64.0.7".parse().unwrap()],
        };
        assert_eq!(
            names(&known),
            ["100.64.0.12", "build box", "studio-ssh", "winvm"]
        );
    }

    #[test]
    fn without_tailscale_or_a_config_there_is_nothing_to_offer() {
        assert!(read_tailnet(b"").is_empty());
        assert!(read_tailnet(br#"{"BackendState": "Stopped", "Peer": null}"#).is_empty());
        let home = tempfile::tempdir().unwrap();
        assert!(read_config(home.path()).is_empty());
    }
}
