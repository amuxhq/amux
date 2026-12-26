//! What every agent in a sandbox is told of the machine it is on, where its
//! program reads its person's standing instructions.

use std::path::Path;

use wire::sandbox_config::Work;
use wire::{SandboxConfig, SetUpUse};

/// The files, in the home the agents run in.
const FILES: [&str; 2] = [".claude/CLAUDE.md", ".codex/AGENTS.md"];
const HEADING: &str = "# This machine";

/// Writes them for the agent `config` is to start, once for a disk.
pub(super) fn write(home: &Path, config: &SandboxConfig) -> Result<(), String> {
    let text = text(config);
    for file in FILES {
        let at = home.join(file);
        let held = std::fs::read_to_string(&at).unwrap_or_default();
        if held.contains(HEADING) {
            continue;
        }
        let written = match held.trim() {
            "" => text.clone(),
            held => format!("{held}\n\n{text}"),
        };
        let folder = at.parent().unwrap_or(home);
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&at, written))
            .map_err(|error| format!("writing {}: {error}", at.display()))?;
    }
    Ok(())
}

/// What an agent is told where its repository's setup was given up. The reason
/// follows.
pub(crate) const GAVE_UP: &str = "The repository has not been set up here: working out how was \
                                  given up, for the reason below.";

fn text(config: &SandboxConfig) -> String {
    let mut text = format!(
        "{HEADING}

It is a sandbox: a machine of its own for this one piece of work. You may install anything, \
start servers and databases, and change any setting. Nobody else works here, and the person's \
own computer is not reachable from it. The machine sleeps when nothing goes on and may start \
afresh when it wakes, with its files as they were and nothing running.
"
    );
    if config.repository.is_none() || matches!(config.work, Some(Work::SetUpWork(_))) {
        return text;
    }
    let used = match config.set_up_use() {
        SetUpUse::Unspecified => {
            "
The repository was set up by `.agents/setup`, which later sandboxes run again whenever its \
packages change, and `.agents/resume` starts what it needs running after each start of the \
machine. When you install something by hand that the project needs from now on, add it to \
`.agents/setup` too, in the same change. If Git leaves that file out here, your change can only \
carry it with `git add --force .agents/setup`: do that when the person wants it shared.
"
        }
        SetUpUse::GaveUp => {
            text.push_str(&format!("\n{GAVE_UP}"));
            " Install what your work needs, and tell the person if something stays impossible.\n"
        }
        SetUpUse::None => {
            "
The repository has not been set up here, because the person wanted to start at once. Install \
what your work needs.
"
        }
    };
    text.push_str(used);
    if config.set_up_use() == SetUpUse::GaveUp && !config.set_up_said.is_empty() {
        text.push_str(&format!("\n```\n{}\n```\n", config.set_up_said));
    }
    text
}
