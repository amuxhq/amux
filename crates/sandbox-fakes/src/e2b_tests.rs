//! The adapter for E2B before a stand-in for its HTTP API and for its
//! program in each sandbox.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sandbox_core::provider::{
    CopyName, CopyRef, From, Machine, MachineName, MachineRef, Power, ProviderError, Size,
};
use sandbox_providers::{E2b, SandboxProvider};
use serde_json::{Value, json};

use crate::folders::Folders;
use crate::serve::{Answered, Asked, serve};
use crate::stand_in::{self, settled, stopped};

const KEY: &str = "e2b_good";
/// What a team is called, in the names of all it has.
const TEAM: &str = "adas-team-1a2b";
/// How long a template takes to build here.
const BUILDING: Duration = Duration::from_millis(200);

/// What E2B keeps of a sandbox beside the machine.
#[derive(Clone)]
struct Kept {
    metadata: Value,
    /// The template or snapshot it was made from, which stays while it does.
    from: String,
    /// The key it was asked for with, and what was asked.
    asked: (String, Value),
    /// How many listings it could have been in.
    listings: u32,
}

struct Template {
    size: Size,
    /// When its build was begun; none until what is in it is said.
    begun: Option<Instant>,
}

struct StandIn {
    machines: Folders,
    kept: Mutex<BTreeMap<String, Kept>>,
    templates: Mutex<BTreeMap<String, Template>>,
    snapshots: Mutex<BTreeMap<String, (CopyRef, Size)>>,
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// By the key they were asked with: each is answered again to that.
    refused: Mutex<BTreeMap<String, (u16, String)>>,
}

type Said = Result<Answered, (u16, String)>;

fn gone(what: &str) -> (u16, String) {
    (404, format!("{what} doesn't exist"))
}

fn refused(error: ProviderError) -> (u16, String) {
    match error {
        ProviderError::Gone => gone("it"),
        other => panic!("{other:?}"),
    }
}

fn nothing() -> Answered {
    Answered {
        status: 204,
        headers: Vec::new(),
        body: Vec::new(),
    }
}

/// One message of many: flags, its length, and what it says.
fn message(flags: u8, said: &Value) -> Vec<u8> {
    let said = said.to_string();
    let mut message = vec![flags];
    message.extend((said.len() as u32).to_be_bytes());
    message.extend(said.bytes());
    message
}

impl StandIn {
    async fn answer(&self, asked: Asked) -> Answered {
        let path: Vec<&str> = asked.path.iter().map(String::as_str).collect();
        let body = asked.json();
        let known = asked.header("x-api-key") == Some(KEY);
        let said = match (asked.method.as_str(), path.as_slice()) {
            ("POST", ["files"]) => self.write(&asked).await,
            ("POST", ["process.Process", "Start"]) => self.run(&asked).await,
            _ if !known => Err((401, "Invalid API key".into())),
            ("GET", ["v2", "templates", name]) => self.template(name),
            ("POST", ["v3", "templates"]) => self.make_template(&body),
            ("POST", ["v2", "templates", id, "builds", "b1"]) => self.build(id, &body),
            ("DELETE", ["templates", id]) => self.delete_snapshot(id).await,
            ("GET", ["snapshots"]) => {
                let snapshots = self.snapshots.lock().unwrap();
                let all = snapshots.keys().map(|id| snapshot(id)).collect();
                Ok(page(all, &asked.query))
            }
            ("GET", ["v2", "sandboxes"]) => self.list(&asked.query).await,
            ("POST", ["v2", "sandboxes"]) => {
                let key = asked.header("idempotency-key").unwrap();
                let before = self.refused.lock().unwrap().get(key).cloned();
                let said = match before {
                    Some(refused) => Err(refused),
                    None => self.make(key, &body).await,
                };
                if let Err(refused) = &said {
                    let mut all = self.refused.lock().unwrap();
                    all.insert(key.to_owned(), refused.clone());
                }
                said
            }
            ("GET", ["sandboxes", id]) => match self.told(id).await {
                Some(told) => Ok(Answered::json(200, &told)),
                None => Err(gone(id)),
            },
            ("DELETE", ["sandboxes", id]) => self.delete(id).await,
            ("POST", ["sandboxes", id, verb] | ["v2", "sandboxes", id, verb]) => {
                self.act(id, verb, &body).await
            }
            other => panic!("E2B has no {other:?}"),
        };
        said.unwrap_or_else(|(status, said)| {
            let mut body = json!({"code": status, "message": said});
            if said.starts_with("Idempotency-Key") {
                body["error_code"] = json!("idempotency_request_mismatch");
            }
            Answered::json(status, &body)
        })
    }

    fn template(&self, name: &str) -> Said {
        let templates = self.templates.lock().unwrap();
        let template = templates.get(name).ok_or_else(|| gone(name))?;
        let built = template
            .begun
            .is_some_and(|begun| begun.elapsed() > BUILDING);
        let mut told = json!({
            "names": [format!("{TEAM}/{name}")],
            "buildStatus": if built { "ready" } else { "building" },
            "updatedAt": jiff::Timestamp::now().to_string(),
        });
        if built {
            told["defaultBuild"] = json!({"buildID": "b1"});
        }
        Ok(Answered::json(200, &told))
    }

    fn make_template(&self, asked: &Value) -> Said {
        let name = asked["name"].as_str().unwrap();
        let size = Size {
            cpus: asked["cpuCount"].as_u64().unwrap() as u32,
            memory_gb: (asked["memoryMB"].as_u64().unwrap() / 1024) as u32,
        };
        let template = Template { size, begun: None };
        let had = self.templates.lock().unwrap().insert(name.into(), template);
        assert!(had.is_none(), "{name} was begun twice");
        Ok(Answered::json(
            202,
            &json!({"templateID": name, "buildID": "b1", "names": [format!("{TEAM}/{name}")]}),
        ))
    }

    fn build(&self, id: &str, asked: &Value) -> Said {
        assert!(!asked["fromImage"].as_str().unwrap().is_empty());
        // Ubuntu's own resolver finds none there.
        let steps = asked["steps"].to_string();
        assert!(steps.contains("/etc/resolv.conf"), "{steps}");
        self.templates.lock().unwrap().get_mut(id).unwrap().begun = Some(Instant::now());
        Ok(Answered::json(202, &Value::Null))
    }

    async fn told(&self, id: &str) -> Option<Value> {
        let machine = settled(&self.machines, id).await?;
        let kept = self.kept.lock().unwrap().get(id)?.clone();
        let state = match machine.power {
            Power::Running => "running",
            Power::Asleep => "paused",
            other => panic!("{other:?}"),
        };
        Some(json!({
            "sandboxID": id, "state": state, "metadata": kept.metadata,
            "startedAt": "2026-12-26T07:42:39.759349935Z", "envdAccessToken": format!("of-{id}"),
        }))
    }

    async fn list(&self, query: &BTreeMap<String, String>) -> Said {
        let (name, value) = query["metadata"].split_once('=').unwrap();
        let ids: Vec<String> = self.kept.lock().unwrap().keys().cloned().collect();
        let mut all = Vec::new();
        for id in ids {
            all.extend(self.told(&id).await);
        }
        all.retain(|told| told["metadata"][name] == value);
        // One only just made is in some listings and not in others.
        let mut kept = self.kept.lock().unwrap();
        all.retain(|told| {
            let kept = told["sandboxID"].as_str().and_then(|id| kept.get_mut(id));
            let Some(kept) = kept else { return false };
            kept.listings += 1;
            ![1, 3].contains(&kept.listings)
        });
        Ok(page(all, query))
    }

    async fn make(&self, key: &str, asked: &Value) -> Said {
        // It would be deleted, with all that is on it, when its time is up.
        assert_eq!(asked["autoPause"], true);
        let kept = self.kept.lock().unwrap().clone();
        if let Some((id, kept)) = kept.iter().find(|(_, kept)| kept.asked.0 == key) {
            return match kept.asked.1 == *asked {
                true => Ok(Answered::json(201, &json!({"sandboxID": id}))),
                false => Err((409, "Idempotency-Key was used for something else".into())),
            };
        }
        let of = asked["templateID"].as_str().unwrap().to_owned();
        let snapshot = self.snapshots.lock().unwrap().get(&of).cloned();
        let (from, size) = match snapshot {
            Some((copy, size)) => (From::Copy(copy), size),
            None => {
                let templates = self.templates.lock().unwrap();
                let template = templates.get(&of).ok_or_else(|| gone(&of))?;
                if template
                    .begun
                    .is_none_or(|begun| begun.elapsed() <= BUILDING)
                {
                    return Err(gone("tag 'default'"));
                }
                (From::Base, template.size)
            }
        };
        let made = MachineName(key.to_owned());
        let made = self.machines.create(&made, &from, size, "").await;
        let id = made.map_err(refused)?.id;
        let kept = Kept {
            metadata: asked["metadata"].clone(),
            from: of,
            asked: (key.to_owned(), asked.clone()),
            listings: 0,
        };
        self.kept.lock().unwrap().insert(id.0.clone(), kept);
        let lasts = Duration::from_secs(asked["timeout"].as_u64().unwrap());
        let _ = self.machines.set_deadline(&id, lasts).await;
        Ok(Answered::json(201, &json!({"sandboxID": id.0})))
    }

    async fn delete(&self, id: &str) -> Said {
        self.kept
            .lock()
            .unwrap()
            .remove(id)
            .ok_or_else(|| gone(id))?;
        let deleted = self.machines.delete(&MachineRef(id.into())).await;
        deleted.map_err(refused)?;
        Ok(nothing())
    }

    async fn delete_snapshot(&self, id: &str) -> Said {
        let used = self
            .kept
            .lock()
            .unwrap()
            .values()
            .any(|kept| kept.from == id);
        if used {
            let said = "cannot delete template because there are paused sandboxes using it";
            return Err((400, said.into()));
        }
        let gone = self
            .snapshots
            .lock()
            .unwrap()
            .remove(id)
            .ok_or_else(|| gone(id))?;
        self.machines.delete_copy(&gone.0).await.map_err(refused)?;
        Ok(nothing())
    }

    async fn machine(&self, id: &str) -> Result<Machine, (u16, String)> {
        settled(&self.machines, id).await.ok_or_else(|| gone(id))
    }

    async fn act(&self, id: &str, verb: &str, asked: &Value) -> Said {
        let there = self.machine(id).await?;
        let size = self.size(id);
        match verb {
            "connect" => {
                let started = self.machines.start(&there.id, size).await;
                started.map_err(refused)?;
                let lasts = Duration::from_secs(asked["timeout"].as_u64().unwrap());
                let _ = self.machines.set_deadline(&there.id, lasts).await;
                Ok(Answered::json(201, &json!({"sandboxID": id})))
            }
            "pause" if there.power == Power::Asleep => {
                Err((409, "sandbox is already paused".into()))
            }
            "pause" => {
                stopped(&self.machines, id).await;
                Ok(nothing())
            }
            // It says it does not know one that sleeps.
            "timeout" if there.power == Power::Asleep => Err(gone(id)),
            "timeout" => {
                let lasts = Duration::from_secs(asked["timeout"].as_u64().unwrap());
                let _ = self.machines.set_deadline(&there.id, lasts).await;
                Ok(nothing())
            }
            "snapshots" => {
                // With its memory a copy would go on as the machine it is of.
                assert_eq!(asked["memory"], false);
                let name = CopyName(asked["name"].as_str().unwrap().to_owned());
                let copy = self.machines.save_copy(&there.id, &name).await;
                let id = format!("{TEAM}/{}:default", name.0);
                let copy = (copy.map_err(refused)?.id, size);
                self.snapshots.lock().unwrap().insert(id.clone(), copy);
                Ok(Answered::json(201, &snapshot(&id)))
            }
            other => panic!("E2B has no {other}"),
        }
    }

    fn size(&self, id: &str) -> Size {
        let from = self.kept.lock().unwrap()[id].from.clone();
        let copied = self
            .snapshots
            .lock()
            .unwrap()
            .get(&from)
            .map(|(_, size)| *size);
        copied.unwrap_or_else(|| self.templates.lock().unwrap()[&from].size)
    }

    /// The sandbox a call to the program in one is for, if that may be asked
    /// and runs.
    async fn inside(&self, asked: &Asked) -> Result<MachineRef, (u16, String)> {
        let id = asked.header("e2b-sandbox-id").unwrap();
        assert_eq!(asked.header("e2b-sandbox-port"), Some("49983"));
        let root = format!("Basic {}", STANDARD.encode("root:"));
        assert_eq!(asked.header("authorization"), Some(&*root));
        assert_eq!(asked.header("x-access-token"), Some(&*format!("of-{id}")));
        match self.machine(id).await {
            Ok(there) if there.power == Power::Running => Ok(there.id),
            _ => Err((502, "The sandbox was not found".into())),
        }
    }

    async fn write(&self, asked: &Asked) -> Said {
        self.inside(asked).await?;
        if asked.header("content-length").is_none() {
            return Err((411, "Length Required".into()));
        }
        // Others may read what is written, so the folder has to be root's own.
        let file = asked.query["path"].clone();
        assert!(file.starts_with("/root/"), "{file}");
        self.files.lock().unwrap().insert(file, asked.body.to_vec());
        Ok(Answered::json(200, &json!([])))
    }

    async fn run(&self, asked: &Asked) -> Said {
        let id = self.inside(asked).await?;
        let (head, body) = asked.body.split_at(5);
        assert_eq!(head[1..], (body.len() as u32).to_be_bytes());
        let body: Value = serde_json::from_slice(body).unwrap();
        let args = body["process"]["args"].as_array().unwrap();
        let args: Vec<&str> = args.iter().map(|arg| arg.as_str().unwrap()).collect();
        let ["-c", wrapper, "sh", script, file] = args.as_slice() else {
            panic!("{args:?}");
        };
        let input = self.files.lock().unwrap().remove(*file).unwrap();
        let ran = stand_in::with_input(&self.machines, &id, wrapper, script, &input).await;
        let mut end = json!({"exited": true});
        // It leaves out a zero.
        if ran.exit_code != 0 {
            end["exitCode"] = json!(ran.exit_code);
        }
        let data = |name: &str, bytes: &[u8]| json!({"data": {name: STANDARD.encode(bytes)}});
        let events = [
            json!({"start": {"pid": 7}}),
            data("stdout", &ran.stdout),
            json!({"keepalive": {}}),
            data("stderr", &ran.stderr),
            json!({"end": end}),
        ];
        let mut body = events
            .map(|event| message(0, &json!({"event": event})))
            .concat();
        body.extend(message(2, &json!({})));
        Ok(Answered {
            status: 200,
            headers: Vec::new(),
            body,
        })
    }
}

fn snapshot(id: &str) -> Value {
    json!({"snapshotID": id, "names": [id.split(':').next().unwrap()]})
}

/// One on each page.
fn page(all: Vec<Value>, query: &BTreeMap<String, String>) -> Answered {
    let at: usize = query.get("nextToken").map_or(0, |at| at.parse().unwrap());
    let more = all.len() > at + 1;
    let page: Vec<Value> = all.into_iter().skip(at).take(1).collect();
    let mut answered = Answered::json(200, &json!(page));
    if more {
        answered
            .headers
            .push(("X-Next-Token", (at + 1).to_string()));
    }
    answered
}

#[tokio::test(flavor = "multi_thread")]
async fn e2bs_adapter_does_what_a_provider_must() {
    let dir = tempfile::tempdir().unwrap();
    let e2b = Arc::new(StandIn {
        machines: stand_in::machines(dir.path(), crate::like_e2b()),
        kept: Mutex::default(),
        templates: Mutex::default(),
        snapshots: Mutex::default(),
        files: Mutex::default(),
        refused: Mutex::default(),
    });
    let at = serve(move |asked| {
        let e2b = e2b.clone();
        async move { e2b.answer(asked).await }
    })
    .await;
    let good = E2b::at(&at, &at, KEY);
    // The first is told to wait, for longer than a test would.
    good.check().await.unwrap();
    let (name, size) = (MachineName("amux-early".into()), good.facts().default_size);
    let early = good.create(&name, &From::Base, size, "").await;
    assert!(
        matches!(
            &early,
            Err(ProviderError::Busy {
                retry_after: Some(_),
                ..
            })
        ),
        "{early:?}"
    );
    tokio::time::sleep(BUILDING * 2).await;
    stand_in::holds(&good, &E2b::at(&at, &at, "e2b_other")).await;
}

/// Its docs know one answer to a key it does not take, for whatever reason.
#[tokio::test]
async fn an_e2b_key_that_ended_is_connected_again() {
    let at = serve(|_| async {
        Answered::json(
            401,
            &json!({"code": 401, "message": "Authentication error"}),
        )
    })
    .await;
    stand_in::takes_an_ended_key_for_one(&E2b::at(&at, &at, KEY)).await;
}
