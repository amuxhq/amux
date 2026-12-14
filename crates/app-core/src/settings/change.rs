//! One thing a person picked: what it changes, and whether it took.

use wire::{Settings, UpdateSettingsRequest};

use super::{Setting, Switch};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Choice {
    /// Blank for the machine's own.
    Name(String),
    Switch(Switch, bool),
    Experiment(String, bool),
    Repository(String, bool),
}

/// None for a switch that is not offered here.
pub(super) fn is_on(settings: &Settings, switch: Switch) -> Option<bool> {
    match switch {
        Switch::StartAtLogin => settings.start_at_login,
        Switch::KeepAwake => Some(settings.keep_awake),
        Switch::Telemetry => Some(settings.telemetry),
        Switch::AutoReports => Some(settings.auto_reports),
        Switch::Nightly => Some(settings.nightly),
    }
}

impl Choice {
    pub(super) fn setting(&self) -> Setting {
        match self {
            Choice::Name(_) => Setting::Name,
            Choice::Switch(switch, _) => Setting::Switch(*switch),
            Choice::Experiment(name, _) => Setting::Experiment(name.clone()),
            Choice::Repository(path, _) => Setting::Repository(path.clone()),
        }
    }

    /// Whether this leaves nothing of `earlier`. Nightly builds turn on both
    /// of what they need.
    pub(super) fn decides(&self, earlier: &Choice) -> bool {
        let nightly = *self == Choice::Switch(Switch::Nightly, true);
        let needed = matches!(
            earlier,
            Choice::Switch(Switch::Telemetry | Switch::AutoReports, _)
        );
        self.setting() == earlier.setting() || (nightly && needed)
    }

    /// Shows it as taken. A repository being added is listed apart until the
    /// device says where it is: it may be one that is there, written another
    /// way.
    pub(super) fn lay_over(&self, settings: &mut Settings) {
        match self {
            Choice::Name(name) if name.is_empty() => {}
            Choice::Name(name) => settings.host_name.clone_from(name),
            Choice::Switch(switch, on) => match switch {
                Switch::StartAtLogin => settings.start_at_login = Some(*on),
                Switch::KeepAwake => settings.keep_awake = *on,
                Switch::Telemetry => settings.telemetry = *on,
                Switch::AutoReports => settings.auto_reports = *on,
                Switch::Nightly => {
                    settings.nightly = *on;
                    settings.telemetry |= *on;
                    settings.auto_reports |= *on;
                }
            },
            Choice::Experiment(name, on) => {
                let mut all = settings.experiments.iter_mut();
                if let Some(one) = all.find(|one| one.name == *name) {
                    one.enabled = *on;
                    one.applying = true;
                }
            }
            Choice::Repository(_, true) => {}
            Choice::Repository(path, false) => settings.repositories.retain(|one| one != path),
        }
    }

    /// Whether it is in force. A name cleared is the machine's own, which
    /// nobody here knows.
    pub(super) fn holds(&self, settings: &Settings) -> bool {
        match self {
            Choice::Name(name) => name.is_empty() || settings.host_name == *name,
            Choice::Switch(switch, on) => is_on(settings, *switch) == Some(*on),
            Choice::Experiment(name, on) => {
                let mut all = settings.experiments.iter();
                all.any(|one| one.name == *name && one.enabled == *on)
            }
            Choice::Repository(path, kept) => {
                let path = path.trim_end_matches('/');
                let same = |one: &String| match path.strip_prefix('~') {
                    Some(from_home) => one.ends_with(from_home),
                    None => one == path,
                };
                settings.repositories.iter().any(same) == *kept
            }
        }
    }

    /// What is asked of the daemon for it, where that needs nothing of what
    /// is in force.
    pub(super) fn alone(&self) -> UpdateSettingsRequest {
        let mut change = UpdateSettingsRequest::default();
        match self {
            Choice::Name(name) => change.host_name = Some(name.clone()),
            Choice::Switch(switch, on) => {
                let on = Some(*on);
                match switch {
                    Switch::StartAtLogin => change.start_at_login = on,
                    Switch::KeepAwake => change.keep_awake = on,
                    Switch::Telemetry => change.telemetry = on,
                    Switch::AutoReports => change.auto_reports = on,
                    Switch::Nightly => {
                        change.nightly = on;
                        if on == Some(true) {
                            (change.telemetry, change.auto_reports) = (on, on);
                        }
                    }
                }
            }
            Choice::Experiment(..) | Choice::Repository(..) => {}
        }
        change
    }

    /// The whole list of experiments with this one switched; none when
    /// nothing is left to change.
    pub(super) fn change(&self, read: &Settings) -> Option<UpdateSettingsRequest> {
        let Choice::Experiment(name, on) = self else {
            return None;
        };
        let pressed = read.experiments.iter().find(|one| one.name == *name)?;
        if pressed.enabled == *on {
            return None;
        }
        let all = read.experiments.iter();
        let names = all
            .filter(|one| if one.name == *name { *on } else { one.enabled })
            .map(|one| one.name.clone())
            .collect();
        Some(UpdateSettingsRequest {
            experiments: Some(wire::ExperimentList { names }),
            ..UpdateSettingsRequest::default()
        })
    }
}
