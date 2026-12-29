//! The adapter for Fly Sprites before a stand-in for its HTTP API.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sandbox_core::provider::{
    CopyName, CopyRef, From, Machine, MachineName, MachineRef, Power, ProviderError, Size,
};
use sandbox_providers::{SandboxProvider, Sprites};
use serde_json::{Value, json};

use crate::folders::Folders;
use crate::rules::Traits;
use crate::serve::{Answered, Asked, serve};
use crate::stand_in::{self, settled, stopped};

const KEY: &str = "fm2_good";

/// What is kept of a Sprite beside the machine.
#[derive(Clone)]
struct Kept {
    id: String,
    labels: Value,
    size: Size,
    /// How long it stays up with nothing outside using it.
    unused: Duration,
    checkpoint: Option<(String, CopyRef)>,
}

struct StandIn {
    machines: Folders,
    /// By name, which is what a Sprite goes by.
    kept: Mutex<BTreeMap<String, Kept>>,
    /// What was written to files, until a command takes it.
    files: Mutex<BTreeMap<String, Vec<u8>>>,
}

type Said = Result<Answered, (u16, &'static str)>;

const GONE: (u16, &str) = (404, "not_found");

fn refused(error: ProviderError) -> (u16, &'static str) {
    match error {
        ProviderError::Gone => GONE,
        ProviderError::TooManyAwake { .. } => (429, "org_limit_exceeded"),
        other => panic!("{other:?}"),
    }
}

/// An answer with a line for each step.
fn steps(last: &Value) -> Answered {
    let body = format!("{}\n{last}\n", json!({"type": "sprite_status"}));
    Answered {
        status: 200,
        headers: Vec::new(),
        body: body.into_bytes(),
    }
}

fn size(config: &Value) -> Size {
    Size {
        cpus: config["max_cpus"].as_u64().unwrap() as u32,
        memory_gb: config["max_ram_gb"].as_f64().unwrap() as u32,
    }
}

impl StandIn {
    async fn answer(&self, asked: Asked) -> Answered {
        // Without it, it is another API.
        assert_eq!(asked.header("sprites-api-version"), Some("2026-12-01"));
        if asked.header("authorization") != Some(&format!("Bearer {KEY}")) {
            return Answered::json(401, &json!({"error": "authentication failed"}));
        }
        let path: Vec<&str> = asked.path.iter().map(String::as_str).collect();
        let body = asked.json();
        let said = match (asked.method.as_str(), path.as_slice()) {
            ("GET", ["sprites"]) => self.list(&asked.query).await,
            ("POST", ["sprites"]) => self.make(&body).await,
            ("GET", ["sprites", name]) => match self.told(name).await {
                Some(told) => Ok(Answered::json(200, &told)),
                None => Err(GONE),
            },
            ("PUT", ["sprites", name]) => self.change(name, &body).await,
            ("DELETE", ["sprites", name]) => self.delete(name).await,
            ("PUT", ["sprites", name, "fs", "write"]) => match self.kept(name) {
                Ok(_) => self.write(name, &asked).await,
                // The one refusal without a word of its own.
                Err(_) => {
                    return Answered::json(404, &json!({"error": "sprite not found"}));
                }
            },
            ("POST", ["sprites", name, verb]) => self.act(name, verb, &body).await,
            other => panic!("Sprites has no {other:?}"),
        };
        said.unwrap_or_else(|(status, code)| {
            let message = format!("Sprites says {code}");
            // It has two ways to write one.
            let body = match code {
                "not_found" | "already_exists" => json!({"error": message, "code": code}),
                _ => json!({"error": {"code": code, "message": message}}),
            };
            Answered::json(status, &body)
        })
    }

    fn kept(&self, name: &str) -> Result<Kept, (u16, &'static str)> {
        self.kept.lock().unwrap().get(name).cloned().ok_or(GONE)
    }

    fn change_kept(&self, name: &str, change: impl FnOnce(&mut Kept)) {
        change(self.kept.lock().unwrap().get_mut(name).unwrap());
    }

    async fn machine(&self, name: &str) -> Option<Machine> {
        settled(&self.machines, &self.kept(name).ok()?.id).await
    }

    async fn told(&self, name: &str) -> Option<Value> {
        let machine = self.machine(name).await?;
        let kept = self.kept(name).ok()?;
        let status = match machine.power {
            Power::Running => "running",
            // It says so of one that suspended itself, whose memory it has.
            Power::Asleep => "cold",
            other => panic!("{other:?}"),
        };
        Some(json!({
            "name": name, "status": status, "labels": kept.labels,
            "created_at": "2026-12-26T07:38:08.477280Z",
            "config": {"max_cpus": kept.size.cpus, "max_ram_gb": f64::from(kept.size.memory_gb)},
        }))
    }

    /// One on each page.
    async fn list(&self, query: &BTreeMap<String, String>) -> Said {
        let names: Vec<String> = self.kept.lock().unwrap().keys().cloned().collect();
        let mut told = Vec::new();
        for name in names
            .iter()
            .filter(|name| name.starts_with(&query["prefix"]))
        {
            told.extend(self.told(name).await);
        }
        let at: usize = query
            .get("continuation_token")
            .map_or(0, |at| at.parse().unwrap());
        let more = told.len() > at + 1;
        let page: Vec<Value> = told.into_iter().skip(at).take(1).collect();
        let next = more.then(|| (at + 1).to_string());
        Ok(Answered::json(
            200,
            &json!({
                "name": "ada", "sprites": page, "has_more": more,
                "next_continuation_token": next,
            }),
        ))
    }

    async fn make(&self, asked: &Value) -> Said {
        let name = asked["name"].as_str().unwrap();
        assert!(name.len() <= 64 && !name.contains("--"), "{name}");
        if self.kept(name).is_ok() {
            return Err((409, "already_exists"));
        }
        let config = &asked["config"];
        let unused = Duration::from_millis(config["idle_timeout_ms"].as_u64().unwrap_or(30_000));
        // It would sleep before the sandbox in it does, which then never
        // records that it ended cleanly.
        assert!(unused > Sprites::new("").facts().idle, "{unused:?}");
        let made = MachineName(name.to_owned());
        let made = self
            .machines
            .create(&made, &From::Base, size(config), "")
            .await;
        let id = made.map_err(refused)?.id;
        let _ = self.machines.set_deadline(&id, unused).await;
        let kept = Kept {
            id: id.0,
            labels: json!([]),
            size: size(config),
            unused,
            checkpoint: None,
        };
        self.kept.lock().unwrap().insert(name.to_owned(), kept);
        Ok(Answered::json(201, &self.told(name).await.unwrap()))
    }

    async fn change(&self, name: &str, asked: &Value) -> Said {
        self.kept(name)?;
        if asked["labels"].is_array() {
            self.change_kept(name, |kept| kept.labels = asked["labels"].clone());
        }
        if asked["config"].is_object() {
            self.change_kept(name, |kept| kept.size = size(&asked["config"]));
        }
        Ok(steps(&self.told(name).await.unwrap()))
    }

    async fn delete(&self, name: &str) -> Said {
        let id = MachineRef(self.kept(name)?.id);
        self.machines.delete(&id).await.map_err(refused)?;
        self.kept.lock().unwrap().remove(name);
        Ok(Answered {
            status: 204,
            headers: Vec::new(),
            body: Vec::new(),
        })
    }

    /// Using a Sprite from outside starts it.
    async fn used(&self, name: &str) -> Result<MachineRef, (u16, &'static str)> {
        let kept = self.kept(name)?;
        let id = MachineRef(kept.id);
        self.machines.start(&id, kept.size).await.map_err(refused)?;
        Ok(id)
    }

    async fn write(&self, name: &str, asked: &Asked) -> Said {
        self.used(name).await?;
        assert_eq!(asked.query["mode"], "0600");
        let file = asked.query["path"].clone();
        assert!(file.starts_with("/root/"), "{file}");
        self.files.lock().unwrap().insert(file, asked.body.to_vec());
        Ok(Answered::json(200, &json!({"size": asked.body.len()})))
    }

    async fn act(&self, name: &str, verb: &str, asked: &Value) -> Said {
        let kept = self.kept(name)?;
        match verb {
            "exec" => return self.run(name, asked).await,
            "keep-awake" => {
                let long = asked["duration_ms"].as_u64().unwrap();
                assert!(long <= 3_600_000, "an hour is the most it takes");
                let id = self.used(name).await?;
                let _ = self
                    .machines
                    .set_deadline(&id, Duration::from_millis(long))
                    .await;
                return Ok(Answered::json(200, &json!({"keep_awake_until_ms": 1})));
            }
            "start" => {
                let id = self.used(name).await?;
                let _ = self.machines.set_deadline(&id, kept.unused).await;
            }
            "suspend" => {
                // It lets go of the memory of one that sleeps already.
                let there = self.machine(name).await.ok_or(GONE)?;
                assert_eq!(there.power, Power::Running);
                stopped(&self.machines, &kept.id).await;
            }
            "stop" => {
                assert_eq!(asked["cold"], true);
                stopped(&self.machines, &kept.id).await;
            }
            "checkpoint" => {
                let id = asked["id"].as_str().unwrap();
                if kept.checkpoint.is_some_and(|(known, _)| known == id) {
                    return Err((409, "checkpoint_already_exists"));
                }
                let copy = CopyName(format!("amux-of-{name}"));
                let machine = MachineRef(kept.id);
                let saved = self.machines.save_copy(&machine, &copy).await.unwrap();
                self.change_kept(name, |kept| kept.checkpoint = Some((id.into(), saved.id)));
            }
            "fork" => {
                let to = asked["new_sprite_name"].as_str().unwrap();
                if self.kept(to).is_ok() {
                    return Err((409, "idempotency_conflict"));
                }
                let checkpoint = kept.checkpoint.clone();
                let checkpoint = checkpoint.filter(|(id, _)| asked["id"] == **id);
                let (_, copy) = checkpoint.ok_or((404, "checkpoint_not_found"))?;
                let made = MachineName(to.to_owned());
                let made = self
                    .machines
                    .create(&made, &From::Copy(copy), kept.size, "")
                    .await;
                let id = made.map_err(refused)?.id.0;
                // It is asleep, and has the labels of what it was made from.
                stopped(&self.machines, &id).await;
                let fork = Kept {
                    id,
                    checkpoint: None,
                    ..kept
                };
                self.kept.lock().unwrap().insert(to.to_owned(), fork);
            }
            other => panic!("Sprites has no {other}"),
        }
        Ok(steps(&json!({"type": "done"})))
    }

    async fn run(&self, name: &str, asked: &Value) -> Said {
        let id = self.used(name).await?;
        assert_eq!(
            (&asked["user"], &asked["env"]["HOME"]),
            (&json!("root"), &json!("/root"))
        );
        let argv: Vec<&str> = asked["argv"]
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| arg.as_str().unwrap())
            .collect();
        let ["/bin/sh", "-c", wrapper, "sh", script, file, ..] = argv.as_slice() else {
            panic!("{argv:?}");
        };
        let input = self.files.lock().unwrap().remove(*file).unwrap();
        // Its own command is no part of a folder's machine.
        let ran = if script.ends_with("sprite-env suspend") {
            stopped(&self.machines, &id.0).await;
            Default::default()
        } else if script.contains("sprite-env keep-awake --for") {
            Default::default()
        } else {
            // What makes a plain Ubuntu the machine it is to be has no place
            // on this one.
            let from = wrapper.rfind("exec < ").unwrap();
            assert_eq!(from > 0, argv.len() > 6);
            let ran = stand_in::with_input(&self.machines, &id, &wrapper[from..], script, &input);
            ran.await
        };
        Ok(steps(&json!({
            "type": "exec", "exit_status": ran.exit_code, "encoding": "base64",
            "stdout": STANDARD.encode(&ran.stdout), "stderr": STANDARD.encode(&ran.stderr),
        })))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn spritess_adapter_does_what_a_provider_must() {
    let dir = tempfile::tempdir().unwrap();
    let traits = Traits {
        facts: Sprites::new("").facts(),
        starting: Duration::ZERO,
        ..crate::like_boat()
    };
    let sprites = Arc::new(StandIn {
        machines: stand_in::machines(dir.path(), traits),
        kept: Mutex::default(),
        files: Mutex::default(),
    });
    let at = serve(move |asked| {
        let sprites = sprites.clone();
        async move { sprites.answer(asked).await }
    })
    .await;
    stand_in::holds(&Sprites::at(&at, KEY), &Sprites::at(&at, "fm2_other")).await;
}

/// As its docs have it.
#[tokio::test]
async fn a_sprites_token_that_ended_is_connected_again() {
    let at = serve(|_| async { Answered::json(401, &json!({"error": "token expired"})) }).await;
    stand_in::takes_an_ended_key_for_one(&Sprites::at(&at, KEY)).await;
}
