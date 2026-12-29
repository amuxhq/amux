//! A real computer with sandboxes on, for trying its adapter by hand: asked on
//! its service's own socket, which `ssh -L` brings to this computer.

use std::convert::Infallible;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use hyper_util::rt::TokioIo;
use sandbox_providers::{Device, SandboxProvider};
use tonic::Status;
use tonic::body::Body;
use tonic::codegen::http;
use tonic::transport::Endpoint;
use tower::{Service, ServiceExt as _};

/// The computer whose service answers on `socket`.
pub fn at(socket: &str) -> Arc<dyn SandboxProvider> {
    Arc::new(Device::new(Socket(socket.into()), None))
}

/// All that its service answers.
#[cfg(test)]
pub(crate) fn calls(
    socket: &str,
) -> (
    wire::machine_service_client::MachineServiceClient<Socket>,
    wire::machine_admin_service_client::MachineAdminServiceClient<Socket>,
) {
    let socket = Socket(socket.into());
    (
        wire::machine_service_client(socket.clone()),
        wire::machine_admin_service_client(socket),
    )
}

/// Connects afresh for each call: a story deletes what it made from another
/// runtime than it ran on.
#[derive(Clone)]
pub(crate) struct Socket(pub PathBuf);

impl Socket {
    pub async fn send(self, request: http::Request<Body>) -> Result<http::Response<Body>, Status> {
        let away = |error: tonic::transport::Error| Status::unavailable(format!("{error:?}"));
        let channel = Endpoint::from_static("http://computer")
            .connect_with_connector(tower::service_fn(move |_| {
                let socket = self.0.clone();
                async move {
                    tokio::net::UnixStream::connect(socket)
                        .await
                        .map(TokioIo::new)
                }
            }))
            .await
            .map_err(away)?;
        channel.oneshot(request).await.map_err(away)
    }
}

impl Service<http::Request<Body>> for Socket {
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Infallible>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        let sent = self.clone().send(request);
        Box::pin(async move { Ok(sent.await.unwrap_or_else(Status::into_http)) })
    }
}
