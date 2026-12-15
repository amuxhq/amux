//! Adding a machine over SSH, as its steps read while it happens.

use wire::add_over_ssh_response::News;
use wire::{AddFailure, AddStage};

use crate::{Device, DevicePlace};

/// A machine being added, from what its daemon has said so far.
#[derive(Clone, Debug, PartialEq)]
pub struct Adding {
    /// What its person calls it.
    pub name: String,
    /// Who SSH signs in as there; empty when only SSH knows.
    pub user: String,
    /// The account it is to be signed in to.
    pub account: Option<String>,
    now: AddStage,
    found: Option<wire::SshFound>,
    /// What ssh waits to be told.
    pub question: Option<wire::SshQuestion>,
    pub end: Option<AddEnd>,
}

/// The machines to offer beside `devices`: one that can be asked to pair is
/// offered as that instead.
pub fn ssh_offers(machines: &[wire::SshMachine], devices: &[Device]) -> Vec<wire::SshMachine> {
    let ready = |machine: &&wire::SshMachine| {
        devices.iter().any(|device| {
            device.place == DevicePlace::Ready
                && device.entry.name().eq_ignore_ascii_case(&machine.name)
        })
    };
    machines
        .iter()
        .filter(|machine| !ready(machine))
        .cloned()
        .collect()
}

/// Where a machine is known from: "linux · tailscale", "ssh config"; or
/// what to do with one that cannot be added from here.
pub fn ssh_words(machine: &wire::SshMachine) -> String {
    let platform = match machine.platform() {
        wire::Platform::Windows => return "windows · install amux there".to_owned(),
        wire::Platform::Macos => Some("mac"),
        wire::Platform::Linux => Some("linux"),
        _ => None,
    };
    let known = if machine.on_tailnet {
        "tailscale"
    } else {
        "ssh config"
    };
    platform.map_or_else(
        || known.to_owned(),
        |platform| format!("{platform} · {known}"),
    )
}

/// How adding a machine ended.
#[derive(Clone, Debug, PartialEq)]
pub enum AddEnd {
    Added(wire::AddedMachine),
    /// Why not, as a sentence to show.
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AddStepState {
    Done,
    Now,
    Next,
    Failed,
}

const STAGES: [AddStage; 5] = [
    AddStage::Connect,
    AddStage::Install,
    AddStage::Start,
    AddStage::Pair,
    AddStage::SignIn,
];

impl Adding {
    pub fn new(name: String, user: String, account: Option<String>) -> Adding {
        Adding {
            name,
            user,
            account,
            now: AddStage::Connect,
            found: None,
            question: None,
            end: None,
        }
    }

    pub fn hear(&mut self, news: News) {
        match news {
            News::Doing(stage) => {
                self.now = AddStage::try_from(stage).unwrap_or(self.now);
                self.question = None;
            }
            News::Found(found) => {
                if !found.account.is_empty() {
                    self.account = None;
                }
                self.found = Some(found);
                self.question = None;
            }
            News::Question(question) => self.question = Some(question),
            News::Added(added) => {
                self.question = None;
                self.end = Some(AddEnd::Added(added));
            }
            News::Failed(failed) => {
                self.question = None;
                // A daemon that went away said nothing of the step.
                if failed.stage() != AddStage::Unspecified {
                    self.now = failed.stage();
                }
                let why = failed_words(&failed, self.now, &self.name);
                self.end = Some(AddEnd::Failed(why));
            }
        }
    }

    /// The account the machine had already, which is left alone.
    pub fn own_account(&self) -> Option<&str> {
        self.found
            .as_ref()
            .map(|found| found.account.as_str())
            .filter(|account| !account.is_empty())
    }

    /// Every step in order, each as it reads now. One that does not apply
    /// is left out.
    pub fn steps(&self) -> Vec<(AddStepState, String)> {
        STAGES
            .into_iter()
            .filter(|stage| match stage {
                AddStage::SignIn => self.account.is_some(),
                _ => true,
            })
            .map(|stage| {
                let state = match &self.end {
                    Some(AddEnd::Added(_)) => AddStepState::Done,
                    _ if stage < self.now => AddStepState::Done,
                    _ if stage > self.now => AddStepState::Next,
                    Some(AddEnd::Failed(_)) => AddStepState::Failed,
                    None => AddStepState::Now,
                };
                let words = match state {
                    AddStepState::Done => self.done(stage),
                    _ => doing(stage).to_owned(),
                };
                (state, words)
            })
            .collect()
    }

    fn done(&self, stage: AddStage) -> String {
        match stage {
            AddStage::Install => match &self.found {
                Some(found) if found.installed => format!("Installed amux {}", found.version),
                Some(found) => format!("amux {} was there already", found.version),
                None => "Installed amux".to_owned(),
            },
            AddStage::Start => "amux is running".to_owned(),
            AddStage::Pair => "Paired".to_owned(),
            AddStage::SignIn => match &self.account {
                Some(account) => format!("Signed in as {account}"),
                None => "Signed in".to_owned(),
            },
            _ if self.user.is_empty() => "Connected over SSH".to_owned(),
            _ => format!("Connected over SSH as {}", self.user),
        }
    }
}

fn doing(stage: AddStage) -> &'static str {
    match stage {
        AddStage::Install => "Installing amux",
        AddStage::Start => "Starting amux",
        AddStage::Pair => "Pairing",
        AddStage::SignIn => "Signing in",
        _ => "Connecting over SSH",
    }
}

fn failed_words(failed: &wire::AddFailed, stage: AddStage, name: &str) -> String {
    match failed.reason() {
        AddFailure::TooOld => format!(
            "The amux on {name} is too old to be added. Run `amux update` there, then try again."
        ),
        AddFailure::ThisDevice => format!("{name} is this device."),
        AddFailure::Unspecified => {
            let message = failed.message.trim_end_matches('.');
            format!("{} didn’t work: {message}.", doing(stage))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(news: impl IntoIterator<Item = News>) -> Adding {
        let mut adding = Adding::new("nova".into(), "ada".into(), Some("ada@example.com".into()));
        news.into_iter().for_each(|news| adding.hear(news));
        adding
    }

    fn drawn(adding: &Adding) -> String {
        adding
            .steps()
            .into_iter()
            .map(|(state, words)| {
                let mark = match state {
                    AddStepState::Done => '✓',
                    AddStepState::Now => '…',
                    AddStepState::Next => ' ',
                    AddStepState::Failed => '✗',
                };
                format!("{mark} {words}\n")
            })
            .collect()
    }

    fn doing(stage: AddStage) -> News {
        News::Doing(stage as i32)
    }

    fn found(installed: bool, account: &str) -> News {
        News::Found(wire::SshFound {
            version: "0.11.0".into(),
            installed,
            account: account.into(),
        })
    }

    #[test]
    fn each_step_reads_as_it_is_done() {
        let question = wire::SshQuestion {
            text: "ada@nova's password:".into(),
            secret: true,
        };
        let adding = heard([doing(AddStage::Connect), News::Question(question.clone())]);
        assert_eq!(adding.question, Some(question));
        let adding = heard([
            doing(AddStage::Connect),
            doing(AddStage::Install),
            found(true, ""),
            doing(AddStage::Start),
            doing(AddStage::Pair),
        ]);
        assert_eq!(
            drawn(&adding),
            "✓ Connected over SSH as ada\n\
             ✓ Installed amux 0.11.0\n\
             ✓ amux is running\n\
             … Pairing\n\
             \x20 Signing in\n"
        );
    }

    #[test]
    fn a_machine_with_its_own_account_is_not_signed_in() {
        let adding = heard([
            found(false, "bob@example.com"),
            News::Added(wire::AddedMachine::default()),
        ]);
        assert_eq!(adding.own_account(), Some("bob@example.com"));
        assert_eq!(
            drawn(&adding),
            "✓ Connected over SSH as ada\n\
             ✓ amux 0.11.0 was there already\n\
             ✓ amux is running\n\
             ✓ Paired\n"
        );
    }

    #[test]
    fn a_failed_step_says_why_and_the_rest_wait() {
        let failed = |stage: AddStage, reason: AddFailure, message: &str| {
            heard([News::Failed(wire::AddFailed {
                stage: stage as i32,
                reason: reason as i32,
                message: message.into(),
            })])
        };
        let adding = failed(
            AddStage::Install,
            AddFailure::Unspecified,
            "Error: unsupported operating system: FreeBSD",
        );
        assert_eq!(
            drawn(&adding),
            "✓ Connected over SSH as ada\n\
             ✗ Installing amux\n\
             \x20 Starting amux\n\
             \x20 Pairing\n\
             \x20 Signing in\n"
        );
        let why = |adding: Adding| match adding.end {
            Some(AddEnd::Failed(why)) => why,
            end => panic!("{end:?}"),
        };
        assert_eq!(
            why(adding),
            "Installing amux didn’t work: Error: unsupported operating system: FreeBSD."
        );
        assert_eq!(
            why(failed(AddStage::Connect, AddFailure::TooOld, "error: …")),
            "The amux on nova is too old to be added. Run `amux update` there, then try again."
        );
        assert_eq!(
            why(failed(AddStage::Connect, AddFailure::ThisDevice, "")),
            "nova is this device."
        );
    }
}
