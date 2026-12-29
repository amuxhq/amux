//! The agent programs a machine may come without, or with ones that lack
//! what a sandbox's need.

use std::collections::BTreeSet;
use std::process::{Command, Stdio};

use sign_ins::{ANTIGRAVITY, CLAUDE, CODEX, GROK};
use wire::SandboxConfig;
use wire::sandbox_config::Work;

use crate::sign_ins::SIGN_IN;

/// How long one may take, in seconds: less than a device waits for the
/// machine to take what it is told.
const WITHIN: &str = "120";

/// The script, run as root, that installs `program`, quick and harmless where
/// it is there; none for one amux does not install.
fn installer(program: &str) -> Option<&'static str> {
    match program {
        CLAUDE => Some(include_str!("install/claude.sh")),
        CODEX => Some(include_str!("install/codex.sh")),
        ANTIGRAVITY => Some(include_str!("install/antigravity.sh")),
        GROK => Some(include_str!("install/grok.sh")),
        "opencode" => Some(include_str!("install/opencode.sh")),
        _ => None,
    }
}

/// The programs a sandbox told `config` is to have: its agent's, and each it
/// has a sign-in for, as an agent may start another. A clean machine has
/// those its person uses, since others start from its disk: Claude and Codex,
/// and the ones it is told.
fn wanted(config: &SandboxConfig) -> BTreeSet<&str> {
    let signed_in = config.values.iter().filter(|value| value.value.is_some());
    let signed_in = signed_in.filter_map(|value| value.name.strip_prefix(SIGN_IN));
    let of_copies: &[String] = match &config.work {
        Some(Work::MakeCopy(copy)) => &copy.programs,
        _ => &[],
    };
    let always: &[&str] = match &config.work {
        Some(Work::MakeCopy(_)) => &[CLAUDE, CODEX],
        _ => &[],
    };
    signed_in
        .chain(of_agent(config))
        .chain(of_copies.iter().map(String::as_str))
        .chain(always.iter().copied())
        .filter(|program| installer(program).is_some())
        .collect()
}

fn of_agent(config: &SandboxConfig) -> Option<&str> {
    let agent = match config.work.as_ref()? {
        Work::Task(agent) => agent,
        Work::MakeCopy(_) => return None,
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
    let mut within = Command::new("timeout");
    install(program, within.args([WITHIN, "sh", "-c", script]))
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
    use wire::{CreateAgentRequest, MakeCopyWork, SharedValue};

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
        assert_eq!(
            of(&[signed_in("codex", false)], task("opencode")),
            ["opencode"]
        );
        assert_eq!(of(&[], task("my-agent")), [""; 0]);
        let copy = Some(Work::MakeCopy(MakeCopyWork {
            programs: vec!["github".into(), "grok".into()],
            ..Default::default()
        }));
        assert_eq!(of(&[github], copy), ["claude", "codex", "grok"]);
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
