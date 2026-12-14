//! Which of the daemon's own code answers each call.
//!
//! A call is brought to the device a real one would carry it to before it
//! gets here: a chat, the fleet and drafts are read where the app is, from
//! what that device holds of the others, and what is asked of an agent goes
//! to the device the agent runs on. From there it is answered by what
//! answers it in the node, so a world has no rules of its own. A call no
//! test has needed yet stops the test by name.

use std::future::Future;

use app_core::kit::{Request, Response};
use daemon_core::payload::{self, CallError, ClientRequest, Status};
use futures_util::{StreamExt as _, stream};
use node::handle::Host as _;
use node::{ServeError, blobs, pairing, relay};

use crate::carry::{Answering, Written};
use crate::here::Here;
use crate::pairing as pairs;

/// Starts answering `request` on `here`, which reads what the app says after
/// it from `written`.
pub(crate) fn answer(here: Here, request: Request, written: Written) -> Answering {
    match request {
        Request::Inventory(_) => {
            let fleet = here.follow(ClientRequest::SubscribeInventory);
            Box::pin(fleet.map(|said| match said.map_err(read_failed)? {
                payload::Response::Inventory(event) => {
                    let event = Some(wire::InventoryEvent::clone(&event));
                    let said = wire::SubscribeInventoryResponse { event };
                    Ok(Response::Inventory(Box::new(said)))
                }
                other => unreachable!("the fleet's stream said {other:?}"),
            }))
        }
        Request::Session(request) => {
            let wire::SubscribeSessionRequest { agent_id, tail, .. } = *request;
            let session = here.follow(ClientRequest::SubscribeSession { agent_id, tail });
            Box::pin(session.map(|said| match said.map_err(read_failed)? {
                payload::Response::Session(event) => {
                    let event = Some(wire::SessionEvent::clone(&event));
                    let said = wire::SubscribeSessionResponse { event };
                    Ok(Response::Session(Box::new(said)))
                }
                other => unreachable!("a chat's stream said {other:?}"),
            }))
        }
        Request::ListEntries(request) => one(async move {
            match read(&here, ClientRequest::ListEntries(*request)).await? {
                payload::Response::Entries(page) => Ok(Response::ListEntries(Box::new(page))),
                other => unreachable!("entries were answered with {other:?}"),
            }
        }),
        Request::ListItems(request) => one(async move {
            match read(&here, ClientRequest::ListItems(*request)).await? {
                payload::Response::Fetched(page) => Ok(Response::ListItems(Box::new(page))),
                other => unreachable!("items were answered with {other:?}"),
            }
        }),
        Request::ListMessages(request) => one(async move {
            match read(&here, ClientRequest::ListMessages(*request)).await? {
                payload::Response::Messages(page) => Ok(Response::ListMessages(Box::new(page))),
                other => unreachable!("messages were answered with {other:?}"),
            }
        }),
        Request::GetItem(request) => one(async move {
            match read(&here, ClientRequest::GetItem(*request)).await? {
                payload::Response::Item(item) => {
                    let item = wire::GetItemResponse { item: Some(item) };
                    Ok(Response::GetItem(Box::new(item)))
                }
                other => unreachable!("an item was answered with {other:?}"),
            }
        }),
        Request::GetBlob(request) => one(async move {
            let bytes = blobs::read(&here, *request).await;
            let bytes = bytes.map_err(|error| error.to_wire())?;
            let blob = wire::GetBlobResponse { bytes };
            Ok(Response::GetBlob(Box::new(blob)))
        }),
        Request::GetDraft(request) => one(async move {
            let agent_id = request.agent_id;
            let draft = match read(&here, ClientRequest::GetDraft { agent_id }).await? {
                payload::Response::Draft(draft) => draft,
                other => unreachable!("a draft was answered with {other:?}"),
            };
            let draft = wire::GetDraftResponse { draft: Some(draft) };
            Ok(Response::GetDraft(Box::new(draft)))
        }),
        Request::UpdateDraft(request) => one(async move {
            let draft = request.draft.unwrap_or_default();
            let keep = ClientRequest::UpdateDraft {
                agent_id: request.agent_id,
                draft: draft.clone(),
            };
            here.ask(keep).await.map_err(read_failed)?;
            let kept = wire::UpdateDraftResponse { draft: Some(draft) };
            Ok(Response::UpdateDraft(Box::new(kept)))
        }),
        Request::SendInput(request) => one(async move {
            let verdict = relay::send_input(&here, &request).await;
            let verdict = verdict.map_err(|error| error.to_wire())?;
            Ok(Response::SendInput(Box::new(verdict)))
        }),
        Request::PairingAsks(_) => pairs::asks(here),
        Request::AskToPair(request) => pairs::ask_to_pair(here, *request),
        Request::Invite(request) => pairs::invite(here, *request),
        Request::AddOverSsh(request) => pairs::add_over_ssh(here, *request, written),
        Request::AnswerAsk(request) => one(async move {
            let answered = pairing::answer_ask(&here, *request).await?;
            Ok(Response::AnswerAsk(Box::new(answered)))
        }),
        Request::Unpair(request) => one(async move {
            let unpaired = pairing::unpair(&here, *request).await?;
            Ok(Response::Unpair(Box::new(unpaired)))
        }),
        Request::SetIgnored(request) => one(async move {
            let ignored = pairing::set_ignored(&here, *request).await?;
            Ok(Response::SetIgnored(Box::new(ignored)))
        }),
        Request::DevicesSeen(_) => one(async move {
            let seen = pairing::devices_seen(&here).await?;
            Ok(Response::DevicesSeen(Box::new(seen)))
        }),
        Request::ListPeers(_) => one(async move {
            let peers = pairing::list_peers(&here);
            let peers = wire::ListPeersResponse { peers };
            Ok(Response::ListPeers(Box::new(peers)))
        }),
        Request::GetDeviceIdentity(_) => one(async move {
            let identity = Some(pairing::device_identity(&here));
            let identity = wire::GetDeviceIdentityResponse { identity };
            Ok(Response::GetDeviceIdentity(Box::new(identity)))
        }),
        Request::ListSshMachines(_) => one(async move {
            let machines = pairing::ssh_machines(&here).await;
            Ok(Response::ListSshMachines(Box::new(machines)))
        }),

        request @ (Request::CreateAgent(_)
        | Request::RenameAgent(_)
        | Request::SetFiling(_)
        | Request::MarkSeen(_)
        | Request::ResumeAgent(_)
        | Request::DeleteAgent(_)
        | Request::PutBlob(_)
        | Request::GetCatalogue(_)
        | Request::GetActivity(_)
        | Request::PinFolder(_)
        | Request::RemoveFolder(_)
        | Request::RefreshLimits(_)
        | Request::RedeemReset(_)
        | Request::ListFolder(_)
        | Request::ListRepositoryFiles(_)
        | Request::SearchText(_)
        | Request::ReadFile(_)
        | Request::OpenReview(_)
        | Request::EditReview(_)
        | Request::GetReviewFiles(_)
        | Request::GetChanges(_)
        | Request::PreviewDelete(_)
        | Request::Terminals(_)
        | Request::CreateTerminal(_)
        | Request::RenameTerminal(_)
        | Request::CaptureTerminal(_)
        | Request::AttachTerminal(_)
        | Request::SignInOffers(_)
        | Request::Dump(_)
        | Request::SubmitReport(_)
        | Request::ReportCrash(_)
        | Request::SendCrash(_)
        | Request::SignOut(_)
        | Request::RedeemSignIn(_)
        | Request::OfferSignIn(_)
        | Request::AnswerSignInOffer(_)
        | Request::Profiles(_)
        | Request::Setup(_)
        | Request::SignIn(_)
        | Request::GetInstallation(_)
        | Request::GetSettings(_)
        | Request::WebSignInLink(_)
        | Request::Shutdown(_)
        | Request::CreateProfile(_)
        | Request::BindProfile(_)
        | Request::RenameProfile(_)
        | Request::DeleteProfile(_)
        | Request::AnswerSignIn(_)
        | Request::UpdateSettings(_)
        | Request::AnswerSetup(_)) => {
            panic!("a world does not carry {:?} yet", request.kind())
        }
    }
}

/// An answer that comes whole.
fn one(answer: impl Future<Output = Result<Response, wire::Error>> + 'static) -> Answering {
    Box::pin(stream::once(answer))
}

/// A read this device's core answers once.
async fn read(here: &Here, request: ClientRequest) -> Result<payload::Response, wire::Error> {
    let answer = here.ask(request).await.map_err(read_failed)?;
    answer.ok_or_else(|| ServeError::Stopped.to_wire())
}

fn read_failed(error: CallError) -> wire::Error {
    ServeError::from(Status::Failed(error)).to_wire()
}
