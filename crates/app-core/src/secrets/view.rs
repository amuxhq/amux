use wire::{ByteKey, Platform};

use super::{SecretLine, Secrets, SecretsAct, Sheet, Writing, about, said, words};
use crate::kit::{Given, ProfileId, Told};
use crate::sandboxes::{SandboxButton, SandboxNotice};
use crate::{Act, Offer, Why};

/// The page about secrets.
#[derive(Clone, Debug, PartialEq)]
pub struct SecretsPage {
    pub profile: ByteKey,
    /// The daemon has not said yet.
    pub loading: bool,
    /// What a secret is, while there is none.
    pub about: Option<String>,
    pub secrets: Vec<SecretRow>,
    /// Said under them.
    pub kept: Option<String>,
    pub add: SandboxButton,
    /// Why none can be added here yet.
    pub cannot_add: Option<String>,
    /// Those no device of the person's can open, and what is said of them.
    pub lost: Vec<SecretRow>,
    pub lost_title: String,
    pub lost_about: String,
    /// The devices that can open any.
    pub opens: Vec<OpensRow>,
    pub trouble: Option<SandboxNotice>,
    pub sheet: Option<SecretSheet>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SecretRow {
    pub secret: ByteKey,
    pub name: String,
    /// Where it may be sent, and what it says of itself.
    pub line: String,
    /// What there is to do with it.
    pub does: Vec<SandboxButton>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OpensRow {
    pub device: ByteKey,
    pub platform: Platform,
    pub name: String,
    /// How it asks who its person is.
    pub line: String,
}

/// Asked over the page, drawn from top to bottom as it stands here.
#[derive(Clone, Debug, PartialEq)]
pub struct SecretSheet {
    pub title: String,
    pub words: Option<String>,
    pub lines: Vec<SheetLine>,
    pub problem: Option<String>,
    /// What the sheet is for.
    pub does: SandboxButton,
    /// That loses something for good.
    pub loses: bool,
    pub put_away: SandboxButton,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetLine {
    pub line: SecretLine,
    pub label: String,
    /// Shown in it while it is empty.
    pub empty: String,
    pub given: Given,
    /// Nobody else is to see it.
    pub hidden: bool,
    /// Said under it.
    pub note: Option<String>,
}

fn button(profile: &ProfileId, label: &str, act: SecretsAct) -> SandboxButton {
    SandboxButton {
        label: label.to_owned(),
        act: Offer::Ready(Act::Secrets(ByteKey(profile.clone()), act)),
    }
}

impl Secrets {
    pub fn page(&self, profile: &ProfileId, told: &Told) -> SecretsPage {
        let mut page = SecretsPage {
            profile: ByteKey(profile.clone()),
            loading: true,
            about: None,
            secrets: Vec::new(),
            kept: None,
            add: button(profile, "Add a Secret…", SecretsAct::Add),
            cannot_add: None,
            lost: Vec::new(),
            lost_title: words::LOST_TITLE.to_owned(),
            lost_about: words::LOST.to_owned(),
            opens: Vec::new(),
            trouble: None,
            sheet: None,
        };
        let Some(said) = said(profile, told) else {
            return page;
        };
        page.loading = false;
        if said.save_to.is_none() {
            page.add.act = Offer::Disabled(Why::NoVault);
            page.cannot_add = Some(words::NO_VAULT.to_owned());
        }
        for held in &said.secrets {
            let vault = held.secret.as_ref().map(|it| &it.vault);
            let mut devices = said.devices.iter();
            let opens =
                devices.any(|it| vault.is_some_and(|vault| it.opens_vaults.contains(vault)));
            let about = about(held);
            let websites = match about.websites.is_empty() {
                true => words::COMMANDS.to_owned(),
                false => about.websites.join(", "),
            };
            let id = || ByteKey(held.secret_id.clone());
            let going = self.going.iter().any(|(going, _)| *going == held.secret_id);
            let mut does = vec![button(profile, "Delete…", SecretsAct::Delete(id()))];
            if opens && !about.name.is_empty() {
                does.insert(0, button(profile, "Replace…", SecretsAct::Replace(id())));
            }
            if going {
                for one in &mut does {
                    one.act = Offer::Disabled(Why::Working);
                }
            }
            let line = match about.note.is_empty() {
                true => websites,
                false => format!("{websites} · {}", about.note),
            };
            let row = SecretRow {
                secret: id(),
                line: if about.name.is_empty() {
                    String::new()
                } else {
                    line
                },
                name: match about.name.is_empty() {
                    true => words::UNREADABLE.to_owned(),
                    false => about.name,
                },
                does,
            };
            match opens {
                true => page.secrets.push(row),
                false => page.lost.push(row),
            }
        }
        for rows in [&mut page.secrets, &mut page.lost] {
            rows.sort_by_cached_key(|row| (row.name.to_lowercase(), row.secret.clone()));
        }
        page.about = said.secrets.is_empty().then(|| words::ABOUT.to_owned());
        page.kept = (!page.secrets.is_empty()).then(|| words::KEPT.to_owned());
        let fleet = told.fleet_so_far(profile);
        let opens = said.devices.iter().filter(|it| !it.opens_vaults.is_empty());
        page.opens = opens
            .filter_map(|it| {
                let host = fleet?.host(&it.host_id)?;
                let platform = host.platform();
                Some(OpensRow {
                    device: ByteKey(it.host_id.clone()),
                    platform,
                    name: host.name().to_owned(),
                    line: words::opens_with(platform).to_owned(),
                })
            })
            .collect();
        page.trouble = self.trouble.as_ref().map(|(title, why)| SandboxNotice {
            title: title.clone(),
            detail: Some(why.clone()),
            waits: false,
            buttons: vec![button(profile, "OK", SecretsAct::PutAwayTrouble)],
        });
        page.sheet = self.sheet(profile, said);
        page
    }

    fn sheet(&self, profile: &ProfileId, said: &super::Said) -> Option<SecretSheet> {
        let put_away = button(profile, "Cancel", SecretsAct::PutAwaySheet);
        match self.sheet.as_ref()? {
            Sheet::Write(it) => Some(it.sheet(profile, put_away)),
            Sheet::Delete(id) => {
                let held = said.secrets.iter().find(|one| one.secret_id == *id)?;
                let name = about(held).name;
                Some(SecretSheet {
                    title: match name.is_empty() {
                        true => "Delete This Secret?".to_owned(),
                        false => format!("Delete {name}?"),
                    },
                    words: Some(words::DELETES.to_owned()),
                    lines: Vec::new(),
                    problem: None,
                    does: button(profile, "Delete", SecretsAct::Confirm),
                    loses: true,
                    put_away,
                })
            }
        }
    }

    /// The fields of the form that is up, by what is typed in each.
    pub(crate) fn fields(page: &SecretsPage) -> Vec<(crate::FieldId, Given)> {
        let lines = page.sheet.iter().flat_map(|sheet| &sheet.lines);
        let id = |line| crate::FieldId::Secret(page.profile.clone(), line);
        lines.map(|it| (id(it.line), it.given.clone())).collect()
    }
}

impl Writing {
    fn sheet(&self, profile: &ProfileId, put_away: SandboxButton) -> SecretSheet {
        let replaces = self.replaces.is_some();
        let line = |line, label: &str, empty: &str, field: &crate::kit::Field| SheetLine {
            line,
            label: label.to_owned(),
            empty: empty.to_owned(),
            given: field.given(),
            hidden: line == SecretLine::Key,
            note: match line {
                SecretLine::Note => Some(words::NOTE.to_owned()),
                SecretLine::Websites => Some(words::WEBSITES.to_owned()),
                SecretLine::Name | SecretLine::Key => None,
            },
        };
        let mut does = button(profile, "Save", SecretsAct::Save);
        if self.sent.is_some() {
            does.act = Offer::Disabled(Why::Working);
        } else if !self.filled_in() {
            does.act = Offer::Disabled(Why::NotFilledIn);
        }
        let mut lines = vec![
            line(SecretLine::Name, "Name", "Hetzner", &self.name),
            line(
                SecretLine::Key,
                "Key",
                if replaces {
                    "Paste the new key"
                } else {
                    "Paste the key"
                },
                &self.key,
            ),
            line(SecretLine::Note, "Note", "Read-only", &self.note),
            line(
                SecretLine::Websites,
                "Website",
                "api.hetzner.cloud",
                &self.websites,
            ),
        ];
        // Where the person begins to type is what they came to change.
        if replaces {
            lines.swap(0, 1);
        }
        SecretSheet {
            title: match replaces {
                true => format!("Replace {}", self.was),
                false => "Add a Secret".to_owned(),
            },
            words: None,
            lines,
            problem: self.problem.clone(),
            does,
            loses: false,
            put_away,
        }
    }
}
