//! Makes one call. The dispatch is made from the apps' table of calls, so a
//! call added there is carried or this does not compile.

use app_core::approvals::{Answer, Answered, Given, GivenKey};
use app_core::kit::{AGAIN_MS, RECONNECT_MS, Request, Response};
use app_core::secrets::Typed;
use app_core::with_calls;
use client::secrets::{self, Key, NotDone, Opened, VaultName};
use client::{Conn, NotSent, RpcError};
use futures_util::{StreamExt as _, future, stream};
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant, sleep};
use tonic::Streaming;
use wire::answer_approval_request::Answer as Said;

/// What more the core says on a stream that goes both ways.
pub(crate) type Says = mpsc::UnboundedReceiver<Request>;

/// Hears each message of a stream as it comes.
type Hear<'a> = &'a (dyn Fn(Response) + Send + Sync);

/// The generated client of each service in the table.
macro_rules! service {
    (InstallationService) => { wire::installation_service_client::InstallationServiceClient<Conn> };
    (InventoryService) => { wire::inventory_service_client::InventoryServiceClient<Conn> };
    (SessionService) => { wire::session_service_client::SessionServiceClient<Conn> };
    (DraftService) => { wire::draft_service_client::DraftServiceClient<Conn> };
    (ProfileAdminService) => { wire::profile_admin_service_client::ProfileAdminServiceClient<Conn> };
    (HostService) => { wire::host_service_client::HostServiceClient<Conn> };
    (AgentService) => { wire::agent_service_client::AgentServiceClient<Conn> };
    (ApprovalService) => { wire::approval_service_client::ApprovalServiceClient<Conn> };
    (FileService) => { wire::file_service_client::FileServiceClient<Conn> };
    (ReviewService) => { wire::review_service_client::ReviewServiceClient<Conn> };
    (SandboxService) => { wire::sandbox_service_client::SandboxServiceClient<Conn> };
    (SecretService) => { wire::secret_service_client::SecretServiceClient<Conn> };
    (TerminalService) => { wire::terminal_service_client::TerminalServiceClient<Conn> };
}

/// How each kind of call travels.
macro_rules! travel {
    (Change $stub:ident save_secret SaveSecret($request:ident) $says:ident $hear:ident) => {{
        $stub.save_secret(lock(*$request)?).await?;
        Ok(Some(Response::SaveSecret(Box::default())))
    }};
    (Change $stub:ident answer_approval $name:ident($request:ident) $says:ident $hear:ident) => {{
        let answer = answers(&mut $stub, *$request, &[]).await?;
        Ok(Some(Response::$name(Box::new(answer))))
    }};
    // An agent takes one input once, however often it arrives.
    (Change $stub:ident send_input $name:ident($request:ident) $says:ident $hear:ident) => {{
        let answer = $stub.send_input(wire::repeatable(*$request)).await?;
        Ok(Some(Response::$name(Box::new(answer.into_inner()))))
    }};
    (Ask $($call:tt)*) => { travel!(once $($call)*) };
    (Change $($call:tt)*) => { travel!(once $($call)*) };
    (once $stub:ident $method:ident $name:ident($request:ident) $says:ident $hear:ident) => {{
        let answer = $stub.$method(*$request).await?.into_inner();
        Ok(Some(Response::$name(Box::new(answer))))
    }};
    (Listen $stub:ident $method:ident $name:ident($request:ident) $says:ident $hear:ident) => {
        listen($stub.$method(*$request).await?.into_inner(), $hear, |said| {
            Response::$name(Box::new(said))
        })
        .await
    };
    (Converse $stub:ident $method:ident $name:ident($request:ident) $says:ident $hear:ident) => {{
        // What was said before the stream opened waits in `says`, and goes
        // behind the request that opened it.
        let more = stream::unfold($says, async |mut says| Some((says.recv().await?, says)))
            .filter_map(|said| {
                future::ready(match said {
                    Request::$name(said) => Some(*said),
                    _ => None,
                })
            });
        let says = stream::iter([*$request]).chain(more);
        listen($stub.$method(says).await?.into_inner(), $hear, |said| {
            Response::$name(Box::new(said))
        })
        .await
    }};
}

/// The client of the service that takes answers.
type Approvals = wire::approval_service_client::ApprovalServiceClient<Conn>;

/// Gives a person's answer on `conn`, with the saved keys it names in it,
/// which are among `opened`.
pub(crate) async fn answer_with(
    conn: Conn,
    answer: Answer,
    opened: &[Opened],
) -> Result<Response, RpcError> {
    let origin = conn.origin();
    let mut to = Approvals::with_origin(conn, origin);
    let answer = answers(&mut to, answer, opened).await?;
    Ok(Response::AnswerApproval(Box::new(answer)))
}

/// Answers each request in turn. Allowing one may do others that wait for the
/// same site, and one answered already counts as it was answered: that it is
/// gone is only said where all of them are.
///
/// One that never left, because its host is out of reach, is sent again for a
/// while. So is one whose reply was lost: its host takes an answer once, and
/// one it has taken already is what the person wanted. That is done here, with
/// the keys open already: opening them asks the person, and may have saved
/// something.
async fn answers(
    to: &mut Approvals,
    answer: Answer,
    opened: &[Opened],
) -> Result<wire::AnswerApprovalResponse, RpcError> {
    let requests = answer.requests;
    for one in &requests {
        // None is sent where one can't be.
        written(one, opened)?;
    }
    let again = Duration::from_millis(AGAIN_MS.unsigned_abs());
    let a_while = Duration::from_millis(RECONNECT_MS.unsigned_abs());
    let mut until = Instant::now() + a_while;
    let (mut taken, mut gone) = (None, None);
    for one in &requests {
        let mut lost = None;
        let answered = loop {
            // Written anew each time, so that no key waits in it.
            let sent = to.answer_approval(written(one, opened)?).await;
            match sent
                .map(tonic::Response::into_inner)
                .map_err(RpcError::from)
            {
                Err(why)
                    if why.not_sent() == Some(NotSent::Unreachable)
                        && Instant::now() + again <= until =>
                {
                    sleep(again).await;
                }
                Err(why) if why.uncertain() && lost.is_none() => {
                    lost = Some(why);
                    until = Instant::now() + a_while;
                    sleep(again).await;
                }
                Err(why) if lost.is_some() && why.code() == Some(wire::ErrorCode::NotFound) => {
                    break Ok(wire::AnswerApprovalResponse::default());
                }
                // Out of reach now, but the one before may have been taken.
                Err(why) => break Err(lost.unwrap_or(why)),
                answered => break answered,
            }
        };
        match answered {
            Ok(answer) => taken = Some(answer),
            Err(why) if why.code() == Some(wire::ErrorCode::NotFound) => gone = Some(why),
            Err(why) => return Err(why),
        }
    }
    match (taken, gone) {
        (None, Some(why)) => Err(why),
        (taken, _) => Ok(taken.unwrap_or_default()),
    }
}

/// An answer as its host takes it, with the keys in it.
fn written(answer: &Answered, opened: &[Opened]) -> Result<wire::AnswerApprovalRequest, RpcError> {
    let given = |given: &Given| {
        let (name, description, key, saved) = match &given.key {
            GivenKey::Typed {
                name,
                description,
                key,
                saved,
            } => {
                let key = key.clone().into_bytes();
                (name.clone(), description.clone(), key, *saved)
            }
            GivenKey::Saved(id) => {
                let one = opened.iter().find(|one| one.id == *id);
                let one = one.ok_or_else(|| cannot_open(NotDone::CannotOpen))?;
                let said = one.said.clone();
                let key = one.key.as_bytes().to_vec();
                (said.name, said.description, key, true)
            }
        };
        Ok(wire::GivenSecret {
            placeholder: given.placeholder.clone(),
            name,
            description,
            key,
            unsaved: !saved,
        })
    };
    let given = answer.allowed.as_ref().map(|all| all.iter().map(given));
    let allowed = given.map(|all| all.collect::<Result<_, RpcError>>());
    Ok(wire::AnswerApprovalRequest {
        request_id: answer.request_id.clone(),
        answer: Some(match allowed.transpose()? {
            Some(given) => Said::Allowed(wire::Allowed { given }),
            None => Said::Refused(wire::Empty {}),
        }),
    })
}

fn cannot_open(why: NotDone) -> RpcError {
    let code = wire::ErrorCode::FailedPrecondition;
    RpcError::Refused(wire::Error::new(code, why.to_string()))
}

async fn listen<T>(
    mut stream: Streaming<T>,
    hear: Hear<'_>,
    of: fn(T) -> Response,
) -> Result<Option<Response>, RpcError> {
    while let Some(said) = stream.message().await? {
        hear(of(said));
    }
    Ok(None)
}

/// What the person says of a secret, beside its key.
pub(crate) fn said(typed: &Typed) -> secrets::Said {
    secrets::Said {
        name: typed.name.clone(),
        description: typed.description.clone(),
        websites: typed.websites.clone(),
    }
}

/// The one call that is not made as the core has it: the daemon never sees a
/// key that is not locked.
fn lock(typed: Typed) -> Result<wire::SaveSecretRequest, RpcError> {
    let said = said(&typed);
    let key = Key::new(typed.key.unwrap_or_default());
    let vault = typed.vault.unwrap_or_default();
    let vault = VaultName::read(&vault).map_err(NotDone::from);
    let locked = vault.and_then(|vault| secrets::lock(vault, said, key, typed.replaces));
    locked.map_err(|why| {
        let code = wire::ErrorCode::InvalidArgument;
        RpcError::Refused(wire::Error::new(code, why.to_string()))
    })
}

macro_rules! dispatch {
    ($($how:ident $place:ident $service:ident $method:ident $name:ident($request:ty) -> $answer:ty;)*) => {
        /// Makes the call on `conn` and stays until it ends: with its
        /// answer, or with none when it was a stream and that closed.
        pub(crate) async fn run(
            conn: Conn,
            request: Request,
            says: Says,
            hear: Hear<'_>,
        ) -> Result<Option<Response>, RpcError> {
            let origin = conn.origin();
            match request {
                $(Request::$name(request) => {
                    let mut stub = <service!($service)>::with_origin(conn, origin)
                        .max_decoding_message_size(wire::CHANNEL_MESSAGE_SIZE_LIMIT)
                        .max_encoding_message_size(wire::CHANNEL_MESSAGE_SIZE_LIMIT);
                    travel!($how stub $method $name(request) says hear)
                })*
            }
        }
    };
}
with_calls!(dispatch);

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use client::{Installation, Surface};
    use tonic::Status;
    use wire::approval_service_server::ApprovalService;

    use super::*;

    fn allows(key: GivenKey) -> Answered {
        let placeholder = "key".to_owned();
        Answered {
            request_id: vec![1; 16],
            allowed: Some(vec![Given { placeholder, key }]),
        }
    }

    fn given(answer: Answered, opened: &[Opened]) -> Option<wire::GivenSecret> {
        let written = written(&answer, opened).ok()?;
        let Some(Said::Allowed(allowed)) = written.answer else {
            panic!("it is allowed");
        };
        allowed.given.into_iter().next()
    }

    #[test]
    fn a_saved_key_is_only_given_once_it_is_open() {
        assert!(given(allows(GivenKey::Saved(vec![7; 16])), &[]).is_none());
    }

    #[test]
    fn a_pasted_key_is_given_by_the_name_it_was_asked_for_by() {
        let typed = GivenKey::Typed {
            name: "Hetzner".to_owned(),
            description: "Read-only".to_owned(),
            key: "planted".to_owned(),
            saved: false,
        };
        let given = given(allows(typed), &[]).expect("it needs no vault");
        assert_eq!(
            (&*given.name, &*given.description),
            ("Hetzner", "Read-only")
        );
        assert_eq!(given.key, b"planted");
        assert!(given.unsaved);
    }

    #[test]
    fn a_refusal_carries_no_key() {
        let refused = Answered {
            request_id: vec![1; 16],
            allowed: None,
        };
        let written = written(&refused, &[]).expect("there is none to open");
        assert!(matches!(written.answer, Some(Said::Refused(_))));
    }

    /// How long a host takes, and what it says then.
    type Says = (Duration, Result<(), wire::Error>);

    /// A host that answers as it is told to, oldest first, and then takes
    /// everything.
    #[derive(Clone, Default)]
    struct There {
        says: Arc<Mutex<Vec<Says>>>,
        asked: Arc<Mutex<Vec<u8>>>,
    }

    #[tonic::async_trait]
    impl ApprovalService for There {
        async fn list_secrets(
            &self,
            _: tonic::Request<wire::ListSecretsRequest>,
        ) -> Result<tonic::Response<wire::ListSecretsResponse>, Status> {
            unreachable!("nobody asks")
        }

        async fn ask_for_command(
            &self,
            _: tonic::Request<wire::AskForCommandRequest>,
        ) -> Result<tonic::Response<wire::AskForCommandResponse>, Status> {
            unreachable!("nobody types a command")
        }

        async fn answer_approval(
            &self,
            request: tonic::Request<wire::AnswerApprovalRequest>,
        ) -> Result<tonic::Response<wire::AnswerApprovalResponse>, Status> {
            let id = request.into_inner().request_id[0];
            self.asked.lock().unwrap().push(id);
            let says = {
                let mut says = self.says.lock().unwrap();
                (!says.is_empty()).then(|| says.remove(0))
            };
            if let Some((after, said)) = says {
                sleep(after).await;
                said.map_err(|why| RpcError::Refused(why).into_status())?;
            }
            Ok(tonic::Response::new(wire::AnswerApprovalResponse {}))
        }

        async fn stop_approvals(
            &self,
            _: tonic::Request<wire::StopApprovalsRequest>,
        ) -> Result<tonic::Response<wire::StopApprovalsResponse>, Status> {
            unreachable!("nobody stops it")
        }
    }

    /// Refuses two requests of an agent whose host answers so, and says how
    /// that went, which were sent, and how long it took.
    async fn refused(says: Vec<Says>) -> (Option<RpcError>, Vec<u8>, Duration) {
        let there = There::default();
        *there.says.lock().unwrap() = says;
        let service = wire::approval_service_server(there.clone());
        let nothing = |_: &[u8]| unreachable!("no profile is opened");
        let door = Installation::in_memory(service, Surface::Ios, nothing).door();
        let answer = Answer {
            requests: [1, 2].map(|id| no(vec![id])).into(),
            ..Answer::default()
        };
        let began = Instant::now();
        let went = answer_with(door, answer, &[]).await.err();
        let asked = there.asked.lock().unwrap().clone();
        (went, asked, began.elapsed())
    }

    fn no(request_id: Vec<u8>) -> Answered {
        Answered {
            request_id,
            allowed: None,
        }
    }

    const SOON: Duration = Duration::from_millis(1);

    fn unreachable() -> Says {
        let reason = wire::ErrorReason::HostUnreachable;
        (SOON, Err(wire::Error::because(reason, "desk is away")))
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_that_never_left_is_sent_again() {
        // The first is taken, and the second is sent until it leaves.
        let (went, asked, _) = refused(vec![(SOON, Ok(())), unreachable(), unreachable()]).await;
        assert!(went.is_none(), "{went:?}");
        assert_eq!(asked, [1, 2, 2, 2]);

        let away = std::iter::repeat_with(unreachable).take(100).collect();
        let (went, asked, took) = refused(away).await;
        assert_eq!(went.unwrap().not_sent(), Some(NotSent::Unreachable));
        assert!(asked.iter().all(|id| *id == 1), "{asked:?}");
        let within = Duration::from_secs(9)..Duration::from_secs(11);
        assert!(within.contains(&took), "{took:?}");
    }

    fn lost() -> Says {
        let words = "desk went quiet";
        (SOON, Err(wire::Error::new(wire::ErrorCode::Aborted, words)))
    }

    /// The host had taken the first, which is what it says of the next: that
    /// nothing waits. The person's answer counts all the same.
    #[tokio::test(start_paused = true)]
    async fn an_answer_whose_reply_was_lost_counts_as_it_was_given() {
        let gone = || {
            let words = "it was answered or taken back already";
            (
                SOON,
                Err(wire::Error::new(wire::ErrorCode::NotFound, words)),
            )
        };
        let (went, asked, _) = refused(vec![lost(), gone(), lost(), gone()]).await;
        assert!(went.is_none(), "{went:?}");
        assert_eq!(asked, [1, 1, 2, 2]);
        // It had not taken this one.
        let (went, asked, _) = refused(vec![lost()]).await;
        assert!(went.is_none(), "{went:?}");
        assert_eq!(asked, [1, 1, 2]);
        // Nothing was lost: somebody else answered both.
        let (went, ..) = refused(vec![gone(), gone()]).await;
        assert_eq!(went.unwrap().code(), Some(wire::ErrorCode::NotFound));

        let away = std::iter::repeat_with(unreachable).take(100);
        let (went, ..) = refused([lost()].into_iter().chain(away).collect()).await;
        assert!(
            went.unwrap().uncertain(),
            "nobody knows whether it was taken"
        );
    }

    /// A call to a sandbox that sleeps is held until it is up.
    #[tokio::test(start_paused = true)]
    async fn an_answer_on_its_way_is_waited_for_however_long_that_takes() {
        let minute = Duration::from_secs(60);
        let (went, asked, took) = refused(vec![(minute, Ok(()))]).await;
        assert!(went.is_none(), "{went:?}");
        assert_eq!(asked, [1, 2]);
        assert!(took >= minute);
    }
}
