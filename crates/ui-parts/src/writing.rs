//! What stands around a message being written: why something was not sent,
//! what waits, and what the agent runs on.

use app_core::card::{AskedOfAgent, NotDoneView};
use app_core::composer::{Notice, QueuedView, UnderwayView};
use app_core::message::{NotAttached, NotAttachedWhy};
use app_core::{
    AwayReason, ClientCommand, ComposerWait, ControlsSummary, PermissionChoice, SettingChange,
    SignInView, Underway,
};
use ui_format::{ProsePart, Segment};
use ui_state::{Refusal, RefusalReason};
use wire::SignInState;

use crate::around;
use crate::said::{capital, chip_words};

/// Under who runs a subagent, where its message field would be.
pub const TAKES_NO_MESSAGES: &str = "It takes no messages.";

/// Who runs a subagent that its parent's program runs. `agent` is what that
/// program is called, or "".
pub fn run_by(agent: &str) -> String {
    let agent = if agent.is_empty() {
        "Its parent"
    } else {
        agent
    };
    format!("{agent} runs this subagent")
}

/// What the message field says while nothing is written in it. `here` is what
/// the device it is on is called: "this Mac".
pub fn message_hint(wait: Option<&ComposerWait>, host: &str, working: bool, here: &str) -> String {
    let why = match wait {
        None if working => return "Queue a message".to_owned(),
        None => return "Reply".to_owned(),
        Some(ComposerWait::CatchingUp) => "Catching up".to_owned(),
        Some(ComposerWait::Reconnecting) => "Reconnecting".to_owned(),
        Some(ComposerWait::HostAway { host: named, away }) => {
            let host = named.as_deref().unwrap_or(host);
            match away {
                AwayReason::DeviceRevoked => format!("{host} unpaired {}", here),
                AwayReason::DeviceSignedOut => capital(&format!("{} is signed out", here)),
                AwayReason::Offline | AwayReason::RelayNeedsPro => {
                    format!("{host} is out of reach")
                }
            }
        }
    };
    format!("{why} · your draft is kept")
}

/// `agent` is the program's name, as its host gives it.
pub fn notice(notice: &Notice, agent: &str) -> String {
    match notice {
        Notice::NotSent(refused) => format!("Not sent: {}", refusal(refused)),
        Notice::NotAttached(file) => not_attached(file),
        Notice::NoLongerWaiting => "The agent had already started on it.".to_owned(),
        Notice::NotConfirmed => "The connection dropped before the agent answered.".to_owned(),
        Notice::NoSuchCommand {
            command,
            offered,
            hint,
        } => no_such_command(command, offered, hint.as_deref(), agent),
        Notice::NoSuchValue {
            command,
            value,
            offered,
        } => {
            let what = match command {
                ClientCommand::Effort => "effort level",
                ClientCommand::Model | ClientCommand::Rename => "model",
            };
            let offers = match &offered[..] {
                [] => String::new(),
                offered => format!(" It offers {}.", offered.join(", ")),
            };
            format!("No {what} named {value}.{offers}")
        }
        Notice::NotRunning(command) => match command {
            ClientCommand::Model => "The model can be changed once the agent runs.",
            ClientCommand::Effort => "The effort can be changed once the agent runs.",
            ClientCommand::Rename => "The agent can be renamed once it runs.",
        }
        .to_owned(),
        Notice::NotRenamed(why) => format!("Not renamed: {why}"),
        Notice::NotRestarted(why) => format!("Not started again: {why}"),
    }
}

pub fn not_attached(file: &NotAttached) -> String {
    let name = &file.name;
    match &file.why {
        NotAttachedWhy::TooLarge { limit_mb } => format!(
            "{name} is not attached because it is over the {limit_mb} MB limit for attachments."
        ),
        NotAttachedWhy::NoImages => "This agent takes no images.".to_owned(),
        NotAttachedWhy::Failed(why) => format!("{name} is not attached: {why}"),
    }
}

/// "Codex does not run /status here. It runs /compact, /clear." or, for a
/// skill, "Codex takes a skill as a mention: type $lint."
fn no_such_command(command: &str, offered: &[String], hint: Option<&str>, agent: &str) -> String {
    let slashed = |name: &str| match name.starts_with(['/', '$']) {
        true => name.to_owned(),
        false => format!("/{name}"),
    };
    let agent = if agent.is_empty() {
        "This agent"
    } else {
        agent
    };
    if let Some(hint) = hint {
        return format!("{agent} takes a skill as a mention: type {hint}.");
    }
    let runs = match offered {
        [] => String::new(),
        offered => {
            let offered: Vec<_> = offered.iter().map(|name| slashed(name)).collect();
            format!(" It runs {}.", offered.join(", "))
        }
    };
    format!("{agent} does not run {} here.{runs}", slashed(command))
}

/// Why the agent or its device refused something: in their own words where
/// they have any.
pub fn refusal(refused: &Refusal) -> String {
    if let Some(detail) = &refused.detail {
        return detail.clone();
    }
    match refused.reason {
        RefusalReason::Exited => "it had exited",
        RefusalReason::Exiting => "it was exiting",
        RefusalReason::AgentClosed => "it is settled",
        RefusalReason::Draining => "its device is shutting down",
        RefusalReason::HostUnreachable => "its device is away",
        RefusalReason::Unsupported => "this agent can’t take it",
        RefusalReason::ClosedAsk => "the ask had already closed",
        RefusalReason::NotQueued => "it was no longer queued",
        RefusalReason::TooLong => "it is longer than the agent takes",
        RefusalReason::Unspecified => "it was refused",
    }
    .to_owned()
}

/// What was asked of the agent and not done, and why, or that it may not
/// have been.
pub fn not_done(view: &NotDoneView) -> String {
    let said = |not: &str, may_not: &str| match &view.why {
        Some(why) => format!("{not}: {}", refusal(why)),
        None => may_not.to_owned(),
    };
    let set = |what: &str, to: &str| {
        said(
            &format!("The {what} didn’t change{to}"),
            &format!("The {what} may not have changed{to}"),
        )
    };
    match &view.asked {
        AskedOfAgent::Stop => said("The agent didn’t stop", "The agent may not have stopped"),
        AskedOfAgent::Set(SettingChange::Model(model)) => set("model", &format!(" to {model}")),
        AskedOfAgent::Set(SettingChange::Effort(effort)) => set("effort", &format!(" to {effort}")),
        AskedOfAgent::Set(_) => set("setting", ""),
    }
}

/// The title of the notice that a provider is to be signed in to, and what
/// it says under it: the account and what went wrong, how to sign in on the
/// agent's device, and that sending tries again, since nothing here can sign
/// it in.
pub fn sign_in(view: &SignInView, device: &str) -> (String, String) {
    let state = match view.state {
        SignInState::Failed => "Sign-in failed",
        _ => "Signed out",
    };
    let account = match view.account.as_str() {
        "" => state.to_owned(),
        account => format!("{state} · {account}"),
    };
    let steps = match view.hint.trim().trim_end_matches('.') {
        "" => format!("Sign it in on {device}."),
        steps => format!("{steps} on {device}."),
    };
    let again = "Signed in elsewhere? Send a message to try again.";
    let lines = [&account, &view.message, &steps, again];
    let lines: Vec<_> = lines.into_iter().filter(|line| !line.is_empty()).collect();
    let title = format!("{} needs you to sign in", view.provider_name);
    (title, lines.join("\n"))
}

/// A message on one line, its files by their names.
fn line<'a>(parts: impl IntoIterator<Item = &'a Segment>) -> String {
    let said = parts.into_iter().map(|part| match part {
        Segment::Text(words) => words.clone(),
        Segment::Attachment(view) => format!("[{}]", chip_words(view).0),
    });
    let said: String = said.collect();
    said.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a message that waits for the agent says, and how it waits.
pub fn queued(view: &QueuedView) -> (String, String) {
    let state = match &view.row {
        row if row.steered => "steered".to_owned(),
        row => match &row.from_agent {
            Some(agent) => format!("queued from {agent}"),
            None => "queued".to_owned(),
        },
    };
    (line(&view.row.text), state)
}

/// The same of one on its way.
pub fn underway(view: &UnderwayView, device: &str) -> (String, String) {
    let parts = view.prompt.text.iter().map(|part| match part {
        ProsePart::Text(words) => Segment::Text(words.source.clone()),
        ProsePart::Attachment(view) => Segment::Attachment(view.clone()),
    });
    let state = around::underway(view.prompt.underway, device);
    let words = line(&parts.collect::<Vec<_>>());
    (words, state.unwrap_or_else(|| "queued".to_owned()))
}

pub fn is_lost(view: &UnderwayView) -> bool {
    view.prompt.underway == Underway::MayNotHaveArrived
}

/// "High", "XHigh": providers list efforts in small letters, with no name of
/// their own.
pub fn effort(value: &str) -> String {
    match value {
        "xhigh" => "XHigh".to_owned(),
        value => capital(value),
    }
}

pub fn permission(choice: &PermissionChoice) -> &str {
    if choice.custom {
        "Custom"
    } else {
        &choice.display_name
    }
}

/// What a list says of a permission beyond its name.
pub fn permission_detail(choice: &PermissionChoice) -> &str {
    match choice {
        it if it.unlisted => "Reported by the agent",
        it if !it.settable && !it.never_asks => "Can’t be picked from here",
        it if it.does.is_empty() && it.never_asks => "Acts without asking",
        it => &it.does,
    }
}

/// What an agent runs on, beside its composer: the model, and after it the
/// effort, the permission in force, which decides what it does unasked, and a
/// mode that is not the usual one. Of each after the model, whether it is a
/// warning: that the agent asks before nothing.
pub fn runs_on(
    controls: &ControlsSummary,
    permission: Option<&PermissionChoice>,
) -> (String, Vec<(String, bool)>) {
    let effort = controls.effort.as_deref().map(|it| (effort(it), false));
    let permission = permission.or(controls.permission.as_ref());
    let permission = permission.map(|it| (self::permission(it).to_owned(), it.never_asks));
    let mode = controls.mode.as_ref();
    let mode = mode.map(|it| (it.display_name.clone(), false));
    let rest = [effort, permission, mode].into_iter().flatten().collect();
    (controls.model.clone().unwrap_or_default(), rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_message_says_what_sending_would_do_or_why_it_waits() {
        let away = |away, host: Option<&str>| ComposerWait::HostAway {
            host: host.map(str::to_owned),
            away,
        };
        let hint = |wait: ComposerWait| message_hint(Some(&wait), "studio", true, "this Mac");
        let kept = [
            (ComposerWait::CatchingUp, "Catching up"),
            (away(AwayReason::Offline, None), "studio is out of reach"),
            (
                away(AwayReason::DeviceRevoked, Some("attic")),
                "attic unpaired this Mac",
            ),
            (
                away(AwayReason::DeviceSignedOut, None),
                "This Mac is signed out",
            ),
        ];
        for (wait, why) in kept {
            assert_eq!(hint(wait), format!("{why} · your draft is kept"));
        }
        assert_eq!(message_hint(None, "studio", false, "this Mac"), "Reply");
        assert_eq!(
            message_hint(None, "studio", true, "this Mac"),
            "Queue a message"
        );
    }

    #[test]
    fn of_what_an_agent_runs_on_only_a_permission_that_never_asks_warns() {
        let permission = |never_asks| PermissionChoice {
            value: "it".to_owned(),
            display_name: "It".to_owned(),
            custom: false,
            current: true,
            unlisted: false,
            normal: false,
            never_asks,
            settable: true,
            does: String::new(),
        };
        let controls = ControlsSummary {
            model: Some("Haiku".to_owned()),
            effort: Some("high".to_owned()),
            ..Default::default()
        };
        let warned = |never_asks| {
            let (_, rest) = runs_on(&controls, Some(&permission(never_asks)));
            let warned = rest.into_iter().filter(|(_, warns)| *warns);
            warned.map(|(said, _)| said).collect::<Vec<_>>()
        };
        assert_eq!(warned(true), ["It"]);
        assert!(warned(false).is_empty());
    }

    #[test]
    fn a_command_the_agent_does_not_run_is_told_with_those_it_does() {
        let runs = ["compact".to_owned(), "$lint".to_owned()];
        assert_eq!(
            no_such_command("status", &runs, None, "Codex"),
            "Codex does not run /status here. It runs /compact, $lint."
        );
        assert_eq!(
            no_such_command("/lint", &[], Some("$lint"), ""),
            "This agent takes a skill as a mention: type $lint."
        );
    }
}
