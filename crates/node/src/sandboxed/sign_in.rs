//! Signing a program in here for the device that controls this sandbox, which
//! keeps what comes of it.

use link_layer::trust::Role;
use wire::{ErrorCode, SignInProgramResponse};

use crate::HostId;
use crate::grpc::{EventStream, wire_error};
use crate::runtime::ProfileRuntime;
use crate::shared::sign_ins::{Answers, From};

impl ProfileRuntime {
    /// Signs `program` in here for every sandbox of the person's, as a sandbox
    /// is asked to by the device `from`. What the sandbox has of an earlier
    /// sign-in is no part of it.
    pub(crate) fn sign_in_for_controller(
        &self,
        from: HostId,
        program: &str,
        answers: Answers,
    ) -> Result<EventStream<SignInProgramResponse>, wire::Error> {
        if self.sandboxed().is_none() || self.driver().role(from) != Some(Role::Controller) {
            return Err(wire_error(
                ErrorCode::PermissionDenied,
                "a program is signed in for sandboxes on the device in front of its person",
            ));
        }
        self.sign_in_apart(From::New, program, answers)
    }
}
