//! amux's errors: `google.rpc.Status` values, gRPC's richer error model.
//!
//! The code is gRPC's own. What the code alone does not say rides in the
//! details as Any: a `google.rpc.ErrorInfo` naming one of amux's
//! [`ErrorReason`]s.

use crate::rpc::{Code, ErrorInfo, Status};
use crate::{ErrorReason, Refusal};

/// The domain of every `ErrorInfo` amux writes.
pub(crate) const DOMAIN: &str = "amux.sh";

pub(crate) const REASON_PREFIX: &str = "ERROR_REASON_";

const REFUSAL_PREFIX: &str = "REFUSAL_";

/// The `ErrorInfo` metadata key naming the refusal of a REFUSED error.
const REFUSAL_KEY: &str = "refusal";

impl Status {
    pub fn new(code: Code, message: impl Into<String>) -> Status {
        Status {
            code: code as i32,
            message: message.into(),
            details: Vec::new(),
        }
    }

    /// An error the code alone does not say: `reason`'s code, and an
    /// `ErrorInfo` naming it.
    pub fn because(reason: ErrorReason, message: impl Into<String>) -> Status {
        let code = match reason {
            ErrorReason::Unspecified => Code::Unknown,
            ErrorReason::HostUnreachable | ErrorReason::VersionMismatch | ErrorReason::Refused => {
                Code::FailedPrecondition
            }
            ErrorReason::Asleep => Code::Unavailable,
            ErrorReason::PaymentRequired | ErrorReason::SystemPermission => Code::PermissionDenied,
        };
        let info = ErrorInfo {
            reason: reason
                .as_str_name()
                .trim_start_matches(REASON_PREFIX)
                .to_owned(),
            domain: DOMAIN.to_owned(),
            metadata: Default::default(),
        };
        Status::new(code, message).with_detail(&info)
    }

    /// An agent's refusal of an input or a message, relayed as an error:
    /// FAILED_PRECONDITION, with an `ErrorInfo` of reason REFUSED naming
    /// the refusal, so a caller reads which without parsing words.
    pub fn refused(refusal: Refusal, message: impl Into<String>) -> Status {
        let info = ErrorInfo {
            reason: ErrorReason::Refused
                .as_str_name()
                .trim_start_matches(REASON_PREFIX)
                .to_owned(),
            domain: DOMAIN.to_owned(),
            metadata: [(
                REFUSAL_KEY.to_owned(),
                refusal
                    .as_str_name()
                    .trim_start_matches(REFUSAL_PREFIX)
                    .to_owned(),
            )]
            .into(),
        };
        Status::new(Code::FailedPrecondition, message).with_detail(&info)
    }

    /// The refusal a REFUSED error names.
    pub fn refusal(&self) -> Option<Refusal> {
        let info = self.detail::<ErrorInfo>()?;
        if info.domain != DOMAIN || self.reason() != Some(ErrorReason::Refused) {
            return None;
        }
        Refusal::from_str_name(&format!(
            "{REFUSAL_PREFIX}{}",
            info.metadata.get(REFUSAL_KEY)?
        ))
    }

    /// The status with `detail` added to its details.
    pub fn with_detail<M: prost::Name>(mut self, detail: &M) -> Status {
        self.details
            .push(prost_types::Any::from_msg(detail).expect("a message encodes into a Vec"));
        self
    }

    /// The code, or UNKNOWN for a number this build does not know.
    pub fn code(&self) -> Code {
        Code::try_from(self.code).unwrap_or(Code::Unknown)
    }

    /// The amux reason an `ErrorInfo` in the details names.
    pub fn reason(&self) -> Option<ErrorReason> {
        let info = self.detail::<ErrorInfo>()?;
        if info.domain != DOMAIN {
            return None;
        }
        ErrorReason::from_str_name(&format!("{REASON_PREFIX}{}", info.reason))
    }

    /// The first detail of type `M`.
    pub fn detail<M: prost::Name + Default>(&self) -> Option<M> {
        self.details
            .iter()
            .find(|any| any.type_url == M::type_url())
            .and_then(|any| any.to_msg().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_rides_as_error_info_naming_it() {
        let status = Status::refused(Refusal::AgentClosed, "closed");
        assert_eq!(status.code(), Code::FailedPrecondition);
        assert_eq!(status.reason(), Some(ErrorReason::Refused));
        assert_eq!(status.refusal(), Some(Refusal::AgentClosed));
        assert_eq!(Status::new(Code::FailedPrecondition, "x").refusal(), None);
    }

    #[test]
    fn a_reason_rides_as_error_info_on_its_code() {
        let status = Status::because(ErrorReason::HostUnreachable, "the desk is away");
        assert_eq!(status.code(), Code::FailedPrecondition);
        assert_eq!(status.reason(), Some(ErrorReason::HostUnreachable));
        let info = status.detail::<ErrorInfo>().expect("an ErrorInfo");
        assert_eq!(
            (info.reason.as_str(), info.domain.as_str()),
            ("HOST_UNREACHABLE", DOMAIN)
        );
        assert_eq!(
            status.details[0].type_url,
            "type.googleapis.com/google.rpc.ErrorInfo"
        );
        assert_eq!(Status::new(Code::NotFound, "no such agent").reason(), None);
    }
}
