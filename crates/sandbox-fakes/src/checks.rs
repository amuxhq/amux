//! What every provider has to do for a sandbox, checked once for all of
//! them: the pretend one, an adapter before a stub, and the real ones.
//!
//! One walk through the lives of three machines, because a real machine costs
//! money and minutes. What it finds wrong it writes down and goes on, unless
//! nothing after it could mean anything.

use std::fmt;
use std::future::Future;
use std::time::{Duration, Instant};

use sandbox_core::provider::{
    CopyName, CopyRef, From, Machine, MachineName, MachineRef, Power, ProviderError, RunOutput,
    SavedCopy,
};
use sandbox_providers::SandboxProvider;

/// How the checks are made on one provider.
#[derive(Clone, Debug)]
pub struct Bench {
    /// What the machines are named with, after `amux-`: a test's own.
    pub mark: String,
    /// How long anything may take, and how long between looks.
    pub patience: Duration,
    pub look: Duration,
    /// The machines are Linux with a root of their own, not folders on
    /// somebody's computer.
    pub real: bool,
}

/// What came of each check, in the order they were made.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub checks: Vec<(&'static str, Result<(), String>)>,
}

impl Found {
    pub fn wrong(&self) -> usize {
        self.checks
            .iter()
            .filter(|(_, found)| found.is_err())
            .count()
    }
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (check, found) in &self.checks {
            match found {
                Ok(()) => writeln!(f, "ok     {check}")?,
                Err(why) => writeln!(f, "WRONG  {check}: {why}")?,
            }
        }
        write!(f, "{} checks, {} wrong", self.checks.len(), self.wrong())
    }
}

/// Nothing after this could mean anything.
struct Over;

struct Walk<'a> {
    provider: &'a dyn SandboxProvider,
    bench: &'a Bench,
    found: Found,
    from: Instant,
}

/// Makes every check, and deletes what it made whatever comes of them.
pub async fn check(provider: &dyn SandboxProvider, bench: &Bench) -> Found {
    let mut walk = Walk {
        provider,
        bench,
        found: Found::default(),
        from: Instant::now(),
    };
    let _ = walk.walk().await;
    walk.clear().await;
    walk.found
}

/// What a key the provider does not know has to be told.
pub async fn check_refused(provider: &dyn SandboxProvider) -> Found {
    let sign_in = |error: Option<ProviderError>| match error {
        Some(ProviderError::SignIn { said }) if !said.trim().is_empty() => Ok(()),
        other => Err(format!("{other:?}")),
    };
    let checks = vec![
        (
            "a key it does not know is a sign-in to make again, in its words",
            sign_in(provider.check().await.err()),
        ),
        ("and lists nothing", sign_in(provider.list().await.err())),
    ];
    Found { checks }
}

fn same<T: PartialEq + fmt::Debug>(found: &T, wanted: &T) -> Result<(), String> {
    match found == wanted {
        true => Ok(()),
        false => Err(format!("{found:?}, not {wanted:?}")),
    }
}

fn is(so: bool, otherwise: impl FnOnce() -> String) -> Result<(), String> {
    match so {
        true => Ok(()),
        false => Err(otherwise()),
    }
}

fn text(ran: &RunOutput) -> String {
    String::from_utf8_lossy(&ran.stdout).trim().to_owned()
}

/// Leaves something running for a quarter of an hour, and says which process.
/// It names the machine, by which the pretend provider knows it.
const LEFT_RUNNING: &str = "nohup sh -c 'i=0; while [ $i -lt 900 ]; do sleep 1; i=$((i+1)); done' \
    \"${PRETEND_MACHINE:-left}\" >/dev/null 2>&1 </dev/null & echo $!";
/// Where the checks keep a file on a machine.
const HERE: &str = "${PRETEND_MACHINE:-/root}";
/// What the machines are said to be for.
const REPOSITORY: &str = "github.com/acme/shop";
const ANOTHER: &str = "github.com/acme/stall";

impl Walk<'_> {
    fn say(&mut self, check: &'static str, found: Result<(), String>) -> Result<(), Over> {
        let ok = found.is_ok();
        if self.bench.real {
            println!("{:>4}s {check}", self.from.elapsed().as_secs());
        }
        self.found.checks.push((check, found));
        ok.then_some(()).ok_or(Over)
    }

    /// Asks again for as long as the provider says to, as a device does.
    async fn patient<T, F: Future<Output = Result<T, ProviderError>>>(
        &self,
        ask: impl Fn() -> F,
    ) -> Result<T, ProviderError> {
        let until = Instant::now() + self.bench.patience;
        loop {
            let (wait, said) = match ask().await {
                Err(ProviderError::Busy {
                    retry_after, said, ..
                }) if Instant::now() < until => (retry_after.unwrap_or(self.bench.look), said),
                Err(ProviderError::StartsUsed { retry_after, said }) if Instant::now() < until => {
                    (retry_after, said)
                }
                other => return other,
            };
            if self.bench.real {
                println!("{:>4}s   waits: {said}", self.from.elapsed().as_secs());
            }
            tokio::time::sleep(wait.min(Duration::from_secs(60))).await;
        }
    }

    /// A machine only just made may be missing from a listing or two.
    async fn find(&self, name: &MachineName) -> Result<Option<Machine>, String> {
        for _ in 0..2 {
            let found = self.find_now(name).await?;
            if found.is_some() {
                return Ok(found);
            }
            tokio::time::sleep(self.bench.look).await;
        }
        self.find_now(name).await
    }

    async fn find_now(&self, name: &MachineName) -> Result<Option<Machine>, String> {
        let listing = self.patient(|| self.provider.list()).await;
        let listing = listing.map_err(|error| error.to_string())?;
        let mut named = listing
            .machines
            .into_iter()
            .filter(|machine| machine.name == *name);
        let found = named.next();
        match named.next() {
            Some(_) => Err("two machines have the name".into()),
            None => Ok(found),
        }
    }

    /// Waits until the machine is `wanted`, having been nothing on its way
    /// there but what is in `through`.
    async fn comes_to(
        &self,
        name: &MachineName,
        through: &[Power],
        wanted: Power,
    ) -> Result<(), String> {
        let until = Instant::now() + self.bench.patience;
        loop {
            let power = self.find(name).await?.map(|machine| machine.power);
            match power {
                Some(power) if power == wanted => return Ok(()),
                Some(power) if through.contains(&power) && Instant::now() < until => {}
                other => return Err(format!("it was {other:?}")),
            }
            tokio::time::sleep(self.bench.look).await;
        }
    }

    async fn run(&self, id: &MachineRef, script: &str, input: &[u8]) -> Result<RunOutput, String> {
        self.patient(|| self.provider.run(id, script, input))
            .await
            .map_err(|error| error.to_string())
    }

    /// Runs `script`, and answers what it printed.
    async fn says(&self, id: &MachineRef, script: &str) -> Result<String, String> {
        let ran = self.run(id, script, b"").await?;
        match ran.exit_code {
            0 => Ok(text(&ran)),
            code => Err(format!("{code}: {}", String::from_utf8_lossy(&ran.stderr))),
        }
    }

    fn name(&self, sandbox: u8) -> MachineName {
        MachineName::new(&self.bench.mark, &[sandbox; 16], u32::from(sandbox))
    }

    async fn walk(&mut self) -> Result<(), Over> {
        let facts = self.provider.facts();
        let account = self.provider.check().await;
        let label = account.map(|account| account.label);
        self.say(
            "a good key says whose account it opens",
            match label {
                // A device is no account: its person has a name for it.
                Ok(label) if !label.is_empty() || facts.links_with.is_some() => Ok(()),
                other => Err(format!("{other:?}")),
            },
        )?;
        let sorted = facts
            .sizes
            .is_sorted_by_key(|size| (size.memory_gb, size.cpus));
        let _ = self.say(
            "its sizes go up, and the usual one is among them",
            is(sorted && facts.sizes.contains(&facts.default_size), || {
                format!("{:?} in {:?}", facts.default_size, facts.sizes)
            }),
        );
        let first = self.name(1);
        let absent = self.find(&first).await;
        self.say(
            "nothing is listed before it is made",
            same(&absent, &Ok(None)),
        )?;

        let id = self.made(&first).await?;
        self.runs(&id).await;
        self.stays_up(&first, &id).await;
        self.sleeps(&first, &id).await?;
        self.changes_size(&first, &id).await;
        self.copies(&first, &id).await?;
        Ok(())
    }

    /// Asked for once, twice, and as something else.
    async fn made(&mut self, name: &MachineName) -> Result<MachineRef, Over> {
        let (provider, size) = (self.provider, self.provider.facts().default_size);
        let create = || provider.create(name, &From::Base, size, REPOSITORY);
        let made = self.patient(create).await;
        self.say(
            "a machine is made under the name asked for",
            match &made {
                Ok(machine) => same(&machine.name, name),
                Err(error) => Err(error.to_string()),
            },
        )?;
        let id = made.map_err(|_| Over)?.id;
        let again = self.patient(create).await;
        let _ = self.say(
            "asked again the same, it answers the same machine",
            match again {
                Ok(machine) => same(&machine.id, &id),
                Err(error) => Err(error.to_string()),
            },
        );
        let other = self
            .provider
            .facts()
            .sizes
            .into_iter()
            .find(|other| *other != size);
        if let Some(other) = other {
            let _ = provider.create(name, &From::Base, other, REPOSITORY).await;
        }
        let found = self.find(name).await;
        self.say(
            "asked again for another size, there is still one of the name",
            match found {
                Ok(Some(machine)) => same(&machine.id, &id),
                other => Err(format!("{other:?}")),
            },
        )?;
        let up = self
            .comes_to(name, &[Power::Starting], Power::Running)
            .await;
        self.say("it starts, and is said to run only once it does", up)?;
        let says = self.is_for(name, REPOSITORY).await;
        let _ = self.say("it says which repository it is for", says);
        Ok(id)
    }

    /// Whoever lists it and knows nothing of it is told so.
    async fn is_for(&self, name: &MachineName, repository: &str) -> Result<(), String> {
        let found = self.find(name).await?.map(|machine| machine.repository);
        same(&found.as_deref(), &Some(repository))
    }

    async fn runs(&mut self, id: &MachineRef) {
        let ran = self
            .run(id, "printf 'a\\0b'; printf c >&2; exit 7", b"")
            .await;
        let wanted = RunOutput {
            exit_code: 7,
            stdout: b"a\0b".to_vec(),
            stderr: b"c".to_vec(),
        };
        let _ = self.say(
            "a script that fails answers its code and both outputs, whole",
            same(&ran, &Ok(wanted)),
        );
        let odd = "printf '%s' \"it's \\\"ok\\\" \\$HOME ✓\"\nprintf '\\n%s' two";
        let said = self.says(id, odd).await;
        let _ = self.say(
            "a script's quotes, dollars and lines arrive as written",
            same(&said, &Ok("it's \"ok\" $HOME ✓\ntwo".to_owned())),
        );
        let nothing = self.says(id, "wc -c | tr -d ' '").await;
        let _ = self.say(
            "no input is an input that ends",
            same(&nothing, &Ok("0".into())),
        );
        // Every byte there is, and more than one packet or pipe holds.
        let input: Vec<u8> = (0..3 << 20).map(|at: u32| (at ^ (at >> 9)) as u8).collect();
        let sum = self.run(id, "cksum", &input).await.map(|ran| text(&ran));
        let wanted = format!("{} {}", cksum(&input), input.len());
        let _ = self.say(
            "three megabytes of input arrive whole",
            same(&sum, &Ok(wanted)),
        );
        // Its own command line would hold what it looks for, so it looks for
        // what it reads.
        let look = format!(
            "umask 077; cat > \"{HERE}/s\"; ps -eo args > \"{HERE}/p\"; \
             ! grep -qF -f \"{HERE}/s\" \"{HERE}/p\"; code=$?; rm \"{HERE}/s\" \"{HERE}/p\"; exit $code"
        );
        let hidden = self.run(id, &look, b"not-for-others-7f3a").await;
        let _ = self.say(
            "what a script reads is in no command line",
            match hidden {
                Ok(ran) => same(&ran.exit_code, &0),
                Err(error) => Err(error),
            },
        );
        if self.bench.real {
            let who = self.says(id, "id -u").await;
            let _ = self.say("it runs as root", same(&who, &Ok("0".into())));
            let slow = self.says(id, "sleep 75; echo done").await;
            let _ = self.say(
                "one that takes over a minute is waited for",
                same(&slow, &Ok("done".into())),
            );
            let has = self
                .says(
                    id,
                    "command -v git curl systemctl docker >/dev/null && echo all",
                )
                .await;
            let _ = self.say(
                "it has Git, curl, systemd and Docker",
                same(&has, &Ok("all".into())),
            );
            let out = self
                .says(
                    id,
                    "curl -fsS -o /dev/null -w '%{http_code}' https://github.com",
                )
                .await;
            let _ = self.say("it reaches the internet", same(&out, &Ok("200".into())));
        }
    }

    async fn stays_up(&mut self, name: &MachineName, id: &MachineRef) {
        let facts = self.provider.facts();
        let provider = self.provider;
        let before = self.boot(id).await;
        let started = self
            .patient(|| provider.start(id, facts.default_size))
            .await;
        let after = self.boot(id).await;
        let _ = self.say(
            "starting one that runs is no error and leaves it as it is",
            match started {
                Ok(()) => same(&after, &before),
                Err(error) => Err(error.to_string()),
            },
        );
        if let Some(command) = &facts.stays_awake {
            let ran = self.run(id, command, b"").await.map(|ran| ran.exit_code);
            let _ = self.say("its command to stay awake works inside", same(&ran, &Ok(0)));
        }
        if let Some(ahead) = facts.deadline {
            let moved = self.patient(|| provider.set_deadline(id, ahead)).await;
            let still = self.comes_to(name, &[], Power::Running).await;
            let _ = self.say(
                "the time it is stopped at can be moved",
                moved.map_err(|error| error.to_string()).and(still),
            );
        }
    }

    /// What tells one boot from the next: the kernel's own id, or the pretend
    /// machine's.
    async fn boot(&self, id: &MachineRef) -> Result<String, String> {
        // A pretend machine says which it is on itself: on Linux it would
        // otherwise be the one of the computer that runs this.
        let ask = "[ -n \"${AMUX_TEST_BOOT_ID:-}\" ] && echo \"$AMUX_TEST_BOOT_ID\" || \
                   cat /proc/sys/kernel/random/boot_id";
        self.says(id, ask).await
    }

    async fn sleeps(&mut self, name: &MachineName, id: &MachineRef) -> Result<(), Over> {
        let facts = self.provider.facts();
        let (provider, size) = (self.provider, facts.default_size);
        let down = [Power::Running, Power::Stopping];
        let before = self.boot(id).await;
        let runs = self.says(id, LEFT_RUNNING).await;
        // Written last thing, and not synced: a stop is no power cut.
        let kept = self.says(id, &format!("echo kept > \"{HERE}/kept\"")).await;
        let stopped = self.patient(|| provider.stop(id)).await;
        let stopped = kept
            .map(drop)
            .and(stopped.map_err(|error| error.to_string()));
        self.say("it can be stopped", stopped)?;
        let asleep = self.comes_to(name, &down, Power::Asleep).await;
        self.say("and comes to be asleep", asleep)?;
        let again = provider.stop(id).await;
        let _ = self.say(
            "stopping one that sleeps is no error",
            again.map_err(|error| error.to_string()),
        );
        let (one, two) = tokio::join!(
            self.patient(|| provider.start(id, size)),
            self.patient(|| provider.start(id, size)),
        );
        let up = self
            .comes_to(name, &[Power::Asleep, Power::Starting], Power::Running)
            .await;
        self.say(
            "two devices that start it at once start it",
            one.and(two).map_err(|error| error.to_string()).and(up),
        )?;
        let kept = self.says(id, &format!("cat \"{HERE}/kept\"")).await;
        self.say("its disk is as it was", same(&kept, &Ok("kept".into())))?;
        let after = self.boot(id).await;
        let forgets = facts
            .memory
            .is_some_and(|memory| memory < Duration::from_secs(120));
        let _ = self.say(
            "its memory is kept for as long as the provider says",
            is(before == after || forgets, || {
                format!("{before:?}, then {after:?}")
            }),
        );
        let still = match &runs {
            Ok(pid) => {
                let ask = format!("kill -0 {pid} 2>/dev/null && echo runs || echo gone");
                self.says(id, &ask).await
            }
            Err(error) => Err(error.clone()),
        };
        let wanted = if before == after { "runs" } else { "gone" };
        let _ = self.say(
            "what ran goes on on the same boot, and is gone on another",
            same(&still, &Ok(wanted.into())),
        );

        if let Some(command) = &facts.sleeps_itself {
            // It may be gone before it answers.
            let _ = provider.run(id, command, b"").await;
            let asleep = self.comes_to(name, &down, Power::Asleep).await;
            self.say("its own command puts it to sleep", asleep)?;
            let started = self.patient(|| provider.start(id, size)).await;
            let up = self
                .comes_to(name, &[Power::Asleep, Power::Starting], Power::Running)
                .await;
            self.say(
                "from which it is started as from any other",
                started.map_err(|error| error.to_string()).and(up),
            )?;
        }

        let _ = self
            .says(id, &format!("echo later > \"{HERE}/kept\""))
            .await;
        let stopped = self.patient(|| provider.stop(id)).await;
        let started = self.patient(|| provider.start(id, size)).await;
        let any = [
            Power::Running,
            Power::Stopping,
            Power::Asleep,
            Power::Starting,
        ];
        // A start in the middle of a stop may be heard and then forgotten:
        // it is asked for again where it is found asleep.
        let mut up = Err("it never settled".to_owned());
        let until = Instant::now() + self.bench.patience;
        let mut runs = 0;
        while Instant::now() < until {
            match self.find(name).await {
                Ok(Some(machine)) if machine.power == Power::Running => runs += 1,
                Ok(Some(machine)) if machine.power == Power::Asleep => {
                    runs = 0;
                    let _ = provider.start(id, size).await;
                }
                Ok(Some(machine)) if any.contains(&machine.power) => runs = 0,
                other => {
                    up = Err(format!("{other:?}"));
                    break;
                }
            }
            if runs == 3 {
                up = Ok(());
                break;
            }
            tokio::time::sleep(self.bench.look).await;
        }
        let asked = stopped.and(started).map_err(|error| error.to_string());
        self.say("started as it stops, it comes to run", asked.and(up))?;
        let kept = self.says(id, &format!("cat \"{HERE}/kept\"")).await;
        self.say("with its disk as it was", same(&kept, &Ok("later".into())))
    }

    async fn changes_size(&mut self, name: &MachineName, id: &MachineRef) {
        let facts = self.provider.facts();
        let usual = facts
            .sizes
            .iter()
            .position(|size| *size == facts.default_size);
        let (true, Some(usual)) = (facts.resizes, usual) else {
            return;
        };
        let provider = self.provider;
        let stopped = self.patient(|| provider.stop(id)).await;
        let down = [Power::Running, Power::Stopping];
        let asleep = self.comes_to(name, &down, Power::Asleep).await;
        let mut other = facts.sizes.get(usual + 1).copied();
        let mut started = match other {
            Some(bigger) => self.patient(|| provider.start(id, bigger)).await,
            None => Err(ProviderError::Refused {
                said: "there is none bigger".into(),
                plan: None,
            }),
        };
        // The provider or the plan may have no bigger one; then it has a
        // smaller.
        if let (Err(ProviderError::Refused { .. }), true) = (&started, usual > 0) {
            let smaller = facts.sizes[usual - 1];
            other = Some(smaller);
            started = self.patient(|| provider.start(id, smaller)).await;
        }
        let up = self
            .comes_to(name, &[Power::Asleep, Power::Starting], Power::Running)
            .await;
        let done = stopped.and(started).map_err(|error| error.to_string());
        let done = done.and(asleep).and(up);
        let has = match (self.bench.real, other) {
            // A person's own computer gives fewer processors where it has
            // fewer, and its sizes differ in memory alone.
            (true, Some(other)) => self
                .says(
                    id,
                    "echo $(nproc) $(awk '/MemTotal/ {print $2}' /proc/meminfo)",
                )
                .await
                .and_then(|said| {
                    let mut numbers = said.split(' ').filter_map(|word| word.parse().ok());
                    let (cpus, kib) = (numbers.next(), numbers.next());
                    let most = u64::from(other.memory_gb) << 20;
                    let right = cpus.is_some_and(|cpus: u64| cpus <= other.cpus.into())
                        && kib.is_some_and(|kib| kib <= most && kib > most / 4 * 3);
                    is(right, || format!("{said}, not {other:?}"))
                }),
            _ => Ok(()),
        };
        let _ = self.say("it is started at another size", done.and(has));
    }

    async fn copies(&mut self, name: &MachineName, id: &MachineRef) -> Result<(), Over> {
        let (provider, size) = (self.provider, self.provider.facts().default_size);
        let none = From::Copy(CopyRef("amux-test-no-such-copy".into()));
        let from_none = provider
            .create(&self.name(3), &none, size, REPOSITORY)
            .await;
        let _ = self.say(
            "one from a copy that is not there is not made",
            match from_none {
                Err(ProviderError::Gone) => Ok(()),
                other => Err(format!("{other:?}")),
            },
        );
        let copy = CopyName(format!("amux-{}-copy", self.bench.mark));
        let saved = self.patient(|| provider.save_copy(id, &copy)).await;
        self.say(
            "its disk is saved as a copy under the name asked for",
            match &saved {
                Ok(saved) => same(&saved.name, &copy),
                Err(error) => Err(error.to_string()),
            },
        )?;
        let saved = saved.map_err(|_| Over)?;
        let listed = self.patient(|| provider.list()).await;
        let is_saved = |copy: &SavedCopy| (&copy.id, &copy.name) == (&saved.id, &saved.name);
        let _ = self.say(
            "the copy is listed as one, and not as a machine",
            match listed {
                Ok(listing) => is(
                    listing.copies.iter().any(is_saved)
                        && !listing
                            .machines
                            .iter()
                            .any(|machine| machine.name.0 == copy.0),
                    || format!("{listing:?}"),
                ),
                Err(error) => Err(error.to_string()),
            },
        );
        let deleted = self.patient(|| provider.delete(id)).await;
        let listed = self.patient(|| provider.list()).await;
        let _ = self.say(
            "deleting the machine it was saved from leaves the copy",
            match deleted.and(listed) {
                Ok(listing) => is(listing.copies.iter().any(is_saved), || {
                    format!("{listing:?}")
                }),
                Err(error) => Err(error.to_string()),
            },
        );
        let second = self.name(2);
        let from = From::Copy(saved.id.clone());
        let made = self
            .patient(|| provider.create(&second, &from, size, ANOTHER))
            .await;
        let up = self
            .comes_to(&second, &[Power::Starting], Power::Running)
            .await;
        self.say(
            "a machine is made from the copy",
            made.as_ref()
                .map(drop)
                .map_err(|error| error.to_string())
                .and(up),
        )?;
        let made = made.map_err(|_| Over)?.id;
        let says = self.is_for(&second, ANOTHER).await;
        let _ = self.say("it says its own repository, not the copy's", says);
        let kept = self.says(&made, &format!("cat \"{HERE}/kept\"")).await;
        let _ = self.say(
            "it has what was on the disk",
            same(&kept, &Ok("later".into())),
        );
        let _ = self.say(
            "and is a machine of its own",
            is(made != *id, || format!("{made:?} twice")),
        );
        let keeps = format!("echo further > \"{HERE}/further\"; sync");
        let kept = self.says(&made, &keeps).await.map(drop);
        let next = CopyName(format!("amux-{}-copy-2", self.bench.mark));
        let brought_on = self.patient(|| provider.save_copy(&made, &next)).await;
        self.say(
            "a machine that came from a copy is saved as another",
            match &brought_on {
                Ok(copy) => kept.and(same(&copy.name, &next)),
                Err(error) => Err(error.to_string()),
            },
        )?;
        let brought_on = brought_on.map_err(|_| Over)?;
        for check in [
            "a machine is deleted as it runs",
            "and deleted again is no error",
        ] {
            let deleted = self.patient(|| provider.delete(&made)).await;
            let _ = self.say(check, deleted.map_err(|error| error.to_string()));
        }
        let gone = self.goes(&second).await;
        self.say("it is listed no more", gone)?;
        let third = self.name(4);
        let from = From::Copy(brought_on.id.clone());
        let made = self
            .patient(|| provider.create(&third, &from, size, REPOSITORY))
            .await;
        let up = self
            .comes_to(&third, &[Power::Starting], Power::Running)
            .await;
        self.say(
            "a machine is made from the copy of a copy",
            made.as_ref()
                .map(drop)
                .map_err(|error| error.to_string())
                .and(up),
        )?;
        let made = made.map_err(|_| Over)?.id;
        let both = format!("cat \"{HERE}/kept\" \"{HERE}/further\"");
        let had = self.says(&made, &both).await;
        let wanted = Ok("later\nfurther".to_owned());
        let _ = self.say("it has what was on both", same(&had, &wanted));
        let stopped = self.patient(|| provider.stop(&made)).await;
        let asleep = self
            .comes_to(&third, &[Power::Running, Power::Stopping], Power::Asleep)
            .await;
        // It may be kept for as long as something that began as it is there.
        let deleted = provider.delete_copy(&saved.id).await;
        if self.bench.real {
            println!("        the first copy: {deleted:?}");
        }
        let _ = self.say(
            "as it sleeps the first copy is deleted, or kept until it is gone",
            match (stopped, deleted) {
                (Ok(()), Ok(()) | Err(ProviderError::Busy { .. })) => asleep,
                other => Err(format!("{other:?}")),
            },
        );
        let started = self.patient(|| provider.start(&made, size)).await;
        let up = self
            .comes_to(&third, &[Power::Asleep, Power::Starting], Power::Running)
            .await;
        let still = self.says(&made, &both).await;
        let _ = self.say(
            "and it wakes with its disk whole",
            started
                .map_err(|error| error.to_string())
                .and(up)
                .and(same(&still, &wanted)),
        );
        let deleted = self.patient(|| provider.delete(&made)).await;
        let gone = self.goes(&third).await;
        self.say(
            "it is deleted too",
            deleted.map_err(|error| error.to_string()).and(gone),
        )?;
        for check in [
            "copies nothing uses are deleted",
            "and deleted once more is no error",
        ] {
            let deleted = self.patient(|| provider.delete_copy(&brought_on.id)).await;
            let first = self.patient(|| provider.delete_copy(&saved.id)).await;
            let deleted = deleted.and(first);
            let _ = self.say(check, deleted.map_err(|error| error.to_string()));
        }
        let gone = |found: Result<(), ProviderError>| match found {
            Err(ProviderError::Gone) => Ok(()),
            other => Err(format!("{other:?}")),
        };
        let found = gone(provider.start(&made, size).await);
        let _ = self.say("starting one that is gone says so", found);
        let found = gone(provider.stop(&made).await);
        let _ = self.say("and so does stopping it", found);
        let found = gone(provider.run(&made, "true", b"").await.map(drop));
        let _ = self.say("and running something on it", found);
        // Where the copy is kept in the machine it went with that.
        let deleted = self.patient(|| provider.delete(id)).await;
        let left = self.goes(name).await;
        self.say(
            "the first is deleted too, asleep or not",
            deleted.map_err(|error| error.to_string()).and(left),
        )
    }

    async fn goes(&self, name: &MachineName) -> Result<(), String> {
        let until = Instant::now() + self.bench.patience;
        while let Some(machine) = self.find(name).await? {
            if Instant::now() > until {
                return Err(format!("{machine:?}"));
            }
            tokio::time::sleep(self.bench.look).await;
        }
        Ok(())
    }

    /// Deletes whatever has the bench's mark.
    async fn clear(&mut self) {
        let prefix = format!("amux-{}-", self.bench.mark);
        // What was made last is in every listing by then.
        tokio::time::sleep(self.bench.look * 2).await;
        let left = async {
            let listing = self.patient(|| self.provider.list()).await?;
            for copy in listing
                .copies
                .iter()
                .filter(|copy| copy.name.0.starts_with(&prefix))
            {
                self.patient(|| self.provider.delete_copy(&copy.id)).await?;
            }
            let machines = listing.machines.iter();
            let mut names = Vec::new();
            for machine in machines.filter(|machine| machine.name.0.starts_with(&prefix)) {
                self.patient(|| self.provider.delete(&machine.id)).await?;
                names.push(machine.name.clone());
            }
            Ok::<_, ProviderError>(names)
        };
        let left = left.await.map_err(|error| error.to_string());
        let mut found = left.as_ref().map(drop).map_err(Clone::clone);
        for name in left.unwrap_or_default() {
            found = found.and(self.goes(&name).await);
        }
        let _ = self.say("nothing of the checks' is left", found);
    }
}

/// POSIX `cksum`'s sum of `bytes`.
fn cksum(bytes: &[u8]) -> u32 {
    let step = |mut crc: u32, byte: u8| {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc >> 31 == 1 { 0x04c1_1db7 } else { 0 };
        }
        crc
    };
    let mut crc = bytes.iter().fold(0, |crc, byte| step(crc, *byte));
    let mut length = bytes.len();
    while length > 0 {
        crc = step(crc, length as u8);
        length >>= 8;
    }
    !crc
}

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod tests {
    use sandbox_core::provider::Facts;

    use super::*;
    use crate::folders::{Folders, Inside};
    use crate::rules::Traits;

    async fn walk(traits: Traits) -> Found {
        let traits = Traits {
            stopping: Duration::from_millis(300),
            starting: Duration::from_millis(200),
            ..traits
        };
        let dir = tempfile::tempdir().unwrap();
        let inside = Inside {
            amux: "/nowhere/amux".into(),
            programs: dir.path().join("bin"),
            environment: Vec::new(),
        };
        let provider = Folders::new(dir.path().join("p"), traits, inside).unwrap();
        let bench = Bench {
            mark: "test-0".into(),
            patience: Duration::from_secs(10),
            look: Duration::from_millis(50),
            real: false,
        };
        let found = check(&provider, &bench).await;
        println!("{found}");
        found
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_pretend_providers_do_what_a_provider_must() {
        let boat = crate::like_boat();
        let forgets = Traits {
            facts: Facts {
                memory: Some(Duration::ZERO),
                ..boat.facts.clone()
            },
            runs_early: true,
            ..crate::like_boat()
        };
        let (boat, forgets, e2b) = tokio::join!(walk(boat), walk(forgets), walk(crate::like_e2b()));
        for found in [boat, forgets, e2b] {
            assert_eq!(found.wrong(), 0, "{found}");
        }
    }
}
