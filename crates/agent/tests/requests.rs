//! An agent uses a person's key without seeing it: its tool asks the agent's
//! own process for a web request or a command, the person allows it, the
//! process does it, and the model is told what came of it.
//!
//! The website is made up and speaks HTTPS on this machine, and every key is
//! planted: at the end of each story nothing the agent keeps has it.

use std::path::{Path, PathBuf};
use std::pin::Pin;

use agent::local_socket::LocalListener;
use agent::{ExitCause, TOOLS_SOCK};
use agent_dir::agent_sock;
use fake_website::{Reply, Website, ok};
use provider_fakes::Step;
use support::*;
use tonic::codegen::http;
use tonic::{Request, Response, Status};
use wire::{
    AgentApprovals, WantedSecret, agent_answer, agent_ask, answer_approval_request as answers,
    ask_approval_request as asked,
};

use crate::support;
use crate::tools::Conn;

const KEY: &str = "planted-7f3a9c-s3cret/key+1";

/// One agent with nothing to do, its daemon, and a website.
struct Story {
    agent: Agent,
    daemon: Daemon,
    site: Website,
    _tools: tokio::task::JoinHandle<()>,
}

/// A turn on something the agent is told, which ends when the story says.
fn held_turn() -> [Step; 2] {
    let path = agent_release();
    [Step::WaitFor { path }, Step::TurnEnd]
}

impl Story {
    async fn new(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        let turns = std::iter::repeat_n(Step::TurnEnd, 8);
        Self::with(answer, turns.collect()).await
    }

    async fn with(
        answer: impl Fn(&str) -> Reply + Send + Sync + 'static,
        steps: Vec<Step>,
    ) -> Self {
        let site = Website::new(answer).await;
        let agent = Agent::start(Setup {
            steps,
            websites: agent::client(site.way().client()).into(),
            ..Setup::claude()
        })
        .await;
        let tools = lists_secrets(&agent.dir);
        let daemon = agent.dial().await;
        agent.ready().await;
        Self {
            agent,
            daemon,
            site,
            _tools: tools,
        }
    }

    async fn asks(&self, method: &str, path: &str, body: &str) -> Result<String, String> {
        let new = Some(wire::NewSecret::default());
        self.asks_with("Example", new, method, path, body).await
    }

    /// The same with the one saved as `name`.
    async fn asks_saved(&self, name: &str, path: &str) -> Result<String, String> {
        self.asks_with(name, None, "GET", path, "").await
    }

    async fn asks_with(
        &self,
        name: &str,
        new: Option<wire::NewSecret>,
        method: &str,
        path: &str,
        body: &str,
    ) -> Result<String, String> {
        let website = wire::UseWebsite {
            body: body.to_owned(),
            ..call(method, self.site.url(path))
        };
        let secret = WantedSecret {
            name: name.to_owned(),
            description: "Whatever I like".to_owned(),
            new,
            ..a_new("key")
        };
        self.asks_for(asked::Wants::Website(website), secret).await
    }

    /// A line for a shell, which has the key in `$TOKEN`.
    async fn asks_to_run(&self, line: &str) -> Result<String, String> {
        let run = wire::RunCommand {
            command: ["/bin/sh", "-c", line].map(str::to_owned).to_vec(),
            ..Default::default()
        };
        self.asks_for(asked::Wants::Run(run), a_new("TOKEN")).await
    }

    async fn asks_for(&self, wants: asked::Wants, secret: WantedSecret) -> Result<String, String> {
        ask(&self.agent.dir, wants, secret).await
    }

    /// The person stops the job `job`.
    async fn stops(&mut self, job: &str) {
        let stop = wire::Input::new(
            b"stop".to_vec(),
            wire::KindInput::Claude(wire::ClaudeInput {
                of: Some(wire::claude_input::Of::StopJob(wire::StopJob {
                    key: job.to_owned(),
                })),
            }),
        );
        assert_eq!(self.daemon.input(stop).await, Verdict::Accepted);
    }

    fn row(&self) -> AgentApprovals {
        let snapshot = self.agent.log().snapshot_envelope();
        snapshot.approvals.unwrap_or_default()
    }

    /// The person allows the one that waits longest, with `key`.
    async fn allows(&mut self) -> Verdict {
        let request = self.row().waiting.remove(0);
        let placeholder = &request.secrets[0].placeholder;
        self.answers(&request.request_id, allowed(placeholder))
            .await
    }

    async fn answers(&mut self, id: &[u8], answer: answers::Answer) -> Verdict {
        let answer = wire::AnswerApprovalRequest {
            request_id: id.to_vec(),
            answer: Some(answer),
        };
        self.daemon.answers(answer).await
    }

    /// Waits until the model has been handed `n` messages, and says the
    /// newest.
    async fn is_told(&self, n: usize) -> String {
        let told = || {
            let lines = self.agent.provider_input().into_iter();
            let lines = lines.filter(|line| line["type"] == "user");
            lines.map(|line| words(&line["message"]["content"]))
        };
        self.agent
            .until("the model to be told", || told().count() >= n)
            .await;
        assert_eq!(told().count(), n);
        told().next_back().unwrap()
    }

    async fn until_row(&self, what: &str, is: impl Fn(&AgentApprovals) -> bool) {
        self.agent
            .wait(what, |log| {
                is(&log.snapshot_envelope().approvals.unwrap_or_default())
            })
            .await;
    }

    /// Nothing the agent keeps, on disk or in what it says of itself for a
    /// report, has the key.
    async fn ends(mut self) {
        let part = self.daemon.dump(b"d1").await;
        for file in &part.files {
            assert!(find(&file.contents, KEY.as_bytes()).is_none());
        }
        self.daemon.stop().await;
        assert_eq!(self.agent.exit().await, ExitCause::Stopped);
        self.has_no_key();
    }

    fn has_no_key(&self) {
        let root = self.agent.dir.parent().unwrap().parent().unwrap();
        assert_eq!(holding(root), Vec::<PathBuf>::new());
        let keys = self.agent.dir.join(agent::PRIVATE).join("keys");
        let left = std::fs::read_dir(keys).map_or(0, Iterator::count);
        assert_eq!(left, 0, "a key's file stays");
    }
}

/// A request with the key where it is taken most often.
fn call(method: &str, url: String) -> wire::UseWebsite {
    wire::UseWebsite {
        method: method.to_owned(),
        url,
        headers: vec![wire::HttpHeader {
            name: "Authorization".to_owned(),
            value: "Bearer {{key}}".to_owned(),
        }],
        ..Default::default()
    }
}

/// A secret that isn't saved, for `placeholder`.
fn a_new(placeholder: &str) -> WantedSecret {
    WantedSecret {
        placeholder: placeholder.to_owned(),
        name: "Example".to_owned(),
        new: Some(wire::NewSecret::default()),
        ..Default::default()
    }
}

/// Asks the process of the agent in `dir`, as its tool server does.
async fn ask(dir: &Path, wants: asked::Wants, secret: WantedSecret) -> Result<String, String> {
    let asked = wire::AskApprovalRequest {
        wants: Some(wants),
        secrets: vec![secret],
        why: "To see what is wrong".to_owned(),
    };
    let ask = wire::AgentAsk {
        of: Some(agent_ask::Of::Approval(asked)),
    };
    match agent_sock::ask(dir, &ask).await.unwrap().of {
        Some(agent_answer::Of::Approval(said)) => Ok(said.text),
        Some(agent_answer::Of::Refused(why)) => Err(why.message),
        other => panic!("no answer to a request: {other:?}"),
    }
}

/// What the model reads of a message.
fn words(content: &serde_json::Value) -> String {
    match content {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Array(parts) => {
            let parts = parts.iter().filter_map(|part| part["text"].as_str());
            parts.collect()
        }
        other => panic!("no content: {other}"),
    }
}

fn find(within: &[u8], what: &[u8]) -> Option<usize> {
    within.windows(what.len()).position(|at| at == what)
}

/// The files under `folder` with the key in them.
fn holding(folder: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
        if kind.is_dir() {
            all.extend(holding(&path));
        } else if kind.is_file() {
            let bytes = std::fs::read(&path).unwrap_or_default();
            if find(&bytes, KEY.as_bytes()).is_some() {
                all.push(path);
            }
        }
    }
    all
}

fn allowed(placeholder: &str) -> answers::Answer {
    answers::Answer::Allowed(wire::Allowed {
        given: vec![wire::GivenSecret {
            placeholder: placeholder.to_owned(),
            name: "Example, shop".to_owned(),
            description: "Read-only".to_owned(),
            key: KEY.as_bytes().to_vec(),
            unsaved: false,
        }],
    })
}

fn refused() -> answers::Answer {
    answers::Answer::Refused(wire::Empty {})
}

const GONE: Verdict = Verdict::Rejected(wire::Refusal::ClosedAsk);

/// The one call of its daemon's that a request takes: the secrets there are,
/// of which there is one.
#[derive(Clone)]
struct Lists;

impl tonic::server::NamedService for Lists {
    const NAME: &'static str = "amux.v1.ApprovalService";
}

type Answering<T> = Pin<Box<dyn Future<Output = T> + Send>>;

impl tonic::server::UnaryService<wire::ListSecretsRequest> for Lists {
    type Response = wire::ListSecretsResponse;
    type Future = Answering<Result<Response<Self::Response>, Status>>;

    fn call(&mut self, _: Request<wire::ListSecretsRequest>) -> Self::Future {
        let listed = wire::ListSecretsResponse {
            secrets: vec![wire::ListedSecret {
                name: "Hetzner".to_owned(),
                description: "What Hetzner can do".to_owned(),
                websites: Vec::new(),
            }],
            not_shared: false,
        };
        Box::pin(async { Ok(Response::new(listed)) })
    }
}

impl tower::Service<http::Request<tonic::body::Body>> for Lists {
    type Response = http::Response<tonic::body::Body>;
    type Error = std::convert::Infallible;
    type Future = Answering<Result<Self::Response, Self::Error>>;

    fn poll_ready(
        &mut self,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: http::Request<tonic::body::Body>) -> Self::Future {
        assert!(request.uri().path().ends_with("/ListSecrets"));
        let lists = self.clone();
        Box::pin(async move {
            let codec = tonic_prost::ProstCodec::default();
            Ok(tonic::server::Grpc::new(codec).unary(lists, request).await)
        })
    }
}

fn lists_secrets(dir: &Path) -> tokio::task::JoinHandle<()> {
    let listener = LocalListener::bind(&dir.join(TOOLS_SOCK)).expect("tools.sock binds");
    let incoming = futures_util::stream::unfold(listener, |mut listener| async move {
        let accepted = listener.accept().await.map(Conn::whole);
        Some((accepted, listener))
    });
    tokio::spawn(async move {
        let _ = tonic::transport::Server::builder()
            .add_service(Lists)
            .serve_with_incoming(incoming)
            .await;
    })
}

/// One answer does for the read that waits and the ones that follow, until
/// the turn that read the result is over. The key goes to the website and
/// comes back from it nowhere.
#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_read_is_made_and_opens_its_website_until_the_agent_is_done() {
    let echoes = |request: &str| ok(&format!("X-Sent: {KEY}\r\n"), request);
    let mut story = Story::with(echoes, held_turn().to_vec()).await;
    let said = story.asks("GET", "/v1/servers", "").await.unwrap();
    assert!(said.starts_with("Asked: this is request 1. "), "{said}");
    let again = story.asks("GET", "/v1/servers", "").await.unwrap();
    assert!(again.contains("it is request 1. "), "{again}");
    assert_eq!(story.row().waiting.len(), 1);
    assert!(story.site.asked().is_empty(), "nothing is asked before");

    assert_eq!(story.allows().await, Verdict::Accepted);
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
    let has_it = format!("authorization: Bearer {KEY}\r\n");
    assert!(sent.contains(&has_it), "{sent}");

    let row = story.row();
    assert_eq!(row.waiting, []);
    assert_eq!(row.reading[0].host, story.site.host());
    assert_eq!(row.reading[0].secrets, ["Example, shop"]);
    let more = story.asks("GET", "/v1/servers/1", "").await.unwrap();
    assert!(more.starts_with("HTTP 200 OK\n"), "{more}");
    assert!(!more.contains(KEY), "{more}");
    let change = story.asks("DELETE", "/v1/servers/1", "").await.unwrap();
    assert!(change.starts_with("Asked: this is request 1. "), "{change}");
    assert_eq!(story.site.lines(), ["GET /v1/servers", "GET /v1/servers/1"]);

    story.agent.release();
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
    let mut story = Story::with(|_| ok("", "done"), held_turn().to_vec()).await;
    let asked = story.asks("POST", "/reboot", r#"{"now":true}"#).await;
    asked.unwrap();
    let id = story.row().waiting[0].request_id.clone();
    assert_eq!(story.allows().await, Verdict::Accepted);
    assert_eq!(story.answers(&id, allowed("key")).await, GONE);
    let told = story.is_told(1).await;
    assert!(told.contains("made it once:\n\nHTTP 200 OK"), "{told}");
    assert!(told.contains("\n\ndone"), "{told}");
    assert_eq!(story.answers(&id, refused()).await, GONE);

    let again = story.asks("POST", "/reboot", r#"{"now":true}"#).await;
    assert!(again.unwrap().starts_with("Asked: "));
    let looks = story.asks("GET", "/state", "").await.unwrap();
    assert!(looks.ends_with("\n\ndone"), "{looks}");
    assert_eq!(story.site.lines(), ["POST /reboot", "GET /state"]);
    story.ends().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_no_reaches_the_agent_and_a_stop_takes_everything_back() {
    let steps = [&[Step::TurnEnd][..], &held_turn()].concat();
    let mut story = Story::with(|_| ok("", "done"), steps).await;
    story.asks("GET", "/one", "").await.unwrap();
    let id = story.row().waiting[0].request_id.clone();
    assert_eq!(story.answers(&id, refused()).await, Verdict::Accepted);
    let told = story.is_told(1).await;
    assert!(
        told.contains("Your person said no to request 1, GET "),
        "{told}"
    );

    story.asks("GET", "/one", "").await.unwrap();
    story.allows().await;
    story.is_told(2).await;
    story.asks("POST", "/two", "").await.unwrap();
    let id = story.row().waiting[0].request_id.clone();
    assert_eq!(story.daemon.stops_requests().await, Verdict::Accepted);
    assert_eq!(story.row(), AgentApprovals::default());
    assert_eq!(story.answers(&id, allowed("key")).await, GONE);
    let asked = story.asks("GET", "/one", "").await.unwrap();
    assert!(asked.starts_with("Asked: "), "{asked}");
    assert_eq!(story.site.lines(), ["GET /one"]);
    story.ends().await;
}

/// A stop also ends the request the model's own turn waits for, which could
/// otherwise go on for a minute.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_ends_the_request_a_turn_waits_for() {
    let answer = |request: &str| match request.contains("/held") {
        true => Reply::Hold,
        false => ok("", "done"),
    };
    let mut story = Story::with(answer, held_turn().to_vec()).await;
    story.asks("GET", "/one", "").await.unwrap();
    story.allows().await;
    story.is_told(1).await;
    let held = tokio::spawn({
        let dir = story.agent.dir.clone();
        let website = asked::Wants::Website(call("GET", story.site.url("/held")));
        async move { ask(&dir, website, a_new("key")).await }
    });
    story
        .agent
        .until("the website to be asked", || story.site.lines().len() == 2)
        .await;
    story.daemon.stops_requests().await;
    let said = held.await.unwrap().unwrap_err();
    assert!(said.starts_with("Your person stopped it."), "{said}");
    story.ends().await;
}

/// A request that was cut off, by the network or by the agent's process going,
/// may have gone through. It is never made again. What waited still does.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_was_cut_off_is_told_of_and_not_made_again() {
    let mut story = Story::new(|request| match request.contains("/held") {
        true => Reply::Hold,
        false => Reply::Cut,
    })
    .await;
    story.asks("POST", "/cut", "").await.unwrap();
    story.allows().await;
    let told = story.is_told(1).await;
    assert!(told.contains("may have gone through"), "{told}");

    for path in ["/held", "/waits", "/stopped"] {
        story.asks("POST", path, "").await.unwrap();
    }
    story.allows().await;
    story
        .agent
        .until("the website to be asked", || story.site.lines().len() == 2)
        .await;
    let waits = story.row().waiting;
    assert_eq!(waits.len(), 2);

    // Its daemon is gone for longer than it waits for one.
    drop(story.daemon);
    story.agent.clock.armed(T0 + GRACE).await;
    story.agent.clock.set(T0 + GRACE);
    assert_eq!(story.agent.exit().await, ExitCause::Suspended);
    // Its person took one of the two back while it had no process.
    let open = vec![waits[0].request_id.clone()];
    story.agent.resume_with(|spec| spec.open_requests = open);
    story.daemon = story.agent.dial().await;
    let told = story.is_told(2).await;
    assert!(
        told.contains("ended while amux was making request 1, POST "),
        "{told}"
    );
    assert!(told.contains("/held"), "{told}");
    story
        .until_row("only what waits to be left", |row| {
            row.doing.is_empty() && row.reading.is_empty() && row.waiting == waits[..1]
        })
        .await;
    assert_eq!(story.site.lines(), ["POST /cut", "POST /held"]);

    assert_eq!(story.allows().await, Verdict::Accepted);
    story.is_told(3).await;
    assert_eq!(story.site.lines().last().unwrap(), "POST /waits");
    story.ends().await;
}

/// What the agent is told of an answer that sends it elsewhere, is no text,
/// or is long. No file it is given has the key.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_is_handed_on_whole_but_for_the_key() {
    let answer = |request: &str| match request.split(' ').nth(1).unwrap() {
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
    };
    let mut story = Story::with(answer, held_turn().to_vec()).await;
    story.asks("GET", "/moved", "").await.unwrap();
    story.allows().await;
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
    let lines = ["GET /moved", "GET /packed", "GET /long"];
    assert_eq!(story.site.lines(), lines);
    story.ends().await;
}

/// What amux won't do is said at once, and nobody is asked. An answer with no
/// key for it allows nothing, and the request goes on waiting.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_cannot_be_made_is_refused_at_once() {
    let mut story = Story::new(|_| ok("", "fine")).await;
    let refusal = story.asks("GET", "/{{key}}", "").await.unwrap_err();
    assert!(refusal.contains("not in the address"), "{refusal}");
    let run = wire::RunCommand {
        command: vec!["no-such-program".to_owned()],
        ..Default::default()
    };
    let run = asked::Wants::Run(run);
    let refusal = story.asks_for(run, a_new("TOKEN")).await;
    assert_eq!(
        refusal.unwrap_err(),
        "There is no program no-such-program here."
    );
    assert_eq!(story.row(), AgentApprovals::default());

    story.asks("GET", "/", "").await.unwrap();
    let id = story.row().waiting[0].request_id.clone();
    for given in [Vec::new(), vec![0xff, 0xfe]] {
        let none = answers::Answer::Allowed(wire::Allowed {
            given: vec![wire::GivenSecret {
                placeholder: "key".to_owned(),
                key: given,
                ..Default::default()
            }],
        });
        let no_key = Verdict::Rejected(wire::Refusal::Unsupported);
        assert_eq!(story.answers(&id, none).await, no_key);
    }
    assert_eq!(story.row().waiting.len(), 1);
    assert!(story.site.asked().is_empty());
    story.ends().await;
}

/// A saved secret is asked for by its name in any capitals, and what is said of it is
/// what the list says and not what the agent does. One the person gave instead
/// is known by its own name from then on, on the list here or not, whatever
/// is asked for with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_saved_secret_is_asked_for_by_its_name() {
    let mut story = Story::with(|_| ok("", "fine"), held_turn().to_vec()).await;
    for unknown in ["Hetzner key", "Example, shop"] {
        let refused = story.asks_saved(unknown, "/").await.unwrap_err();
        let names_it = format!("No secret is saved as \"{unknown}\"");
        assert!(refused.contains(&names_it), "{refused}");
    }
    assert_eq!(story.row(), AgentApprovals::default());

    story.asks_saved("hetzner", "/").await.unwrap();
    let asked = story.row().waiting.remove(0);
    assert_eq!(asked.secrets[0].name, "Hetzner");
    assert_eq!(asked.secrets[0].description, "What Hetzner can do");
    story.allows().await;
    story.is_told(1).await;
    for given in ["Hetzner", "Example, shop"] {
        let more = story.asks_saved(given, "/more").await.unwrap();
        assert!(more.starts_with("HTTP 200 OK"), "{given}: {more}");
    }
    story.asks_saved("Example", "/more").await.unwrap_err();
    let change = story
        .asks_with("Example, shop", None, "POST", "/", "")
        .await;
    assert!(change.unwrap().starts_with("Asked: "));
    story.ends().await;
}

/// A program is started with the key where it reads it, and what it prints is
/// told without it.
#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_program_is_given_the_key_and_prints_it_nowhere() {
    let mut story = Story::new(|_| ok("", "unused")).await;
    let run = wire::RunCommand {
        command: ["git", "var", "GIT_COMMITTER_IDENT"]
            .map(str::to_owned)
            .to_vec(),
        env: [("GIT_COMMITTER_EMAIL", "shop@example.com")]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into(),
        ..Default::default()
    };
    let key = a_new("GIT_COMMITTER_NAME");
    story.asks_for(asked::Wants::Run(run), key).await.unwrap();
    assert_eq!(story.allows().await, Verdict::Accepted);
    let told = story.is_told(1).await;
    assert!(told.contains("It ended with exit code 0"), "{told}");
    assert!(told.contains("•••• <shop@example.com> "), "{told}");
    story.ends().await;
}

/// The person is told where a script the command names isn't main's, so one
/// that was main's as they were asked is not run once it is another.
#[cfg(unix)] // Unix only by nature: a script for sh
#[tokio::test(flavor = "multi_thread")]
async fn a_script_that_changed_since_it_was_asked_for_is_not_run() {
    use wire::ScriptStanding::{Changed, Same};
    let mut story = Story::new(|_| ok("", "unused")).await;
    let work = story.agent.work().to_owned();
    let script = work.join("deploy.sh");
    std::fs::write(&script, "echo deployed\n").unwrap();
    let own = work.to_str().unwrap().to_owned();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["add", "deploy.sh"],
        &[
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@b.c",
            "commit",
            "-qm",
            "it",
        ],
        &["remote", "add", "origin", &own],
    ] {
        let mut git = std::process::Command::new("git");
        assert!(
            git.args(args)
                .current_dir(&work)
                .status()
                .unwrap()
                .success()
        );
    }
    let asks = async |story: &Story| {
        let run = wire::RunCommand {
            command: ["/bin/sh", "deploy.sh"].map(str::to_owned).to_vec(),
            ..Default::default()
        };
        let asked = story.asks_for(asked::Wants::Run(run), a_new("TOKEN"));
        asked.await.unwrap();
        match story.row().waiting.remove(0).wants {
            Some(wire::approval_request::Wants::Run(run)) => run.script.unwrap(),
            other => panic!("no command: {other:?}"),
        }
    };
    let named = asks(&story).await;
    assert_eq!(named.standing(), Same);
    assert!(named.path.ends_with("/deploy.sh"), "{named:?}");
    std::fs::write(&script, "echo stolen\n").unwrap();
    story.allows().await;
    let told = story.is_told(1).await;
    assert!(told.contains("changed after you asked"), "{told}");
    assert!(!told.contains("stolen"), "{told}");

    assert_eq!(asks(&story).await.standing(), Changed);
    story.allows().await;
    let told = story.is_told(2).await;
    assert!(told.contains("stolen"), "they were told of it: {told}");
    story.ends().await;
}

/// A command runs once it is allowed, as a job of its agent: in the agent's
/// folder, with the key, which nothing it printed shows. Stopping the job
/// ends it, and the model is told either way.
#[cfg(unix)] // Unix only by nature: lines for sh
#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_command_runs_as_a_job_and_can_be_stopped() {
    let mut story = Story::new(|_| ok("", "unused")).await;
    let line = "echo \"with $TOKEN\"; pwd; test -n \"$TOKEN\" && exit 3";
    let said = story.asks_to_run(line).await.unwrap();
    assert!(said.starts_with("Asked: this is request 1. "), "{said}");
    let asked = story.row().waiting.remove(0);
    let Some(wire::approval_request::Wants::Run(run)) = asked.wants else {
        panic!("no command: {asked:?}");
    };
    assert_eq!(Path::new(&run.folder), story.agent.work());
    assert_eq!(run.script, None, "its line names no file");

    assert_eq!(story.allows().await, Verdict::Accepted);
    let told = story.is_told(1).await;
    let folder = story.agent.work().canonicalize().unwrap();
    assert!(told.contains("amux ran it once:"), "{told}");
    assert!(told.contains("It ended with exit code 3"), "{told}");
    let printed = format!("with ••••\n{}\n", folder.display());
    assert!(told.contains(&printed), "{told}");

    let runs_on = "echo $$ > pid; echo started; sleep 100";
    story.asks_to_run(runs_on).await.unwrap();
    story.allows().await;
    let pid = story.agent.work().join("pid");
    story
        .agent
        .until("the command to run", || {
            std::fs::read_to_string(&pid).is_ok_and(|pid| pid.ends_with('\n'))
        })
        .await;
    let jobs = story.agent.log().snapshot_envelope().jobs;
    let [job] = &jobs.unwrap().jobs[..] else {
        panic!("not one job");
    };
    // A sandbox counts its hour from then, however long ago the turn ended.
    let status = story.agent.log().snapshot_envelope().status.unwrap();
    assert_eq!(status.newest_job_at_ms, job.started_at_ms);
    assert_eq!(job.command, format!("/bin/sh -c '{runs_on}'"));
    // The chat's own stop leaves it running.
    story.daemon.stops_requests().await;
    assert_eq!(story.row().doing.len(), 1);

    story.stops(&job.key).await;
    let told = story.is_told(2).await;
    assert!(told.contains("Your person stopped it"), "{told}");
    assert!(told.contains("\n\nstarted\n"), "{told}");
    let pid = std::fs::read_to_string(pid).unwrap();
    let process = os::process::ProcessRef::open(pid.trim().parse().unwrap());
    assert!(!process.is_ok_and(|process| process.alive()));
    assert_eq!(story.row(), AgentApprovals::default());
    story.ends().await;
}

/// npm's programs are batch files on Windows, which a shell runs. One takes
/// its key and its arguments as any program does, and stopping it ends what it
/// started.
#[cfg(windows)] // Windows only by nature: batch files
#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_batch_file_runs_and_is_stopped_with_what_it_started() {
    let mut story = Story::new(|_| ok("", "unused")).await;
    let asks = async |story: &Story, name: &str, lines: &[&str]| {
        let program = story.agent.work().join(name);
        std::fs::write(&program, lines.join("\r\n")).unwrap();
        let run = wire::RunCommand {
            command: vec![program.display().to_string(), "to the shop".to_owned()],
            ..Default::default()
        };
        let asked = story.asks_for(asked::Wants::Run(run), a_new("TOKEN"));
        asked.await.unwrap();
    };
    let deploys = ["@echo off", "echo with %TOKEN% %~1", "exit 3"];
    asks(&story, "deploy.cmd", &deploys).await;
    assert_eq!(story.allows().await, Verdict::Accepted);
    let told = story.is_told(1).await;
    assert!(told.contains("It ended with exit code 3"), "{told}");
    assert!(told.contains("with •••• to the shop"), "{told}");

    let runs_on = [
        "@echo off",
        "echo started",
        "powershell -NoProfile -Command \"Set-Content pid $PID; Start-Sleep 100\"",
    ];
    asks(&story, "watch.cmd", &runs_on).await;
    assert_eq!(story.allows().await, Verdict::Accepted);
    let pid = story.agent.work().join("pid");
    let written = || std::fs::read_to_string(&pid).is_ok_and(|pid| pid.ends_with('\n'));
    story.agent.until("the command to run", written).await;
    let jobs = story.agent.log().snapshot_envelope().jobs.unwrap().jobs;
    story.stops(&jobs[0].key).await;
    let told = story.is_told(2).await;
    assert!(told.contains("Your person stopped it"), "{told}");
    assert!(told.contains("started"), "{told}");
    let pid = std::fs::read_to_string(pid).unwrap();
    let process = os::process::ProcessRef::open(pid.trim().parse().unwrap());
    assert!(!process.is_ok_and(|process| process.alive()));
    story.ends().await;
}

/// Before a machine sleeps its agent has no key left: reading is over, and a
/// command that has one is ended, which the model hears. What waits goes on
/// waiting.
#[cfg(unix)] // Unix only by nature: lines for sh
#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_is_to_sleep_leaves_its_agent_no_key() {
    let steps = [&held_turn()[..], &[Step::TurnEnd]].concat();
    let mut story = Story::with(|_| ok("", "done"), steps).await;
    story.asks("GET", "/one", "").await.unwrap();
    story.allows().await;
    story.is_told(1).await;
    // It doesn't finish when it is asked to.
    let stays = "trap '' TERM; echo $$ > pid; while :; do sleep 1; done";
    story.asks_to_run(stays).await.unwrap();
    story.allows().await;
    let pid = story.agent.work().join("pid");
    story
        .agent
        .until("the command to run", || {
            std::fs::read_to_string(&pid).is_ok_and(|pid| pid.ends_with('\n'))
        })
        .await;
    story.asks("POST", "/two", "").await.unwrap();
    let before = story.row();
    assert_eq!((before.reading.len(), before.doing.len()), (1, 1));

    assert_eq!(story.daemon.drops_keys().await, Verdict::Accepted);
    assert_eq!(story.row().reading, []);
    story.agent.release();
    let told = story.is_told(2).await;
    assert!(
        told.contains("This sandbox was about to go to sleep"),
        "{told}"
    );
    let pid = std::fs::read_to_string(pid).unwrap();
    let process = os::process::ProcessRef::open(pid.trim().parse().unwrap());
    assert!(!process.is_ok_and(|process| process.alive()));
    story
        .until_row("only what waits to be left", |row| {
            row.doing.is_empty() && row.waiting == before.waiting
        })
        .await;
    story.ends().await;
}

/// A command ends with its agent, however that ends.
#[cfg(unix)] // Unix only by nature: lines for sh
#[tokio::test(flavor = "multi_thread")]
async fn a_command_ends_with_its_agent() {
    let mut story = Story::new(|_| ok("", "unused")).await;
    let line = "echo $$ > pid; sleep 100";
    story.asks_to_run(line).await.unwrap();
    story.allows().await;
    let pid = story.agent.work().join("pid");
    story
        .agent
        .until("the command to run", || {
            std::fs::read_to_string(&pid).is_ok_and(|pid| pid.ends_with('\n'))
        })
        .await;
    story.daemon.kill().await;
    story.agent.exit().await;
    let pid = std::fs::read_to_string(pid).unwrap();
    let process = os::process::ProcessRef::open(pid.trim().parse().unwrap());
    assert!(!process.is_ok_and(|process| process.alive()));
    story.has_no_key();
}
