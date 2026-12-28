//! A command that takes keys: whether amux runs it, and what its person is
//! told of it beyond its words.

use std::collections::BTreeSet;
use std::path::Path;

use wire::{GiveSecret, RunCommand, WantedSecret};

use crate::website::{LONGEST, Unusable, unusable};

/// Programs that run what a file of the project tells them to.
const RUNNERS: [&str; 49] = [
    "ansible-playbook",
    "bash",
    "bun",
    "bundle",
    "cargo",
    "cmake",
    "cmd",
    "composer",
    "dash",
    "deno",
    "docker",
    "dotnet",
    "env",
    "fastlane",
    "fish",
    "go",
    "gradle",
    "gradlew",
    "java",
    "just",
    "ksh",
    "make",
    "mise",
    "mvn",
    "mvnw",
    "ninja",
    "node",
    "npm",
    "npx",
    "perl",
    "php",
    "pnpm",
    "poetry",
    "powershell",
    "pwsh",
    "python",
    "python3",
    "rake",
    "ruby",
    "sh",
    "swift",
    "task",
    "terraform",
    "tofu",
    "tox",
    "tsx",
    "uv",
    "yarn",
    "zsh",
];

/// `asked` as a person is shown it and as it will be run. `program` is the
/// file its first word starts, and `usual` the one that same word starts in a
/// terminal of the person's; either is None where there is none. `why` is an
/// agent's, and None for one typed in a terminal.
pub fn command(
    asked: RunCommand,
    secrets: &[WantedSecret],
    why: Option<&str>,
    program: Option<&Path>,
    usual: Option<&Path>,
) -> Result<RunCommand, Unusable> {
    if why.is_some_and(|why| why.trim().is_empty()) {
        return unusable("Say why, for the person who has to allow it.");
    }
    let mut asked = asked;
    let Some(name) = asked.command.first().filter(|name| !name.is_empty()) else {
        return unusable("command has to begin with a program.");
    };
    let Some(program) = program else {
        return unusable(format!("There is no program {name} here."));
    };
    let set = asked.env.iter().flat_map(|(name, value)| [name, value]);
    if asked
        .command
        .iter()
        .chain(set)
        .any(|text| text.contains('\0'))
    {
        return unusable("A command can't have a NUL in it.");
    }
    if secrets.is_empty() {
        return unusable("Name at least one secret.");
    }
    let mut variables = BTreeSet::new();
    let mut typed = 0;
    for secret in secrets {
        let at = secret.placeholder.as_str();
        if secret.name.trim().is_empty() {
            return unusable(format!("Say what the key {at} is, such as \"Hetzner\"."));
        }
        if secret.give() == GiveSecret::Input {
            typed += 1;
        } else if !is_variable(at) {
            return unusable(format!(
                "{at:?} can't be the name of an environment variable."
            ));
        }
        if !variables.insert(at) {
            return unusable(format!("{at} is given two keys."));
        }
        if asked.env.contains_key(at) {
            return unusable(format!("{at} is in env already. Leave it out there."));
        }
    }
    if typed > 1 {
        return unusable("Only one secret can be given as input.");
    }
    if let Some(name) = asked.env.keys().find(|name| !is_variable(name)) {
        return unusable(format!(
            "{name:?} can't be the name of an environment variable."
        ));
    }
    let words = asked.command.iter().map(String::len);
    let set = asked
        .env
        .iter()
        .map(|(name, value)| name.len() + value.len());
    let secrets = secrets.iter().map(crate::website::length);
    let all = words
        .chain(set)
        .chain(secrets)
        .chain([why.map_or(0, str::len)]);
    if all.sum::<usize>() > LONGEST {
        return unusable("That's too long to ask a person about: the most is 32 KB.");
    }
    asked.runs_project_code = runs_project_code(program, Path::new(&asked.folder));
    asked.program = match usual == Some(program) {
        true => String::new(),
        false => program.display().to_string(),
    };
    Ok(asked)
}

fn is_variable(name: &str) -> bool {
    let mut letters = name.bytes();
    letters
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        && letters.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// Whether what `program` does is said by a file an agent in `folder` could
/// have written.
fn runs_project_code(program: &Path, folder: &Path) -> bool {
    let name = program.file_stem().and_then(|name| name.to_str());
    let name = name.unwrap_or_default().to_ascii_lowercase();
    program.starts_with(folder) || RUNNERS.contains(&name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(at: &str, give: GiveSecret) -> WantedSecret {
        WantedSecret {
            placeholder: at.to_owned(),
            name: "Fly".to_owned(),
            give: give.into(),
            ..WantedSecret::default()
        }
    }

    fn run(words: &[&str]) -> RunCommand {
        RunCommand {
            command: words.iter().map(|word| (*word).to_owned()).collect(),
            folder: "/work/shop".to_owned(),
            ..RunCommand::default()
        }
    }

    #[test]
    fn a_person_is_told_of_an_unusual_program_and_of_the_projects_own_code() {
        for (program, usual, shown, own) in [
            ("/usr/bin/fly", Some("/usr/bin/fly"), "", false),
            ("/opt/fly", Some("/usr/bin/fly"), "/opt/fly", false),
            ("/opt/fly", None, "/opt/fly", false),
            ("/work/shop/fly", None, "/work/shop/fly", true),
            ("/usr/bin/npm", Some("/usr/bin/npm"), "", true),
            ("/usr/bin/NPM.cmd", Some("/usr/bin/NPM.cmd"), "", true),
            ("/usr/bin/env", Some("/usr/bin/env"), "", true),
        ] {
            let secrets = [wanted("FLY_API_TOKEN", GiveSecret::Unspecified)];
            let asked = command(
                run(&["fly", "deploy"]),
                &secrets,
                Some("To deploy"),
                Some(Path::new(program)),
                usual.map(Path::new),
            )
            .unwrap();
            assert_eq!(
                (&*asked.program, asked.runs_project_code),
                (shown, own),
                "{program}"
            );
        }
    }

    #[test]
    fn a_command_nobody_could_run_is_refused_in_words() {
        use GiveSecret::{File, Input, Variable};
        let program = Path::new("/usr/bin/fly");
        let refused = |asked: RunCommand, secrets: &[WantedSecret]| {
            let made = command(asked, secrets, Some("To deploy"), Some(program), None);
            made.unwrap_err().to_string()
        };
        let token = || wanted("TOKEN", Variable);
        for (secrets, says) in [
            (vec![], "Name at least one secret."),
            (vec![wanted("MY-TOKEN", Variable)], "environment variable"),
            (
                vec![token(), wanted("TOKEN", File)],
                "TOKEN is given two keys.",
            ),
            (
                vec![wanted("a", Input), wanted("b", Input)],
                "Only one secret",
            ),
        ] {
            let said = refused(run(&["fly", "deploy"]), &secrets);
            assert!(said.contains(says), "{said}");
        }
        assert!(refused(run(&[]), &[token()]).contains("begin with a program"));
        let mut twice = run(&["fly"]);
        twice.env.insert("TOKEN".to_owned(), "x".to_owned());
        assert!(refused(twice, &[token()]).contains("in env already"));
        let none = command(run(&["flyy"]), &[token()], Some("To deploy"), None, None);
        assert_eq!(
            none.unwrap_err().to_string(),
            "There is no program flyy here."
        );
    }
}
