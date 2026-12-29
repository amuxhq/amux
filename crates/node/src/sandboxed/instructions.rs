//! What every agent in a sandbox is told of the machine it is on, after its
//! person's own standing instructions ([`sandbox_guest::personal`]).

/// What it begins with.
pub(super) const HEADING: &str = "# This machine";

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

/// How a key gets to later sandboxes. A script may end up in Git.
const ADD_A_KEY: &str = "
If you add a key to a `.env` file that later sandboxes need too, leave it where you work, write it \
in no script, and call `propose_setup`: the person is asked about it by its name. A plain setting \
can go in `.agents/resume`.
";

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
start again, and any plain setting you add to a `.env` file, because every new sandbox gets a fresh \
one.
- Both work on ARM and on x86: ask `uname -m` where a download differs.
- Keep secrets out of both.
- Some machines don't keep `~/.cache`: install nothing there that a later start needs.
";

/// `repository` is none for a sandbox that has none.
pub(super) fn text(repository: Option<Stands>) -> String {
    let set_up = match repository {
        None => String::new(),
        Some(Stands::SaysItself) => format!(
            "
New sandboxes here start from `.agents/setup` in this repository. If it's wrong, or you added \
something every future agent would benefit from, change it with your work:

{RULES}{ADD_A_KEY}"
        ),
        Some(Stands::Saved) => format!(
            "
New sandboxes here start from `.agents/setup`. If it's wrong, or you added something every future \
agent would benefit from, update it and call `propose_setup` once, just before you end your turn:

{RULES}{ADD_A_KEY}"
        ),
        Some(Stands::First) => format!(
            "
The rest is for the agent the person talks to. If another agent started you, you are a subagent: \
skip it, and install what your work needs.

This repository isn't set up yet. Do that first, then the task.

- Work out the steps the setup needs and track them in your task list, with the person's task last.
- Get the project running here, and write what it took in `.agents/setup`.
{RULES}\
- A key later sandboxes need goes in the `.env` file where you work, and nowhere else. \
`propose_setup` offers it to the person by its name.
- Stop once you're fairly confident another agent could start work: it builds, the app starts, and \
a quick test or two passes. Don't run whole test suites or fix failing tests. This should take \
minutes. If one part is slow or stubborn, leave it out and say so.
- Call `propose_setup`, then start the task without waiting for an answer. Mistakes are fine: a \
later agent can propose a fix.

If the person asks you to skip this, skip it.
"
        ),
        Some(Stands::NotSetUp) => format!(
            "
This repository isn't set up. Install what your work needs, and call `propose_setup` only if the \
person asks for a setup, or you added a key.
{ADD_A_KEY}"
        ),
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
