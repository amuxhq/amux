//! What a client does about the secrets a person saved for their agents:
//! SecretService.
//!
//! Answered by the node the client is attached to, never on a link, and only
//! to a person. An agent asks for a secret where its person can see what for,
//! and is told nothing here of which there are.

use std::sync::{Arc, Weak};

use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status, Streaming};
use wire::secret_service_server::SecretService;
use wire::{
    DeleteSecretRequest, DeleteSecretResponse, ErrorCode, GuardVaultsRequest, GuardVaultsResponse,
    SaveSecretRequest, SaveSecretResponse, SubscribeSecretsRequest, SubscribeSecretsResponse,
};

use crate::api::caller::{Caller, for_a_caller};
use crate::grpc::{EventStream, status, upgrade, wire_error};
use crate::runtime::ProfileRuntime;

pub(in crate::api) fn mount(routes: &mut RoutesBuilder, runtime: &Weak<ProfileRuntime>) {
    routes.add_service(for_a_caller(wire::secret_service_server(Secrets {
        runtime: runtime.clone(),
    })));
}

#[derive(Clone)]
struct Secrets {
    runtime: Weak<ProfileRuntime>,
}

impl Secrets {
    fn of_a_person<T>(&self, request: &Request<T>) -> Result<Arc<ProfileRuntime>, Status> {
        if let Caller::Agent { .. } = Caller::of(request)? {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a person looks after their secrets",
            )));
        }
        upgrade(&self.runtime)
    }
}

#[tonic::async_trait]
impl SecretService for Secrets {
    type SubscribeSecretsStream = EventStream<SubscribeSecretsResponse>;
    type GuardVaultsStream = EventStream<GuardVaultsResponse>;

    async fn subscribe_secrets(
        &self,
        request: Request<SubscribeSecretsRequest>,
    ) -> Result<Response<Self::SubscribeSecretsStream>, Status> {
        let runtime = self.of_a_person(&request)?;
        Ok(Response::new(runtime.follow_secrets()))
    }

    async fn save_secret(
        &self,
        request: Request<SaveSecretRequest>,
    ) -> Result<Response<SaveSecretResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let request = request.into_inner();
        let secret_id = request.secret_id.clone();
        runtime.save_secret(request).map_err(status)?;
        Ok(Response::new(SaveSecretResponse { secret_id }))
    }

    async fn delete_secret(
        &self,
        request: Request<DeleteSecretRequest>,
    ) -> Result<Response<DeleteSecretResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let id = request.into_inner().secret_id;
        runtime.delete_secret(&id).map_err(status)?;
        Ok(Response::new(DeleteSecretResponse {}))
    }

    async fn guard_vaults(
        &self,
        request: Request<Streaming<GuardVaultsRequest>>,
    ) -> Result<Response<Self::GuardVaultsStream>, Status> {
        let runtime = self.of_a_person(&request)?;
        let handed = runtime.guard_vaults(request.into_inner()).await?;
        Ok(Response::new(handed))
    }
}
