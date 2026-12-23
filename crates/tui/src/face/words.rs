//! Words the pages share.

use app_core::NotTaken;

/// Why a change did not take, as the end of a sentence.
pub(super) fn not_taken(why: &NotTaken) -> String {
    match why {
        NotTaken::NotRunning => "amux is not running".to_owned(),
        NotTaken::Lost => "the connection broke, and it may have been done".to_owned(),
        NotTaken::Said(words) => words.clone(),
    }
}

/// What was asked of the agent and not done, and why, or that it may not
/// have been.
pub(super) fn not_done_by_agent(view: &app_core::card::NotDoneView) -> String {
    use app_core::SettingChange;
    use app_core::card::AskedOfAgent;
    let said = |not: String, may_not: String| match &view.why {
        Some(why) => format!("{not}: {}", super::asks::refusal_words(why)),
        None => may_not,
    };
    let set = |what: &str, to: &str| {
        said(
            format!("The {what} didn't change{to}"),
            format!("The {what} may not have changed{to}"),
        )
    };
    match &view.asked {
        AskedOfAgent::Stop => said(
            "The agent didn't stop".to_owned(),
            "The agent may not have stopped".to_owned(),
        ),
        AskedOfAgent::Set(SettingChange::Model(model)) => set("model", &format!(" to {model}")),
        AskedOfAgent::Set(SettingChange::Effort(effort)) => set("effort", &format!(" to {effort}")),
        AskedOfAgent::Set(_) => set("setting", ""),
    }
}

/// Why something asked of an agent's device was not done.
pub(super) fn not_done(why: &app_core::fleet::NotDone) -> String {
    use app_core::fleet::NotDone;
    match why {
        NotDone::Unreachable => "its device cannot be reached".to_owned(),
        NotDone::NotCarried(words) | NotDone::Unpaired(words) | NotDone::Refused(words) => {
            words.clone()
        }
        NotDone::MayHaveBeen => "it may not have been done".to_owned(),
        #[allow(unreachable_patterns)]
        _ => "it was not done".to_owned(),
    }
}
