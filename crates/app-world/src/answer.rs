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
use futures_util::{StreamExt as _, TryFutureExt as _, TryStreamExt as _, stream};
use node::handle::Host as _;
use node::reports::Reports as _;
use node::{
    Caller, CatalogueError, ServeError, blobs, changes, crashes, create, drafts, files, own_agents,
    pairing, relay, reviews, usage,
};

use crate::carry::{Answering, Written};
use crate::here::Here;
use crate::{approvals, install, pairing as pairs, sandboxes, secrets, terminals};

/// Starts answering `request` on `here`, asked for by `who`. What the app
/// says after it is read from `written`.
pub(crate) fn answer(here: Here, who: Caller, request: Request, written: Written) -> Answering {
    /// The answer of the function the node's own service calls.
    macro_rules! carried {
        ($call:ident, $answer:expr) => {
            one(async move { Ok(Response::$call(Box::new($answer.await?))) })
        };
    }
    let request = match sandboxes::answer(&here, request, written.clone()) {
        Ok(answering) => return answering,
        Err(request) => request,
    };
    let request = match secrets::answer(&here, request) {
        Ok(answering) => return answering,
        Err(request) => request,
    };
    match request {
        Request::Inventory(_) => {
            let fleet = here.follow(ClientRequest::SubscribeInventory);
            let sandboxes = here.shell.sandboxes.clone();
            Box::pin(fleet.map(move |said| match said.map_err(read_failed)? {
                payload::Response::Inventory(event) => {
                    let mut event = wire::InventoryEvent::clone(&event);
                    sandboxes.borrow().marks(&mut event);
                    let event = Some(event);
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
        Request::GetDraft(request) => carried!(GetDraft, drafts::get(&here, &who, *request)),
        Request::ListDrafts(_) => carried!(ListDrafts, drafts::list(&here, &who)),
        Request::UpdateDraft(request) => {
            carried!(UpdateDraft, drafts::update(&here, &who, *request))
        }
        Request::PairingAsks(_) => pairs::asks(here),
        Request::AskToPair(request) => pairs::ask_to_pair(here, *request),
        Request::Invite(request) => pairs::invite(here, *request),
        Request::AddOverSsh(request) => pairs::add_over_ssh(here, *request, written),
        Request::AnswerAsk(request) => one(async move {
            let answered = pairs::answer_ask(&here, *request).await?;
            Ok(Response::AnswerAsk(Box::new(answered)))
        }),
        Request::Unpair(request) => one(async move {
            let lost = request.others_too;
            let mut unpaired = pairing::unpair(&here, *request).await?;
            if lost {
                let had = &here.shell.sandboxes.borrow().to_replace;
                let had = had.iter().map(|what| wire::ToReplace {
                    what: Some(what.clone()),
                });
                unpaired.to_replace = had.collect();
            }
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

        Request::CreateAgent(request) => one(async move {
            let agent = create::create(&here, &who, *request).await?;
            let onboarding = &here.shell.install.onboarding;
            onboarding
                .agent_made(here.id(), &who, &agent, |device| here.name(device))
                .expect("the first agent from a device is kept");
            let agent = Some(agent);
            let made = wire::CreateAgentResponse { agent };
            Ok(Response::CreateAgent(Box::new(made)))
        }),
        Request::SendInput(request) => {
            carried!(SendInput, relay::send_input(&here, &who, &request))
        }
        Request::RenameAgent(request) => {
            carried!(RenameAgent, own_agents::rename(&here, &who, *request))
        }
        Request::SetFiling(request) => {
            carried!(SetFiling, own_agents::set_filing(&here, &who, *request))
        }
        Request::MarkSeen(request) => {
            carried!(MarkSeen, own_agents::mark_seen(&here, &who, *request))
        }
        Request::ResumeAgent(request) => {
            carried!(ResumeAgent, own_agents::resume(&here, &who, *request))
        }
        Request::DeleteAgent(request) => {
            carried!(DeleteAgent, own_agents::delete(&here, &who, *request))
        }
        Request::AnswerApproval(request) => {
            carried!(AnswerApproval, approvals::answer(&here, &who, *request))
        }
        Request::StopApprovals(request) => {
            carried!(StopApprovals, approvals::stop(&here, &who, *request))
        }
        Request::PutBlob(request) => carried!(PutBlob, blobs::put(&here, &who, *request)),
        Request::PreviewDelete(request) => {
            carried!(
                PreviewDelete,
                changes::preview_delete(&here, &who, *request)
            )
        }

        Request::GetCatalogue(request) => one(async move {
            let provider = &request.provider;
            let offered = here.shell.offers.catalogue(provider);
            let offered = offered.ok_or_else(|| match provider.as_str() {
                "" => CatalogueError::NoProvider.to_wire(),
                other => CatalogueError::NoAgent(other.to_owned()).to_wire(),
            })?;
            Ok(Response::GetCatalogue(Box::new(offered)))
        }),
        Request::GetActivity(request) => carried!(GetActivity, usage::activity(&here, *request)),
        Request::PinFolder(request) => one(async move {
            let pinned = here.shell.settings.pin(&request.path, request.pinned);
            if pinned.map_err(|error| error.to_wire())?.is_some() {
                here.shell.changed();
                here.nudge();
            }
            let pinned = wire::PinFolderResponse {};
            Ok(Response::PinFolder(Box::new(pinned)))
        }),
        Request::RemoveFolder(request) => one(async move {
            let path = request.path;
            // The node leaves how it went unsaid too.
            let _ = here.ask(ClientRequest::RemoveFolder { path }).await;
            let removed = wire::RemoveFolderResponse {};
            Ok(Response::RemoveFolder(Box::new(removed)))
        }),
        Request::ListFolder(request) => {
            carried!(ListFolder, files::list_folder(&here, &who, *request))
        }
        Request::ListRepositoryFiles(request) => carried!(
            ListRepositoryFiles,
            files::list_repository_files(&here, &who, *request)
        ),
        Request::SearchText(request) => Box::pin(
            async move { files::search_text(&here, &who, *request).await }
                .try_flatten_stream()
                .map_ok(|found| Response::SearchText(Box::new(found))),
        ),
        Request::ReadFile(request) => Box::pin(
            async move { files::read_file(&here, &who, *request).await }
                .try_flatten_stream()
                .map_ok(|part| Response::ReadFile(Box::new(part))),
        ),

        Request::GetInstallation(_) => one(async move {
            let version = node::version().to_owned();
            let installation = Some(wire::Installation { version });
            let installation = wire::GetInstallationResponse { installation };
            Ok(Response::GetInstallation(Box::new(installation)))
        }),
        Request::Profiles(_) => Box::pin(install::profiles(here)),
        Request::CreateProfile(request) => one(async move {
            let created = install::create(&here, &request);
            Ok(Response::CreateProfile(Box::new(created)))
        }),
        Request::RenameProfile(request) => one(async move {
            let renamed = install::rename(&here, &request)?;
            Ok(Response::RenameProfile(Box::new(renamed)))
        }),
        Request::DeleteProfile(request) => one(async move {
            let deleted = install::delete(&here, &request)?;
            Ok(Response::DeleteProfile(Box::new(deleted)))
        }),
        Request::BindProfile(request) => carried!(BindProfile, here.bind(*request)),
        Request::SignIn(request) => Box::pin(here.sign_in(*request)),
        Request::AnswerSignIn(request) => one(async move {
            here.shell.install.asking.answer(&request)?;
            let answered = wire::AnswerSignInResponse {};
            Ok(Response::AnswerSignIn(Box::new(answered)))
        }),
        Request::WebSignInLink(request) => {
            carried!(WebSignInLink, here.web_sign_in_link(*request))
        }
        Request::SignOut(_) => carried!(SignOut, here.sign_out()),
        Request::RedeemSignIn(request) => {
            carried!(RedeemSignIn, here.redeem_sign_in(*request))
        }
        Request::OfferSignIn(request) => carried!(OfferSignIn, here.offer_sign_in(*request)),
        Request::SignInOffers(_) => Box::pin(here.sign_in_offers()),
        Request::AnswerSignInOffer(request) => {
            carried!(AnswerSignInOffer, here.answer_sign_in_offer(*request))
        }
        Request::Setup(request) => Box::pin(install::setup(here, &request)),
        Request::AnswerSetup(request) => one(async move {
            let answered = install::answer_setup(&here, &request)?;
            Ok(Response::AnswerSetup(Box::new(answered)))
        }),

        Request::GetChanges(request) => {
            carried!(GetChanges, changes::get_changes(&here, &who, *request))
        }
        Request::OpenReview(request) => {
            let named = !here.shell.no_review_counter.get();
            one(async move {
                let mut opened = reviews::open(&here, &who, *request).await?;
                if let Some(summary) = opened.review.as_mut().filter(|_| !named) {
                    summary.counter = None;
                }
                Ok(Response::OpenReview(Box::new(opened)))
            })
        }
        Request::EditReview(request) => {
            let named = !here.shell.no_review_counter.get();
            one(async move {
                let mut edited = reviews::edit(&here, &who, *request).await?;
                if let Some(summary) = edited.review.as_mut().filter(|_| !named) {
                    summary.counter = None;
                }
                Ok(Response::EditReview(Box::new(edited)))
            })
        }
        Request::GetReviewFiles(request) => Box::pin(
            async move { reviews::get_files(&here, &who, *request).await }
                .try_flatten_stream()
                .map_ok(|part| Response::GetReviewFiles(Box::new(part))),
        ),

        Request::RefreshLimits(_) => one(async move {
            here.act(|inside| inside.refresh_limits(here.at));
            let asked = wire::RefreshLimitsResponse {};
            Ok(Response::RefreshLimits(Box::new(asked)))
        }),
        Request::RedeemReset(request) => one(async move {
            let came = here.act(|inside| inside.redeem(here.at, &request));
            let outcome = came.map_err(|error| error.to_wire())? as i32;
            let came = wire::RedeemResetResponse { outcome };
            Ok(Response::RedeemReset(Box::new(came)))
        }),

        Request::GetSettings(_) => one(async move {
            let settings = Some(here.shell.wire_settings());
            let settings = wire::GetSettingsResponse { settings };
            Ok(Response::GetSettings(Box::new(settings)))
        }),
        Request::UpdateSettings(request) => one(async move {
            let settings = Some(here.update_settings(&request)?);
            let settings = wire::UpdateSettingsResponse { settings };
            Ok(Response::UpdateSettings(Box::new(settings)))
        }),

        Request::Dump(request) => {
            one(async move { Ok(Response::Dump(Box::new(here.dump(&request)))) })
        }
        Request::SubmitReport(request) => one(async move {
            let sent = node::reports::submit(&here, *request).await;
            let sent = sent.map_err(|error| error.to_wire())?;
            Ok(Response::SubmitReport(Box::new(sent)))
        }),
        Request::ReportCrash(request) => one(async move {
            let app = node::Program::Mac;
            let kept = crashes::report(&here, app, &request.diagnostic);
            let (_, kept) = kept.map_err(|error| error.to_wire())?;
            if here.sends_by_itself() {
                // The node leaves how it went unsaid too.
                let _ = crashes::send(&here, &kept.report_path).await;
            }
            Ok(Response::ReportCrash(Box::new(kept)))
        }),
        Request::SendCrash(request) => one(async move {
            let sent = crashes::send(&here, &request.report_path).await;
            let sent = sent.map_err(|error| error.to_wire())?;
            Ok(Response::SendCrash(Box::new(sent)))
        }),

        Request::Shutdown(_) => one(async move {
            let heard = wire::ShutdownResponse {};
            // Let go of outside the world, as they tell it.
            let lost = here.act(|inside| inside.shut_down(&here.shell.install));
            drop(lost);
            Ok(Response::Shutdown(Box::new(heard)))
        }),

        request => terminals::answer(here, who, request, written)
            .unwrap_or_else(|| one(async { Err(no_such_service()) })),
    }
}

/// An answer that comes whole.
pub(crate) fn one(
    answer: impl Future<Output = Result<Response, wire::Error>> + 'static,
) -> Answering {
    Box::pin(stream::once(answer))
}

/// A read this device's core answers once.
async fn read(here: &Here, request: ClientRequest) -> Result<payload::Response, wire::Error> {
    let answer = here.ask(request).await.map_err(read_failed)?;
    answer.ok_or_else(|| ServeError::Stopped.to_wire())
}

/// What an app reads of a service the daemon does not serve.
fn no_such_service() -> wire::Error {
    wire::Error::new(wire::ErrorCode::Unimplemented, wire::HOST_NEEDS_UPDATE)
}

fn read_failed(error: CallError) -> wire::Error {
    ServeError::from(Status::Failed(error)).to_wire()
}
