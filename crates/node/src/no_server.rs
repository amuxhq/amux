//! Holding sandboxes, on a system that can't.

use wire::{ErrorCode, SetUpSandboxServerRequest, SetUpServerOutcome};

use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;

fn cannot<T>() -> Result<T, wire::Error> {
    let why = "This device can’t hold sandboxes.";
    Err(wire_error(ErrorCode::FailedPrecondition, why))
}

impl ProfileRuntime {
    pub(crate) async fn set_up_server(
        &self,
        _: SetUpSandboxServerRequest,
    ) -> Result<SetUpServerOutcome, wire::Error> {
        cannot()
    }

    pub(crate) async fn change_server(&self, _: vm_core::Amounts) -> Result<(), wire::Error> {
        cannot()
    }

    pub(crate) async fn turn_off_server(&self) -> Result<(), wire::Error> {
        cannot()
    }

    pub(crate) fn server_said(&self) -> Option<wire::SandboxServer> {
        None
    }
}
