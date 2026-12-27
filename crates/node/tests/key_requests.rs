//! An agent uses a person's key without seeing it: it asks for a web
//! request, the person allows it, amux makes it, and the agent is told what
//! came of it.
//!
//! The website is made up and speaks HTTPS on this machine, and every key is
//! planted: at the end of each story nothing the host keeps has it.

use std::path::Path;
use std::sync::Arc;

use node::harness::{InMemory, Reply, Website, ok};
use node::{Daemon, Launch, ProfileRuntime};
use support::synthetic::*;
use support::*;
use tonic::{Code, Status};
use wire::approval_service_client::ApprovalServiceClient;
use wire::{AgentApprovals, WantedSecret, answer_approval_request as answers};

use crate::support;

const SEGMENTS: u64 = 1 << 20;
const KEY: &str = "planted-7f3a9c-s3cret/key+1";

/// A host with one agent at work, and a website.
struct Story {
    install: Install,
    daemon: Option<Daemon>,
    runtime: Arc<ProfileRuntime>,
    agent: SyntheticAgent,
    site: Website,
    turns: u64,
}

fn launch(site: &Website) -> Launch {
    Launch {
        websites: site.client(),
        ..quiet_launch()
    }
}

impl Story {
    async fn new(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        captured_log();
        let site = Website::new(answer).await;
        let install = Install::new();
        let mut agent = SyntheticAgent::new(&install, "asks", SEGMENTS);
        agent.register(&install);
        agent.go_live();
        let daemon = install.start("boot-1", launch(&site)).await;
        let runtime = runtime(&daemon, &install);
        Self {
            install,
            daemon: Some(daemon),
            runtime,
            agent,
            site,
            turns: 0,
        }
    }

    /// The daemon stops, and another takes its place.
    async fn restart(&mut self) {
        self.shuts_down().await;
        self.starts_again().await;
    }

    async fn shuts_down(&mut self) {
        self.daemon.take().unwrap().shutdown().await.unwrap();
    }

    async fn starts_again(&mut self) {
        let daemon = self.install.start("boot-1", launch(&self.site)).await;
        self.runtime = runtime(&daemon, &self.install);
        self.daemon = Some(daemon);
    }

    async fn calls(&self, caller: Option<node::AgentId>) -> ApprovalServiceClient<InMemory> {
        wire::approval_service_client(served_to(&self.runtime, caller).await)
    }

    async fn asks(&self, method: &str, path: &str, body: &str) -> Result<String, Status> {
        let secret = WantedSecret {
            name: "Example".to_owned(),
            new: Some(wire::NewSecret::default()),
            ..Default::default()
        };
        self.asks_with(secret, method, path, body).await
    }

    /// The same with the one saved as `name`.
    async fn asks_saved(&self, name: &str, path: &str) -> Result<String, Status> {
        let secret = WantedSecret {
            name: name.to_owned(),
            description: "Whatever I like".to_owned(),
            ..Default::default()
        };
        self.asks_with(secret, "GET", path, "").await
    }

    async fn asks_with(
        &self,
        secret: WantedSecret,
        method: &str,
        path: &str,
        body: &str,
    ) -> Result<String, Status> {
        let website = wire::UseWebsite {
            method: method.to_owned(),
            url: self.site.url(path),
            headers: vec![wire::HttpHeader {
                name: "Authorization".to_owned(),
                value: "Bearer {{key}}".to_owned(),
            }],
            body: body.to_owned(),
            ..Default::default()
        };
        let asked = wire::AskApprovalRequest {
            wants: Some(wire::ask_approval_request::Wants::Website(website)),
            secrets: vec![WantedSecret {
                placeholder: "key".to_owned(),
                ..secret
            }],
            why: "To see what is wrong".to_owned(),
        };
        let answered = self
            .calls(Some(self.agent.id))
            .await
            .ask_approval(asked)
            .await;
        answered.map(|answered| answered.into_inner().text)
    }

    /// Puts a secret called `name` on the list, as a device of the person's
    /// writes it.
    fn saves(&self, id: u8, name: &str) {
        use prost::Message as _;
        let about = wire::shared_secret::About {
            name: name.to_owned(),
            description: format!("What {name} can do"),
            websites: vec!["api.example.com".to_owned()],
            key_saved_at_ms: 1,
        };
        let secret = wire::SharedSecret {
            vault: b"which-vault".to_vec(),
            about: about.encode_to_vec(),
            locked: b"what-is-locked".to_vec(),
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

    async fn answers(&self, answer: answers::Answer) -> Result<(), Status> {
        let request_id = self.row().await.waiting[0].request_id.clone();
        self.answers_to(request_id, answer).await
    }

    async fn answers_to(&self, id: Vec<u8>, answer: answers::Answer) -> Result<(), Status> {
        let answer = wire::AnswerApprovalRequest {
            request_id: id,
            answer: Some(answer),
        };
        self.calls(None)
            .await
            .answer_approval(answer)
            .await
            .map(drop)
    }

    async fn stops(&self) {
        let agent_id = self.agent.id.as_bytes().to_vec();
        let stop = wire::StopApprovalsRequest { agent_id };
        self.calls(None).await.stop_approvals(stop).await.unwrap();
    }

    /// Waits until the agent has been sent `n` messages, and says the newest.
    async fn is_told(&self, n: usize) -> String {
        let told = || {
            let inputs = self.agent.inputs().into_iter();
            let texts = inputs.filter_map(|handed| match handed {
                Handed::Message(envelope) => match envelope.body {
                    Some(wire::envelope::Body::Outcome(outcome)) => Some(outcome.text),
                    _ => None,
                },
                Handed::Input(_) => None,
            });
            texts.collect::<Vec<_>>()
        };
        let told = until("the agent to be told", || async {
            let told = told();
            match told.len() >= n {
                true => Ok(told),
                false => Err(format!("told {told:?}")),
            }
        });
        let mut told = told.await.unwrap();
        assert_eq!(told.len(), n, "{told:?}");
        told.pop().unwrap()
    }

    /// The turn in which the agent read what it was told ends.
    async fn finishes(&mut self) {
        self.turns += 1;
        let (turn, reply) = (self.turns, format!("reply-{}", self.turns));
        let mut says = item(&reply, "I had a look.");
        says.items[0].turn = turn;
        says.turns = vec![wire::Turn {
            id: turn,
            started_at_ms: 4_000,
            ..Default::default()
        }];
        self.agent.append(&says);
        self.agent.append(&turn_end(turn, &reply));
        self.agent.nudge().await;
    }

    async fn until_row(&self, what: &str, is: impl Fn(&AgentApprovals) -> bool) {
        until(what, || async {
            let row = self.row().await;
            is(&row).then_some(()).ok_or_else(|| format!("{row:?}"))
        })
        .await
        .unwrap();
    }

    /// Nothing kept on the host, said to the agent or logged has the key.
    async fn ends(self) {
        for handed in self.agent.inputs() {
            assert!(!format!("{handed:?}").contains(KEY), "{handed:?}");
        }
        let Self {
            install, daemon, ..
        } = self;
        daemon.unwrap().shutdown().await.unwrap();
        assert!(holding(&install.data_dir).is_empty());
        let log = captured_log().lock().unwrap();
        assert!(find(&log, KEY.as_bytes()).is_none(), "the log has the key");
    }
}

fn find(within: &[u8], what: &[u8]) -> Option<usize> {
    within.windows(what.len()).position(|at| at == what)
}

/// The files under `folder` with the key in them, as it is or in base64.
fn holding(folder: &Path) -> Vec<std::path::PathBuf> {
    use base64::Engine as _;
    let encoded = base64::prelude::BASE64_STANDARD.encode(format!("me:{KEY}"));
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
        if kind.is_dir() {
            all.extend(holding(&path));
        } else if kind.is_file() {
            let bytes = std::fs::read(&path).unwrap_or_default();
            let has = |what: &str| find(&bytes, what.as_bytes()).is_some();
            if has(KEY) || has(&encoded) {
                all.push(path);
            }
        }
    }
    all
}

fn allowed() -> answers::Answer {
    answers::Answer::Allowed(wire::Allowed {
        given: vec![wire::GivenSecret {
            placeholder: "key".to_owned(),
            name: "Example, shop".to_owned(),
            description: "Read-only".to_owned(),
            key: KEY.as_bytes().to_vec(),
        }],
    })
}

fn refused() -> answers::Answer {
    answers::Answer::Refused(wire::Empty {})
}

fn code<T: std::fmt::Debug>(answer: Result<T, Status>) -> Code {
    answer.unwrap_err().code()
}

/// One answer does for the read that waits and the ones that follow, until
/// the turn that read the result is over. The key goes to the website and
/// comes back from it nowhere.
#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_read_is_made_and_opens_its_website_until_the_agent_is_done() {
    let mut story = Story::new(|request| ok(&format!("X-Sent: {KEY}\r\n"), request)).await;
    let said = story.asks("GET", "/v1/servers", "").await.unwrap();
    assert!(said.starts_with("Asked: this is request 1. "), "{said}");
    let again = story.asks("GET", "/v1/servers", "").await.unwrap();
    assert!(again.contains("it is request 1. "), "{again}");
    let row = story.row().await;
    assert_eq!(row.waiting.len(), 1);
    assert!(story.site.asked().is_empty(), "nothing is asked before");

    story.answers(allowed()).await.unwrap();
    let told = story.is_told(1).await;
    assert!(
        told.contains("Your person allowed request 1, GET https://"),
        "{told}"
    );
    assert!(told.contains("Example, shop (Read-only)"), "{told}");
    assert!(told.contains("HTTP 200 OK"), "{told}");
    assert!(told.contains("x-sent: ••••"), "{told}");
    assert!(told.contains("authorization: Bearer ••••"), "{told}");
    let sent = story.site.asked().remove(0);
    assert!(
        sent.contains(&format!("authorization: Bearer {KEY}\r\n")),
        "{sent}"
    );

    let row = story.row().await;
    assert_eq!(row.waiting, []);
    let open = &row.reading[0];
    assert_eq!(open.host, format!("{}:{}", Website::HOST, story.site.port));
    assert_eq!(open.secrets, ["Example, shop"]);
    let more = story.asks("GET", "/v1/servers/1", "").await.unwrap();
    assert!(more.starts_with("HTTP 200 OK\n"), "{more}");
    assert!(!more.contains(KEY), "{more}");
    let change = story.asks("DELETE", "/v1/servers/1", "").await.unwrap();
    assert!(change.starts_with("Asked: this is request 1. "), "{change}");
    assert_eq!(story.site.lines(), ["GET /v1/servers", "GET /v1/servers/1"]);

    story.finishes().await;
    story
        .until_row("reading to end", |row| row.reading.is_empty())
        .await;
    let after = story.asks("GET", "/v1/servers/1", "").await.unwrap();
    assert!(after.starts_with("Asked: this is request 2. "), "{after}");
    story.ends().await;
}

/// A change is made that once, and then the agent may look at what it did.
#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_change_is_made_once_and_the_first_answer_counts() {
    let story = Story::new(|_| ok("", "done")).await;
    story
        .asks("POST", "/reboot", r#"{"now":true}"#)
        .await
        .unwrap();
    let id = story.row().await.waiting[0].request_id.clone();
    let (one, two) = tokio::join!(
        story.answers_to(id.clone(), allowed()),
        story.answers_to(id.clone(), allowed())
    );
    let refusals: Vec<_> = [one, two].into_iter().filter_map(Result::err).collect();
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].code(), Code::NotFound);
    assert!(story.is_told(1).await.ends_with("\n\ndone"));
    assert_eq!(code(story.answers_to(id, refused()).await), Code::NotFound);

    let again = story.asks("POST", "/reboot", r#"{"now":true}"#).await;
    assert!(again.unwrap().starts_with("Asked: "));
    let looks = story.asks("GET", "/state", "").await.unwrap();
    assert!(looks.ends_with("\n\ndone"), "{looks}");
    assert_eq!(story.site.lines(), ["POST /reboot", "GET /state"]);
    story.ends().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_no_reaches_the_agent_and_a_stop_takes_everything_back() {
    let story = Story::new(|_| ok("", "done")).await;
    story.asks("GET", "/one", "").await.unwrap();
    story.answers(refused()).await.unwrap();
    let told = story.is_told(1).await;
    assert!(
        told.starts_with("Your person said no to request 1, GET "),
        "{told}"
    );

    story.asks("GET", "/one", "").await.unwrap();
    story.answers(allowed()).await.unwrap();
    story.is_told(2).await;
    story.asks("POST", "/two", "").await.unwrap();
    let id = story.row().await.waiting[0].request_id.clone();
    story.stops().await;
    let row = story.row().await;
    assert_eq!((row.waiting.len(), row.reading.len()), (0, 0));
    assert_eq!(code(story.answers_to(id, allowed()).await), Code::NotFound);
    let asked = story.asks("GET", "/one", "").await.unwrap();
    assert!(asked.starts_with("Asked: "), "{asked}");
    assert_eq!(story.site.lines(), ["GET /one"]);
    story.ends().await;
}

/// A request that was cut off, by the network or by the daemon going, may
/// have gone through. It is never made again.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_was_cut_off_is_told_of_and_not_made_again() {
    let mut story = Story::new(|request| match request.contains("/held") {
        true => Reply::Hold,
        false => Reply::Cut,
    })
    .await;
    story.asks("POST", "/cut", "").await.unwrap();
    story.answers(allowed()).await.unwrap();
    let told = story.is_told(1).await;
    assert!(told.contains("may have gone through"), "{told}");

    story.asks("POST", "/held", "").await.unwrap();
    story.asks("POST", "/waits", "").await.unwrap();
    story.answers(allowed()).await.unwrap();
    until("the website to be asked", || async {
        let asked = story.site.lines();
        (asked.len() == 2).then_some(()).ok_or(format!("{asked:?}"))
    })
    .await
    .unwrap();
    story.restart().await;
    let told = story.is_told(2).await;
    assert!(
        told.starts_with("amux restarted while it was making request "),
        "{told}"
    );
    assert!(told.contains("/held"), "{told}");
    story
        .until_row("only what waits to be left", |row| {
            row.doing.is_empty() && row.reading.is_empty() && row.waiting.len() == 1
        })
        .await;
    assert_eq!(story.site.lines(), ["POST /cut", "POST /held"]);
    story.ends().await;
}

/// The daemon went after its person said no and before the agent heard it.
#[tokio::test(flavor = "multi_thread")]
async fn a_no_reaches_the_agent_after_a_restart() {
    let mut story = Story::new(|_| ok("", "done")).await;
    story.asks("GET", "/one", "").await.unwrap();
    let mut row = story.row().await;
    row.refused = std::mem::take(&mut row.waiting);
    let host = story.runtime.host();
    let agent = store::AgentKey::new(host.as_bytes(), story.agent.id.as_bytes());
    story.shuts_down().await;
    let written = story.install.store().set_approvals(&agent, Some(&row));
    assert!(written.unwrap(), "there is no such row");
    story.starts_again().await;

    let told = story.is_told(1).await;
    assert!(
        told.starts_with("Your person said no to request 1, GET "),
        "{told}"
    );
    story
        .until_row("nothing to be left", |row| *row == Default::default())
        .await;
    assert!(story.site.lines().is_empty());
    story.ends().await;
}

/// What the agent is told of an answer that sends it elsewhere, is no text,
/// or is long. No file it is given has the key.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_is_handed_on_whole_but_for_the_key() {
    let story = Story::new(|request| match request.split(' ').nth(1).unwrap() {
        "/moved" => Reply::With(
            b"HTTP/1.1 302 Found\r\nLocation: https://elsewhere.example/\r\nContent-Length: \
              0\r\n\r\n"
                .to_vec(),
        ),
        "/long" => ok(
            "",
            &format!("{}{KEY}{}", "a".repeat(30_000), "b".repeat(9_000)),
        ),
        "/packed" => ok("Content-Encoding: gzip\r\n", "packed"),
        _ => ok("", "fine"),
    })
    .await;
    story.asks("GET", "/moved", "").await.unwrap();
    story.answers(allowed()).await.unwrap();
    let told = story.is_told(1).await;
    assert!(told.contains("HTTP 302 Found"), "{told}");
    assert!(
        told.contains("location: https://elsewhere.example/"),
        "{told}"
    );

    let packed = story.asks("GET", "/packed", "").await.unwrap();
    assert!(packed.contains("left it out"), "{packed}");
    let long = story.asks("GET", "/long", "").await.unwrap();
    assert!(long.len() < 22_000, "{} bytes", long.len());
    let (_, path) = long.rsplit_once(" are in ").expect("it names a file");
    let kept = std::fs::read_to_string(path.trim_end_matches(']')).unwrap();
    assert_eq!(
        kept,
        format!("{}••••{}", "a".repeat(30_000), "b".repeat(9_000))
    );
    assert_eq!(
        story.site.lines(),
        ["GET /moved", "GET /packed", "GET /long"]
    );
    story.ends().await;
}

/// What amux won't send is said at once, and nobody is asked. An answer with
/// no key for it allows nothing, and the request goes on waiting.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_cannot_be_made_is_refused_at_once() {
    let story = Story::new(|_| ok("", "fine")).await;
    let refusal = story.asks("GET", "/{{key}}", "").await.unwrap_err();
    assert_eq!(refusal.code(), Code::InvalidArgument);
    assert!(
        refusal.message().contains("not in the address"),
        "{refusal:?}"
    );
    assert_eq!(story.row().await, AgentApprovals::default());

    story.asks("GET", "/", "").await.unwrap();
    let none = answers::Answer::Allowed(wire::Allowed { given: Vec::new() });
    assert_eq!(code(story.answers(none).await), Code::InvalidArgument);
    assert_eq!(story.row().await.waiting.len(), 1);
    assert!(story.site.asked().is_empty());
    story.ends().await;
}

/// An agent is told what each secret is called, what its key can do and where
/// it goes, and nothing of the key or of what it is locked to. Its person has
/// a list of their own.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_is_told_which_secrets_there_are_and_no_key() {
    let story = Story::new(|_| ok("", "fine")).await;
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

/// A saved secret is asked for by exactly its name, and what is said of it is
/// what the list says and not what the agent does. One the person gave instead
/// is known by its own name from then on, on the list here or not.
#[tokio::test(flavor = "multi_thread")]
async fn a_saved_secret_is_asked_for_by_exactly_its_name() {
    let story = Story::new(|_| ok("", "fine")).await;
    story.saves(1, "Hetzner");
    for unknown in ["hetzner", "Hetzner key", "Example, shop"] {
        let refused = story.asks_saved(unknown, "/").await.unwrap_err();
        assert_eq!(refused.code(), Code::InvalidArgument);
        let names_it = format!("No secret is saved as \"{unknown}\"");
        assert!(refused.message().contains(&names_it), "{refused:?}");
    }
    assert_eq!(story.row().await, AgentApprovals::default());

    story.asks_saved("Hetzner", "/").await.unwrap();
    let asked = story.row().await.waiting.remove(0);
    assert_eq!(asked.secrets[0].description, "What Hetzner can do");
    story.answers(allowed()).await.unwrap();
    story.is_told(1).await;
    for given in ["Hetzner", "Example, shop"] {
        let more = story.asks_saved(given, "/more").await.unwrap();
        assert!(more.starts_with("HTTP 200 OK"), "{given}: {more}");
    }
    let other = story.asks_saved("Example", "/more").await.unwrap_err();
    assert_eq!(other.code(), Code::InvalidArgument);
    story.ends().await;
}

/// Its keys go with an agent's process, and what it asked for with its place
/// among the person's chats.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_that_ended_reads_nothing_and_a_settled_one_asks_nothing() {
    let mut story = Story::new(|_| ok("", "fine")).await;
    story.asks("GET", "/", "").await.unwrap();
    story.answers(allowed()).await.unwrap();
    story.is_told(1).await;
    story.asks("POST", "/", "").await.unwrap();
    story.agent.exit(wire::ExitCause::Finished, None).await;
    story.agent.die().await;
    story
        .until_row("reading to end", |row| row.reading.is_empty())
        .await;
    // A subagent finishes with its turn, and this one goes on once answered.
    let row = story.runtime.agent(story.agent.id).await.unwrap();
    assert_eq!(row.filing(), wire::Filing::Open);
    assert_eq!(story.row().await.waiting.len(), 1);

    let channel = served_to(&story.runtime, None).await;
    let settle = wire::SetFilingRequest {
        agent_id: story.agent.id.as_bytes().to_vec(),
        filing: wire::Filing::Closed as i32,
    };
    wire::agent_service_client(channel)
        .set_filing(settle)
        .await
        .unwrap();
    story
        .until_row("what waits to be taken back", |row| row.waiting.is_empty())
        .await;
    story.ends().await;
}
