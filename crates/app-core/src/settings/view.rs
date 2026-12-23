use super::change::{Choice, is_on};
use super::{Appearance, Setting, Settings, SettingsAct, Switch};
use crate::kit::Given;
use crate::{Act, NotTaken, Offer, Why};

/// The device's settings as they are, with what the person has just picked.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct SettingsPage {
    /// Absent until the settings have been read.
    pub settings: Option<SettingLines>,
    /// Hex SHA-256 of this device's public key, empty until read.
    pub device_fingerprint: String,
    /// amux does not answer, so what is shown may be old.
    pub unread: bool,
    /// What the last change that did not take was, and why not.
    pub problem: Option<SettingProblem>,
    pub nightly_question: Option<NightlyQuestion>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SettingLines {
    /// What other devices call this one.
    pub name: Given,
    /// Puts back the name it has, while another is written over it.
    pub leave_name: Offer,
    /// Absent where amux is not started by the system.
    pub start_at_login: Option<SwitchLine>,
    pub keep_awake: SwitchLine,
    pub telemetry: SwitchLine,
    pub auto_reports: SwitchLine,
    pub nightly: SwitchLine,
    pub experiments: Vec<ExperimentLine>,
    pub repositories: Vec<RepositoryLine>,
    /// Repositories being added, as they were written.
    pub adding: Vec<String>,
    pub repository: Given,
    pub add_repository: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SwitchLine {
    pub on: bool,
    pub flip: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ExperimentLine {
    pub name: String,
    pub description: String,
    pub switch: SwitchLine,
    /// amux starts again by itself to apply it, and has not yet.
    pub applying: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct RepositoryLine {
    pub path: String,
    pub remove: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SettingProblem {
    pub setting: Setting,
    pub why: NotTaken,
    pub put_away: Offer,
}

/// Nightly builds turn on usage counts and automatic reports.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NightlyQuestion {
    pub yes: Offer,
    pub no: Offer,
}

/// How the app is drawn on this device, with the way to each other way.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AppearanceView {
    pub wearing: Appearance,
    /// System, light and dark, in that order.
    pub choices: Vec<AppearanceChoice>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AppearanceChoice {
    pub appearance: Appearance,
    pub choose: Offer,
}

fn of(act: SettingsAct) -> Offer {
    Offer::Ready(Act::Settings(act))
}

impl Settings {
    /// None until the device has said what it keeps, and on an app that
    /// does not keep it.
    pub fn appearance(&self) -> Option<AppearanceView> {
        let wearing = self.appearance?;
        let all = [Appearance::System, Appearance::Light, Appearance::Dark];
        Some(AppearanceView {
            wearing,
            choices: all
                .into_iter()
                .map(|appearance| AppearanceChoice {
                    appearance,
                    choose: of(SettingsAct::Wear(appearance)),
                })
                .collect(),
        })
    }

    pub fn view(&self) -> SettingsPage {
        SettingsPage {
            settings: self.lines(),
            device_fingerprint: self
                .identity
                .as_ref()
                .map(|(_, fp)| fp.clone())
                .unwrap_or_default(),
            unread: self.unread,
            problem: self.problem.clone().map(|(setting, why)| SettingProblem {
                setting,
                why,
                put_away: of(SettingsAct::PutAwayProblem),
            }),
            nightly_question: self.nightly.then(|| NightlyQuestion {
                yes: of(SettingsAct::ConfirmNightly),
                no: of(SettingsAct::CancelNightly),
            }),
        }
    }

    fn lines(&self) -> Option<SettingLines> {
        let now = self.now()?;
        let line = |switch| {
            let on = is_on(&now, switch)?;
            let flip = SettingsAct::Set { switch, on: !on };
            let needed = matches!(switch, Switch::Telemetry | Switch::AutoReports);
            Some(SwitchLine {
                on,
                flip: match needed && now.nightly {
                    true => Offer::Disabled(Why::NightlyNeedsIt),
                    false => of(flip),
                },
            })
        };
        let always = |switch| line(switch).expect("only starting at login is ever missing");
        let sending = self.sending.iter().map(|sending| &sending.choice);
        Some(SettingLines {
            name: self.name.given(),
            leave_name: match self.naming {
                true => of(SettingsAct::LeaveName),
                false => Offer::Hidden,
            },
            start_at_login: line(Switch::StartAtLogin),
            keep_awake: always(Switch::KeepAwake),
            telemetry: always(Switch::Telemetry),
            auto_reports: always(Switch::AutoReports),
            nightly: always(Switch::Nightly),
            experiments: now
                .experiments
                .iter()
                .map(|one| ExperimentLine {
                    name: one.name.clone(),
                    description: one.description.clone(),
                    switch: SwitchLine {
                        on: one.enabled,
                        flip: of(SettingsAct::SetExperiment {
                            name: one.name.clone(),
                            on: !one.enabled,
                        }),
                    },
                    applying: one.applying,
                })
                .collect(),
            repositories: now
                .repositories
                .iter()
                .map(|path| RepositoryLine {
                    path: path.clone(),
                    remove: of(SettingsAct::RemoveRepository(path.clone())),
                })
                .collect(),
            adding: sending
                .chain(&self.waiting)
                .filter_map(|choice| match choice {
                    Choice::Repository(path, true) => Some(path.clone()),
                    _ => None,
                })
                .collect(),
            repository: self.repository.given(),
            add_repository: match self.repository.words().is_blank() {
                true => Offer::Disabled(Why::NothingWritten),
                false => of(SettingsAct::AddRepository),
            },
        })
    }
}
