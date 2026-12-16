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
