//! What an agent wants of the person, in the plain form its readers share.
//!
//! The fleet row and a push say the same thing, so they read one type. A
//! protobuf `Notice` is what travels; this is what a reader words, on any
//! client and in a notification extension with no protobuf in it, whose
//! mirror in Swift or Kotlin is written by hand.

use serde::{Deserialize, Serialize};

use crate::{
    ApprovalRequest, ExitCause, IncarnationEnd, Notice, RequestEffect, approval_request,
    ask_notice, blocked_notice, notice,
};

impl ExitCause {
    /// Whether the agent ended in a way nobody meant. A cause this build
    /// doesn't know is not failure, and neither is a suspension, which the
    /// agent chose and the next message undoes.
    pub fn failed(cause: i32) -> bool {
        !matches!(
            Self::try_from(cause).unwrap_or_default(),
            Self::Unspecified
                | Self::Finished
                | Self::Stopped
                | Self::Killed
                | Self::Quit
                | Self::Suspended
        )
    }
}

impl IncarnationEnd {
    /// The provider's own end: its exit code, or the signal that ended it.
    pub fn provider_exited(code: Option<i32>, signal: Option<i32>) -> Self {
        // A clean exit is not a failure: the program finished of its own
        // accord.
        let cause = if code == Some(0) {
            ExitCause::Quit
        } else {
            ExitCause::ProviderExited
        };
        IncarnationEnd {
            cause: cause as i32,
            detail: None,
            exit_code: code.filter(|_| cause == ExitCause::ProviderExited),
            signal,
        }
    }

    /// What the end says beyond its cause, in words a person reads: the
    /// cause's own, else the provider's exit status ("exit code 1",
    /// "killed by signal 15"). None when it says nothing more.
    pub fn words(&self) -> Option<String> {
        if let Some(detail) = self.detail.as_deref().filter(|detail| !detail.is_empty()) {
            return Some(detail.to_owned());
        }
        match (self.exit_code, self.signal) {
            (_, Some(signal)) => Some(format!("killed by signal {signal}")),
            (Some(code), None) => Some(format!("exit code {code}")),
            (None, None) => None,
        }
    }

    /// Whether the provider ended by a signal a machine shutting down or a
    /// closed terminal sends (SIGHUP, SIGINT, SIGKILL, SIGTERM): killed by
    /// one, or exiting with the status a shell gives for one, 128 and its
    /// number, as a provider that catches it does (Claude exits 143 on
    /// SIGTERM). amux's own stops and kills end with causes of their own,
    /// so such a provider was ended from outside.
    pub fn signalled_from_outside(&self) -> bool {
        const SIGNALS: [i32; 4] = [1, 2, 9, 15];
        self.cause == ExitCause::ProviderExited as i32
            && (self.signal.is_some_and(|signal| SIGNALS.contains(&signal))
                || self
                    .exit_code
                    .is_some_and(|code| SIGNALS.iter().any(|signal| code == 128 + signal)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Said {
    /// The head ask.
    Ask {
        /// What an answer would name.
        key: String,
        wants: Wants,
        /// The provider's reason, when it gave one.
        why: String,
        /// How many other asks are open.
        more: u32,
    },
    /// A turn stopped because the provider isn't signed in.
    SignedOut,
    /// A turn stopped at a spent usage window; it resets at the latest reset
    /// of the windows that are, when the provider says.
    UsageLimit { resets_at_ms: Option<i64> },
    /// The provider's words for why its turn failed.
    Failed { message: String },
    /// The process ended unexpectedly: pushed, never on a row, which has the
    /// exit from the inventory.
    Died { detail: String },
    /// A long command in a terminal of the agent's workspace finished while
    /// nobody watched it: pushed, never on a row.
    TerminalFinished {
        /// The terminal, by its id.
        terminal: String,
        command: String,
        /// None when the shell did not say.
        exit_code: Option<i32>,
        duration_ms: u64,
    },
    /// An agent in a sandbox proposes how its repository is set up: pushed,
    /// never on a row.
    SetUpProposed {
        /// As its person calls it: `shop`.
        repository: String,
        /// It changes the setup there is.
        changes: bool,
    },
    /// It asks for something that takes a key it must not see.
    KeyWanted {
        /// The key, as whoever asks calls it: `Hetzner key`.
        key: String,
        /// It is one the person has not saved, and is asked to paste.
        new: bool,
        /// The website it would change something at. Empty where it only reads.
        changes: String,
        /// What it would run. Empty for a website.
        command: String,
    },
    /// Its sandbox can't start until its person does something: pushed, never
    /// on a row, which says why in fewer words.
    SandboxStopped {
        /// What the sandbox runs on, as its person knows it: `boat`.
        runs_on: String,
        why: SandboxStop,
    },
}

/// What only the person can put right about a sandbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SandboxStop {
    /// What it runs on takes the account's key no more.
    Key,
    /// The account's plan starts no more.
    Plan,
    /// What it runs on won't have this one, at the size it is.
    Refused,
    /// It started and never answered.
    NeverAnswered,
    /// Its machine is there no more.
    Gone,
}

impl SandboxStop {
    /// Said of an agent whose sandbox runs on `runs_on`.
    pub fn words(self, runs_on: &str) -> String {
        match self {
            Self::Key => format!("{runs_on} needs you to reconnect it"),
            Self::Plan => format!("{runs_on} won’t start another sandbox"),
            Self::Refused => format!("{runs_on} won’t start this sandbox"),
            Self::NeverAnswered => "Its sandbox didn’t start".to_owned(),
            Self::Gone => format!("{runs_on} no longer has its sandbox"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Wants {
    Run {
        command: String,
    },
    Change {
        path: String,
        files: u32,
        /// Whether the file is new; absent when the provider doesn't say.
        created: Option<bool>,
    },
    Use {
        server: String,
        tool: String,
    },
    Question {
        text: String,
    },
    /// The title is empty when the plan has none of its own.
    Plan {
        title: String,
    },
    Access {
        reason: String,
    },
    /// A form, a link or an ask this build cannot read: the provider's own
    /// sentence, and the server that sent it when one did.
    Other {
        server: String,
        text: String,
    },
}

impl From<Option<ask_notice::Wants>> for Wants {
    fn from(wants: Option<ask_notice::Wants>) -> Self {
        match wants {
            Some(ask_notice::Wants::Run(run)) => Self::Run {
                command: run.command,
            },
            Some(ask_notice::Wants::Change(change)) => Self::Change {
                path: change.path,
                files: change.files,
                created: change.created,
            },
            Some(ask_notice::Wants::Use(tool)) => Self::Use {
                server: tool.server,
                tool: tool.tool,
            },
            Some(ask_notice::Wants::Question(question)) => Self::Question {
                text: question.text,
            },
            Some(ask_notice::Wants::Plan(plan)) => Self::Plan { title: plan.title },
            Some(ask_notice::Wants::Access(access)) => Self::Access {
                reason: access.reason,
            },
            Some(ask_notice::Wants::Other(other)) => Self::Other {
                server: other.server,
                text: other.text,
            },
            None => Self::Other {
                server: String::new(),
                text: String::new(),
            },
        }
    }
}

/// A secret's name and that it is a key, unless the name says so.
pub fn key_called(name: &str) -> String {
    let last = name.split_whitespace().last().unwrap_or_default();
    let says = ["key", "token", "password", "secret"];
    match says.contains(&&*last.to_lowercase()) {
        true => name.to_owned(),
        false => format!("{name} key"),
    }
}

/// A command in one line, as a shell would read the same words: a word is in
/// quotes where it wouldn't be one without, and what can't be seen is spelled
/// out.
pub fn command_line(command: &[String]) -> String {
    let words: Vec<_> = command.iter().map(|word| command_word(word)).collect();
    words.join(" ")
}

/// One word of such a line.
pub fn command_word(word: &str) -> String {
    let unseen = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{feff}'
            )
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
    };
    let is_plain = |c: char| c.is_alphanumeric() || "_-./:=@%+,".contains(c);
    if word.contains(unseen) {
        let each = word.chars().map(|c| match c {
            '\n' => "\\n".to_owned(),
            '\t' => "\\t".to_owned(),
            '\'' | '\\' => format!("\\{c}"),
            c if unseen(c) => format!("\\u{:04x}", u32::from(c)),
            c => c.to_string(),
        });
        return format!("$'{}'", each.collect::<String>());
    }
    match !word.is_empty() && word.chars().all(is_plain) {
        true => word.to_owned(),
        false => format!("'{}'", word.replace('\'', "'\\''")),
    }
}

/// "a Hetzner key", "an OpenAI API key".
pub fn one_key(key: &str) -> String {
    let vowel = key.starts_with(['a', 'e', 'i', 'o', 'A', 'E', 'I', 'O']);
    let a = if vowel { "an" } else { "a" };
    format!("{a} {key}")
}

impl Said {
    /// What asks to be allowed because it takes a key.
    pub fn key_wanted(request: &ApprovalRequest) -> Self {
        let names = request.secrets.iter().map(|one| key_called(&one.name));
        let names: Vec<_> = names.collect();
        let (changes, command) = match &request.wants {
            Some(approval_request::Wants::Website(website)) => match website.effect() {
                RequestEffect::Reads | RequestEffect::Queries => (String::new(), String::new()),
                _ => (website.host.clone(), String::new()),
            },
            Some(approval_request::Wants::Run(run)) => (String::new(), command_line(&run.command)),
            None => (String::new(), String::new()),
        };
        Self::KeyWanted {
            key: names.join(", "),
            new: request.secrets.iter().any(|one| one.new.is_some()),
            changes,
            command,
        }
    }

    /// None for a notice that says nothing, as one from a newer build might.
    pub fn of(notice: Notice) -> Option<Self> {
        Some(match notice.of? {
            notice::Of::Ask(ask) => Self::Ask {
                key: ask.key,
                wants: ask.wants.into(),
                why: ask.why,
                more: ask.more,
            },
            notice::Of::Blocked(blocked) => match blocked.why? {
                blocked_notice::Why::SignedOut(_) => Self::SignedOut,
                blocked_notice::Why::Usage(usage) => Self::UsageLimit {
                    resets_at_ms: usage.resets_at_ms,
                },
                blocked_notice::Why::Failed(failed) => Self::Failed {
                    message: failed.message,
                },
            },
            notice::Of::Died(died) => Self::Died {
                detail: died
                    .ended
                    .and_then(|ended| ended.detail)
                    .unwrap_or_default(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{ExitCause, IncarnationEnd};

    /// A provider ended by a shutdown's signal, or exiting with the status
    /// a shell gives for one, reads as ended from outside; any other exit
    /// does not, and the words say the status itself.
    #[test]
    fn a_provider_ending_by_a_shutdowns_signal_reads_signalled() {
        for signal in [1, 2, 9, 15] {
            let end = IncarnationEnd::provider_exited(None, Some(signal));
            assert!(end.signalled_from_outside(), "{end:?}");
            assert_eq!(end.words(), Some(format!("killed by signal {signal}")));
        }
        for code in [129, 130, 137, 143] {
            let end = IncarnationEnd::provider_exited(Some(code), None);
            assert!(end.signalled_from_outside(), "{end:?}");
            assert_eq!(end.words(), Some(format!("exit code {code}")));
        }
        for (code, signal) in [
            (Some(1), None),
            (Some(134), None),
            (Some(15), None),
            (None, Some(6)),
        ] {
            let end = IncarnationEnd::provider_exited(code, signal);
            assert!(!end.signalled_from_outside(), "{end:?}");
        }
        let quit = IncarnationEnd::provider_exited(Some(0), None);
        assert_eq!(quit.cause(), ExitCause::Quit);
        assert_eq!(quit.words(), None);
        let unstarted = IncarnationEnd {
            cause: ExitCause::CouldNotStart as i32,
            detail: Some("no claude".into()),
            ..Default::default()
        };
        assert_eq!(unstarted.words().as_deref(), Some("no claude"));
        assert!(!unstarted.signalled_from_outside());
    }

    /// An end someone meant, a suspension and a cause this build does not
    /// know are no failure: nothing pushes "died" for them, and clients
    /// draw them as ended.
    #[test]
    fn only_an_end_nobody_meant_is_a_failure() {
        for cause in [
            ExitCause::Unspecified,
            ExitCause::Finished,
            ExitCause::Stopped,
            ExitCause::Killed,
            ExitCause::Quit,
            ExitCause::Suspended,
        ] {
            assert!(!ExitCause::failed(cause as i32), "{cause:?}");
        }
        assert!(!ExitCause::failed(9_999));
        for cause in [
            ExitCause::ProviderExited,
            ExitCause::DaemonLost,
            ExitCause::Orphaned,
            ExitCause::CouldNotStart,
            ExitCause::DirectoryFailed,
            ExitCause::EndedWhileAway,
            ExitCause::EndedUnexpectedly,
        ] {
            assert!(ExitCause::failed(cause as i32), "{cause:?}");
        }
    }
}
