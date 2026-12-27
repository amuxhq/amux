//! Makes one call. The dispatch is made from the apps' table of calls, so a
//! call added there is carried or this does not compile.

use app_core::approvals::{Answer, Given, GivenKey};
use app_core::kit::{Request, Response};
use app_core::secrets::Typed;
use app_core::with_calls;
use client::secrets::{self, Key, Said, VaultName};
use client::{Conn, RpcError};
use futures_util::{StreamExt as _, future, stream};
use tokio::sync::mpsc;
use tonic::{Status, Streaming};
use wire::answer_approval_request::Answer as Answered;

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
        let answer = $stub.answer_approval(answer(*$request)?).await?.into_inner();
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

/// The answer as its host takes it, with the keys in it. A saved one is
/// refused: nothing here can open it.
fn answer(answer: Answer) -> Result<wire::AnswerApprovalRequest, Status> {
    let given = |given: Given| match given.key {
        GivenKey::Typed { name, key } => Ok(wire::GivenSecret {
            placeholder: given.placeholder,
            name,
            note: String::new(),
            key: key.into_bytes(),
        }),
        GivenKey::Saved(_) => Err(Status::failed_precondition(
            "no key to open that secret is on this device",
        )),
    };
    let given = answer.allowed.map(|all| all.into_iter().map(given));
    let allowed = given.map(|all| all.collect::<Result<_, _>>()).transpose()?;
    Ok(wire::AnswerApprovalRequest {
        request_id: answer.request_id,
        answer: Some(match allowed {
            Some(given) => Answered::Allowed(wire::Allowed { given }),
            None => Answered::Refused(wire::Empty {}),
        }),
    })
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
pub(crate) fn said(typed: &Typed) -> Said {
    Said {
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
    let vault = VaultName::read(&vault).map_err(secrets::NotDone::from);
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
