//! Makes one call. The dispatch is made from the apps' table of calls, so a
//! call added there is carried or this does not compile.

use app_core::approvals::{Answer, Answered, Given, GivenKey};
use app_core::kit::{Request, Response};
use app_core::secrets::Typed;
use app_core::with_calls;
use client::secrets::{self, Key, NotDone, Opened, VaultName};
use client::{Conn, RpcError};
use futures_util::{StreamExt as _, future, stream};
use tokio::sync::mpsc;
use tonic::{Code, Streaming};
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
    (Change $stub:ident save_secret $name:ident($request:ident) $says:ident $hear:ident) => {{
        $stub.save_secret(lock(*$request)?).await?;
        Ok(Some(Response::$name(Box::default())))
    }};
    (Change $stub:ident answer_approval $name:ident($request:ident) $says:ident $hear:ident) => {{
        let answer = answers(&mut $stub, *$request, &[]).await?;
        Ok(Some(Response::$name(Box::new(answer))))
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
async fn answers(
    to: &mut Approvals,
    answer: Answer,
    opened: &[Opened],
) -> Result<wire::AnswerApprovalResponse, RpcError> {
    let requests = answer.requests.into_iter();
    let requests = requests.map(|one| written(one, opened));
    let requests = requests.collect::<Result<Vec<_>, _>>()?;
    let (mut taken, mut gone) = (None, None);
    for request in requests {
        match to.answer_approval(request).await {
            Ok(answer) => taken = Some(answer.into_inner()),
            Err(why) if why.code() == Code::NotFound => gone = Some(why),
            Err(why) => return Err(why.into()),
        }
    }
    match (taken, gone) {
        (None, Some(why)) => Err(why.into()),
        (taken, _) => Ok(taken.unwrap_or_default()),
    }
}

/// An answer as its host takes it, with the keys in it.
fn written(answer: Answered, opened: &[Opened]) -> Result<wire::AnswerApprovalRequest, RpcError> {
    let given = |given: Given| {
        let (name, note, key) = match given.key {
            GivenKey::Typed { name, key } => (name, String::new(), key.into_bytes()),
            GivenKey::Saved(id) => {
                let one = opened.iter().find(|one| one.id == id);
                let one = one.ok_or_else(|| cannot_open(NotDone::CannotOpen))?;
                let about = one.about.clone();
                (about.name, about.note, one.key.as_bytes().to_vec())
            }
        };
        Ok(wire::GivenSecret {
            placeholder: given.placeholder,
            name,
            note,
            key,
        })
    };
    let given = answer.allowed.map(|all| all.into_iter().map(given));
    let allowed = given.map(|all| all.collect::<Result<_, RpcError>>());
    Ok(wire::AnswerApprovalRequest {
        request_id: answer.request_id,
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
        note: typed.note.clone(),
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
    use super::*;

    fn allows(key: GivenKey) -> Answered {
        let placeholder = "key".to_owned();
        Answered {
            request_id: vec![1; 16],
            allowed: Some(vec![Given { placeholder, key }]),
        }
    }

    fn given(answer: Answered, opened: &[Opened]) -> Option<wire::GivenSecret> {
        let written = written(answer, opened).ok()?;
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
            key: "planted".to_owned(),
        };
        let given = given(allows(typed), &[]).expect("it needs no vault");
        assert_eq!((&*given.name, &*given.note), ("Hetzner", ""));
        assert_eq!(given.key, b"planted");
    }

    #[test]
    fn a_refusal_carries_no_key() {
        let refused = Answered {
            request_id: vec![1; 16],
            allowed: None,
        };
        let written = written(refused, &[]).expect("there is none to open");
        assert!(matches!(written.answer, Some(Said::Refused(_))));
    }
}
