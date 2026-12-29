//! What every agent in a sandbox is told of the machine it is on, where its
//! program reads its person's standing instructions.

use std::path::Path;

/// The files, in the home the agents run in.
const FILES: [&str; 2] = [".claude/CLAUDE.md", ".codex/AGENTS.md"];
/// Where amux's own part of them begins, which is the last.
const HEADING: &str = "# This machine";

/// How the sandbox's repository stands, for an agent that starts now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stands {
    /// It has its own script in Git, which is changed like the rest of it.
    SaysItself,
    /// A person said yes to a script.
    Saved,
    /// Nobody set it up, and this sandbox's agent is to.
    First,
    /// Nobody set it up, and that is somebody else's to do or nobody's.
    NotSetUp,
}

/// Writes them, in the place of what they said before. `repository` is none
/// for a sandbox that has none.
pub(super) fn write(home: &Path, repository: Option<Stands>) -> Result<(), String> {
    let text = text(repository);
    for file in FILES {
        let at = home.join(file);
        let held = std::fs::read_to_string(&at).unwrap_or_default();
        let own = held.split(HEADING).next().unwrap_or_default();
        let written = match own.trim() {
            "" => text.clone(),
            own => format!("{own}\n\n{text}"),
        };
        if written == held {
            continue;
        }
        let folder = at.parent().unwrap_or(home);
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&at, written))
            .map_err(|error| format!("writing {}: {error}", at.display()))?;
    }
    Ok(())
}

/// This machine's, as people call it.
pub(super) fn processor() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "ARM",
        _ => "x86",
    }
}

/// What holds for every script, whoever writes it and wherever it is kept.
const RULES: &str = "\
- `.agents/setup` works on a fresh machine without you, and again on one it already set up: there \
it skips large data that is already loaded, such as a database dump.
- `.agents/resume` runs each time a machine starts, and is safe to run twice. Put there what has to \
start again, and any line you add to a `.env` file, because every new sandbox gets a fresh one.
- Both work on ARM and on x86: ask `uname -m` where a download differs.
- Keep secrets out of both.
- Some machines don't keep `~/.cache`: install nothing there that a later start needs.
";

fn text(repository: Option<Stands>) -> String {
    let set_up = match repository {
        None => String::new(),
        Some(Stands::SaysItself) => format!(
            "
New sandboxes here start from `.agents/setup` in this repository. If it's wrong, or you added \
something every future agent would benefit from, change it with your work:

{RULES}"
        ),
        Some(Stands::Saved) => format!(
            "
New sandboxes here start from `.agents/setup`. If it's wrong, or you added something every future \
agent would benefit from, update it and call `propose_setup` once, just before you end your turn:

{RULES}"
        ),
        Some(Stands::First) => format!(
            "
The rest is for the agent the person talks to. If another agent started you, you are a subagent: \
skip it, and install what your work needs.

This repository isn't set up yet. Do that first, then the task.

- Work out the steps the setup needs and track them in your task list, with the person's task last.
- Get the project running here, and write what it took in `.agents/setup`.
{RULES}\
- Stop once you're fairly confident another agent could start work: it builds, the app starts, and \
a quick test or two passes. Don't run whole test suites or fix failing tests. This should take \
minutes. If one part is slow or stubborn, leave it out and say so.
- Call `propose_setup`, then start the task without waiting for an answer. Mistakes are fine: a \
later agent can propose a fix.

If the person asks you to skip this, skip it.
"
        ),
        Some(Stands::NotSetUp) => "
This repository isn't set up. Install what your work needs, and call `propose_setup` only if the \
person asks for a setup.
"
        .to_owned(),
    };
    format!(
        "{HEADING}

It is a sandbox: a machine of its own for this one piece of work. You may install anything, \
start servers and databases, and change any setting. Nobody else works here, and the person's \
own computer is not reachable from it. The machine sleeps when nothing goes on and may start \
afresh when it wakes, with its files as they were and nothing running.
{set_up}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It is written again whenever the repository stands otherwise.
    #[test]
    fn what_is_told_replaces_what_was_and_leaves_the_rest() {
        let home = tempfile::tempdir().unwrap();
        let at = home.path().join(FILES[0]);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, "Use tabs.\n").unwrap();
        let read = || std::fs::read_to_string(&at).unwrap();
        write(home.path(), Some(Stands::First)).unwrap();
        assert!(read().starts_with("Use tabs.\n\n# This machine"));
        assert!(read().contains("isn't set up yet"));
        write(home.path(), Some(Stands::Saved)).unwrap();
        assert!(!read().contains("isn't set up yet"));
        assert!(read().starts_with("Use tabs.\n\n# This machine"));
        assert!(read().contains("New sandboxes here start from"));
        let other = std::fs::read_to_string(home.path().join(FILES[1])).unwrap();
        assert!(other.starts_with(HEADING));
    }
}
