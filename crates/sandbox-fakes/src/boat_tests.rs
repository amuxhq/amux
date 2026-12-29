//! boat's adapter before a stand-in for boat's HTTP API: the pretend
//! provider's machines, asked for and spoken of in boat's words. What the
//! stand-in says is what the real one was seen or is documented to say.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sandbox_core::provider::{
    CopyName, From, Machine, MachineName, MachineRef, Plan, Power, ProviderError, Size,
};
use sandbox_providers::{Boat, SandboxProvider};
use serde_json::{Value, json};

use crate::folders::Folders;
use crate::rules::Traits;
use crate::serve::{Answered, Asked, serve};
use crate::stand_in;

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
        ProviderError::StartsUsed { .. } => (429, "rate_limited"),
        ProviderError::Plan { .. } => (403, "plan_required"),
        ProviderError::Refused { .. } => (400, "invalid_request"),
        ProviderError::SignIn { .. } => (401, "unauthorized"),
        ProviderError::Busy { .. } => (409, "sandbox_starting"),
    }
}

impl StandIn {
    async fn answer(&self, asked: Asked) -> Answered {
        let known = asked.header("authorization") == Some(&format!("Bearer {KEY}"));
        let key = asked.header("idempotency-key").unwrap_or_default();
        let confirms = asked.header("x-ascii-confirm-delete");
        let body = asked.json();
        let path: Vec<&str> = asked.path.iter().map(String::as_str).collect();
        let said = match (known, asked.method.as_str(), path.as_slice()) {
            (false, ..) => Err((401, "unauthorized")),
            (_, "GET", ["me"]) => Ok((
                200,
                json!({"user": {"login": "ada", "email": "ada@example.test"}}),
            )),
            (_, "GET", ["sandboxes"]) => self.list(&asked.query).await,
            (_, "POST", ["sandboxes"]) => self.make(key, From::Base, body).await,
            (_, "GET", ["sandboxes", id]) => self.one(id).await.map(|one| (200, one)),
            (_, "PATCH", ["sandboxes", id]) => self.change(id, &body).await,
            (_, "DELETE", ["sandboxes", id]) if confirms == Some(*id) => self.delete(id).await,
            (_, "POST", ["sandboxes", id, verb]) => self.act(id, verb, key, body).await,
            _ => Err((400, "invalid_request")),
        };
        let (status, body) = said.unwrap_or_else(|(status, code)| {
            let message = format!("boat says {code}");
            (
                status,
                json!({"ok": false, "code": code, "message": message}),
            )
        });
        Answered::json(status, &body)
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
            Power::Asleep | Power::Paused => "archived",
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
    async fn list(&self, query: &BTreeMap<String, String>) -> Said {
        let label = query.get("label").ok_or((400, "invalid_query"))?;
        let (name, value) = label.split_once('=').ok_or((400, "invalid_query"))?;
        let mut told: Vec<Value> = self
            .all()
            .await?
            .iter()
            .filter_map(|machine| self.told(machine))
            .filter(|told| told["labels"][name] == value)
            .collect();
        let at: usize = query.get("cursor").map_or(0, |at| at.parse().unwrap());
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
        let made = self.machines.create(&name, &from, size(word), "").await;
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
    let traits = Traits {
        starting: Duration::from_millis(200),
        ..crate::like_boat()
    };
    let boat = Arc::new(StandIn {
        machines: stand_in::machines(dir.path(), traits),
        kept: Mutex::default(),
    });
    let at = serve(move |asked| {
        let boat = boat.clone();
        async move { boat.answer(asked).await }
    })
    .await;
    stand_in::holds(&Boat::at(&at, KEY), &Boat::at(&at, "boat_other")).await;
}

/// As its docs have it. Every other 403 is about the plan.
#[tokio::test]
async fn a_boat_key_that_ended_is_connected_again() {
    let at = serve(|_| async {
        let error = json!({"code": "api_key_expired", "message": "This API key has expired."});
        let body = json!({
            "ok": false, "status": 403, "code": error["code"], "message": error["message"],
            "error": error,
        });
        Answered::json(403, &body)
    })
    .await;
    stand_in::takes_an_ended_key_for_one(&Boat::at(&at, KEY)).await;
}

/// A size that a plan has not: the next sandbox may well start, so it says
/// nothing of the account. boat's refusal doesn't say which plan that is.
#[tokio::test]
async fn a_machine_too_large_for_a_boat_plan_is_refused_alone() {
    let refusal = |code: &'static str, limits: Value| async move {
        let at = serve(move |asked| {
            let limits = limits.clone();
            async move {
                let one = json!({"id": "one", "state": "archived", "type": "default"});
                match (asked.method.as_str(), asked.path.len()) {
                    ("POST", _) => Answered::json(403, &json!({"code": code, "message": "No."})),
                    (_, 2) => Answered::json(200, &json!({"sandbox": one})),
                    _ if asked.path[0] == "limits" => Answered::json(200, &limits),
                    _ => Answered::json(
                        200,
                        &json!({"sandboxes": [], "pageInfo": {"hasMore": false}}),
                    ),
                }
            }
        })
        .await;
        let boat = Boat::at(&at, KEY);
        let started = boat.start(&MachineRef("one".into()), size("large")).await;
        let name = MachineName("one".into());
        let made = boat.create(&name, &From::Base, size("large"), "").await;
        assert_eq!(made.unwrap_err(), started.clone().unwrap_err());
        started
    };
    let refused = |dollars| {
        let (said, plan) = (
            "No.".to_owned(),
            Some(Plan {
                dollars,
                holds: None,
            }),
        );
        Err(ProviderError::Refused { said, plan })
    };
    let paid = json!({"sandboxPlanKey": "box_20", "sandboxPlanDollars": 20});
    assert_eq!(
        refusal("machine_class_plan_required", paid).await,
        refused(Some(20))
    );
    let trial = json!({"sandboxPlanKey": "trial", "sandboxPlanDollars": 20});
    assert_eq!(
        refusal("trial_machine_class_not_allowed", trial).await,
        refused(None)
    );
}

/// The two refusals of a start that are both a 429: one says which of its
/// windows is full, and for how long.
#[tokio::test]
async fn boat_says_when_it_takes_the_next_start() {
    let refusal = |body: Value| async move {
        let at = serve(move |_| {
            let body = body.clone();
            async move { Answered::json(429, &body) }
        })
        .await;
        let boat = Boat::at(&at, KEY);
        let size = boat.facts().default_size;
        boat.start(&MachineRef("one".into()), size).await
    };
    // As boat answered a trial account, without its tables of what plans allow.
    let said = "You used all 75 sandbox starts included in the last 24 hours.\n\
        Your running sandboxes keep running. New ones can start again at 12:19 UTC.";
    let used = json!({
        "ok": false, "type": "sandbox.error", "status": 429,
        "code": "rate_limited", "message": said,
        "error": {
            "code": "rate_limited", "message": said, "status": 429,
            "details": {
                "accessTier": "trial", "blockedReason": null, "startBlockedReason": null,
                "window": "day", "limit": 75, "cause": "trial",
                "nextStartAt": "2026-12-28T12:19:25.987Z", "retryAfterSeconds": 23_472,
            },
        },
    });
    let retry_after = Duration::from_secs(23_472);
    let said = said.to_owned();
    assert_eq!(
        refusal(used).await,
        Err(ProviderError::StartsUsed { retry_after, said })
    );
    let asked_too_much = json!({
        "ok": false, "code": "IP_RATE_LIMIT_EXCEEDED", "message": "Slow down.", "retryAfter": 5,
    });
    assert!(matches!(
        refusal(asked_too_much).await,
        Err(ProviderError::Busy { quoted: true, .. })
    ));
}
