//! The virtual machines this computer holds for sandboxes, for the person's
//! other devices: MachineService.
//!
//! A root service answers it on a socket only this daemon's user may open
//! (`amux vmd`, `crates/vmd`). A call from a paired daemon asking for itself
//! is passed to that socket unread, and the answer passed back, so what one
//! side adds needs nothing here. The service is told beside it where this
//! profile takes links, for the machines to link to it. A computer with no
//! such service answers that it has none.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Weak;
use std::task::{Context, Poll};

use futures_util::future::BoxFuture;
use tonic::Status;
use tonic::body::Body;
use tonic::codegen::http;
use tonic::metadata::BinaryMetadataValue;
use tonic::server::NamedService;
use tonic::service::RoutesBuilder;
use tower::{Service, ServiceExt as _};

use super::caller::PairedDaemon;
use crate::LINK_SOCKET;
use crate::runtime::ProfileRuntime;

/// Mounts MachineService, which only links serve.
pub(in crate::api) fn mount(routes: &mut RoutesBuilder, runtime: &Weak<ProfileRuntime>) {
    let machines = runtime.upgrade().map(|runtime| Machines::here(&runtime));
    routes.add_service(machines.unwrap_or_default());
}

/// Asks this host's own service, for what this daemon does itself.
pub(crate) async fn machines_here(
    runtime: &ProfileRuntime,
    request: http::Request<Body>,
) -> Result<http::Response<Body>, Status> {
    Machines::here(runtime).ask(request).await
}

#[derive(Clone, Default)]
struct Machines {
    /// Where this machine's service answers, if it can have one.
    socket: Option<PathBuf>,
    /// Where this profile takes links.
    links: PathBuf,
}

impl NamedService for Machines {
    const NAME: &'static str = "amux.v1.MachineService";
}

impl Machines {
    fn here(runtime: &ProfileRuntime) -> Self {
        Machines {
            socket: runtime.launch().held_here.map(|paths| paths.socket),
            links: runtime.dir().join(LINK_SOCKET),
        }
    }

    async fn pass(self, request: http::Request<Body>) -> Result<http::Response<Body>, Status> {
        PairedDaemon::settled(request.extensions())?;
        self.ask(request).await
    }

    async fn ask(self, mut request: http::Request<Body>) -> Result<http::Response<Body>, Status> {
        let links = BinaryMetadataValue::from_bytes(self.links.as_os_str().as_encoded_bytes());
        let links = http::HeaderValue::from_bytes(links.as_encoded_bytes());
        let links = links.map_err(|error| Status::internal(error.to_string()))?;
        request.headers_mut().insert(vm_core::LINK_SOCKET, links);
        let off = || Status::failed_precondition("Sandboxes aren't turned on for this computer.");
        crate::held_here::service(self.socket.as_deref().ok_or_else(off)?)
            .await?
            .oneshot(request)
            .await
            .map_err(|_| Status::unavailable("The computer's sandboxes stopped answering."))
    }
}

impl Service<http::Request<Body>> for Machines {
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = BoxFuture<'static, Result<Self::Response, Infallible>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        let machines = self.clone();
        Box::pin(async move {
            Ok(machines
                .pass(request)
                .await
                .unwrap_or_else(Status::into_http))
        })
    }
}

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod tests {
    use tonic::codegen::http::HeaderValue;

    use super::*;
    use crate::HostId;

    /// A service that says which path it was asked.
    #[derive(Clone)]
    struct Echo;

    impl NamedService for Echo {
        const NAME: &'static str = Machines::NAME;
    }

    impl Service<http::Request<Body>> for Echo {
        type Response = http::Response<Body>;
        type Error = Infallible;
        type Future = std::future::Ready<Result<Self::Response, Infallible>>;

        fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
            Poll::Ready(Ok(()))
        }

        fn call(&mut self, request: http::Request<Body>) -> Self::Future {
            let mut answer = http::Response::new(Body::empty());
            let path = HeaderValue::from_str(request.uri().path()).unwrap();
            answer.headers_mut().insert("asked", path);
            std::future::ready(Ok(answer))
        }
    }

    fn ask(from: Option<PairedDaemon>) -> http::Request<Body> {
        let mut request = http::Request::new(Body::empty());
        *request.uri_mut() = "http://host/amux.v1.MachineService/New".parse().unwrap();
        if let Some(from) = from {
            request.extensions_mut().insert(from);
        }
        request
    }

    /// A call no paired daemon was settled for reaches nothing, and one
    /// that was goes through whatever it asks.
    #[tokio::test]
    async fn only_a_paired_daemon_reaches_the_service() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("vmd");
        let machines = Machines {
            socket: Some(socket.clone()),
            links: dir.path().join(LINK_SOCKET),
        };
        let paired = PairedDaemon(HostId::nil());
        let off = machines.clone().pass(ask(Some(paired))).await.unwrap_err();
        assert_eq!(off.code(), tonic::Code::FailedPrecondition);

        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let incoming = futures_util::stream::unfold(listener, |listener| async move {
            Some((listener.accept().await.map(|(stream, _)| stream), listener))
        });
        let serving = tonic::transport::Server::builder()
            .add_service(Echo)
            .serve_with_incoming(incoming);
        let serving = tokio::spawn(serving);
        assert!(machines.clone().pass(ask(None)).await.is_err());
        let answer = machines.pass(ask(Some(paired))).await.unwrap();
        assert_eq!(answer.headers()["asked"], "/amux.v1.MachineService/New");
        serving.abort();
    }
}
