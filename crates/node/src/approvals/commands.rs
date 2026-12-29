//! Commands in this host's terminals that take a key: `amux secret run`.
//!
//! A request lasts as long as the call that asks, so one whose command was
//! ended or whose terminal was closed is gone from every device. The key goes
//! to that call's caller, which becomes the program: nothing of it stays here.

use std::sync::{Arc, Mutex, MutexGuard};

use os::Pid;
use tokio::sync::oneshot;
use wire::approval_request::{From as Asker, Wants};
use wire::{
    AnswerApprovalRequest, ApprovalRequest, AskForCommandRequest, AskForCommandResponse, ErrorCode,
    FromCommand, GivenSecret, ListedSecret, answer_approval_request,
};

use super::{nothing_waits, push};
use crate::api::At;
use crate::grpc::wire_error;
use crate::handle::Host as _;
use crate::runtime::ProfileRuntime;

/// What waits, oldest first.
#[derive(Default)]
pub(crate) struct Commands(Mutex<Vec<Waits>>);

struct Waits {
    request: ApprovalRequest,
    /// None is a no.
    answer: oneshot::Sender<Option<AskForCommandResponse>>,
}

impl Commands {
    fn all(&self) -> MutexGuard<'_, Vec<Waits>> {
        self.0.lock().unwrap()
    }

    pub(crate) fn asked(&self) -> Vec<ApprovalRequest> {
        self.all().iter().map(|one| one.request.clone()).collect()
    }

    fn take(&self, id: &[u8]) -> Option<Waits> {
        let mut all = self.all();
        let at = all.iter().position(|one| one.request.request_id == id)?;
        Some(all.remove(at))
    }
}

/// Takes the request back once nobody waits for it.
struct Held<'a> {
    runtime: &'a ProfileRuntime,
    id: Vec<u8>,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        if self.runtime.commands.take(&self.id).is_some() {
            self.runtime.tell_own_host();
        }
    }
}

impl ProfileRuntime {
    /// Asks the person for what the command of the process `from` takes, and
    /// answers once they have.
    pub(crate) async fn ask_for_command(
        self: &Arc<Self>,
        from: Option<Pid>,
        asked: AskForCommandRequest,
    ) -> Result<AskForCommandResponse, wire::Error> {
        self.no_agent_asks(from).await?;
        let request = self.request_of(asked);
        let (answer, answered) = oneshot::channel();
        {
            let mut all = self.commands.all();
            if all.len() == secret_core::MOST_WAITING {
                let words = "too many commands wait to be allowed on this device already";
                return Err(wire_error(ErrorCode::ResourceExhausted, words));
            }
            all.push(Waits {
                request: request.clone(),
                answer,
            });
        }
        let _held = Held {
            runtime: self,
            id: request.request_id.clone(),
        };
        self.tell_own_host();
        push::wanted_in_a_terminal(self, &request);
        match answered.await {
            Ok(Some(given)) => Ok(given),
            Ok(None) => Err(wire_error(
                ErrorCode::PermissionDenied,
                "you said no, so nothing was run",
            )),
            Err(_) => Err(wire_error(ErrorCode::Unavailable, "amux is stopping")),
        }
    }

    /// It asks for each key by name, whether this device knows of one that is
    /// called so or not: the one that allows it finds the key.
    fn request_of(&self, asked: AskForCommandRequest) -> ApprovalRequest {
        let mut secrets = asked.secrets;
        let listed = self.listed_secrets();
        for one in &mut secrets {
            let is_it = |saved: &&ListedSecret| saved.name.eq_ignore_ascii_case(&one.name);
            if let Some(saved) = listed.iter().find(is_it) {
                one.name.clone_from(&saved.name);
                one.description.clone_from(&saved.description);
            }
        }
        ApprovalRequest {
            request_id: uuid::Uuid::new_v4().into_bytes().to_vec(),
            from: Some(Asker::Command(FromCommand {})),
            wants: asked.run.map(Wants::Run),
            secrets,
            why: String::new(),
            asked_at_ms: self.now_ms(),
        }
    }

    /// The person's answer to a command, where it is to one. The first counts.
    pub(super) fn answer_command(
        &self,
        answer: &AnswerApprovalRequest,
        at: At,
    ) -> Option<Result<(), wire::Error>> {
        let id = &answer.request_id;
        let asked = self.commands.asked();
        let asked = asked.iter().find(|request| request.request_id == *id)?;
        let given = match &answer.answer {
            Some(answer_approval_request::Answer::Allowed(allowed)) => {
                let given = |one: &wire::WantedSecret| {
                    let mut given = allowed.given.iter();
                    let is_it = |given: &&GivenSecret| {
                        given.placeholder == one.placeholder && !given.key.is_empty()
                    };
                    let missing = || secret_core::NotAllowed::NoKey(one.placeholder.clone());
                    given.find(is_it).cloned().ok_or_else(missing)
                };
                let all: Result<Vec<_>, _> = asked.secrets.iter().map(given).collect();
                match all {
                    Ok(given) => Some(AskForCommandResponse {
                        given,
                        allowed_on: self.name_of(at),
                    }),
                    Err(why) => {
                        return Some(Err(wire_error(ErrorCode::InvalidArgument, why.to_string())));
                    }
                }
            }
            _ => None,
        };
        let Some(waits) = self.commands.take(id) else {
            return Some(Err(nothing_waits()));
        };
        self.tell_own_host();
        // Its command ended this very moment.
        Some(waits.answer.send(given).map_err(|_| nothing_waits()))
    }

    /// What the device the person is at is called; nothing for this one.
    fn name_of(&self, at: At) -> String {
        let At::Paired(from) = at else {
            return String::new();
        };
        let paired = self.edge().map(|edge| edge.trusted()).unwrap_or_default();
        let named = paired.into_iter().find(|(host, ..)| *host == from);
        named.map(|(_, name, _)| name).unwrap_or_default()
    }

    /// Refuses an agent's own shell: what the program prints would be in its
    /// chat, with the key in it.
    async fn no_agent_asks(&self, from: Option<Pid>) -> Result<(), wire::Error> {
        let above = match from {
            Some(from) => tokio::task::spawn_blocking(move || os::process::ancestors(from)).await,
            None => Ok(None),
        };
        let Ok(Some(above)) = above else {
            let words = "amux can't tell which program asks this, so it asks nobody";
            return Err(wire_error(ErrorCode::PermissionDenied, words));
        };
        let agents = self.together.agents();
        if above.iter().any(|pid| agents.contains(pid)) {
            let words = "an agent asks with its run_with_secret tool, which hides the key in what \
                         the program prints";
            return Err(wire_error(ErrorCode::PermissionDenied, words));
        }
        Ok(())
    }
}
