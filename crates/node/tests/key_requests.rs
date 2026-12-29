//! What the daemon does about a request for a key: it shows on the agent's row
//! that one waits, hands a person's answer to the agent's process, and keeps
//! nothing of it. Making the request is the agent's, and tested there.

use std::sync::Arc;

use node::harness::InMemory;
use node::{Daemon, ProfileRuntime};
use support::synthetic::*;
use support::*;
use tonic::{Code, Status};
use wire::approval_service_client::ApprovalServiceClient;
use wire::{AgentApprovals, ExitCause, answer_approval_request as answers};

use crate::support;

const SEGMENTS: u64 = 1 << 20;
const KEY: &str = "planted-7f3a9c-s3cret/key+1";

/// A host with one agent that is connected.
struct Story {
    install: Install,
    daemon: Daemon,
    runtime: Arc<ProfileRuntime>,
    agent: SyntheticAgent,
}

impl Story {
    async fn new() -> Self {
        captured_log();
        let install = Install::new();
        let mut agent = SyntheticAgent::new(&install, "asks", SEGMENTS);
        agent.register(&install);
        agent.go_live();
        let daemon = install.start("boot-1", quiet_launch()).await;
        let runtime = runtime(&daemon, &install);
        Self {
            install,
            daemon,
            runtime,
            agent,
        }
    }

    async fn calls(&self, caller: Option<node::AgentId>) -> ApprovalServiceClient<InMemory> {
        wire::approval_service_client(served_to(&self.runtime, caller).await)
    }

    /// The agent says that this many of its requests wait.
    async fn asks(&mut self, waiting: u8) {
        let request = |id: u8| wire::ApprovalRequest {
            request_id: vec![id; 16],
            ..Default::default()
        };
        let asked = AgentApprovals {
            waiting: (1..=waiting).map(request).collect(),
            ..Default::default()
        };
        let mut says = snapshot(wire::Phase::Idle, &[], 1_000);
        says.snapshot.as_mut().unwrap().approvals = Some(asked.clone());
        self.agent.append(&says);
        self.agent.nudge().await;
        until("the row to say so", || async {
            let row = self.row().await;
            (row == asked).then_some(()).ok_or(format!("{row:?}"))
        })
        .await
        .unwrap();
    }

    /// Puts a secret called `name` on the list, as a device of the person's
    /// writes it.
    fn saves(&self, id: u8, name: &str) {
        use prost::Message as _;
        let about = wire::shared_secret::About {
            name: name.to_owned(),
            websites: vec!["api.example.com".to_owned()],
            key_saved_at_ms: 1,
        };
        let secret = wire::SharedSecret {
            vault: b"which-vault".to_vec(),
            about: about.encode_to_vec(),
            locked: b"what-is-locked".to_vec(),
            description: format!("What {name} can do"),
        };
        let name = format!("secret/{}", uuid::Uuid::from_bytes([id; 16]));
        let list = self.runtime.shared();
        list.set(&name, secret.encode_to_vec()).unwrap();
    }

    /// What the agent's row says it asked for.
    async fn row(&self) -> AgentApprovals {
        let row = self.runtime.agent(self.agent.id).await.unwrap();
        row.approvals.unwrap_or_default()
    }

    async fn answers(&self, id: u8, answer: answers::Answer) -> Result<(), Status> {
        let answer = wire::AnswerApprovalRequest {
            request_id: vec![id; 16],
            answer: Some(answer),
        };
        let mut calls = self.calls(None).await;
        calls.answer_approval(answer).await.map(drop)
    }

    async fn stops(&self) {
        let agent_id = self.agent.id.as_bytes().to_vec();
        let stop = wire::StopApprovalsRequest { agent_id };
        self.calls(None).await.stop_approvals(stop).await.unwrap();
    }

    /// Nothing the daemon wrote or logged has the key.
    async fn ends(self) {
        self.daemon.shutdown().await.unwrap();
        let mut folders = vec![self.install.data_dir.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
                if kind.is_dir() {
                    folders.push(path);
                } else if kind.is_file() {
                    let bytes = std::fs::read(&path).unwrap_or_default();
                    assert!(!has_key(&bytes), "the key is in {path:?}");
                }
            }
        }
        let log = captured_log().lock().unwrap();
        assert!(!has_key(&log), "the log has the key");
    }
}

fn has_key(within: &[u8]) -> bool {
    within.windows(KEY.len()).any(|at| at == KEY.as_bytes())
}

fn allowed() -> answers::Answer {
    answers::Answer::Allowed(wire::Allowed {
        given: vec![wire::GivenSecret {
            placeholder: "key".to_owned(),
            name: "Example, shop".to_owned(),
            description: "Read-only".to_owned(),
            key: KEY.as_bytes().to_vec(),
            unsaved: false,
        }],
    })
}

fn code<T: std::fmt::Debug>(answer: Result<T, Status>) -> Code {
    answer.unwrap_err().code()
}

/// The answer reaches the process of the agent that waits for it, whole, and
/// that process's word on it is the person's.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_goes_to_the_agent_that_asked_which_says_what_came_of_it() {
    let mut story = Story::new().await;
    story.asks(1).await;
    assert_eq!(code(story.answers(2, allowed()).await), Code::NotFound);
    assert!(story.agent.inputs().is_empty());

    story.answers(1, allowed()).await.unwrap();
    let handed = story.agent.inputs();
    let [Handed::Answer(answer)] = &handed[..] else {
        panic!("not the answer alone");
    };
    assert!(answer.answer == Some(allowed()), "it changed on the way");
    for (refusal, said) in [
        (wire::Refusal::ClosedAsk, Code::NotFound),
        (wire::Refusal::Unsupported, Code::InvalidArgument),
    ] {
        story.agent.answer_with(Answer::Reject(refusal));
        assert_eq!(code(story.answers(1, allowed()).await), said);
    }
    story.ends().await;
}

/// A stop reaches the agent's process too. With none there is nobody to tell,
/// and the row says so by itself: starting the agent for it would be work its
/// person has just stopped.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_is_told_to_a_process_and_starts_none() {
    let mut story = Story::new().await;
    story.asks(2).await;
    story.stops().await;
    assert!(matches!(story.agent.inputs()[..], [Handed::Stop(_)]));
    assert_eq!(
        story.row().await.waiting.len(),
        2,
        "until the agent says so"
    );

    story.agent.exit(ExitCause::Suspended, None).await;
    story.agent.die().await;
    until("the agent to be gone", || async {
        let row = story.runtime.agent(story.agent.id).await.unwrap();
        let cause = row.exit.map(|exit| exit.cause());
        (cause == Some(ExitCause::Suspended))
            .then_some(())
            .ok_or(format!("{cause:?}"))
    })
    .await
    .unwrap();
    story.stops().await;
    assert_eq!(story.row().await, AgentApprovals::default());
    assert_eq!(code(story.answers(1, allowed()).await), Code::NotFound);
    let row = story.runtime.agent(story.agent.id).await.unwrap();
    assert_eq!(row.incarnation, 1, "nothing was started");
    story.ends().await;
}

/// An agent is told what each secret is called, what its key can do and where
/// it goes, and nothing of the key or of what it is locked to. Its person has
/// a list of their own.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_is_told_which_secrets_there_are_and_no_key() {
    let story = Story::new().await;
    for (id, name) in [(1, "Stripe"), (2, "hetzner"), (3, "")] {
        story.saves(id, name);
    }
    let asked = || wire::ListSecretsRequest {};
    let mut agent = story.calls(Some(story.agent.id)).await;
    let told = agent.list_secrets(asked()).await.unwrap().into_inner();
    let listed = |name: &str| wire::ListedSecret {
        name: name.to_owned(),
        description: format!("What {name} can do"),
        websites: vec!["api.example.com".to_owned()],
    };
    assert_eq!(told.secrets, [listed("hetzner"), listed("Stripe")]);
    let refused = story.calls(None).await.list_secrets(asked()).await;
    assert_eq!(code(refused), Code::PermissionDenied);
    story.ends().await;
}
