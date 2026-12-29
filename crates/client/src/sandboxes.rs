//! What a person does about sandboxes: what they run on, and starting work
//! in one. Answered by the client's own node. A chat in a sandbox is an
//! ordinary agent's, reached as any other is.

use futures_util::{StreamExt as _, TryStreamExt as _};
use tokio::sync::mpsc::UnboundedReceiver;
use wire::connect_sandbox_provider_request::Step;
use wire::sandbox_service_client::SandboxServiceClient;
use wire::{ErrorCode, SubscribeSandboxesResponse, connect_sandbox_provider_response};

use crate::{Conn, EventStream, RpcError, held_events, stub};

/// A sandbox and what would go with it.
pub type WouldLose = (wire::SandboxStatus, wire::PreviewDeleteSandboxResponse);

/// How many sandboxes are woken together to say what they hold.
const AWAKE_TOGETHER: usize = 4;

#[derive(Clone)]
pub struct Sandboxes {
    conn: Conn,
}

impl Sandboxes {
    pub(crate) fn new(conn: Conn) -> Sandboxes {
        Sandboxes { conn }
    }

    fn stub(&self) -> SandboxServiceClient<Conn> {
        stub!(
            SandboxServiceClient<Conn>,
            (self.conn.clone(), self.conn.origin())
        )
    }

    /// Everything about sandboxes as it is now. None from a node that runs
    /// none.
    pub async fn now(&self) -> Result<Option<SubscribeSandboxesResponse>, RpcError> {
        let request = wire::SubscribeSandboxesRequest {};
        let said = async {
            let mut said = self.stub().subscribe_sandboxes(request).await?.into_inner();
            said.message().await
        };
        match said.await.map_err(RpcError::from) {
            Ok(Some(said)) => Ok(Some(said)),
            Ok(None) => Err(RpcError::Transport("the answer held nothing".to_owned())),
            Err(error) if error.code() == Some(ErrorCode::Unimplemented) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Connects what `first` names. Each of `keys` is tried until one is
    /// taken.
    pub async fn connect(
        &self,
        first: Step,
        keys: UnboundedReceiver<String>,
    ) -> Result<EventStream<connect_sandbox_provider_response::Event>, RpcError> {
        let steps = futures_util::stream::unfold((Some(first), keys), async |(first, mut keys)| {
            let step = match first {
                Some(first) => first,
                None => Step::Key(keys.recv().await?),
            };
            let request = wire::ConnectSandboxProviderRequest { step: Some(step) };
            Some((request, (None, keys)))
        });
        let answers = self.stub().connect_sandbox_provider(steps).await?;
        Ok(held_events(answers.into_inner(), |answer| answer.event))
    }

    /// Forgets the key to an account. Its sandboxes stay there.
    pub async fn disconnect(&self, provider: &[u8]) -> Result<(), RpcError> {
        let request = wire::DisconnectSandboxProviderRequest {
            sandbox_provider_id: provider.to_vec(),
        };
        self.stub().disconnect_sandbox_provider(request).await?;
        Ok(())
    }

    /// Starts an agent in a sandbox of its own. The sandbox and its chat are
    /// in the inventory by the time this answers.
    pub async fn start(&self, request: wire::StartTaskRequest) -> Result<(), RpcError> {
        self.stub().start_task(request).await?;
        Ok(())
    }

    /// Deletes the sandbox, its machine and its chats, with all that is in it.
    pub async fn delete(&self, sandbox: &[u8]) -> Result<(), RpcError> {
        let sandbox_id = sandbox.to_vec();
        let request = wire::DeleteSandboxRequest { sandbox_id };
        self.stub().delete_sandbox(request).await?;
        Ok(())
    }

    /// What deleting the sandboxes on the host `host` would lose, each asked
    /// itself: one that sleeps is woken for it, so this may take minutes.
    pub async fn would_lose(&self, host: &[u8]) -> Result<Vec<WouldLose>, RpcError> {
        let all = self.now().await?.unwrap_or_default().sandboxes;
        let there = all
            .into_iter()
            .filter(|one| one.sandbox_provider_id == host);
        let asked = there.map(|sandbox| async {
            let request = wire::PreviewDeleteSandboxRequest {
                sandbox_id: sandbox.sandbox_id.clone(),
            };
            let preview = self.stub().preview_delete_sandbox(request).await?;
            Ok((sandbox, preview.into_inner()))
        });
        // Not all at once: each needs room to wake.
        futures_util::stream::iter(asked)
            .buffered(AWAKE_TOGETHER)
            .try_collect()
            .await
    }
}
