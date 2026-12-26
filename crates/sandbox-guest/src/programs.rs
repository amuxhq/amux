//! The agent programs a machine may come without, or with ones that lack
//! what a sandbox's need.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};

use sign_ins::{CLAUDE, CODEX};
use wire::SandboxConfig;
use wire::sandbox_config::Work;

use crate::sign_ins::SIGN_IN;

/// Where a machine has its amux, and where the installers put what the
/// others on it find.
const AMUX: &str = "/usr/local/bin/amux";
/// How long one may take, in seconds: less than a device waits for the
/// machine to take what it is told.
const WITHIN: &str = "120";

/// The script, run as root, that installs `program`, quick and harmless where
/// it is there; none for one amux does not install.
fn installer(program: &str) -> Option<&'static str> {
    match program {
        CLAUDE => Some(include_str!("install/claude.sh")),
        CODEX => Some(include_str!("install/codex.sh")),
        _ => None,
    }
}

/// The programs a sandbox told `config` is to have: its agent's, and each it
/// has a sign-in for, as an agent may start another. One that checks a set-up
/// has them all, since others start from its disk.
fn wanted(config: &SandboxConfig) -> BTreeSet<&str> {
    let signed_in = config.values.iter().filter(|value| value.value.is_some());
    let signed_in = signed_in.filter_map(|value| value.name.strip_prefix(SIGN_IN));
    if let Some(Work::Check(_)) = config.work {
        return BTreeSet::from([CLAUDE, CODEX]);
    }
    signed_in
        .chain(of_agent(config))
        .filter(|program| installer(program).is_some())
        .collect()
}

fn of_agent(config: &SandboxConfig) -> Option<&str> {
    let agent = match config.work.as_ref()? {
        Work::Task(agent) => agent,
        Work::SetUpWork(work) => work.agent.as_ref()?,
        Work::Check(_) => return None,
    };
    Some(&agent.provider)
}

/// Has the program on this machine that the agent of a sandbox told `config`
/// runs.
pub fn ready_for_agent(config: &SandboxConfig) -> Result<(), String> {
    of_agent(config).map_or(Ok(()), ready)
}

/// Installs what a sandbox told `config` lacks, all at once; why each that
/// could not be was not.
pub fn install_wanted(config: &SandboxConfig) -> Vec<String> {
    let wanted = wanted(config);
    std::thread::scope(|scope| {
        let installing: Vec<_> = wanted
            .iter()
            .map(|program| scope.spawn(|| ready(program)))
            .collect();
        installing
            .into_iter()
            .filter_map(|one| one.join().expect("an installer's thread").err())
            .collect()
    })
}

/// Has `program` on this machine, unless amux installs none such.
pub fn ready(program: &str) -> Result<(), String> {
    let Some(script) = installer(program) else {
        return Ok(());
    };
    // Run from anywhere else, this is no machine to install things on: a
    // pretend one is a folder on somebody's computer.
    let here = std::env::current_exe().and_then(|here| here.canonicalize());
    match (here, Path::new(AMUX).canonicalize()) {
        (Ok(here), Ok(amux)) if here == amux => install(
            program,
            Command::new("timeout").args([WITHIN, "sh", "-c", script]),
        ),
        _ => Ok(()),
    }
}

fn install(program: &str, command: &mut Command) -> Result<(), String> {
    let ran = command
        // A service is started with none.
        .env("HOME", std::env::home_dir().unwrap_or_default())
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("installing {program}: {error}"))?;
    if ran.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&ran.stderr);
    let last = match ran.status.code() {
        Some(124) => "it took too long",
        _ => said.trim().lines().last().unwrap_or("it failed"),
    };
    Err(format!("installing {program}: {last}"))
}

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod tests {
    use wire::{CheckWork, CreateAgentRequest, SharedValue};

    use super::*;

    #[test]
    fn a_sandbox_has_its_agents_program_and_those_it_can_sign_in_to() {
        let signed_in = |program: &str, held: bool| SharedValue {
            name: format!("{SIGN_IN}{program}"),
            value: held.then(|| b"secret".to_vec()),
            stamp: None,
        };
        let task = |provider: &str| {
            Some(Work::Task(CreateAgentRequest {
                provider: provider.into(),
                ..Default::default()
            }))
        };
        let of = |values: &[SharedValue], work| {
            let config = SandboxConfig {
                values: values.to_vec(),
                work,
                ..Default::default()
            };
            wanted(&config)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let github = signed_in("github", true);
        let codex = signed_in("codex", true);
        assert_eq!(
            of(&[github.clone(), codex], task("claude")),
            ["claude", "codex"]
        );
        assert_eq!(of(&[signed_in("codex", false)], task("opencode")), [""; 0]);
        let check = Some(Work::Check(CheckWork {}));
        assert_eq!(of(&[github], check), ["claude", "codex"]);
    }

    #[test]
    fn an_installer_that_fails_is_said_in_its_last_words() {
        let run = |script: &str| install("claude", Command::new("sh").args(["-c", script]));
        let said = run("echo trying >&2; echo 'no route to host' >&2; exit 7");
        assert_eq!(said.unwrap_err(), "installing claude: no route to host");
        assert_eq!(
            run("exit 124").unwrap_err(),
            "installing claude: it took too long"
        );
        assert_eq!(run("exit 0"), Ok(()));
    }
}
