//! Running one command with a person's keys, and what its agent is told of
//! it.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use interpret::EndWhy;
use os::process::{Tether, Tree};
use secret_core::{Hidden, Hiding, Key};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::{Instant, timeout};
use wire::AgentSpec;

use super::websites::in_a_file;

/// What an agent is shown of the output, which is its end: that says how it
/// went. All of a longer one is in a file.
const SHOWN: usize = 20 * 1024;
/// The most of it that is kept.
const MOST: usize = 20 * 1024 * 1024;
/// How long what a command printed takes to come once it has ended. A
/// program it left running could hold the pipe open for good.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// How a program takes a key.
pub(crate) enum Give {
    /// In this variable.
    Variable(String),
    /// In a file, whose path is in this variable.
    File(String),
    /// On its standard input.
    Input,
}

/// A command as it was allowed.
pub(crate) struct Command {
    /// The file to start, which its person was shown.
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub folder: PathBuf,
    /// What is set for it beyond what its agent's programs have.
    pub vars: BTreeMap<String, String>,
    pub keys: Vec<(Give, Key)>,
}

/// What came of one.
pub(crate) struct Ran {
    /// In words, for its agent, with none of the keys.
    pub text: String,
    /// Why it was ended, where it didn't end by itself.
    pub stopped: Option<EndWhy>,
}

impl Command {
    /// Runs it to its end, or until `stopped`, in the environment of the agent
    /// in `dir`. It ends with this process too, and whatever it started with
    /// it, but for what left its process group.
    pub async fn run(
        self,
        spec: &AgentSpec,
        dir: &Path,
        files: &KeyFiles,
        stopped: impl Future<Output = EndWhy>,
    ) -> Ran {
        let kept = Kept::new(self.keys.iter().map(|(_, key)| key.clone()).collect());
        let at = Instant::now();
        let ran = self.start(spec, files, kept, stopped).await;
        let (ended, kept) = match ran {
            Ok(ran) => ran,
            Err(error) => {
                return Ran {
                    text: format!("It was not started: {error}."),
                    stopped: None,
                };
            }
        };
        let after = at.elapsed().as_secs();
        let how = match &ended {
            Err(EndWhy::Person) => {
                "Your person stopped it. What it had done by then is done".to_owned()
            }
            Err(EndWhy::Sleep) => {
                "This sandbox was about to go to sleep, so amux stopped it. What \
                 it had done by then is done"
                    .to_owned()
            }
            Ok(status) => match (status.code(), os::process::exit_signal(status)) {
                (Some(code), _) => format!("It ended with exit code {code}"),
                (None, Some(signal)) => format!("It was ended by signal {signal}"),
                (None, None) => "It ended".to_owned(),
            },
        };
        Ran {
            text: format!("{how}, after {after} s.\n\n{}", kept.told(dir).await),
            stopped: ended.err(),
        }
    }

    async fn start(
        self,
        spec: &AgentSpec,
        files: &KeyFiles,
        mut kept: Kept,
        stopped: impl Future<Output = EndWhy>,
    ) -> io::Result<(Result<ExitStatus, EndWhy>, Kept)> {
        let Self {
            program,
            arguments,
            folder,
            vars,
            keys,
        } = self;
        let mut command = tokio::process::Command::new(program);
        crate::provider::environment(&mut command, spec);
        command.envs(vars);
        // Each is gone as this returns.
        let mut given = Vec::new();
        let mut input = None;
        for (give, key) in keys {
            match give {
                Give::Variable(name) => {
                    command.env(name, key.text());
                }
                Give::File(name) => {
                    let file = files.put(&key)?;
                    command.env(name, &file.0);
                    given.push(file);
                }
                Give::Input => input = Some(key),
            }
        }
        // One for both, so that they are told in the order they were printed.
        let (output, prints) = os::process::pipe()?;
        command
            .args(arguments)
            .current_dir(folder)
            .stdin(match input {
                Some(_) => Stdio::piped(),
                None => Stdio::null(),
            })
            .stdout(prints.try_clone()?)
            .stderr(prints);
        // As its agent's own programs do.
        os::process::give_way(&mut command);
        let (mut child, tree) = Tree::spawn(&mut command)?;
        // It holds the pipe's other end, and the keys.
        drop(command);
        // None on Windows, where the tree is a job that ends with this
        // process.
        let tether = Tether::new(&child).ok();
        if let Some(pid) = child.id() {
            os::process::set_apart(pid as os::Pid, |error| {
                eprintln!("amux agent: a command shares amux's own resource group: {error}");
            });
        }
        if let (Some(key), Some(mut stdin)) = (input, child.stdin.take()) {
            tokio::spawn(async move {
                // One that doesn't read it says why by itself.
                let _ = stdin.write_all(&written(&key)).await;
            });
        }
        let mut output = os::process::async_reader(output)?;
        let (ended, whole) = {
            let mut life = std::pin::pin!(async {
                let ended = tokio::select! {
                    ended = child.wait() => Ok(ended),
                    why = stopped => Err(why),
                };
                match tether {
                    // It asks all of them to finish, and then makes them.
                    Some(tether) => drop(tokio::join!(tether.release(), child.wait())),
                    None => {
                        let _ = tree.kill();
                        let _ = child.wait().await;
                    }
                }
                io::Result::Ok(match ended {
                    Ok(ended) => Ok(ended?),
                    Err(why) => Err(why),
                })
            });
            let mut taking = std::pin::pin!(async {
                let mut piece = vec![0; 64 * 1024];
                while let Ok(read @ 1..) = output.read(&mut piece).await {
                    kept.take(&piece[..read]);
                }
            });
            tokio::select! {
                ended = &mut life => (ended, timeout(LAST_WORDS, &mut taking).await.is_ok()),
                () = &mut taking => (life.await, true),
            }
        };
        let ended = ended?;
        kept.end(!whole || ended.is_err());
        Ok((ended, kept))
    }
}

/// A key as a file or an input has it. The last line break of several lines
/// was left out as it was saved, and programs that read a private key won't
/// do without.
fn written(key: &Key) -> zeroize::Zeroizing<Vec<u8>> {
    let mut text = Vec::with_capacity(key.text().len() + 1);
    text.extend_from_slice(key.text().as_bytes());
    if text.contains(&b'\n') {
        text.push(b'\n');
    }
    text.into()
}

/// Where keys given as files are, each for as long as its command runs.
pub(crate) struct KeyFiles(PathBuf);

/// One of them, gone when this is dropped.
struct KeyFile(PathBuf);

impl KeyFiles {
    /// Those of the agent in `dir`, where what an earlier process that was cut
    /// off had left is gone.
    pub fn new(dir: &Path) -> Self {
        let folder = dir.join(crate::PRIVATE).join("keys");
        if let Err(error) = std::fs::remove_dir_all(&folder)
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!("amux agent: removing {}: {error}", folder.display());
        }
        Self(folder)
    }

    fn put(&self, key: &Key) -> io::Result<KeyFile> {
        os::fs::create_private_dir(&self.0)?;
        let file = KeyFile(self.0.join(uuid::Uuid::new_v4().to_string()));
        let mut opened = os::fs::create_private(&file.0, os::fs::Create::New)?;
        io::Write::write_all(&mut opened, &written(key))?;
        Ok(file)
    }
}

impl Drop for KeyFile {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.0) {
            eprintln!("amux agent: removing {}: {error}", self.0.display());
        }
    }
}

/// What a command printed, with the keys hidden.
struct Kept {
    /// None once it has ended.
    hiding: Option<Hiding>,
    /// Its beginning, up to [`MOST`].
    first: Vec<u8>,
    /// Its end, at least [`SHOWN`] of it.
    last: Vec<u8>,
    all: usize,
}

impl Kept {
    fn new(keys: Vec<Key>) -> Self {
        Self {
            hiding: Some(Hiding::new(Hidden::new(keys))),
            first: Vec::new(),
            last: Vec::new(),
            all: 0,
        }
    }

    fn take(&mut self, piece: &[u8]) {
        if let Some(hiding) = &mut self.hiding {
            let shown = hiding.next(piece);
            self.keep(&shown);
        }
    }

    fn end(&mut self, cut: bool) {
        if let Some(hiding) = self.hiding.take() {
            self.keep(&hiding.end(cut));
        }
    }

    fn keep(&mut self, shown: &[u8]) {
        self.all += shown.len();
        let room = MOST - self.first.len();
        self.first
            .extend_from_slice(&shown[..shown.len().min(room)]);
        self.last.extend_from_slice(shown);
        if self.last.len() > SHOWN * 2 {
            self.last.drain(..self.last.len() - SHOWN);
        }
    }

    async fn told(self, dir: &Path) -> String {
        if self.all == 0 {
            return "It printed nothing.".to_owned();
        }
        if self.all <= SHOWN {
            return String::from_utf8_lossy(&self.last).into_owned();
        }
        let size = self.first.len().div_ceil(1024);
        let what = match self.all > self.first.len() {
            true => format!("The first {size} KB of it, which is all amux keeps,"),
            false => format!("All {size} KB of it"),
        };
        let kept = match in_a_file(&self.first, dir).await {
            Ok(path) => format!("{what} are in {path}"),
            Err(error) => format!("Keeping it in a file failed: {error}"),
        };
        let last = &self.last[self.last.len() - SHOWN..];
        // From the start of a line, where there is one.
        let from = last.iter().position(|byte| *byte == b'\n');
        let last = String::from_utf8_lossy(&last[from.map_or(0, |at| at + 1)..]);
        format!("[This is the end of what it printed. {kept}.]\n\n{last}")
    }
}

#[cfg(all(test, unix))] // Unix only by nature: lines for sh, and a signal that asks it to finish
mod tests {
    use std::future::pending;

    use super::*;

    const KEY: &str = "planted-51c0-key";
    const SOON: Duration = Duration::from_secs(20);

    struct Place {
        dir: tempfile::TempDir,
        files: KeyFiles,
    }

    fn place() -> Place {
        let dir = tempfile::tempdir().unwrap();
        os::fs::create_private_dir(&dir.path().join(crate::PRIVATE)).unwrap();
        let files = KeyFiles::new(dir.path());
        Place { dir, files }
    }

    impl Place {
        async fn runs(
            &self,
            line: &str,
            keys: Vec<(Give, Key)>,
            stopped: impl Future<Output = EndWhy>,
        ) -> Ran {
            let command = Command {
                program: "/bin/sh".into(),
                arguments: vec!["-c".into(), line.into()],
                folder: self.dir.path().to_owned(),
                vars: BTreeMap::from([("REGION".to_owned(), "lhr".to_owned())]),
                keys,
            };
            let mut spec = AgentSpec::default();
            let place = ("PLACE".to_owned(), "its agent's".to_owned());
            spec.provider_env.extend([place]);
            let ran = command.run(&spec, self.dir.path(), &self.files, stopped);
            timeout(SOON, ran).await.expect("it ends")
        }

        fn keys_left(&self) -> usize {
            std::fs::read_dir(&self.files.0).unwrap().count()
        }
    }

    fn key(text: &str) -> Key {
        Key::new(text.as_bytes()).unwrap()
    }

    #[tokio::test]
    async fn a_program_gets_its_keys_and_its_agent_none_of_them() {
        let place = place();
        let private = "-----BEGIN KEY-----\nplanted-lines\n-----END KEY-----\n";
        let keys = vec![
            (Give::Variable("TOKEN".into()), key(KEY)),
            (Give::File("KEY_FILE".into()), key(private)),
            (Give::Input, key("planted-typed")),
        ];
        // `seen` is what the program had, for the test to look at.
        let line = "{ ls -l \"$KEY_FILE\" | cut -c1-10; \
                    cat \"$KEY_FILE\"; cat; echo; echo \"$TOKEN\"; } > seen; \
                    cat seen; echo \"$REGION, $PLACE\" >&2; pwd; exit 3";
        let ran = place.runs(line, keys, pending()).await;
        assert_eq!(ran.stopped, None);
        let folder = place.dir.path().canonicalize().unwrap();
        let end = format!(
            "-rw-------\n••••\n••••\n••••\nlhr, its agent's\n{}\n",
            folder.display()
        );
        assert!(
            ran.text.starts_with("It ended with exit code 3"),
            "{}",
            ran.text
        );
        assert!(ran.text.ends_with(&end), "{}", ran.text);
        let seen = std::fs::read_to_string(place.dir.path().join("seen")).unwrap();
        let end = format!("-rw-------\n{private}planted-typed\n{KEY}\n");
        assert!(seen.ends_with(&end), "{seen}");
        assert_eq!(place.keys_left(), 0, "a key's file stays");
    }

    #[tokio::test]
    async fn stopping_one_ends_all_it_started() {
        let place = place();
        let up = place.dir.path().join("up");
        let is_up = async {
            while !up.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            EndWhy::Person
        };
        let line = "(trap 'echo told; exit' TERM; echo one; sleep 60 & touch up; wait)";
        let ran = place.runs(line, Vec::new(), is_up).await;
        assert_eq!(ran.stopped, Some(EndWhy::Person));
        assert!(
            ran.text.starts_with("Your person stopped it"),
            "{}",
            ran.text
        );
        assert!(ran.text.ends_with("one\ntold\n"), "{}", ran.text);
    }

    /// What it leaves behind has the key, and holds up nothing.
    #[tokio::test]
    async fn what_a_command_leaves_running_ends_with_it() {
        let place = place();
        let line = "sleep 60 & echo $! > left; echo done";
        let ran = place.runs(line, Vec::new(), pending()).await;
        assert!(ran.text.ends_with("\n\ndone\n"), "{}", ran.text);
        let left = std::fs::read_to_string(place.dir.path().join("left")).unwrap();
        let left = os::process::ProcessRef::open(left.trim().parse().unwrap());
        assert!(!left.is_ok_and(|left| left.alive()));
    }

    #[tokio::test]
    async fn the_end_of_a_long_output_is_told_and_all_of_it_kept_with_no_key() {
        let place = place();
        let keys = vec![(Give::Variable("TOKEN".into()), key(KEY))];
        let line = "echo \"first $TOKEN\"; i=0; while [ $i -lt 4000 ]; do i=$((i+1)); \
                    echo \"line $i of $TOKEN\"; done";
        let ran = place.runs(line, keys, pending()).await;
        assert!(ran.text.ends_with("\nline 4000 of ••••\n"));
        assert!(ran.text.len() < SHOWN + 1024, "{}", ran.text.len());
        let (_, path) = ran.text.split_once("are in ").unwrap();
        let (path, _) = path.split_once(".]").unwrap();
        let kept = std::fs::read_to_string(path).unwrap();
        assert!(kept.starts_with("first ••••\nline 1 of ••••\n"));
        assert_eq!(kept.lines().count(), 4001);
        assert!(!kept.contains("planted"));
    }

    #[tokio::test]
    async fn one_that_cannot_start_says_why() {
        let place = place();
        let command = Command {
            program: place.dir.path().join("none"),
            arguments: Vec::new(),
            folder: place.dir.path().to_owned(),
            vars: BTreeMap::new(),
            keys: Vec::new(),
        };
        let spec = AgentSpec::default();
        let ran = command.run(&spec, place.dir.path(), &place.files, pending());
        let ran = ran.await;
        assert!(ran.text.starts_with("It was not started: "), "{}", ran.text);
    }

    #[test]
    fn a_key_left_by_a_run_that_was_cut_off_goes_at_the_next() {
        let place = place();
        let left = place.files.put(&key(KEY)).unwrap();
        assert!(left.0.exists());
        KeyFiles::new(place.dir.path());
        assert!(!left.0.exists());
    }
}
