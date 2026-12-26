//! How a repository is set up: which script says so, what it depends on,
//! and running it.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};
use wire::SetUpScript;

/// Where a repository says how it is set up, and what is run after every
/// start of its machine.
pub const SET_UP: &str = ".agents/setup";
pub const RESUME: &str = ".agents/resume";

/// How much of the end of a script's output is told.
const SAID: usize = 4_000;
/// How often a running script is looked at.
const LOOK: Duration = Duration::from_millis(50);

/// Files that say which packages, and which versions of the languages, a
/// project is built with.
const DECIDES: [&str; 52] = [
    ".bun-version",
    ".go-version",
    ".java-version",
    ".node-version",
    ".nvmrc",
    ".php-version",
    ".python-version",
    ".ruby-version",
    ".sdkmanrc",
    ".terraform.lock.hcl",
    ".tool-versions",
    ".mise.toml",
    "Cargo.lock",
    "Gemfile.lock",
    "Manifest.toml",
    "Package.resolved",
    "Pipfile.lock",
    "Podfile.lock",
    "bun.lock",
    "bun.lockb",
    "cabal.project.freeze",
    "composer.lock",
    "conan.lock",
    "conda-lock.yml",
    "deno.lock",
    "environment.yml",
    "flake.lock",
    "global.json",
    "go.mod",
    "go.sum",
    "gradle-wrapper.properties",
    "gradle.lockfile",
    "libs.versions.toml",
    "mise.lock",
    "mise.toml",
    "mix.lock",
    "npm-shrinkwrap.json",
    "package-lock.json",
    "packages.lock.json",
    "pdm.lock",
    "pixi.lock",
    "pnpm-lock.yaml",
    "poetry.lock",
    "pubspec.lock",
    "rebar.lock",
    "renv.lock",
    "rust-toolchain",
    "rust-toolchain.toml",
    "stack.yaml.lock",
    "uv.lock",
    "vcpkg.json",
    "yarn.lock",
];

fn git(folder: &Path, args: &[&str]) -> io::Result<Option<String>> {
    let mut git = Command::new("git");
    git.args(args).current_dir(folder).stdin(Stdio::null());
    let ran = git.env("GIT_OPTIONAL_LOCKS", "0").output()?;
    let said = String::from_utf8_lossy(&ran.stdout).into_owned();
    Ok(ran.status.success().then_some(said))
}

fn hex(bytes: impl AsRef<[u8]>) -> String {
    let mut text = String::new();
    for byte in bytes.as_ref() {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// Whether what is checked out in `folder` has `text` in it, for whoever
/// reads the repository.
pub fn has(folder: &Path, text: &str) -> bool {
    let look = ["grep", "--quiet", "--fixed-strings", "-e", text, "HEAD"];
    // One line at a time, which none of these goes over.
    git(folder, &look).is_ok_and(|found| found.is_some())
}

/// The script the repository in `folder` has at `revision`, and its hash;
/// none where it has no `.agents/setup` there.
pub fn own(folder: &Path, revision: &str) -> io::Result<Option<(SetUpScript, String)>> {
    let read = |path: &str| git(folder, &["show", &format!("{revision}:{path}")]);
    let Some(setup) = read(SET_UP)? else {
        return Ok(None);
    };
    let resume = read(RESUME)?.unwrap_or_default();
    let hash = hex(Sha256::digest(format!("{setup}\0{resume}")));
    let script = SetUpScript {
        setup,
        resume,
        ..SetUpScript::default()
    };
    Ok(Some((script, hash)))
}

/// Which script sets a checkout up, of its own and the one its person's
/// devices have. Its own says best, except the very one theirs was written
/// instead of.
pub fn choose(
    own: Option<(SetUpScript, String)>,
    known: Option<&SetUpScript>,
) -> Option<SetUpScript> {
    match (own, known) {
        (Some((_, hash)), Some(known)) if hash == known.instead_of => Some(known.clone()),
        // What proves that the project works, and what else decides its
        // packages, a repository has nowhere to say.
        (Some((own, _)), Some(known)) => Some(SetUpScript {
            setup: own.setup,
            resume: own.resume,
            ..known.clone()
        }),
        (Some((own, _)), None) => Some(own),
        (None, known) => known.cloned(),
    }
}

/// A hash of what `script` installs in the checkout at `folder`: the script,
/// every lockfile and version file, and what the script says decides it too.
pub fn packages(folder: &Path, script: &SetUpScript) -> io::Result<String> {
    let listed = git(folder, &["ls-files", "--stage", "-z"])?.unwrap_or_default();
    let mut hash = Sha256::new();
    hash.update(script.setup.as_bytes());
    // Git lists them in order of their paths.
    for line in listed.split_terminator('\0') {
        let Some((kept, path)) = line.split_once('\t') else {
            continue;
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        let requirements = name.starts_with("requirements") && name.ends_with(".txt");
        let asked = script.inputs.iter().any(|input| input == path);
        if requirements || asked || DECIDES.contains(&name) {
            hash.update(format!("\0{path}\0{kept}"));
        }
    }
    Ok(hex(hash.finalize()))
}

/// Puts `script` where it is run from, in the checkout at `folder`. Git is
/// told to leave out what it does not have, so that it is in nobody's
/// changes. Answers the files Git does have and that now say something else,
/// for [`put_back`].
pub fn put(folder: &Path, script: &SetUpScript) -> io::Result<Vec<&'static str>> {
    let mut changed = Vec::new();
    for (path, text) in [(SET_UP, &script.setup), (RESUME, &script.resume)] {
        let at = folder.join(path);
        let tracked = git(folder, &["ls-files", "--error-unmatch", path])?.is_some();
        if text.is_empty() {
            continue;
        }
        if !tracked {
            leave_out(folder, path)?;
        } else if std::fs::read_to_string(&at).ok().as_ref() == Some(text) {
            continue;
        } else {
            changed.push(path);
        }
        std::fs::create_dir_all(folder.join(".agents"))?;
        std::fs::write(&at, text)?;
        #[cfg(unix)] // out of scope on Windows: holding sandboxes
        if !tracked {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(changed)
}

pub fn put_back(folder: &Path, changed: &[&str]) -> io::Result<()> {
    if !changed.is_empty() {
        let args: Vec<&str> = ["checkout", "--quiet", "--"]
            .into_iter()
            .chain(changed.iter().copied())
            .collect();
        git(folder, &args)?;
    }
    Ok(())
}

/// Has Git not offer the file at `path` in the checkout at `folder`.
pub fn leave_out(folder: &Path, path: &str) -> io::Result<()> {
    let exclude = folder.join(".git/info/exclude");
    let held = std::fs::read_to_string(&exclude).unwrap_or_default();
    let line = format!("/{path}");
    if held.lines().any(|held| held == line) {
        return Ok(());
    }
    std::fs::create_dir_all(folder.join(".git/info"))?;
    std::fs::write(&exclude, format!("{}\n{line}\n", held.trim_end()))
}

/// Runs things in a checkout, one after another, within a time for all of
/// them.
pub struct Runs {
    pub folder: PathBuf,
    /// What they print goes here. Not down a pipe: a server a script starts
    /// and leaves would hold that open, and the script would seem never to
    /// end.
    pub log: PathBuf,
    pub until: Instant,
}

impl Runs {
    /// Runs the script at `path` in the checkout by its own first line, or
    /// else by `sh`.
    pub fn script(&self, path: &str) -> Result<(), String> {
        let text = std::fs::read_to_string(self.folder.join(path))
            .map_err(|error| format!("reading `{path}`: {error}"))?;
        let mut words = text
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("#!"))
            .unwrap_or("sh")
            .split_whitespace();
        let mut command = Command::new(words.next().unwrap_or("sh"));
        command.args(words).arg(path);
        self.run(path, command)
    }

    /// Runs `line` as somebody types it.
    pub fn line(&self, line: &str) -> Result<(), String> {
        let mut command = Command::new("bash");
        command.args(["-c", line]);
        self.run(line, command)
    }

    fn run(&self, name: &str, mut command: Command) -> Result<(), String> {
        let failed = |error: io::Error| format!("running `{name}`: {error}");
        let log = std::fs::File::create(&self.log).map_err(failed)?;
        command
            .current_dir(&self.folder)
            .envs(agent_dir::given::environment())
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(failed)?)
            .stderr(log);
        #[cfg(unix)] // out of scope on Windows: holding sandboxes
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(failed)?;
        let why = loop {
            match child.try_wait().map_err(failed)? {
                Some(status) if status.success() => return Ok(()),
                Some(status) => break format!("failed ({status})"),
                None if Instant::now() >= self.until => {
                    // All it started that did not leave its group.
                    let group = format!("-{}", child.id());
                    let _ = Command::new("kill").args(["-KILL", "--", &group]).status();
                    let _ = child.kill();
                    let _ = child.wait();
                    break "did not finish in time. A setup may not wait for something it starts, \
                           such as a server: that is left running in the background"
                        .to_owned();
                }
                None => std::thread::sleep(LOOK),
            }
        };
        let said = std::fs::read(&self.log).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let said = said.trim();
        let from = said.ceil_char_boundary(said.len().saturating_sub(SAID));
        Err(format!("`{name}` {why}.\n{}", &said[from..]))
    }
}

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod tests {
    use super::*;

    fn script(setup: &str) -> SetUpScript {
        SetUpScript {
            setup: setup.into(),
            ..SetUpScript::default()
        }
    }

    fn repository(folder: &Path, files: &[(&str, &str)]) {
        git(folder, &["init", "--quiet"]).unwrap().unwrap();
        for (path, text) in files {
            let at = folder.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        commit(folder);
    }

    fn commit(folder: &Path) {
        git(folder, &["add", "--all"]).unwrap().unwrap();
        let commit = [
            "-c",
            "user.name=Ada",
            "-c",
            "user.email=ada@example.com",
            "commit",
            "--quiet",
            "-m",
            "A shop",
        ];
        git(folder, &commit).unwrap().unwrap();
    }

    /// A script a chat wrote because the repository's own did not do is used
    /// until the repository's own is another one.
    #[test]
    fn a_repositorys_own_script_wins_unless_it_was_replaced() {
        let known = SetUpScript {
            instead_of: "broken".into(),
            checks: vec!["make test".into()],
            ..script("theirs")
        };
        let chosen = |own: Option<&str>, known| {
            let own = own.map(|hash| (script("own"), hash.to_owned()));
            choose(own, known).map(|chosen| (chosen.setup, chosen.checks.len()))
        };
        assert_eq!(
            chosen(Some("broken"), Some(&known)),
            Some(("theirs".into(), 1))
        );
        assert_eq!(
            chosen(Some("mended"), Some(&known)),
            Some(("own".into(), 1))
        );
        assert_eq!(chosen(None, Some(&known)), Some(("theirs".into(), 1)));
        assert_eq!(chosen(Some("own"), None), Some(("own".into(), 0)));
        assert_eq!(chosen(None, None), None);
    }

    #[test]
    fn only_what_decides_the_packages_changes_their_hash() {
        let dir = tempfile::tempdir().unwrap();
        let files = [
            ("web/package-lock.json", "1"),
            ("shop.js", "1"),
            ("db/seed.sql", "1"),
        ];
        repository(dir.path(), &files);
        let mut with = script("npm ci");
        let hash = |script: &SetUpScript| packages(dir.path(), script).unwrap();
        let first = hash(&with);
        std::fs::write(dir.path().join("shop.js"), "2").unwrap();
        std::fs::write(dir.path().join("db/seed.sql"), "2").unwrap();
        commit(dir.path());
        assert_eq!(hash(&with), first);
        with.inputs = vec!["db/seed.sql".into()];
        let seeded = hash(&with);
        assert_ne!(seeded, first);
        std::fs::write(dir.path().join("web/package-lock.json"), "2").unwrap();
        commit(dir.path());
        assert_ne!(hash(&with), seeded);
    }

    /// It is where the script itself expects to be, in nobody's changes, and
    /// what Git has is as it was afterwards.
    #[test]
    fn a_script_is_put_in_place_and_is_no_change() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        repository(folder, &[("shop.js", "1"), (RESUME, "old")]);
        let script = SetUpScript {
            resume: "new".into(),
            ..script("cd \"$(dirname \"$0\")/..\" && touch ready && echo done")
        };
        let changed = put(folder, &script).unwrap();
        assert_eq!(changed, [RESUME]);
        let runs = Runs {
            folder: folder.to_owned(),
            log: folder.join(".git/log"),
            until: Instant::now() + Duration::from_secs(20),
        };
        runs.script(SET_UP).unwrap();
        assert!(folder.join("ready").exists());
        std::fs::remove_file(folder.join("ready")).unwrap();
        put_back(folder, &changed).unwrap();
        let status = git(folder, &["status", "--porcelain"]).unwrap().unwrap();
        assert_eq!(status, "");
        let (own, _) = own(folder, "HEAD").unwrap().unwrap_or_default();
        assert_eq!(own.setup, "", "it has none of its own");
    }

    /// A server left running holds nothing up, and one that is waited for is
    /// said to be.
    #[test]
    fn a_script_ends_when_it_does_and_not_with_what_it_leaves() {
        let dir = tempfile::tempdir().unwrap();
        let runs = |within| Runs {
            folder: dir.path().to_owned(),
            log: dir.path().join("log"),
            until: Instant::now() + within,
        };
        let long = Duration::from_secs(20);
        let from = Instant::now();
        runs(long).line("sleep 15 & echo $! > left").unwrap();
        assert!(from.elapsed() < Duration::from_secs(10));
        let left = std::fs::read_to_string(dir.path().join("left")).unwrap();
        Command::new("kill").arg(left.trim()).status().unwrap();

        let failed = runs(long).line("echo no psql; exit 3").unwrap_err();
        assert!(failed.contains("exit status: 3") && failed.ends_with("no psql"));
        let hung = runs(Duration::from_millis(200)).line("sleep 30");
        assert!(hung.unwrap_err().contains("did not finish in time"));
    }
}
