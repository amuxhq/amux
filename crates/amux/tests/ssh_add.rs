//! `amux pair user@host` over a real `sshd`, onto a machine with no amux on
//! it: the one SSH session installs it, starts it, names it and pairs it.
//! The installer is a stand-in that copies this build, and everything the
//! machine is given is in a home folder of its own.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use support::desk::{Desk, LONG_GRACE_SECS, say};
use support::{amux_binary, until};
use tokio::io::AsyncWriteExt as _;

use crate::support;

const PASSPHRASE: &str = "correct horse";

/// The machine: an SSH server of this user's on a port of its own, whose
/// commands run as they would for someone whose home is `home`.
struct Machine {
    dir: tempfile::TempDir,
    /// Who to sign in as: a server run by anyone but root takes its own user
    /// alone.
    user: String,
    home: PathBuf,
    _server: tokio::process::Child,
}

impl Machine {
    /// None where OpenSSH's server is not installed, or the account has no
    /// shell for it to run a command in, as a build host's may not.
    async fn start() -> Option<Machine> {
        let installed = |name: &str| {
            ["/usr/sbin", "/usr/bin"]
                .iter()
                .map(|dir| Path::new(dir).join(name))
                .find(|path| path.exists())
        };
        let (sshd, ssh, keygen) = (
            installed("sshd")?,
            installed("ssh")?,
            installed("ssh-keygen")?,
        );
        let user = std::env::var("USER").ok()?;
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        for (key, passphrase) in [("host", ""), ("id", PASSPHRASE), ("plain", "")] {
            let made = std::process::Command::new(&keygen)
                .args(["-q", "-t", "ed25519", "-N", passphrase, "-f"])
                .arg(path(key))
                .status()
                .unwrap();
            assert!(made.success());
        }
        let key = |name: &str| std::fs::read_to_string(path(name)).unwrap();
        std::fs::write(path("authorized_keys"), key("id.pub") + &key("plain.pub")).unwrap();
        // The home, with a tool only a login shell finds, and the places a
        // command over SSH looks: the system's, and the stand-ins.
        let (home, tools, stand_ins) = (path("home"), path("home/tools"), path("stand-ins"));
        for made in [&tools, &stand_ins, &home.join(".config/amux")] {
            std::fs::create_dir_all(made).unwrap();
        }
        provider_fakes::dispatch::link(
            &provider_fakes::dispatch::program(support::binaries(), "fake-claude"),
            &tools.join("claude"),
        )
        .unwrap();
        std::fs::write(
            home.join(".profile"),
            format!("PATH=\"{}:$PATH\"\n", tools.display()),
        )
        .unwrap();
        std::fs::write(
            home.join(".config/amux/config.toml"),
            format!(
                "updates = \"manual\"\nkeep_awake = false\n\
                 releases_url = \"http://127.0.0.1:9/\"\n{}",
                support::NO_REAL_AGENTS
            ),
        )
        .unwrap();
        write_program(
            &stand_ins.join("curl"),
            &format!(
                "#!/bin/sh\ncat <<'END'\necho Downloading\nmkdir -p ~/.amux/bin\n\
                 cp '{}' ~/.amux/bin/amux\nEND\n",
                amux_binary().display()
            ),
        );
        // Linux asks these to start amux with the machine; the real ones
        // would change the machine the test runs on.
        write_program(&stand_ins.join("systemctl"), "#!/bin/sh\nexit 0\n");
        write_program(&stand_ins.join("loginctl"), "#!/bin/sh\nexit 1\n");
        let (no_discovery, how) = support::NO_DISCOVERY;
        write_program(
            &path("login"),
            &format!(
                "#!/bin/sh\nexec env -i HOME='{home}' USER=ada SHELL=/bin/sh \\\n\
                 PATH='{stand_ins}:/usr/bin:/bin' {no_discovery}={how} \\\n\
                 sh -c \"$SSH_ORIGINAL_COMMAND\"\n",
                home = home.display(),
                stand_ins = stand_ins.display(),
            ),
        );
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        std::fs::write(
            path("sshd_config"),
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nAuthorizedKeysFile {}\n\
                 PasswordAuthentication no\nKbdInteractiveAuthentication no\nUsePAM no\n\
                 StrictModes no\nPidFile none\nForceCommand {}\n",
                path("host").display(),
                path("authorized_keys").display(),
                path("login").display(),
            ),
        )
        .unwrap();
        // The person's SSH config. A new host's key and a locked key are
        // both things ssh has to ask about.
        for (config, key, strict) in [("ssh_config", "id", "ask"), ("quiet", "plain", "no")] {
            std::fs::write(
                path(config),
                format!(
                    "Host box\nHostName 127.0.0.1\nPort {port}\nIdentityFile {}\n\
                     IdentitiesOnly yes\nIdentityAgent none\nUserKnownHostsFile {}\n\
                     StrictHostKeyChecking {strict}\n",
                    path(key).display(),
                    path(&format!("{config}.known")).display(),
                ),
            )
            .unwrap();
        }
        let server = tokio::process::Command::new(sshd)
            .args(["-D", "-e", "-f"])
            .arg(path("sshd_config"))
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        until("sshd to listen", || async {
            tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .map(drop)
        })
        .await
        .unwrap();
        write_program(
            &path("ssh"),
            &format!(
                "#!/bin/sh\nexec '{}' -F '{}' \"$@\"\n",
                ssh.display(),
                path("ssh_config").display()
            ),
        );
        let found = tokio::process::Command::new(ssh)
            .arg("-F")
            .arg(path("quiet"))
            .args([
                "-o",
                "BatchMode=yes",
                "box",
                "command -v claude || echo none",
            ])
            .output()
            .await
            .unwrap();
        if !found.status.success() {
            return None;
        }
        assert_eq!(
            String::from_utf8_lossy(&found.stdout).trim(),
            "none",
            "a command over SSH does not find the tool"
        );
        Some(Machine {
            dir,
            user,
            home,
            _server: server,
        })
    }

    fn amux(&self) -> PathBuf {
        self.home.join(".amux/bin/amux")
    }

    /// Runs the machine's amux where the machine is.
    fn run(&self, args: &[&str]) -> std::process::Output {
        std::process::Command::new(self.amux())
            .args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", self.dir.path().join("stand-ins"))
            .env(support::NO_DISCOVERY.0, support::NO_DISCOVERY.1)
            .output()
            .unwrap()
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        if self.amux().exists() {
            let _ = self.run(&["server", "stop"]);
        }
    }
}

fn write_program(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    os::fs::make_executable(path).unwrap();
}

/// `amux pair` on the desk, its person typing `lines`.
async fn pair(desk: &Desk, target: &str, lines: &str) -> (bool, String) {
    let mut child = desk
        .command(&["pair", target])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut typed = child.stdin.take().unwrap();
    typed.write_all(lines.as_bytes()).await.unwrap();
    drop(typed);
    let output = tokio::time::timeout(support::PATIENCE, child.wait_with_output())
        .await
        .expect("amux pair ends")
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    say(format!("$ amux pair {target}"));
    said.lines().for_each(|line| say(format!("  {line}")));
    (output.status.success(), said)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_with_no_amux_is_installed_named_and_paired_in_one_ssh_session() {
    let Some(machine) = Machine::start().await else {
        eprintln!("SKIPPED: this account cannot run an SSH server to add a machine through");
        return;
    };
    let desk = Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        Vec::new(),
    );
    std::fs::copy(machine.dir.path().join("ssh"), desk.bin.join("ssh")).unwrap();
    desk.run(&["server", "start"]).await;

    let target = format!("{}@box", machine.user);
    // Saying no to the machine's key is SSH's to act on.
    let (added, said) = pair(&desk, &target, "no\n").await;
    assert!(!added, "{said}");
    assert!(said.contains("(yes/no"), "{said}");
    assert!(said.contains("Connecting over SSH didn’t work"), "{said}");
    assert!(!machine.amux().exists());

    let (added, said) = pair(&desk, &target, &format!("yes\n{PASSPHRASE}\n")).await;
    assert!(added, "{said}");
    assert!(said.contains("passphrase for key"), "{said}");
    let installed = format!("✓ Installed amux {}", node::version());
    for line in [
        &format!("✓ Connected over SSH as {}", machine.user),
        &installed,
        "✓ amux is running",
        "✓ Paired",
    ] {
        assert!(
            said.lines().any(|said| said.ends_with(line)),
            "{line}: {said}"
        );
    }
    assert_eq!(
        said.contains("sudo loginctl enable-linger ada"),
        cfg!(target_os = "linux"),
        "{said}"
    );
    let named = machine.run(&["config", "get", "host_name"]);
    assert_eq!(String::from_utf8_lossy(&named.stdout).trim(), "box");

    // Each has the other, and the machine offers the tool that only its
    // person's login shell knew of.
    let listed = desk.run(&["devices"]).await;
    assert!(
        listed.lines().any(|line| line.starts_with("box ")),
        "{listed}"
    );
    let near = support::client(&desk.socket).await;
    let box_id = near.admin().list_peers().await.unwrap()[0].host_id.clone();
    until("the machine to offer Claude", || async {
        let offered = near
            .host(&box_id)
            .offered("claude")
            .await
            .map_err(|error| error.to_string())?;
        offered.map(drop).ok_or("no catalogue".to_owned())
    })
    .await
    .unwrap();

    // Again: nothing is installed twice, and it keeps its name.
    let (added, said) = pair(&desk, &target, &format!("{PASSPHRASE}\n")).await;
    assert!(added, "{said}");
    assert!(said.contains("was there already"), "{said}");

    // One from before machines could be added this way says what to do.
    assert!(machine.run(&["server", "stop"]).status.success());
    std::fs::remove_file(machine.amux()).unwrap();
    write_program(
        &machine.amux(),
        "#!/bin/sh\necho \"error: unrecognized subcommand 'ssh-add'\" >&2\nexit 2\n",
    );
    let (added, said) = pair(&desk, &target, &format!("{PASSPHRASE}\n")).await;
    assert!(!added, "{said}");
    assert!(said.contains("too old to be added"), "{said}");
    desk.run(&["server", "stop"]).await;
}
