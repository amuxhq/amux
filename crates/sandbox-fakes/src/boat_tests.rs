//! boat's adapter before a stand-in for boat's HTTP API: the pretend
//! provider's machines, asked for and spoken of in boat's words. What the
//! stand-in says is what the real one was seen or is documented to say.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use sandbox_core::provider::{
    CopyName, From, Machine, MachineName, MachineRef, Power, ProviderError, Size,
};
use sandbox_providers::{Boat, SandboxProvider};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::checks::{Bench, check, check_refused};
use crate::folders::{Folders, Inside};
use crate::rules::Traits;

const KEY: &str = "boat_good";

/// What boat keeps of a sandbox beside the machine.
#[derive(Clone)]
struct Kept {
    labels: Value,
    size: String,
    /// What it was made by, and what was asked then.
    made: (String, Value),
}

struct StandIn {
    machines: Folders,
    kept: Mutex<BTreeMap<String, Kept>>,
}

type Said = Result<(u16, Value), (u16, &'static str)>;

fn size(word: &str) -> Size {
    let (cpus, memory_gb) = match word {
        "small" => (2, 4),
        "default" => (4, 8),
        _ => (8, 16),
    };
    Size { cpus, memory_gb }
}

fn refused(error: ProviderError) -> (u16, &'static str) {
    match error {
        ProviderError::Gone => (404, "not_found"),
        ProviderError::TooManyAwake { .. } => (429, "limit_reached"),
        ProviderError::Plan { .. } => (403, "plan_required"),
        ProviderError::SignIn { .. } => (401, "unauthorized"),
        ProviderError::Busy { .. } => (409, "sandbox_starting"),
    }
}

impl StandIn {
    async fn serve(machines: Folders) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let boat = Arc::new(StandIn {
            machines,
            kept: Mutex::default(),
        });
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let boat = boat.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |request| {
                        let boat = boat.clone();
                        async move { Ok::<_, Infallible>(boat.answer(request).await) }
                    });
                    let serving =
                        http1::Builder::new().serve_connection(TokioIo::new(stream), service);
                    let _ = serving.await;
                });
            }
        });
        format!("http://{addr}")
    }

    async fn answer(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let header = |name: &str| {
            let value = request.headers().get(name)?;
            Some(value.to_str().ok()?.to_owned())
        };
        let known = header("authorization") == Some(format!("Bearer {KEY}"));
        let key = header("idempotency-key").unwrap_or_default();
        let confirms = header("x-ascii-confirm-delete");
        let method = request.method().to_string();
        let uri = request.uri().clone();
        let body = request.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&body).unwrap_or_default();
        let path: Vec<&str> = uri.path().trim_matches('/').split('/').collect();
        let said = match (known, method.as_str(), path.as_slice()) {
            (false, ..) => Err((401, "unauthorized")),
            (_, "GET", ["me"]) => Ok((
                200,
                json!({"user": {"login": "ada", "email": "ada@example.test"}}),
            )),
            (_, "GET", ["sandboxes"]) => self.list(uri.query().unwrap_or_default()).await,
            (_, "POST", ["sandboxes"]) => self.make(&key, From::Base, body).await,
            (_, "GET", ["sandboxes", id]) => self.one(id).await.map(|one| (200, one)),
            (_, "PATCH", ["sandboxes", id]) => self.change(id, &body).await,
            (_, "DELETE", ["sandboxes", id]) if confirms.as_deref() == Some(*id) => {
                self.delete(id).await
            }
            (_, "POST", ["sandboxes", id, verb]) => self.act(id, verb, &key, body).await,
            _ => Err((400, "invalid_request")),
        };
        let (status, body) = said.unwrap_or_else(|(status, code)| {
            let message = format!("boat says {code}");
            (
                status,
                json!({"ok": false, "code": code, "message": message}),
            )
        });
        Response::builder()
            .status(status)
            .body(Full::new(Bytes::from(body.to_string())))
            .unwrap()
    }

    async fn all(&self) -> Result<Vec<Machine>, (u16, &'static str)> {
        let listed = self.machines.list().await.map_err(refused)?;
        Ok(listed.machines)
    }

    fn told(&self, machine: &Machine) -> Option<Value> {
        let kept = self.kept.lock().unwrap().get(&machine.id.0)?.clone();
        let state = match machine.power {
            Power::Starting => "provisioned",
            Power::Running => "idle",
            Power::Stopping => "archiving",
            Power::Asleep => "archived",
            Power::Broken => "error",
        };
        Some(json!({
            "id": machine.id.0, "state": state, "type": kept.size, "labels": kept.labels,
            "error": null, "dataExpiredAt": null,
        }))
    }

    async fn one(&self, id: &str) -> Result<Value, (u16, &'static str)> {
        let all = self.all().await?;
        let found = all.iter().find(|machine| machine.id.0 == id);
        let told = found.and_then(|machine| self.told(machine));
        Ok(json!({"sandbox": told.ok_or((404, "not_found"))?}))
    }

    /// One on each page.
    async fn list(&self, query: &str) -> Said {
        let asked = |name: &str| {
            query
                .split('&')
                .find_map(|part| part.strip_prefix(name)?.strip_prefix('='))
                .map(|value| value.replace("%3D", "="))
        };
        let label = asked("label").ok_or((400, "invalid_query"))?;
        let (name, value) = label.split_once('=').ok_or((400, "invalid_query"))?;
        let mut told: Vec<Value> = self
            .all()
            .await?
            .iter()
            .filter_map(|machine| self.told(machine))
            .filter(|told| told["labels"][name] == value)
            .collect();
        let at: usize = asked("cursor").map_or(0, |at| at.parse().unwrap());
        let more = told.len() > at + 1;
        let page: Vec<Value> = told.drain(at.min(told.len())..).take(1).collect();
        let next = more.then(|| (at + 1).to_string());
        Ok((
            200,
            json!({"sandboxes": page, "pageInfo": {"nextCursor": next, "hasMore": more}}),
        ))
    }

    async fn make(&self, key: &str, from: From, asked: Value) -> Said {
        let made = self
            .kept
            .lock()
            .unwrap()
            .iter()
            .find(|(_, kept)| kept.made.0 == key)
            .map(|(id, kept)| (id.clone(), kept.made.1 == asked));
        match made {
            Some((_, false)) => return Err((409, "idempotency_key_reused")),
            Some((id, true)) => return self.one(&id).await.map(|one| (202, one)),
            None => {}
        }
        let word = asked["type"].as_str().ok_or((400, "invalid_type"))?;
        let name = MachineName(key.to_owned());
        let made = self.machines.create(&name, &from, size(word)).await;
        let id = made.map_err(refused)?.id.0;
        let kept = Kept {
            labels: asked["labels"].clone(),
            size: word.to_owned(),
            made: (key.to_owned(), asked),
        };
        self.kept.lock().unwrap().insert(id.clone(), kept);
        self.one(&id).await.map(|one| (202, one))
    }

    async fn change(&self, id: &str, asked: &Value) -> Said {
        self.one(id).await?;
        if asked["labels"].is_object() {
            let mut kept = self.kept.lock().unwrap();
            kept.get_mut(id).unwrap().labels = asked["labels"].clone();
        }
        if let Some(seconds) = asked["ttlSeconds"].as_u64() {
            let (id, ahead) = (MachineRef(id.into()), Duration::from_secs(seconds));
            let moved = self.machines.set_deadline(&id, ahead).await;
            moved.map_err(refused)?;
        }
        self.one(id).await.map(|one| (200, one))
    }

    async fn delete(&self, id: &str) -> Said {
        self.one(id).await?;
        let deleted = self.machines.delete(&MachineRef(id.into())).await;
        deleted.map_err(refused)?;
        self.kept.lock().unwrap().remove(id);
        Ok((202, json!({})))
    }

    async fn act(&self, id: &str, verb: &str, key: &str, asked: Value) -> Said {
        let there = self.one(id).await?;
        let state = there["sandbox"]["state"].as_str().unwrap().to_owned();
        let machine = MachineRef(id.into());
        match verb {
            "stop" => {
                assert_eq!(asked["exact"], true);
                self.machines.stop(&machine).await.map_err(refused)?;
            }
            "resume" => {
                let mut word = there["sandbox"]["type"].as_str().unwrap().to_owned();
                if let Some(other) = asked["type"].as_str() {
                    if state == "idle" {
                        return Err((409, "sandbox_running_stop_first"));
                    }
                    if other == "large" {
                        return Err((403, "machine_class_plan_required"));
                    }
                    word = other.to_owned();
                }
                let started = self.machines.start(&machine, size(&word)).await;
                started.map_err(refused)?;
                self.kept.lock().unwrap().get_mut(id).unwrap().size = word;
            }
            "fork" => {
                // boat copies what it last saved, which is whole only once
                // the machine has stopped.
                assert_eq!(state, "archived");
                let name = CopyName(format!("amux-of-{id}"));
                let copy = self.machines.save_copy(&machine, &name).await;
                let from = From::Copy(copy.map_err(refused)?.id);
                return self.make(key, from, asked).await;
            }
            "commands" => return self.run(&machine, &asked).await,
            _ => return Err((400, "invalid_request")),
        }
        Ok((202, json!({})))
    }

    async fn run(&self, id: &MachineRef, asked: &Value) -> Said {
        assert_eq!(asked["user"], "root");
        let command = asked["command"].as_str().unwrap();
        let input = asked["stdin"].as_str().unwrap();
        // boat's own command is no part of a folder's machine.
        let ran = if command.contains("boat stop self") {
            self.machines.stop(id).await.map(|()| Default::default())
        } else if command.contains("boat extend self") {
            Ok(Default::default())
        } else {
            self.machines.run(id, command, input.as_bytes()).await
        };
        let ran = ran.map_err(refused)?;
        Ok((
            200,
            json!({
                "exitCode": ran.exit_code, "timedOut": false,
                "stdout": String::from_utf8_lossy(&ran.stdout),
                "stderr": String::from_utf8_lossy(&ran.stderr),
            }),
        ))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn boats_adapter_does_what_a_provider_must() {
    let dir = tempfile::tempdir().unwrap();
    let inside = Inside {
        amux: "/nowhere/amux".into(),
        programs: dir.path().join("bin"),
        environment: Vec::new(),
    };
    let traits = Traits {
        stopping: Duration::from_millis(300),
        starting: Duration::from_millis(200),
        ..crate::like_boat()
    };
    let machines = Folders::new(dir.path().join("p"), traits, inside).unwrap();
    let at = StandIn::serve(machines).await;
    let refused = check_refused(&Boat::at(&at, "boat_other")).await;
    assert_eq!(refused.wrong(), 0, "{refused}");
    let bench = Bench {
        mark: "test-0".into(),
        patience: Duration::from_secs(10),
        look: Duration::from_millis(50),
        real: false,
    };
    let found = check(&Boat::at(&at, KEY), &bench).await;
    assert_eq!(found.wrong(), 0, "{found}");
}
