//! The calls on one agent's review, at the agent's host: the part of
//! `ReviewService` that is a person's alone.

use wire::review_service_client::ReviewServiceClient;
use wire::{
    EditReviewRequest, GetReviewFilesRequest, GetReviewFilesResponse, OpenReviewRequest,
    ReviewEdit, ReviewSummary,
};

use crate::{Addressed, Conn, RpcError, held, stub};

/// One agent's review, each call addressed to the agent's host and naming
/// the agent by the id held there.
#[derive(Clone)]
pub struct AgentReviews {
    to: Addressed,
    agent_id: Vec<u8>,
}

impl AgentReviews {
    pub(crate) fn new(to: Addressed, agent_id: Vec<u8>) -> Self {
        Self { to, agent_id }
    }

    fn stub(&self) -> Result<ReviewServiceClient<Conn>, RpcError> {
        Ok(stub!(ReviewServiceClient<Conn>, self.to.conn()?))
    }

    /// Opens the review as a person does: begun on the first look, and on
    /// a new snapshot when the tree changed and no drafts wait;
    /// `base_branch` picks its base anew, and `refresh` takes a snapshot
    /// even with drafts.
    pub async fn open(
        &self,
        base_branch: Option<String>,
        refresh: bool,
    ) -> Result<ReviewSummary, RpcError> {
        self.open_as(OpenReviewRequest {
            agent_id: self.agent_id.clone(),
            base_branch,
            refresh,
            read_only: false,
        })
        .await
    }

    /// Reads the review as it stands, changing nothing: no review is begun,
    /// no snapshot taken and no base picked. An agent with no review
    /// answers a summary with an empty id.
    pub async fn read(&self) -> Result<ReviewSummary, RpcError> {
        self.open_as(OpenReviewRequest {
            agent_id: self.agent_id.clone(),
            read_only: true,
            ..OpenReviewRequest::default()
        })
        .await
    }

    async fn open_as(&self, request: OpenReviewRequest) -> Result<ReviewSummary, RpcError> {
        held(self.stub()?.open_review(request).await?.into_inner().review)
    }

    /// Streams the bodies of the files `request` asks for of the comparison it
    /// names, for this agent, in requested order as highlighting finishes.
    /// With `list`, the first chunk also carries every file the comparison
    /// changed. Dropping the stream cancels remaining work on the host.
    pub async fn get_files(
        &self,
        request: GetReviewFilesRequest,
    ) -> Result<tonic::Streaming<GetReviewFilesResponse>, RpcError> {
        let request = GetReviewFilesRequest {
            agent_id: self.agent_id.clone(),
            ..request
        };
        Ok(self.stub()?.get_review_files(request).await?.into_inner())
    }

    /// Makes `edits` to the review, all of them or none, and answers the
    /// review as it is after them.
    pub async fn edit(&self, edits: Vec<ReviewEdit>) -> Result<ReviewSummary, RpcError> {
        let request = EditReviewRequest {
            agent_id: self.agent_id.clone(),
            edits,
        };
        held(self.stub()?.edit_review(request).await?.into_inner().review)
    }
}
