//! What a new sandbox needs before it can start, all of it at once: somewhere
//! to run, the agent's sign-in, one to its repository, and for a repository's
//! first the files Git does not have.

use sandbox_core::device::Trouble;
use wire::Platform;

use super::place::RunsIn;
use super::view::act;
use super::{NewAgent, NewAgentAct};
use crate::kit::{ProfileId, Told};
use crate::sandboxes::files::RepositoryFiles;
use crate::sandboxes::{AddsFile, FileTick, Known, ProviderRow, Sandboxes, SandboxesAct, words};
use crate::{Act, Button, Offer};

#[derive(Clone, Debug, PartialEq)]
pub struct NeedsCard {
    /// None after a repository's first, when only what is missing is listed.
    pub title: Option<String>,
    pub rows: Vec<Need>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Need {
    pub of: NeedOf,
    pub name: String,
    pub line: String,
    pub state: NeedState,
    /// The line is about something that went wrong.
    pub failed: bool,
    pub button: Option<Button>,
    /// Whether it is to be, where that is the person's to say.
    pub switch: Option<Switch>,
    /// The files there are to choose among, while they are.
    pub files: Option<NeedsFiles>,
    /// Shows what there is to choose from, or what was chosen again.
    pub opens: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    pub on: bool,
    pub turn: Offer,
}

/// What one is about, for its picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NeedOf {
    /// Somewhere to run: one of the person's own computers, or a cloud.
    Computer(Platform),
    Cloud,
    /// An agent, by its program.
    Agent(String),
    /// An API key for it that this device has.
    Key,
    GitHub,
    Repository,
    Files,
    /// What the person tells every agent, and their skills.
    Personal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeedState {
    Open,
    /// Nobody has to do anything.
    AtWork,
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NeedsFiles {
    pub ticks: Vec<FileTick>,
    pub adds: Option<AddsFile>,
    /// Why they could not be looked for, or one could not be added.
    pub problem: Option<String>,
}

/// What the person has done about the files Git does not have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Looked {
    /// They are shown, and nothing else was missing so far.
    #[default]
    Shown,
    /// Something else was: once it is there they are closed.
    Beside,
    /// Opened again by the person.
    Again,
}

impl Need {
    fn new(of: NeedOf, name: impl Into<String>, line: impl Into<String>) -> Self {
        Self {
            of,
            name: name.into(),
            line: line.into(),
            state: NeedState::Done,
            failed: false,
            button: None,
            switch: None,
            files: None,
            opens: Offer::Hidden,
        }
    }

    fn looks_for(of: NeedOf, name: &str) -> Self {
        Self {
            state: NeedState::AtWork,
            ..Self::new(of, name, "Looking…")
        }
    }

    fn pressed_with(mut self, button: Button) -> Self {
        self.state = NeedState::Open;
        self.button = Some(button);
        self
    }
}

/// Whether nothing is left to do about any of them but the files.
fn ready(rows: &[Need]) -> bool {
    rows.iter().all(|row| row.state != NeedState::Open)
}

/// Whether the person has never had one.
pub(super) fn is_first_of_all(known: Known<'_>) -> bool {
    let mut repositories = known.said.repositories.iter();
    known.said.sandboxes.is_empty() && repositories.all(|at| at.sets_up_first)
}

impl NewAgent {
    /// None where nothing is missing, after a repository's first.
    pub(super) fn needs(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> Option<NeedsCard> {
        let known = Known::of(profile, told)?;
        if self.place(profile, told) != RunsIn::NewSandbox {
            return None;
        }
        let mut rows = self.missing(profile, sandboxes, known, told);
        let first_of_all = is_first_of_all(known);
        // Those of its first are found while the page is up.
        let Some(files) = &self.files else {
            if first_of_all && self.repository(profile, told).is_none() {
                let title = Some(words::first_sandbox(None, false));
                return Some(NeedsCard { title, rows });
            }
            rows.retain(|row| row.state != NeedState::Done || row.button.is_some());
            return (!rows.is_empty()).then_some(NeedsCard { title: None, rows });
        };
        let ready = ready(&rows);
        let name = words::repository(&files.repository);
        rows.extend(self.files_needed(profile, files, ready));
        rows.extend(self.personal_offered(profile, told));
        Some(NeedsCard {
            title: Some(words::first_sandbox((!first_of_all).then_some(name), ready)),
            rows,
        })
    }

    /// Everything but the files, met or not.
    fn missing(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        known: Known<'_>,
        told: &Told,
    ) -> Vec<Need> {
        let repository = self.repository(profile, told);
        let mut rows = vec![self.somewhere(profile, sandboxes, known, told)];
        let sign_in = |program: &str, row: Need| match Self::signed_in(known, program) {
            Some(true) => row,
            works => {
                let row = match words::signs_in(program) {
                    true => {
                        row.pressed_with(sandboxes.signs_in(profile, known, "Sign In", program))
                    }
                    false => row,
                };
                let why = known.no_sign_in(program).filter(|_| row.button.is_some());
                let waits = why.as_ref().map(words::sign_in_waits);
                match (works, waits) {
                    (None, None) => row,
                    (None, Some(waits)) => Need {
                        line: waits.to_owned(),
                        ..row
                    },
                    (Some(_), waits) => Need {
                        line: match waits {
                            Some(waits) => format!("{}. {waits}", words::SIGNED_OUT),
                            None => words::SIGNED_OUT.to_owned(),
                        },
                        failed: true,
                        ..row
                    },
                }
            }
        };
        let signed_in = |program: &str| Self::signed_in(known, program) == Some(true);
        let agent = self.page.agent.as_ref();
        let key = agent.filter(|agent| !signed_in(&agent.id));
        let key = key.and_then(|agent| Some((agent, known.key_here(&agent.id)?)));
        let needs_one = |id: &str| signed_in(id) || !words::works_signed_out(id);
        rows.extend(agent.filter(|agent| needs_one(&agent.id)).map(|agent| {
            let line = match (signed_in(&agent.id), known.gives_own(&agent.id)) {
                (true, _) => words::SIGNED_IN.to_owned(),
                (false, Some(this)) => words::have_the_one_of(this),
                (false, None) => words::A_SIGN_IN_OF_THEIR_OWN.to_owned(),
            };
            let row = Need::new(NeedOf::Agent(agent.id.clone()), &agent.name, line);
            sign_in(&agent.id, row)
        }));
        rows.extend(key.map(|(agent, variable)| {
            let share = SandboxesAct::ShareKey(agent.id.clone());
            Need {
                button: Some(sandboxes.button(profile, words::USE_KEY, share)),
                ..Need::new(NeedOf::Key, variable, words::KEY_FOUND)
            }
        }));
        let is_in = signed_in(words::GITHUB);
        let to_what = match &repository {
            None => Some(words::TO_LIST_CLONE_AND_PUSH.to_owned()),
            Some(address) => (address.starts_with("github.com/"))
                .then(|| words::to_clone(words::repository(address))),
        };
        rows.extend(to_what.map(|to_what| {
            let line = match is_in {
                true => words::REACHES_ALL.to_owned(),
                false => match known.gives_own(words::GITHUB) {
                    Some(this) => format!("{to_what}, with {}’s sign-in", this.within),
                    None => to_what,
                },
            };
            let name = words::program(words::GITHUB);
            sign_in(words::GITHUB, Need::new(NeedOf::GitHub, name, line))
        }));
        rows.extend(repository.is_none().then(|| {
            let choose = Offer::Ready(act(profile, NewAgentAct::ChoosingRepository(true)));
            let row = |line| Need::new(NeedOf::Repository, "Repository", line);
            match is_in {
                true => row(words::AGENT_WORKS_ON_IT).pressed_with(Button {
                    label: "Choose…".to_owned(),
                    act: choose,
                }),
                // Any other can be typed before they sign in.
                false => Need {
                    state: NeedState::Open,
                    opens: choose,
                    ..row(words::AFTER_GITHUB)
                },
            }
        }));
        rows
    }

    /// Where it is to run.
    fn somewhere(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        known: Known<'_>,
        told: &Told,
    ) -> Need {
        let rows = sandboxes.providers(profile, known).into_iter();
        let mut rows = rows.flat_map(|group| group.rows);
        let id = self.provider(profile, told);
        let Some(at) = id.and_then(|id| rows.find(|row| row.provider.0 == id)) else {
            let choose = sandboxes.button(profile, "Choose…", SandboxesAct::AddProvider);
            return Need::new(NeedOf::Cloud, words::WHERE, words::THEY_KEEP_RUNNING)
                .pressed_with(choose);
        };
        let of = at.computer.map_or(NeedOf::Cloud, NeedOf::Computer);
        // What is wrong with an account is said over this, with what to do.
        let held = known.provider(&at.provider.0);
        let works = held.is_some_and(|held| {
            let trouble = words::known(held.trouble());
            !trouble.is_some_and(Trouble::only_the_person_can_fix_it)
        });
        let ProviderRow {
            name,
            line,
            at_work,
            failed,
            button,
            ..
        } = at;
        let row = Need {
            failed,
            ..Need::new(of, name, line)
        };
        match button {
            Some(button) => row.pressed_with(button),
            None if at_work => Need {
                state: NeedState::AtWork,
                ..row
            },
            None if works => row,
            None => Need {
                state: NeedState::Open,
                ..row
            },
        }
    }

    /// The files of a repository's first sandbox; none where it has none and
    /// this device has no checkout to add one from.
    fn files_needed(
        &self,
        profile: &ProfileId,
        files: &RepositoryFiles,
        ready: bool,
    ) -> Option<Need> {
        if files.looking() {
            return Some(Need::looks_for(NeedOf::Files, words::GIT_HAS_NOT));
        }
        let of = |does| Offer::Ready(act(profile, does));
        let ticks = files.ticks(|path, on| of(NewAgentAct::TurnFile { path, on }));
        let adds = files.adds();
        if adds.is_none() && ticks.is_empty() && files.failed().is_none() {
            return None;
        }
        let row = |line: String| Need::new(NeedOf::Files, words::GIT_HAS_NOT, line);
        if ready && self.looked == Looked::Beside {
            let picked = match files.picked() {
                picked if picked.is_empty() => words::NONE_PICKED.to_owned(),
                picked => picked.join(", "),
            };
            return Some(Need {
                opens: of(NewAgentAct::LookAtFiles),
                ..row(picked)
            });
        }
        Some(Need {
            state: NeedState::Open,
            files: Some(NeedsFiles {
                ticks,
                adds,
                problem: files.failed(),
            }),
            ..row(words::AGENTS_READ_THEM.to_owned())
        })
    }

    /// The person's instructions and skills on this computer, while amux holds
    /// none.
    fn personal_offered(&self, profile: &ProfileId, told: &Told) -> Option<Need> {
        let found = self.personal.as_ref()?;
        if found.looking() {
            return Some(Need::looks_for(NeedOf::Personal, words::PERSONAL));
        }
        let found = found.comes_to()?;
        let here = told.fleet_so_far(profile)?.here()?.platform().this()?;
        let line = format!("{found}, copied from {}", here.within);
        let on = !self.page.leaves_personal;
        let turn = act(profile, NewAgentAct::TakePersonal(!on));
        Some(Need {
            switch: Some(Switch {
                on,
                turn: Offer::Ready(turn),
            }),
            ..Need::new(NeedOf::Personal, words::PERSONAL, line)
        })
    }

    /// Notes whether something else is missing beside the files.
    pub(super) fn settle_needs(&mut self, profile: &ProfileId, sandboxes: &Sandboxes, told: &Told) {
        if self.files.is_none() {
            self.looked = Looked::default();
            return;
        }
        let Some(known) = Known::of(profile, told) else {
            return;
        };
        let rows = self.missing(profile, sandboxes, known, told);
        if !ready(&rows) {
            self.looked = Looked::Beside;
        }
    }
}

impl NeedsCard {
    /// What there is to press, in the order it is drawn.
    pub fn presses(&self) -> impl Iterator<Item = &Act> {
        let offers = self.rows.iter().flat_map(|row| {
            let files = row.files.iter().flat_map(|files| &files.ticks);
            let button = row.button.iter().map(|button| &button.act);
            let switch = row.switch.iter().map(|switch| &switch.turn);
            let all = button.chain([&row.opens]).chain(switch);
            all.chain(files.map(|file| &file.turn))
        });
        offers.filter_map(Offer::ready)
    }
}
