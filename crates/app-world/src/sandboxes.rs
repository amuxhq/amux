//! A daemon's sandboxes as a test scripts them: there is no provider here,
//! so what the daemon says of them is what the test makes it say, and what
//! it is asked is kept for the test to look at.

pub mod shown;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use std::task::Poll;

use app_core::kit::{Request, Response};
use futures_util::StreamExt as _;
use futures_util::stream::{poll_fn, unfold};
use wire::connect_sandbox_provider_response::Event as Connected;
use wire::program_sign_in_card::State as Card;
use wire::to_replace::What;
use wire::{connect_sandbox_provider_request, sign_in_program_request};

use crate::answer::one;
use crate::carry::{Answering, Written};
use crate::here::Here;

/// The address of the page a key is made on, whichever the provider.
pub const KEY_PAGE: &str = "https://provider.invalid/keys";

/// What a test makes of one device's sandboxes, and what was asked of them.
#[derive(Default)]
pub struct Sandboxes {
    /// Whether the daemon runs them at all.
    pub on: bool,
    pub said: wire::SubscribeSandboxesResponse,
    /// The keys a provider takes; any other is refused.
    pub keys: BTreeSet<String>,
    /// What each program's sign-in shows, step by step: the next once
    /// something is typed.
    pub sign_ins: BTreeMap<String, Vec<Card>>,
    pub files: BTreeMap<String, wire::FindFilesResponse>,
    /// What is in each text kept for sandboxes; one that is not here is not
    /// written yet.
    pub texts: Vec<(wire::shared_file_name::Name, String)>,
    /// What the agents of the device in hand are told, and their skills.
    pub personal: wire::FindPersonalResponse,
    /// The branches and pull requests of a repository or folder; one that
    /// is not here is answered as a device that knows no such call does.
    pub start_points: BTreeMap<String, wire::ListStartPointsResponse>,
    /// What their GitHub account opens, those pushed to last first.
    pub on_github: Vec<wire::GitHubRepository>,
    /// Why GitHub names none.
    pub github_trouble: wire::GitHubTrouble,
    /// Only what the checkout knows is ever said of them.
    pub github_is_silent: bool,
    /// What each sandbox would lose.
    pub holds: BTreeMap<Vec<u8>, wire::PreviewDeleteSandboxResponse>,
    /// What a device unpaired everywhere held.
    pub to_replace: Vec<What>,
    /// Why the next change is not made, once.
    pub refuses: Option<String>,
    /// Why this one, a sandbox itself, can't be woken: a shell, folder or
    /// review asked of it is refused with it.
    pub cannot_wake: Option<String>,
    /// Every change asked for, oldest first.
    pub asked: Vec<Request>,
    /// The sandboxes wanted awake just now.
    pub awake: Vec<Vec<u8>>,
    /// What the device says of being a computer for them, on its own entry.
    pub computer: Option<wire::SandboxesOnHost>,
    /// The password `sudo` takes there.
    pub sudo: String,
    /// Paired machines its fleet lists as its sandboxes, and whether each
    /// is asleep.
    pub(crate) hosts: BTreeMap<Vec<u8>, bool>,
    version: u64,
}

pub(crate) type Kept = Rc<RefCell<Sandboxes>>;

impl Sandboxes {
    pub(crate) fn change(&mut self, change: impl FnOnce(&mut Self)) {
        change(self);
        self.version += 1;
    }

    /// Says of the hosts that are sandboxes that they are.
    pub(crate) fn marks(&self, event: &mut wire::InventoryEvent) {
        use wire::host_entry::Standing;
        use wire::inventory_event::Of;
        use wire::trusted::Reach;
        let mark = |entry: &mut wire::HostEntry| {
            let Some(asleep) = self.hosts.get(entry.host_id()).copied() else {
                return;
            };
            if let Some(Standing::Trusted(trusted)) = &mut entry.standing {
                trusted.sandbox = true;
                if asleep {
                    trusted.reach = Some(Reach::Asleep(wire::Asleep::default()));
                    trusted.current = false;
                }
            }
        };
        if let Some(Of::Host(entry)) = &mut event.of {
            mark(entry);
        }
    }
}

pub(crate) fn no_such_service() -> wire::Error {
    wire::Error::new(wire::ErrorCode::Unimplemented, wire::HOST_NEEDS_UPDATE)
}

pub(crate) fn refused(words: impl Into<String>) -> wire::Error {
    wire::Error::new(wire::ErrorCode::FailedPrecondition, words.into())
}

/// The next message the app says on a call that goes both ways.
async fn said(written: &Written) -> Request {
    std::future::poll_fn(|_| match written.borrow_mut().pop_front() {
        Some(said) => Poll::Ready(said),
        None => Poll::Pending,
    })
    .await
}

/// Answers a call about sandboxes; None for any other.
pub(crate) fn answer(
    here: &Here,
    request: Request,
    written: Written,
) -> Result<Answering, Request> {
    let kept = here.shell.sandboxes.clone();
    let on = kept.borrow().on;
    if let Request::ListStartPoints(list) = &request
        && let Some(wire::list_start_points_request::Of::Folder(folder)) = &list.of
        && here.shell.asked_about(folder)
    {
        here.nudge();
    }
    let is_theirs = matches!(
        request,
        Request::Sandboxes(_)
            | Request::ConnectSandboxProvider(_)
            | Request::SignInProgram(_)
            | Request::CheckPrograms(_)
            | Request::UpdateProgram(_)
            | Request::WantAwake(_)
            | Request::FindFiles(_)
            | Request::FindFile(_)
            | Request::FindPersonal(_)
            | Request::ReadSharedFile(_)
            | Request::SaveSharedFile(_)
            | Request::ImportPersonal(_)
            | Request::PreviewDeleteSandbox(_)
            | Request::DisconnectSandboxProvider(_)
            | Request::ReadProviderUsage(_)
            | Request::StartTask(_)
            | Request::AnswerSetUp(_)
            | Request::BuildCleanCopy(_)
            | Request::ForgetSetUp(_)
            | Request::SetRepositorySize(_)
            | Request::UseBiggerMachine(_)
            | Request::RunElsewhere(_)
            | Request::SleepNow(_)
            | Request::DeleteSandbox(_)
            | Request::ShareFiles(_)
            | Request::ForgetSharedFile(_)
            | Request::SetDeviceYours(_)
            | Request::RecoverUnknownMachine(_)
            | Request::DeleteUnknownMachine(_)
            | Request::ListStartPoints(_)
            | Request::ListGitHubRepositories(_)
            | Request::SetUpSandboxes(_)
            | Request::ChangeSandboxes(_)
            | Request::TurnOffSandboxes(_)
    );
    if !is_theirs {
        let of_a_tool = matches!(
            request,
            Request::CreateTerminal(_) | Request::ListFolder(_) | Request::OpenReview(_)
        );
        let cannot_wake = kept.borrow().cannot_wake.clone().filter(|_| of_a_tool);
        return match cannot_wake {
            Some(why) => Ok(one(async { Err(refused(why)) })),
            None => Err(request),
        };
    }
    let of_a_computer = matches!(
        request,
        Request::SetUpSandboxes(_) | Request::ChangeSandboxes(_) | Request::TurnOffSandboxes(_)
    );
    let of_a_program = matches!(
        request,
        Request::SignInProgram(_) | Request::CheckPrograms(_) | Request::UpdateProgram(_)
    );
    if !on && !of_a_computer && !of_a_program {
        return Ok(one(async { Err(no_such_service()) }));
    }
    macro_rules! done {
        ($call:ident) => {{
            let refuses = {
                let mut kept = kept.borrow_mut();
                kept.asked.push(request.clone());
                kept.refuses.take()
            };
            one(async move {
                match refuses {
                    Some(words) => Err(refused(words)),
                    None => Ok(Response::$call(Box::default())),
                }
            })
        }};
    }
    Ok(match &request {
        Request::Sandboxes(_) => {
            let mut told = None;
            Box::pin(poll_fn(move |_| {
                let kept = kept.borrow();
                if told == Some(kept.version) {
                    return Poll::Pending;
                }
                told = Some(kept.version);
                let said = Response::Sandboxes(Box::new(kept.said.clone()));
                Poll::Ready(Some(Ok(said)))
            }))
        }
        Request::WantAwake(want) => {
            // Held for as long as the call is.
            struct Wanted(Kept, Vec<u8>);
            impl Drop for Wanted {
                fn drop(&mut self) {
                    let mut kept = self.0.borrow_mut();
                    let at = kept.awake.iter().position(|id| *id == self.1);
                    at.map(|at| kept.awake.remove(at));
                }
            }
            kept.borrow_mut().awake.push(want.sandbox_id.clone());
            // How it stood before it was asked for is no answer.
            let mut told = Some(kept.borrow().version);
            let wanted = Wanted(kept, want.sandbox_id.clone());
            Box::pin(poll_fn(move |_| {
                let Wanted(kept, id) = &wanted;
                let kept = kept.borrow();
                let mut sandboxes = kept.said.sandboxes.iter();
                let stands = sandboxes.find(|one| one.sandbox_id == *id);
                let Some(stands) = stands.filter(|_| told != Some(kept.version)) else {
                    return Poll::Pending;
                };
                told = Some(kept.version);
                let said = wire::WantAwakeResponse {
                    power: stands.power,
                    trouble: stands.trouble,
                };
                Poll::Ready(Some(Ok(Response::WantAwake(Box::new(said)))))
            }))
        }
        Request::ConnectSandboxProvider(first) => {
            let step = first.step.clone();
            Box::pin(
                unfold(
                    (kept, written, step, false),
                    async |(kept, written, step, over)| {
                        use connect_sandbox_provider_request::Step;
                        if over {
                            return None;
                        }
                        let step = match step {
                            Some(step) => step,
                            None => loop {
                                if let Request::ConnectSandboxProvider(next) = said(&written).await
                                    && let Some(step) = next.step
                                {
                                    break step;
                                }
                            },
                        };
                        let (event, over) = match step {
                            Step::Kind(_) => (Ok(Connected::KeyPage(KEY_PAGE.to_owned())), false),
                            Step::Key(key) if kept.borrow().keys.contains(&key) => {
                                (Ok(Connected::SandboxProviderId(key.into_bytes())), true)
                            }
                            Step::Key(_) => {
                                let words = "This key isn’t one of ours.".to_owned();
                                (Ok(Connected::Refused(words)), false)
                            }
                        };
                        let event = event.map(|event| {
                            let event = Some(event);
                            let said = wire::ConnectSandboxProviderResponse { event };
                            Response::ConnectSandboxProvider(Box::new(said))
                        });
                        Some((event, (kept, written, None, over)))
                    },
                )
                .boxed_local(),
            )
        }
        Request::SignInProgram(first) => {
            use sign_in_program_request::Step;
            let program = match &first.step {
                Some(Step::Begin(begin)) => begin.program.clone(),
                _ => String::new(),
            };
            let pages: VecDeque<_> = {
                let kept = kept.borrow();
                kept.sign_ins
                    .get(&program)
                    .cloned()
                    .unwrap_or_default()
                    .into()
            };
            let first = true;
            Box::pin(
                unfold(
                    (pages, written, first, false),
                    async |(mut pages, written, first, over)| {
                        if over {
                            return None;
                        }
                        if !first {
                            said(&written).await;
                        }
                        let card = pages.pop_front().unwrap_or(Card::Done(true));
                        let over = !matches!(card, Card::Page(_));
                        let card = Some(wire::ProgramSignInCard { state: Some(card) });
                        let said = wire::SignInProgramResponse {
                            card,
                            sign_in: None,
                        };
                        let said = Response::SignInProgram(Box::new(said));
                        Some((Ok(said), (pages, written, false, over)))
                    },
                )
                .boxed_local(),
            )
        }
        // What it finds is on the device's entry, as a test says it there.
        Request::CheckPrograms(_) => one(async { Ok(Response::CheckPrograms(Box::default())) }),
        // It goes on until the app stops listening.
        Request::UpdateProgram(_) => Box::pin(futures_util::stream::pending()),
        Request::FindFiles(find) => {
            let found = kept.borrow().files.get(&find.repository).cloned();
            let found = Response::FindFiles(Box::new(found.unwrap_or_default()));
            one(async move { Ok(found) })
        }
        Request::PreviewDeleteSandbox(look) => {
            let holds = kept.borrow().holds.get(&look.sandbox_id).cloned();
            let holds = Response::PreviewDeleteSandbox(Box::new(holds.unwrap_or_default()));
            one(async move { Ok(holds) })
        }
        Request::ListStartPoints(list) => {
            use wire::list_start_points_request::Of;
            let (Some(Of::Folder(of)) | Some(Of::Repository(of))) = &list.of else {
                return Ok(one(async { Err(no_such_service()) }));
            };
            let kept = kept.borrow();
            let Some(found) = kept.start_points.get(of).cloned() else {
                return Ok(one(async { Err(no_such_service()) }));
            };
            // What the checkout knows, and then what GitHub has too.
            let here = wire::ListStartPointsResponse {
                pull_requests: Vec::new(),
                no_pull_requests: None,
                ..found.clone()
            };
            let said = |found| Ok(Response::ListStartPoints(Box::new(found)));
            let first = futures_util::stream::iter([said(here)]);
            match kept.github_is_silent {
                true => Box::pin(first.chain(futures_util::stream::pending())),
                false => Box::pin(first.chain(futures_util::stream::iter([said(found)]))),
            }
        }
        Request::ListGitHubRepositories(list) => {
            let kept = kept.borrow();
            let query = list.query.to_lowercase();
            let named = kept.on_github.iter();
            let named = named.filter(|one| one.address.contains(&query)).take(100);
            let found = wire::ListGitHubRepositoriesResponse {
                repositories: named.cloned().collect(),
                trouble: kept.github_trouble as i32,
            };
            one(async move { Ok(Response::ListGitHubRepositories(Box::new(found))) })
        }
        Request::DisconnectSandboxProvider(_) => {
            done!(DisconnectSandboxProvider)
        }
        Request::ReadProviderUsage(_) => {
            done!(ReadProviderUsage)
        }
        Request::StartTask(_) => done!(StartTask),
        Request::AnswerSetUp(_) => done!(AnswerSetUp),
        Request::BuildCleanCopy(_) => done!(BuildCleanCopy),
        Request::ForgetSetUp(_) => done!(ForgetSetUp),
        Request::SetRepositorySize(_) => {
            done!(SetRepositorySize)
        }
        Request::UseBiggerMachine(_) => done!(UseBiggerMachine),
        Request::RunElsewhere(_) => done!(RunElsewhere),
        Request::SleepNow(_) => done!(SleepNow),
        Request::DeleteSandbox(_) => done!(DeleteSandbox),
        Request::FindFile(find) => {
            let here = kept.borrow().files.get(&find.repository).cloned();
            let within = here.unwrap_or_default().root;
            let path = find.path.strip_prefix(&within).unwrap_or(&find.path);
            let found = wire::FoundFile {
                path: path.trim_start_matches('/').to_owned(),
                unpicked_because: String::new(),
            };
            let found = wire::FindFileResponse { file: Some(found) };
            one(async move { Ok(Response::FindFile(Box::new(found))) })
        }
        Request::FindPersonal(_) => {
            let found = kept.borrow().personal.clone();
            one(async move { Ok(Response::FindPersonal(Box::new(found))) })
        }
        Request::ReadSharedFile(read) => {
            let name = read.name.as_ref().and_then(|name| name.name.as_ref());
            let kept = kept.borrow();
            let text = kept.texts.iter().find(|(at, _)| Some(at) == name);
            let text = text.map(|(_, text)| text.clone().into_bytes());
            one(async move {
                let contents = text.ok_or_else(|| {
                    let code = wire::ErrorCode::NotFound;
                    wire::Error::new(code, "there is no such file")
                })?;
                let read = wire::ReadSharedFileResponse {
                    contents,
                    executable: false,
                };
                Ok(Response::ReadSharedFile(Box::new(read)))
            })
        }
        Request::SaveSharedFile(_) => done!(SaveSharedFile),
        Request::ImportPersonal(_) => done!(ImportPersonal),
        Request::ShareFiles(_) => done!(ShareFiles),
        Request::ForgetSharedFile(_) => done!(ForgetSharedFile),
        Request::SetDeviceYours(_) => done!(SetDeviceYours),
        Request::RecoverUnknownMachine(_) => done!(RecoverUnknownMachine),
        Request::DeleteUnknownMachine(_) => done!(DeleteUnknownMachine),
        Request::SetUpSandboxes(set_up) => {
            use wire::sandboxes_on_host::Standing;
            use wire::{RootAccess, RootAnswer};
            let mut kept = kept.borrow_mut();
            let root = kept.computer.as_ref().and_then(|at| match &at.standing {
                Some(Standing::Offered(at)) => Some(at.root()),
                _ => None,
            });
            let right = set_up.password.as_ref() == Some(&kept.sudo);
            let outcome = match root {
                Some(RootAccess::Free) => RootAnswer::Started,
                Some(RootAccess::Password) if right => RootAnswer::Started,
                Some(RootAccess::Password) => RootAnswer::WrongPassword,
                _ => RootAnswer::NotAllowed,
            };
            kept.asked.push(request.clone());
            let refuses = kept.refuses.take();
            one(async move {
                let outcome = outcome as i32;
                match refuses {
                    Some(words) => Err(refused(words)),
                    None => Ok(Response::SetUpSandboxes(Box::new(
                        wire::SetUpSandboxesResponse { outcome },
                    ))),
                }
            })
        }
        Request::ChangeSandboxes(_) => done!(ChangeSandboxes),
        Request::TurnOffSandboxes(_) => done!(TurnOffSandboxes),
        other => unreachable!("{:?} is not about sandboxes", other.kind()),
    })
}
