//! What the person tells every agent in a sandbox, and their skills: a page
//! of its own, and copying them once from the computer in hand.

use std::collections::BTreeSet;

use super::text::{SharedText, Writing};
use super::view::{Amount, FileTick, SizeChoice};
use super::{Known, Sandboxes, SandboxesAct, Sent, ready, words};
use crate::kit::{Asked, Cx, Failure, Given, Outcome, ProfileId};
use crate::{Button, Offer, Why};

/// The line that stands for all of it, where everything sandboxes have is
/// listed.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonalRow {
    pub title: String,
    /// "AGENTS.md and 6 skills".
    pub line: String,
    pub edit: Button,
}

/// The page, from top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonalPage {
    /// Back to the page about sandboxes.
    pub back: Button,
    pub title: String,
    pub about: String,
    pub instructions_title: String,
    /// Not on a phone, which has none to copy.
    pub import: Option<Button>,
    /// The text, as the person has it there; empty while there is none, and
    /// absent while it is read.
    pub instructions: Option<Given>,
    /// Why it could not be read, or kept.
    pub problem: Option<String>,
    /// Keeps what the person wrote where the text stands, and lets go of it:
    /// while there is any.
    pub changed: Vec<Button>,
    /// In place of the text while there is none.
    pub no_instructions: String,
    /// Opens the text to be changed, where that is not done on the page.
    pub edit: Button,
    pub skills_title: String,
    pub skills: Vec<SkillRow>,
    /// In place of the skills while there are none.
    pub no_skills: String,
    /// What is not copied, and why.
    pub foot: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkillRow {
    pub name: String,
    /// What it is for, in its own words, and how many scripts it has.
    pub line: String,
    pub edit: Button,
    /// Asks first.
    pub remove: Button,
}

/// The page while it is open, and what the person wrote there until it is kept
/// or let go: they may look at something else in between.
#[derive(Debug)]
pub(super) struct Personal {
    pub(super) instructions: Writing,
    /// When what was last asked for was written, by whoever wrote it, if there
    /// was any.
    of_ms: Option<Option<i64>>,
}

impl Default for Personal {
    fn default() -> Self {
        Self {
            instructions: Writing::new(SharedText::Instructions),
            of_ms: None,
        }
    }
}

impl Personal {
    pub(super) fn settle(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        self.instructions.settle(cx);
        let said = Known::of(profile, cx.told()).and_then(|known| known.said.personal.clone());
        let of_ms = said.map(|said| said.has_instructions.then_some(said.changed_at_ms));
        if of_ms.is_some() && of_ms != self.of_ms {
            self.of_ms = of_ms;
            self.instructions.reads(profile, cx);
        }
    }
}

/// Choosing what to copy from the computer in hand.
pub(crate) struct Importing {
    asked: Option<Asked<wire::FindPersonalResponse>>,
    found: Option<Result<wire::FindPersonalResponse, Failure>>,
    /// The text to have, by its place; the first until the person says.
    text: Option<String>,
    left_out: BTreeSet<String>,
    sending: Option<Outcome<wire::ImportPersonalResponse>>,
    failed: Option<String>,
}

impl std::fmt::Debug for Importing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Importing").finish_non_exhaustive()
    }
}

/// `.codex/AGENTS.md` as it is called among the few there are.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl Importing {
    pub(crate) fn find(profile: &ProfileId, cx: &mut Cx<'_>) -> Self {
        Self {
            asked: Some(cx.profile(profile).ask(wire::FindPersonalRequest {})),
            found: None,
            text: None,
            left_out: BTreeSet::new(),
            sending: None,
            failed: None,
        }
    }

    /// Whether what was asked for is copied.
    pub(crate) fn settle(&mut self, cx: &mut Cx<'_>) -> bool {
        if let Some(came) = cx.landed(&mut self.asked) {
            self.found = Some(came);
        }
        match self.sending.as_mut().and_then(|sent| cx.heard(sent)) {
            None => false,
            Some(Ok(_)) => true,
            Some(Err(why)) => {
                self.sending = None;
                self.failed = Some(why.to_string());
                false
            }
        }
    }

    pub(super) fn working(&self) -> Option<&'static str> {
        match (&self.found, &self.sending) {
            (None, _) => Some("Looking for them…"),
            (_, Some(_)) => Some("Copying…"),
            _ => None,
        }
    }

    pub(super) fn problem(&self) -> Option<String> {
        let unread = self.found.as_ref().and_then(|found| found.as_ref().err());
        unread.map(ToString::to_string).or(self.failed.clone())
    }

    fn texts(&self) -> impl Iterator<Item = &wire::FoundText> {
        let found = self.found.iter().flatten();
        let texts = found.flat_map(|found| &found.texts);
        texts.filter(|text| text.refused_because.is_empty())
    }

    fn skills(&self) -> impl Iterator<Item = &wire::FoundSkill> {
        let found = self.found.iter().flatten();
        found.flat_map(|found| &found.skills)
    }

    /// The text to copy, by its place; empty for none.
    fn text(&self) -> &str {
        let first = || self.texts().next().map_or("", |text| &text.path);
        self.text.as_deref().unwrap_or_else(first)
    }

    pub(super) fn pick(&mut self, text: String) {
        self.text = Some(text);
    }

    pub(super) fn turn(&mut self, skill: String, on: bool) {
        match on {
            true => self.left_out.remove(&skill),
            false => self.left_out.insert(skill),
        };
    }

    fn has(&self, skill: &wire::FoundSkill) -> bool {
        skill.refused_because.is_empty() && !self.left_out.contains(&skill.name)
    }

    /// What is to be copied; none where nothing is.
    pub(crate) fn request(&self) -> Option<wire::ImportPersonalRequest> {
        let skills = self.skills().filter(|skill| self.has(skill));
        let request = wire::ImportPersonalRequest {
            text: self.text().to_owned(),
            skills: skills.map(|skill| skill.name.clone()).collect(),
        };
        let any = !request.text.is_empty() || !request.skills.is_empty();
        any.then_some(request)
    }

    /// What would be copied, in short.
    pub(crate) fn comes_to(&self) -> Option<String> {
        let request = self.request()?;
        let is_told = !request.text.is_empty();
        Some(words::told_and_skills(is_told, request.skills.len()))
    }

    pub(super) fn send(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if let Some(request) = self.request().filter(|_| self.sending.is_none()) {
            self.failed = None;
            self.sending = Some(cx.profile(profile).change(request));
        }
    }

    /// Which text, where there is one to have: several differ, and are not
    /// mixed.
    pub(super) fn choice(&self, profile: &ProfileId) -> Option<Amount> {
        let chosen = self.text();
        let choice = |name: &str, path: &str| SizeChoice {
            name: name.to_owned(),
            chosen: chosen == path,
            pick: ready(profile, SandboxesAct::PickText(path.to_owned())),
        };
        let mut choices: Vec<_> = (self.texts())
            .map(|text| {
                let same = self
                    .texts()
                    .filter(|one| file_name(&one.path) == file_name(&text.path));
                match same.count() {
                    1 => choice(file_name(&text.path), &text.path),
                    _ => choice(&format!("~/{}", text.path), &text.path),
                }
            })
            .collect();
        if choices.is_empty() {
            return None;
        }
        choices.push(choice("None", ""));
        let text = self.texts().find(|text| text.path == chosen);
        let mut lines = text.into_iter().flat_map(|text| text.contents.lines());
        let begins = lines.find(|line| !line.trim().is_empty()).unwrap_or("");
        Some(Amount {
            name: "Instructions".to_owned(),
            said: match text {
                Some(_) => format!("Begins “{}”", begins.trim_start_matches('#').trim()),
                None => "Your instructions stay as they are.".to_owned(),
            },
            choices,
        })
    }

    pub(super) fn ticks(&self, profile: &ProfileId) -> Vec<FileTick> {
        let refused = self.found.iter().flatten().flat_map(|found| &found.texts);
        let refused = refused.filter(|text| !text.refused_because.is_empty());
        let texts = refused.map(|text| FileTick {
            path: format!("~/{}", text.path),
            on: false,
            said: Some(text.refused_because.clone()),
            turn: Offer::Disabled(Why::NotFilledIn),
        });
        let skills = self.skills().map(|skill| {
            let refused = !skill.refused_because.is_empty();
            let turn = SandboxesAct::TurnSkill {
                name: skill.name.clone(),
                on: !self.has(skill),
            };
            let said = match refused {
                true => &skill.refused_because,
                false => &skill.description,
            };
            FileTick {
                path: skill.name.clone(),
                on: self.has(skill),
                said: Some(said.clone()).filter(|said| !said.is_empty()),
                turn: match refused {
                    true => Offer::Disabled(Why::NotFilledIn),
                    false => ready(profile, turn),
                },
            }
        });
        texts.chain(skills).collect()
    }
}

impl Known<'_> {
    /// Whether amux holds any of it.
    pub(crate) fn has_personal(self) -> bool {
        let held = self.said.personal.as_ref();
        held.is_some_and(|held| held.has_instructions || !held.skills.is_empty())
    }
}

impl Sandboxes {
    /// Copies what was found on this computer, with nothing asked over it.
    pub(crate) fn copy_personal(
        &mut self,
        profile: &ProfileId,
        request: wire::ImportPersonalRequest,
        cx: &mut Cx<'_>,
    ) {
        let sent = Sent::Personal(cx.profile(profile).change(request));
        let not_done = format!("{} weren’t copied.", words::PERSONAL);
        self.goes(SandboxesAct::ImportPersonal, not_done, sent);
    }

    /// Whether the page is open, over the one about sandboxes.
    pub fn personal_open(&self) -> bool {
        self.personal_open
    }

    pub(super) fn personal_row(&self, profile: &ProfileId, known: Known<'_>) -> PersonalRow {
        let said = known.said.personal.as_ref();
        PersonalRow {
            title: words::PERSONAL.to_owned(),
            line: words::told_and_skills(
                said.is_some_and(|said| said.has_instructions),
                said.map_or(0, |said| said.skills.len()),
            ),
            edit: self.button(profile, "Edit", SandboxesAct::OpenPersonal),
        }
    }

    pub(super) fn personal_page(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
    ) -> Option<PersonalPage> {
        let page = self.personal.as_ref().filter(|_| self.personal_open)?;
        let text = &page.instructions;
        let button = |label: &str, act| self.button(profile, label, act);
        let here = known.fleet.and_then(|fleet| fleet.here());
        let this = here.and_then(|host| host.platform().this());
        let skills = known.said.personal.iter().flat_map(|said| &said.skills);
        Some(PersonalPage {
            back: button("Sandboxes", SandboxesAct::ClosePersonal),
            title: words::PERSONAL.to_owned(),
            about: words::EVERY_NEW_ONE.to_owned(),
            instructions_title: "Instructions".to_owned(),
            import: this.map(|this| {
                let label = format!("Import from {}…", this.name);
                button(&label, SandboxesAct::FindPersonal)
            }),
            instructions: text.is_read().then(|| text.typed.given()),
            problem: text.problem(),
            changed: [
                ("Save", SandboxesAct::SaveInstructions),
                ("Cancel", SandboxesAct::UndoInstructions),
            ]
            .into_iter()
            .filter(|_| text.is_saving() || text.is_changed())
            .map(|(label, act)| Button {
                label: label.to_owned(),
                act: match text.is_saving() {
                    true => Offer::Disabled(Why::Working),
                    false => ready(profile, act),
                },
            })
            .collect(),
            no_instructions: "What every agent in a sandbox is told".to_owned(),
            edit: button("Edit", SandboxesAct::EditText(SharedText::Instructions)),
            skills_title: "Skills".to_owned(),
            skills: skills
                .map(|skill| {
                    let of = || SharedText::Skill(skill.name.clone());
                    SkillRow {
                        name: skill.name.clone(),
                        line: words::skill(&skill.description, skill.scripts),
                        edit: button("Edit", SandboxesAct::EditText(of())),
                        remove: button("Remove…", SandboxesAct::RemoveText(of())),
                    }
                })
                .collect(),
            no_skills: "None yet".to_owned(),
            foot: words::NOT_COPIED.to_owned(),
        })
    }
}
