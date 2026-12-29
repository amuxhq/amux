//! What the agent's process does with its person's keys.
//!
//! The keys are here and nowhere else, in memory, each for as long as the
//! agent's core says that it may still be used. The core decides everything
//! about a request but holds no key: what it has names the answer that brought
//! one ([`KeyRef`]). Here a request is made or a command run, and what came of
//! it goes back to the core, or to the tool that waits for it.

mod commands;
mod websites;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use interpret::{EndWhy, KeyRef, KeyUse, RequestId};
use secret_core::Key;
use tokio::sync::{mpsc, oneshot};
use tokio::task::{AbortHandle, JoinSet};
use wire::approval_request::Wants;
use wire::{
    AgentSpec, ApprovalEnd, ApprovalRequest, AskApprovalRequest, CtlFrame, GiveSecret,
    ProjectScript, RequestDone, RequestMade, RunCommand, WantedSecret, answer_approval_request,
    ask_approval_request, ctl_frame,
};

use self::commands::{Command, Give, KeyFiles};
pub use self::websites::{Websites, client};
use crate::tools;

/// How long a website has to answer a request that a tool waits for, whose
/// provider gives it about a minute.
const WHILE_IT_WAITS: Duration = Duration::from_secs(50);
/// The same for one nobody waits for.
const WITHIN: Duration = Duration::from_secs(5 * 60);

/// What the model reads of a request: what came of it or of asking, or why
/// not.
pub(crate) type Said = Result<String, String>;

pub(crate) struct Requests {
    dir: PathBuf,
    spec: Arc<AgentSpec>,
    websites: Websites,
    files: Arc<KeyFiles>,
    /// By the answer that brought them.
    keys: HashMap<RequestId, BTreeMap<String, Key>>,
    /// The tools that wait, by their request.
    asking: HashMap<Vec<u8>, Asking>,
    /// What ends each of the commands that run.
    running: HashMap<Vec<u8>, oneshot::Sender<EndWhy>>,
    under_way: JoinSet<()>,
    over: mpsc::UnboundedSender<RequestDone>,
}

struct Asking {
    answer: oneshot::Sender<Said>,
    /// The request that is made for it.
    made: Option<AbortHandle>,
}

impl Requests {
    /// Those of the agent in `dir`. Each that is over is sent on `over`, for
    /// [`Requests::is_over`].
    pub fn new(
        dir: &Path,
        spec: &AgentSpec,
        websites: Websites,
        over: mpsc::UnboundedSender<RequestDone>,
    ) -> Self {
        Self {
            dir: dir.to_owned(),
            spec: Arc::new(spec.clone()),
            websites,
            files: Arc::new(KeyFiles::new(dir)),
            keys: HashMap::new(),
            asking: HashMap::new(),
            running: HashMap::new(),
            under_way: JoinSet::new(),
            over,
        }
    }

    /// Takes the keys out of a person's answer before the core sees it. One
    /// that is no key goes with what it was given for, so that the core
    /// refuses the answer.
    pub fn takes_keys(&mut self, frame: &mut CtlFrame) {
        let Some(ctl_frame::Of::AnswerApproval(answer)) = &mut frame.of else {
            return;
        };
        let Some(answer_approval_request::Answer::Allowed(allowed)) = &mut answer.answer else {
            return;
        };
        let mut keys = BTreeMap::new();
        allowed.given.retain_mut(|one| {
            let bytes = zeroize::Zeroizing::new(std::mem::take(&mut one.key));
            let key = Key::new(&bytes);
            let is_one = key.is_some();
            keys.extend(key.map(|key| (one.placeholder.clone(), key)));
            is_one
        });
        if let Ok(id) = RequestId::try_from(answer.request_id.as_slice()) {
            // A second answer to one changes nothing.
            self.keys.entry(id).or_insert(keys);
        }
    }

    /// Forgets every key but those these answers brought.
    pub fn keeps_only(&mut self, in_use: impl FnOnce() -> Vec<RequestId>) {
        if !self.keys.is_empty() {
            let in_use = in_use();
            self.keys.retain(|id, _| in_use.contains(id));
        }
    }

    /// The tool that asks for `request_id` waits on `answer`.
    pub fn asks(&mut self, request_id: Vec<u8>, answer: oneshot::Sender<Said>) {
        self.asking
            .insert(request_id, Asking { answer, made: None });
    }

    pub fn does(&mut self, what: KeyUse) {
        while self.under_way.try_join_next().is_some() {}
        match what {
            KeyUse::Do {
                request,
                keys,
                tool_waits,
            } => self.begins(*request, &keys, tool_waits),
            KeyUse::Tell { request_id, said } => {
                if let Some(asking) = self.asking.remove(&request_id) {
                    let _ = asking.answer.send(said);
                }
            }
            KeyUse::End { request_id, why } => {
                if let Some(running) = self.running.remove(&request_id) {
                    let _ = running.send(why);
                }
            }
            KeyUse::EndForTools => {
                let made = |asking: &Asking| asking.made.is_some();
                let ended = self.asking.extract_if(|_, asking| made(asking));
                for (_, asking) in ended {
                    asking.made.inspect(AbortHandle::abort);
                    let said = "Your person stopped it. It may have gone through.";
                    let _ = asking.answer.send(Err(said.to_owned()));
                }
            }
        }
    }

    fn begins(
        &mut self,
        request: ApprovalRequest,
        keys: &BTreeMap<String, KeyRef>,
        tool_waits: bool,
    ) {
        let key = |(placeholder, from): (&String, &KeyRef)| {
            let key = self.keys.get(&from.answer)?.get(&from.placeholder)?;
            Some((placeholder.clone(), key.clone()))
        };
        let keys: BTreeMap<_, _> = keys.iter().filter_map(key).collect();
        let request_id = request.request_id.clone();
        let (stop, stopped) = oneshot::channel();
        let doing = Doing {
            dir: self.dir.clone(),
            spec: self.spec.clone(),
            websites: self.websites.clone(),
            files: self.files.clone(),
            within: if tool_waits { WHILE_IT_WAITS } else { WITHIN },
        };
        if let Some(Wants::Run(_)) = request.wants {
            self.running.insert(request_id.clone(), stop);
        }
        let over = self.over.clone();
        let asking = request_id.clone();
        let made = self.under_way.spawn(async move {
            let (end, text) = doing.does(request, keys, stopped).await;
            let _ = over.send(RequestDone {
                request_id,
                end: end.into(),
                text,
            });
        });
        if let Some(asking) = self.asking.get_mut(&asking) {
            asking.made = Some(made);
        }
    }

    /// One that was under way is over. Answered to the tool that waits for it,
    /// or else what the core is to hear.
    pub fn is_over(&mut self, done: RequestDone) -> Option<RequestDone> {
        self.running.remove(&done.request_id);
        match self.asking.remove(&done.request_id) {
            Some(asking) => {
                let _ = asking.answer.send(Ok(done.text));
                None
            }
            None => Some(done),
        }
    }

    /// Ends all that is under way, and with it every file a key is in.
    pub async fn end(&mut self) {
        self.keys.clear();
        self.under_way.shutdown().await;
    }
}

/// What one request is done with.
struct Doing {
    dir: PathBuf,
    spec: Arc<AgentSpec>,
    websites: Websites,
    files: Arc<KeyFiles>,
    within: Duration,
}

impl Doing {
    async fn does(
        self,
        request: ApprovalRequest,
        mut keys: BTreeMap<String, Key>,
        stopped: oneshot::Receiver<EndWhy>,
    ) -> (ApprovalEnd, String) {
        match request.wants {
            Some(Wants::Website(asked)) => {
                let answer = self.websites.ask(&asked, &keys, self.within, &self.dir);
                (ApprovalEnd::Allowed, answer.await)
            }
            Some(Wants::Run(run)) if changed_since(&run).await => {
                let said = "The script it names was changed after you asked, so it was not run. \
                            Ask again: your person is told that it changed.";
                (ApprovalEnd::Allowed, said.to_owned())
            }
            Some(Wants::Run(run)) => {
                let give = |one: WantedSecret| {
                    let key = keys.remove(&one.placeholder)?;
                    let give = match one.give() {
                        GiveSecret::Unspecified | GiveSecret::Variable => {
                            Give::Variable(one.placeholder)
                        }
                        GiveSecret::File => Give::File(one.placeholder),
                        GiveSecret::Input => Give::Input,
                    };
                    Some((give, key))
                };
                let command = Command {
                    program: started_by(&run),
                    keys: request.secrets.into_iter().filter_map(give).collect(),
                    arguments: run.command.into_iter().skip(1).collect(),
                    folder: run.folder.into(),
                    vars: run.env.into_iter().collect(),
                };
                let stopped = async {
                    match stopped.await {
                        Ok(why) => why,
                        // It is only that the command is over.
                        Err(_) => std::future::pending().await,
                    }
                };
                let ran = command.run(&self.spec, &self.dir, &self.files, stopped);
                let ran = ran.await;
                let end = match ran.stopped {
                    Some(EndWhy::Person) => ApprovalEnd::Stopped,
                    Some(EndWhy::Sleep) => ApprovalEnd::CutOff,
                    None => ApprovalEnd::Allowed,
                };
                (end, ran.text)
            }
            None => (ApprovalEnd::Allowed, "There was nothing to do.".to_owned()),
        }
    }
}

/// The file its person was shown, or, where they were shown a name alone, the
/// one that name starts in a terminal of theirs.
fn started_by(run: &RunCommand) -> PathBuf {
    let name = run.command.first().map_or("", String::as_str);
    match run.program.as_str() {
        "" => usual(name).unwrap_or_else(|| name.into()),
        program => program.into(),
    }
}

fn usual(name: &str) -> Option<PathBuf> {
    os::paths::Lookup::new(&BTreeMap::new()).find(name.as_ref())
}

/// What the tool server asked for, as its person will be shown it, or why
/// nobody is asked, in words for the model.
pub(crate) async fn made(
    dir: &Path,
    spec: &AgentSpec,
    asked: AskApprovalRequest,
) -> Result<RequestMade, String> {
    let mut secrets = asked.secrets;
    let unknown = fills_in(dir, &mut secrets).await?;
    let wants = match asked.wants {
        Some(ask_approval_request::Wants::Website(website)) => {
            let website = secret_core::website(website, &secrets, &asked.why);
            Wants::Website(website.map_err(|why| why.to_string())?)
        }
        Some(ask_approval_request::Wants::Run(run)) => {
            Wants::Run(runs(spec, run, &secrets, &asked.why).await?)
        }
        None => return Err("it asks for nothing".to_owned()),
    };
    Ok(RequestMade {
        request: Some(ApprovalRequest {
            request_id: uuid::Uuid::new_v4().into_bytes().to_vec(),
            from: None,
            wants: Some(wants),
            secrets,
            why: asked.why,
            // The driver's clock says when.
            asked_at_ms: 0,
        }),
        unknown: unknown.unwrap_or_default(),
    })
}

/// A command as it will be run: in the agent's folder where it names none, and
/// with the program its agent would start by that name.
async fn runs(
    spec: &AgentSpec,
    mut run: RunCommand,
    secrets: &[WantedSecret],
    why: &str,
) -> Result<RunCommand, String> {
    let folder = Path::new(&spec.folder).join(&run.folder);
    if !folder.is_dir() {
        return Err(format!("There is no folder {}.", folder.display()));
    }
    run.folder = folder.display().to_string();
    let name = run.command.first().map_or("", String::as_str);
    let lookup = os::paths::Lookup::new(&spec.provider_env);
    let (program, usual) = match Path::new(name).components().count() {
        0 | 1 => (lookup.find(name.as_ref()), usual(name)),
        _ => (lookup.find(folder.join(name).as_os_str()), None),
    };
    let program = program.as_deref();
    let run = secret_core::command(run, secrets, Some(why), program, usual.as_deref());
    let mut run = run.map_err(|why| why.to_string())?;
    if let Some(program) = program {
        run.script = crate::script::named_by(&run, program).await;
    }
    Ok(run)
}

/// Whether the script its person was told nothing of, as it was main's, is
/// another by now.
async fn changed_since(run: &RunCommand) -> bool {
    use wire::ScriptStanding::{Changed, NotInGit, Same};
    if run.script.as_ref().map(ProjectScript::standing) != Some(Same) {
        return false;
    }
    let now = crate::script::named_by(run, &started_by(run)).await;
    now.is_none_or(|now| matches!(now.standing(), Changed | NotInGit))
}

/// Puts what is said of each saved secret beside its name, written as the
/// person did, for one who answers once it is deleted. Answers the first that isn't saved, where this
/// computer knows which are.
async fn fills_in(dir: &Path, wanted: &mut [WantedSecret]) -> Result<Option<String>, String> {
    if wanted.iter().all(|one| one.new.is_some()) {
        return Ok(None);
    }
    let listed = tools::listed_secrets(dir).await?;
    let mut unknown = None;
    for one in wanted.iter_mut().filter(|one| one.new.is_none()) {
        let mut all = listed.secrets.iter();
        match all.find(|listed| listed.name.eq_ignore_ascii_case(&one.name)) {
            Some(listed) => {
                one.name.clone_from(&listed.name);
                one.description.clone_from(&listed.description);
            }
            None => {
                one.description.clear();
                if listed.not_shared {
                    continue;
                }
                unknown.get_or_insert_with(|| one.name.clone());
            }
        }
    }
    Ok(unknown)
}
