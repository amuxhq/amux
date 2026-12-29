//! How a repository is set up: which script says so, what it depends on,
//! and running it.

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};
use wire::SetUpScript;

/// Where a repository says how it is set up, and what is run after every
/// start of its machine.
pub const SET_UP: &str = ".agents/setup";
pub const RESUME: &str = ".agents/resume";
/// In the installation's root, once the repository was set up on this disk.
pub const IS_SET_UP: &str = "set-up";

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

/// What Git says to `args`. One that fails has said nothing, which is never
/// an answer.
fn said(folder: &Path, args: &[&str]) -> io::Result<String> {
    let mut git = Command::new("git");
    git.args(args).current_dir(folder).stdin(Stdio::null());
    let ran = git.env("GIT_OPTIONAL_LOCKS", "0").output()?;
    if !ran.status.success() {
        let why = String::from_utf8_lossy(&ran.stderr);
        return Err(io::Error::other(format!("Git: {}", why.trim())));
    }
    Ok(String::from_utf8_lossy(&ran.stdout).into_owned())
}

pub(crate) fn hex(bytes: impl AsRef<[u8]>) -> String {
    let mut text = String::new();
    for byte in bytes.as_ref() {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// Whether the repository in `folder` has `text` in it at `revision`, for
/// whoever reads the repository.
pub fn has(folder: &Path, revision: &str, text: &str) -> bool {
    let look = ["grep", "--quiet", "--fixed-strings", "-e", text, revision];
    // One line at a time, which none of these goes over.
    git(folder, &look).is_ok_and(|found| found.is_some())
}

/// The script the repository in `folder` has at `revision`; none where it has
/// no `.agents/setup` there.
pub fn own(folder: &Path, revision: &str) -> io::Result<Option<SetUpScript>> {
    let read = |path: &str| git(folder, &["show", &format!("{revision}:{path}")]);
    let Some(setup) = read(SET_UP)? else {
        return Ok(None);
    };
    let resume = read(RESUME)?.unwrap_or_default();
    Ok(Some(SetUpScript { setup, resume }))
}

/// What a person's no to `script` is remembered by.
pub fn hash(script: &SetUpScript) -> String {
    hex(Sha256::digest(format!(
        "{}\0{}",
        script.setup, script.resume
    )))
}

/// A hash of what `script` installs in the checkout at `folder`: the script,
/// and every lockfile and version file.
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
        if requirements || DECIDES.contains(&name) {
            hash.update(format!("\0{path}\0{kept}"));
        }
    }
    Ok(hex(hash.finalize()))
}

/// Puts `script` where it is run from, in the checkout at `folder`. Git is
/// told to leave out what it does not have, so that it is in nobody's
/// changes. What an earlier script had put there and this one has no more is
/// taken away. Answers the files Git does have and that now say something else,
/// for [`put_back`].
pub fn put(folder: &Path, script: &SetUpScript) -> io::Result<Vec<&'static str>> {
    let mut changed = Vec::new();
    for (path, text) in [(SET_UP, &script.setup), (RESUME, &script.resume)] {
        let at = folder.join(path);
        let tracked = git(folder, &["ls-files", "--error-unmatch", path])?.is_some();
        if text.is_empty() {
            let gone = match tracked {
                true => Ok(()),
                false => std::fs::remove_file(&at),
            };
            match gone {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => continue,
            }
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

/// Whether Git has the file at `path` in the checkout at `folder`.
pub fn is_tracked(folder: &Path, path: &str) -> io::Result<bool> {
    let look = ["--literal-pathspecs", "ls-files", "-z", "--", path];
    Ok(!said(folder, &look)?.is_empty())
}

/// Whether what is at `path` in the checkout at `folder` is the branch's to
/// say: Git has it, or something on the way there is no folder. A link there
/// may lead to a file Git has.
pub fn is_the_branchs(folder: &Path, path: &str) -> io::Result<bool> {
    let mut at = folder.to_owned();
    for part in Path::new(path).parent().into_iter().flatten() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(there) if there.is_dir() => {}
            Ok(_) => return Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error),
        }
    }
    is_tracked(folder, path)
}

/// Has Git not offer the file at `path` in the checkout at `folder`.
pub fn leave_out(folder: &Path, path: &str) -> io::Result<()> {
    let exclude = folder.join(".git/info/exclude");
    let held = std::fs::read_to_string(&exclude).unwrap_or_default();
    let mut line = "/".to_owned();
    for letter in path.chars() {
        // These would make a pattern of a name, and a space at its end is
        // left out of it.
        if "\\*?[ ".contains(letter) {
            line.push('\\');
        }
        line.push(letter);
    }
    if held.lines().any(|held| held == line) {
        return Ok(());
    }
    std::fs::create_dir_all(folder.join(".git/info"))?;
    // A line may end in a space that counts.
    let held = held.trim_end_matches('\n');
    std::fs::write(&exclude, format!("{held}\n{line}\n"))
}

/// The same for one nobody else may ever read: fails where Git would offer it
/// all the same, as when the repository's own `.gitignore` asks for it.
pub fn keep_out(folder: &Path, path: &str) -> io::Result<()> {
    leave_out(folder, path)?;
    // Without the dot, a name that begins with a colon says more than a name.
    let at = format!("./{path}");
    let mut look = Command::new("git");
    look.args(["check-ignore", "--quiet", "--", &at])
        .current_dir(folder)
        .stdin(Stdio::null());
    let looked = look.output()?;
    match looked.status.code() {
        Some(0) => Ok(()),
        Some(1) => Err(io::Error::other(format!(
            "the repository's .gitignore has Git take {path}, and what is in it would be shared \
             with the next commit"
        ))),
        _ => {
            let why = String::from_utf8_lossy(&looked.stderr);
            Err(io::Error::other(format!("Git: {}", why.trim())))
        }
    }
}

/// The line of a `.gitignore` in the checkout at `folder` that has Git take
/// the file at `path`, and that file. A sandbox could not keep it out of Git.
/// A person's own settings may ask for it too, which no clone has.
pub fn asked_for(folder: &Path, path: &str) -> io::Result<Option<(String, String)>> {
    let mut look = Command::new("git")
        .args(["check-ignore", "--verbose", "-z", "--stdin"])
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut asks) = look.stdin.take() {
        // As in `keep_out`.
        asks.write_all(format!("./{path}\0").as_bytes())?;
    }
    let looked = look.wait_with_output()?;
    if !matches!(looked.status.code(), Some(0 | 1)) {
        let why = String::from_utf8_lossy(&looked.stderr);
        return Err(io::Error::other(format!("Git: {}", why.trim())));
    }
    // Which file, which line of it and what that says; nothing where no
    // pattern is about it.
    let said = String::from_utf8_lossy(&looked.stdout);
    let mut said = said.split('\0');
    let (from, line) = (said.next().unwrap_or_default(), said.nth(1));
    let line = line.filter(|line| line.starts_with('!'));
    let is_shared = Path::new(from).is_relative() && from.ends_with(".gitignore");
    Ok(line
        .filter(|_| is_shared)
        .map(|line| (line.to_owned(), from.to_owned())))
}

/// The submodule of the repository in `folder` that `path` is in.
pub fn submodule_of(folder: &Path, path: &str) -> io::Result<Option<String>> {
    let Some((top, _)) = path.split_once('/') else {
        return Ok(None);
    };
    let look = [
        "--literal-pathspecs",
        "ls-files",
        "--stage",
        "-z",
        "--",
        top,
    ];
    let listed = said(folder, &look)?;
    let submodules = listed
        .split_terminator('\0')
        .filter(|entry| entry.starts_with("160000 "))
        .filter_map(|entry| Some(entry.split_once('\t')?.1));
    let mut around = submodules.filter(|submodule| Path::new(path).starts_with(submodule));
    Ok(around.next().map(str::to_owned))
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
pub(crate) mod tests {
    use super::*;

    fn script(setup: &str) -> SetUpScript {
        SetUpScript {
            setup: setup.into(),
            ..SetUpScript::default()
        }
    }

    pub(crate) fn repository(folder: &Path, files: &[(&str, &str)]) {
        git(folder, &["init", "--quiet"]).unwrap().unwrap();
        for (path, text) in files {
            let at = folder.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        commit(folder);
    }

    pub(crate) fn commit(folder: &Path) {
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

    #[test]
    fn only_what_decides_the_packages_changes_their_hash() {
        let dir = tempfile::tempdir().unwrap();
        let files = [("web/package-lock.json", "1"), ("shop.js", "1")];
        repository(dir.path(), &files);
        let hash = |setup: &str| packages(dir.path(), &script(setup)).unwrap();
        let first = hash("npm ci");
        std::fs::write(dir.path().join("shop.js"), "2").unwrap();
        commit(dir.path());
        assert_eq!(hash("npm ci"), first);
        assert_ne!(hash("npm ci --offline"), first);
        std::fs::write(dir.path().join("web/package-lock.json"), "2").unwrap();
        commit(dir.path());
        assert_ne!(hash("npm ci"), first);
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
        assert!(is_tracked(folder, RESUME).unwrap());
        assert!(!is_tracked(folder, SET_UP).unwrap());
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
        assert_eq!(own(folder, "HEAD").unwrap(), None);
    }

    /// A disk made from a copy has the last script on it, whose resume would
    /// go on being run. One in Git is the repository's.
    #[test]
    fn a_script_with_no_resume_takes_the_last_ones_away() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        repository(folder, &[("shop.js", "1")]);
        let resumes = SetUpScript {
            resume: "npm start".into(),
            ..script("npm ci")
        };
        put(folder, &resumes).unwrap();
        assert!(folder.join(RESUME).exists());
        for _ in 0..2 {
            assert_eq!(put(folder, &script("npm ci")).unwrap(), [""; 0]);
            assert!(folder.join(SET_UP).exists() && !folder.join(RESUME).exists());
        }

        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        repository(folder, &[(RESUME, "make up")]);
        put(folder, &script("npm ci")).unwrap();
        assert!(folder.join(RESUME).exists());
    }

    /// A name is never read as a pattern, and one Git would take all the same
    /// is refused.
    #[test]
    fn a_file_is_kept_out_of_git_by_its_name_whatever_that_is() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        repository(folder, &[(".gitignore", "!asked-for.json\n")]);
        let names = [
            "keys[dev].json",
            "st*r.key",
            "wh?t",
            "back\\slash",
            "a space/and one ",
            "#hash",
            "!bang",
            ":(top)colon",
            "é.txt",
        ];
        for name in names {
            keep_out(folder, name).unwrap();
            let at = folder.join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, "a secret").unwrap();
        }
        let status = || git(folder, &["status", "--porcelain"]).unwrap().unwrap();
        assert_eq!(status(), "");
        keep_out(folder, "asked-for.json").unwrap_err();
        // Nothing else of a like name is kept out.
        std::fs::write(folder.join("star.key"), "").unwrap();
        assert_eq!(status(), "?? star.key\n");
    }

    /// Only a `.gitignore` is in every clone: what this person's own settings
    /// ask for is nothing to a sandbox.
    #[test]
    fn a_file_is_asked_for_by_a_line_every_clone_has() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let files = [
            (".gitignore", ".env\n!keys.json\n"),
            ("web/.gitignore", "!deep.key\n"),
        ];
        repository(folder, &files);
        std::fs::write(folder.join(".git/info/exclude"), "!mine.key\n").unwrap();
        let asked = |path: &str| asked_for(folder, path).unwrap();
        let by = |line: &str, file: &str| Some((line.to_owned(), file.to_owned()));
        assert_eq!(asked("keys.json"), by("!keys.json", ".gitignore"));
        assert_eq!(asked("web/deep.key"), by("!deep.key", "web/.gitignore"));
        for path in [".env", "plain.txt", "mine.key", "deep.key"] {
            assert_eq!(asked(path), None, "{path}");
        }
    }

    #[test]
    fn a_file_in_a_submodule_is_told_from_one_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        repository(folder, &[("vendor/ours/a", "1"), ("a", "1")]);
        let submodule = format!("160000,{},vendor/lib", "1".repeat(40));
        let adds = ["update-index", "--add", "--cacheinfo", &submodule];
        git(folder, &adds).unwrap().unwrap();
        let of = |path: &str| submodule_of(folder, path).unwrap();
        assert_eq!(of("vendor/lib/.env").as_deref(), Some("vendor/lib"));
        for path in ["vendor/library/.env", "vendor/ours/.env", ".env"] {
            assert_eq!(of(path), None, "{path}");
        }
    }

    /// No answer is not a no.
    #[test]
    fn a_git_that_fails_does_not_say_that_it_has_no_such_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        repository(folder, &[("shop.js", "1")]);
        assert!(!is_tracked(folder, "none").unwrap());
        std::fs::write(folder.join(".git/index"), "junk").unwrap();
        is_tracked(folder, "shop.js").unwrap_err();
        is_the_branchs(folder, "shop.js").unwrap_err();
    }

    /// A server left running holds nothing up, and one that is waited for is
    /// said to be.
    #[test]
    fn a_script_ends_when_it_does_and_not_with_what_it_leaves() {
        let dir = tempfile::tempdir().unwrap();
        let runs = |setup: &str, within| {
            std::fs::write(dir.path().join("setup"), setup).unwrap();
            let runs = Runs {
                folder: dir.path().to_owned(),
                log: dir.path().join("log"),
                until: Instant::now() + within,
            };
            runs.script("setup")
        };
        let long = Duration::from_secs(20);
        let from = Instant::now();
        runs("sleep 15 & echo $! > left", long).unwrap();
        assert!(from.elapsed() < Duration::from_secs(10));
        let left = std::fs::read_to_string(dir.path().join("left")).unwrap();
        Command::new("kill").arg(left.trim()).status().unwrap();

        let failed = runs("echo no psql; exit 3", long).unwrap_err();
        assert!(failed.contains("exit status: 3") && failed.ends_with("no psql"));
        let hung = runs("sleep 30", Duration::from_millis(200));
        assert!(hung.unwrap_err().contains("did not finish in time"));
    }
}
