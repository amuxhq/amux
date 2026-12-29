//! What a command of an agent's or a person's names of the project it runs in,
//! for whoever is asked to give it a key: an agent may have changed it.

use std::path::{Path, PathBuf};

use git_facts::{AgainstMain, against_main, working_tree};
use wire::{ProjectScript, RunCommand, ScriptStanding};

/// The file of the project that `run` names, which starts `program`. Of
/// several, the one its person has most to look at.
pub async fn named_by(run: &RunCommand, program: &Path) -> Option<ProjectScript> {
    let folder = os::fs::canonical(Path::new(&run.folder)).ok()?;
    let project = working_tree(&folder).map_or_else(|| folder.clone(), |(root, _)| root);
    let mut worst: Option<ProjectScript> = None;
    for named in secret_core::may_name(run, program) {
        let Some(file) = in_project(&project, &named) else {
            continue;
        };
        let standing = match against_main(&folder, &file).await {
            AgainstMain::Same => ScriptStanding::Same,
            AgainstMain::Changed => ScriptStanding::Changed,
            AgainstMain::NotInGit => ScriptStanding::NotInGit,
            AgainstMain::Unknown => ScriptStanding::Unknown,
        };
        let rank = |standing| match standing {
            ScriptStanding::Unspecified | ScriptStanding::Same => 0,
            ScriptStanding::NotInGit => 1,
            ScriptStanding::Unknown => 2,
            ScriptStanding::Changed => 3,
        };
        if worst
            .as_ref()
            .is_none_or(|worst| rank(worst.standing()) < rank(standing))
        {
            worst = Some(ProjectScript {
                path: file.to_string_lossy().into_owned(),
                standing: standing.into(),
            });
        }
    }
    worst
}

/// The file at `named`, where it is one of the project's: where a link in the
/// project leads, or the link itself where that is out of the project.
fn in_project(project: &Path, named: &Path) -> Option<PathBuf> {
    let file = os::fs::canonical(named).ok().filter(|it| it.is_file())?;
    if file.starts_with(project) {
        return Some(file);
    }
    let link = os::fs::canonical(named.parent()?).ok()?;
    let link = link.join(named.file_name()?);
    link.starts_with(project).then_some(link)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(root: &Path, args: &[&str]) {
        let mut git = std::process::Command::new("git");
        git.args(["-c", "user.name=amux", "-c", "user.email=a@example.invalid"]);
        git.args(["-c", "commit.gpgsign=false"]);
        let ran = git.args(args).current_dir(root).output().unwrap();
        assert!(ran.status.success(), "git {args:?}: {ran:?}");
    }

    #[tokio::test]
    async fn a_command_is_held_to_the_worst_of_the_projects_files_it_names() {
        let dir = tempfile::tempdir().unwrap();
        let there = dir.path().join("there");
        std::fs::create_dir_all(there.join("scripts")).unwrap();
        for name in ["scripts/deploy.sh", "scripts/check.sh"] {
            std::fs::write(there.join(name), name).unwrap();
        }
        git(&there, &["init", "-q", "-b", "main"]);
        git(&there, &["add", "."]);
        git(&there, &["commit", "-q", "-m", "start"]);
        git(dir.path(), &["clone", "-q", "there", "shop"]);
        let shop = os::fs::canonical(&dir.path().join("shop")).unwrap();
        std::fs::write(shop.join("new.sh"), "").unwrap();

        let outside = dir.path().join("tool");
        std::fs::write(&outside, "").unwrap();
        let named = async |program: &Path, words: &[&str]| {
            let run = RunCommand {
                command: words.iter().map(|word| (*word).to_owned()).collect(),
                folder: shop.join("scripts").display().to_string(),
                ..RunCommand::default()
            };
            let script = named_by(&run, program).await?;
            let path = Path::new(&script.path).strip_prefix(&shop).unwrap();
            let path = path.to_str().unwrap().replace('\\', "/");
            Some((path, script.standing()))
        };
        let at = |path: &str, standing| Some((path.to_owned(), standing));
        use ScriptStanding::{Changed, NotInGit, Same};

        assert_eq!(named(&outside, &["fly", "deploy", "--app"]).await, None);
        let deploy = shop.join("scripts/deploy.sh");
        let of_the_project = named(&deploy, &["./deploy.sh"]).await;
        assert_eq!(of_the_project, at("scripts/deploy.sh", Same));
        let both = ["sh", "deploy.sh", "../new.sh"];
        assert_eq!(named(&outside, &both).await, at("new.sh", NotInGit));
        std::fs::write(shop.join("scripts/check.sh"), "steal").unwrap();
        let all = ["sh", "../new.sh", "deploy.sh", "check.sh"];
        let worst = at("scripts/check.sh", Changed);
        assert_eq!(named(&outside, &all).await, worst);
    }
}
