//! The accounts page: every profile here, and leaving one.

use app_core::FieldId;
use app_core::accounts::{AccountsView, DeletionFailure, LeavingQuestion, Standing};

use super::doc::{Doc, MARGIN};

fn standing_words(standing: Standing) -> &'static str {
    match standing {
        Standing::NoAccount => "no account",
        Standing::SignedOut => "signed out",
        Standing::Connecting => "connecting",
        Standing::Free => "Free",
        Standing::Pro => "Pro",
        Standing::Retrying => "reconnecting",
        Standing::SignInAgain => "sign in again to stay connected",
        Standing::NeedsUpdate => "needs an update",
    }
}

pub(super) fn draw(doc: &mut Doc, view: &AccountsView, fields: &super::Fields<'_>) {
    let theme = doc.theme;
    doc.blank().line().put("Accounts", theme.emphasis()).blank();
    for line in &view.accounts {
        let who = [&line.email, &line.name, &line.label]
            .into_iter()
            .find(|who| !who.is_empty())
            .cloned()
            .unwrap_or_else(|| "this device".to_owned());
        doc.line()
            .put(if line.in_front { "● " } else { "  " }, theme.attention());
        doc.put(
            who,
            if line.in_front {
                theme.bright()
            } else {
                theme.text()
            },
        )
        .put(
            format!("  {}", standing_words(line.standing)),
            theme.muted(),
        );
        if line.signing_in {
            doc.put("  signing in…", theme.faint());
        }
        doc.offer("switch to it", &line.switch)
            .offer("sign in", &line.sign_in)
            .offer("get Pro", &line.get_pro)
            .careful("sign out", &line.sign_out)
            .careful("remove", &line.remove)
            .careful("delete", &line.delete);
    }
    doc.blank().line().offer("add an account", &view.add);
    let Some(question) = &view.question else {
        return;
    };
    doc.blank();
    match question {
        LeavingQuestion::Remove {
            email,
            remove,
            cancel,
            ..
        } => {
            doc.para(
                &format!("Remove {email} from this device? Its agents stay on its account."),
                MARGIN,
                theme.warning(),
            );
            doc.line()
                .offer("remove", remove)
                .offer("cancel", cancel)
                .asks();
        }
        LeavingQuestion::Delete {
            email,
            failed,
            delete,
            cancel,
            ..
        } => {
            doc.para(
                &format!("Delete the account {email} for good? Type its email to say so."),
                MARGIN,
                theme.warning(),
            );
            doc.line();
            let enter = delete.ready().cloned().map(app_term::TermIntent::Act);
            fields.put(doc, FieldId::AccountEmail, email, enter);
            if let Some(failed) = failed {
                let why = match failed {
                    DeletionFailure::Refused(words) => words.clone(),
                    DeletionFailure::CouldNotTell => {
                        "nobody could tell whether it was deleted".to_owned()
                    }
                    DeletionFailure::Unrecognised => "the email does not match".to_owned(),
                };
                doc.para(&format!("Not deleted: {why}"), MARGIN, theme.warning());
            }
            doc.line()
                .offer("delete", delete)
                .offer("cancel", cancel)
                .asks();
        }
        LeavingQuestion::Renews {
            email,
            stop,
            cancel,
            ..
        } => {
            doc.para(
                &format!("{email}’s Pro renews by itself. Stop it renewing first?"),
                MARGIN,
                theme.warning(),
            );
            doc.line()
                .offer("stop it renewing", stop)
                .offer("cancel", cancel)
                .asks();
        }
    }
}
