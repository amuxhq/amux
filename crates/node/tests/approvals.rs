//! Who may read which keys there are to ask for, and who may allow one.

use tonic::{Code, Status};

use crate::host_acts::{EVERYONE, Setup, Who};

fn is_refused<T>(answer: Result<T, Status>) -> bool {
    answer.is_err_and(|refused| refused.code() == Code::PermissionDenied)
}

/// An agent of this host reads the list and nobody else does; a person answers
/// and stops, wherever they are, and no agent does.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_only_reads_the_list_and_a_person_only_decides() {
    let host = Setup::new().start().await;
    for who in EVERYONE {
        let mut approvals = host.approvals(who);
        let listed = approvals.list_secrets(wire::ListSecretsRequest {});
        assert_eq!(is_refused(listed.await), who != Who::AgentHere, "{who:?}");
        let answered = approvals.answer_approval(wire::AnswerApprovalRequest::default());
        assert_eq!(is_refused(answered.await), who.is_agent(), "{who:?}");
        let stopped = approvals.stop_approvals(wire::StopApprovalsRequest::default());
        assert_eq!(is_refused(stopped.await), who.is_agent(), "{who:?}");
    }
    host.stop().await;
}
