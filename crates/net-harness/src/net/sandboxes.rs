//! A pretend provider on a net, whose machines reach only the net's relay.

use provider_fakes::dispatch::{self, Choice, Plan, Runs};
use provider_fakes::sign_in::Vendor;
use sandbox_fakes::folders::{Folders, Inside};
#[cfg(unix)] // out of scope on Windows: holding sandboxes
use sandbox_fakes::pretend_computer::PretendComputer;
use sandbox_fakes::rules::Traits;

use super::*;

impl Net {
    /// A provider whose machines run the amux under test, and as their
    /// agents what `host` runs for a client: the host's script. They end
    /// with it, so it is dropped before the net is. They clone
    /// `https://example.com/…` from [`Net::repository`].
    pub fn pretend_provider(&self, host: &str, traits: Traits) -> Result<Folders, NetError> {
        let inside = self.inside(self.host(host)?.dir.join("bin"));
        Ok(Folders::new(self.machines(), traits, inside)?)
    }

    /// Has the machines of `device`, whose daemon `host` is, be those of such
    /// a provider.
    #[cfg(unix)] // out of scope on Windows: holding sandboxes
    pub fn machines_of(&self, computer: &PretendComputer, host: &str) -> Result<(), NetError> {
        let programs = self.host(host)?.dir.join("bin");
        let fake = provider_fakes::binaries::path(dispatch::BINARY);
        let socat = dispatch::program(&programs, "socat");
        dispatch::install(&fake, &socat, &Plan::Socat)?;
        let inside = self.inside(programs);
        Ok(computer.host().runs(&self.machines(), inside)?)
    }

    fn machines(&self) -> std::path::PathBuf {
        self.root.path().join("p")
    }

    fn inside(&self, programs: std::path::PathBuf) -> Inside {
        Inside {
            amux: self.binaries.amux(),
            programs,
            environment: [
                ("AMUX_TEST_DISCOVERY_MODE", "disabled".to_owned()),
                ("AMUX_TEST_INTERFACES", String::new()),
                (
                    "AMUX_TEST_ACCOUNT_SERVICE",
                    self.account_service().unwrap_or_default(),
                ),
                (
                    "AMUX_CLOUD_TLS_CA",
                    self.root.path().join(RELAY_CA).display().to_string(),
                ),
                ("GIT_CONFIG_COUNT", "1".to_owned()),
                (
                    "GIT_CONFIG_KEY_0",
                    format!("url.file://{}/.insteadOf", self.origins().display()),
                ),
                ("GIT_CONFIG_VALUE_0", "https://example.com/".to_owned()),
            ]
            .map(|(name, value)| (name.to_owned(), value))
            .to_vec(),
        }
    }

    /// Has the agents called `name`, which amux starts itself, play `script`.
    pub fn script_named(&self, name: &str, script: &Script) -> std::io::Result<()> {
        let at = self.root.path().join(format!("{name}.json"));
        std::fs::write(&at, serde_json::to_vec(script)?)?;
        let choice = Choice {
            provider: Runs::Fake,
            kind: None,
            input: Some(at.with_extension("input")),
            script: Some(at),
        };
        dispatch::choose(&self.choices().join(dispatch::NAMED), name, &choice)
    }

    /// Has `host`'s programs, and so the ones of its pretend provider's
    /// machines, sign in as the real ones do, with what this answers as the
    /// vendors. They run no agents then.
    pub fn pretend_sign_ins(&self, host: &str) -> Result<Vendor, NetError> {
        let bin = self.host(host)?.dir.join("bin");
        let vendor = Vendor(self.root.path().join("vendors"));
        std::fs::create_dir_all(&vendor.0)?;
        let plan = Plan::SignIn {
            dir: vendor.0.clone(),
        };
        let fake = provider_fakes::binaries::path(dispatch::BINARY);
        for name in ["claude", "codex", "gh", "agy", "grok"] {
            dispatch::install(&fake, &dispatch::program(&bin, name), &plan)?;
        }
        Ok(vendor)
    }

    /// Has `host`, and so the machines of its pretend provider, run the fake
    /// ACP agent as the program `name`, playing the host's script.
    pub fn fake_acp_as(&self, host: &str, name: &str) -> Result<(), NetError> {
        let bin = self.host(host)?.dir.join("bin");
        let plan = dispatch::read_plan(&dispatch::program(&bin, "acp"));
        let plan = plan.map_err(std::io::Error::other)?;
        let fake = provider_fakes::binaries::path(dispatch::BINARY);
        Ok(dispatch::install(
            &fake,
            &dispatch::program(&bin, name),
            &plan,
        )?)
    }

    fn origins(&self) -> std::path::PathBuf {
        self.root.path().join("origins")
    }

    /// A repository with `files` on `main`, which the machines of a pretend
    /// provider clone from `example.com/<path>`.
    pub fn repository(&self, path: &str, files: &[(&str, &str)]) -> std::io::Result<()> {
        let folder = self.origins().join(format!("{path}.git"));
        std::fs::create_dir_all(&folder)?;
        for (name, text) in files {
            let file = folder.join(name);
            std::fs::create_dir_all(file.parent().expect("a file is in a folder"))?;
            std::fs::write(file, text)?;
        }
        for args in [
            &["init", "--quiet", "--initial-branch=main"][..],
            &["add", "."],
            &[
                "-c",
                "user.name=Ada",
                "-c",
                "user.email=ada@example.com",
                "commit",
                "--quiet",
                "-m",
                "A shop",
            ],
        ] {
            let ran = std::process::Command::new("git")
                .args(args)
                .current_dir(&folder)
                .output()?;
            if !ran.status.success() {
                let said = String::from_utf8_lossy(&ran.stderr).into_owned();
                return Err(std::io::Error::other(said));
            }
        }
        Ok(())
    }

    /// Whether the repository at `path` can be reached, which it cannot while
    /// the site it is on is down.
    pub fn repository_answers(&self, path: &str, answers: bool) -> std::io::Result<()> {
        let there = self.origins().join(format!("{path}.git"));
        let away = there.with_extension("away");
        match answers {
            true => std::fs::rename(away, there),
            false => std::fs::rename(there, away),
        }
    }
}
