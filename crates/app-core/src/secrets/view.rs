use wire::{ByteKey, Platform, SavedSecret, SecretDevice};

use super::letting::{self, Standing};
use super::once::{about, opened_by};
use super::{SecretLine, Secrets, SecretsAct, Sheet, Writing, said, words};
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
    /// The devices that can open any, or could be let in to.
    pub opens: Vec<OpensRow>,
    /// What devices the person removed could open, and what to do about it if
    /// somebody else has one. Said last, and quietly: most were only replaced.
    pub removed: Vec<String>,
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
    /// How it asks who its person is, or that it opens none yet.
    pub line: String,
    pub let_in: Option<SandboxButton>,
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
            removed: Vec::new(),
            trouble: None,
            sheet: None,
        };
        let Some(said) = said(profile, told) else {
            return page;
        };
        page.loading = false;
        if said.save_to.is_none() && !self.guards {
            page.add.act = Offer::Disabled(Why::NoVault);
            page.cannot_add = Some(words::NO_VAULT.to_owned());
        }
        for held in &said.secrets {
            let opens = opened_by(said, held).next().is_some();
            let about = about(held);
            let websites = match about.websites.is_empty() {
                true => words::COMMANDS.to_owned(),
                false => about.websites.join(", "),
            };
            let id = || ByteKey(held.id.clone());
            let going = self.going.iter().any(|(going, _)| *going == held.id);
            let mut does = vec![button(profile, "Delete…", SecretsAct::Delete(id()))];
            if opens && !about.name.is_empty() {
                let keeps_key = self.guards && letting::opens_here(profile, &held.id, told);
                let label = if keeps_key { "Change…" } else { "Replace…" };
                does.insert(0, button(profile, label, SecretsAct::Replace(id())));
            }
            if going {
                for one in &mut does {
                    one.act = Offer::Disabled(Why::Working);
                }
            }
            let line = match about.description.is_empty() {
                true => websites,
                false => format!("{websites} · {}", about.description),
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
        page.about = page.secrets.is_empty().then(|| words::ABOUT.to_owned());
        page.kept = (!page.secrets.is_empty()).then(|| words::KEPT.to_owned());
        let row = |it: &SecretDevice, line: &str| OpensRow {
            device: ByteKey(it.host_id.clone()),
            platform: it.platform(),
            name: it.name.clone(),
            line: line.to_owned(),
            let_in: None,
        };
        let opens = said.devices.iter().filter(|it| !it.opens_vaults.is_empty());
        page.opens = opens
            .map(|it| row(it, words::opens_with(it.platform())))
            .collect();
        if self.guards {
            page.opens
                .retain(|it| !self.lacks(profile, &it.device, told));
            let lacking = letting::others(profile, told).into_iter();
            let lacking = lacking.filter(|(_, at)| *at != Standing::In);
            page.opens.extend(lacking.filter_map(|(it, at)| {
                let host = || ByteKey(it.host_id.clone());
                let going = self.letting.going(&it.host_id);
                let away = at == Standing::Away;
                // Nothing there could guard them.
                if away && words::opens_with(it.platform()).is_empty() {
                    return None;
                }
                let line = match going {
                    true => words::LETTING_IN.to_owned(),
                    false => words::opens_not(!it.opens_vaults.is_empty(), away),
                };
                let mut row = row(it, &line);
                if !away {
                    let mut does = button(profile, "Let In…", SecretsAct::AskToLetIn(host()));
                    if going {
                        does.act = Offer::Disabled(Why::Working);
                    }
                    row.let_in = Some(does);
                }
                Some(row)
            }));
        }
        let removed = said.lost.iter().filter_map(|it| {
            let had = |one: &&SavedSecret| it.secret_ids.contains(&one.id);
            let had = said.secrets.iter().filter(had);
            let mut names: Vec<_> = had.map(|one| about(one).name).collect();
            names.sort_by_cached_key(|name| name.to_lowercase());
            words::could_open(&it.name, names)
        });
        page.removed = removed.collect();
        if !page.removed.is_empty() {
            page.removed.push(words::if_lost(page.removed.len()));
        }
        page.trouble = self.troubled(profile);
        page.sheet = self.sheet(profile, said);
        page
    }

    fn troubled(&self, profile: &ProfileId) -> Option<SandboxNotice> {
        let (title, why) = self.trouble.as_ref()?;
        Some(SandboxNotice {
            title: title.clone(),
            detail: Some(why.clone()),
            waits: false,
            starts_from_ms: None,
            buttons: vec![button(profile, "OK", SecretsAct::PutAwayTrouble)],
        })
    }

    /// Whether the device doesn't open all that this one does.
    fn lacks(&self, profile: &ProfileId, host: &ByteKey, told: &Told) -> bool {
        let mut others = letting::others(profile, told).into_iter();
        others.any(|(it, at)| it.host_id == host.0 && at != Standing::In)
    }

    /// What is said wherever the person is: that a device was not let in,
    /// where they are not on the page that says so; or whether one may be.
    pub fn asks(&self, profile: &ProfileId, told: &Told) -> Option<SandboxNotice> {
        let troubled = self.troubled(profile).filter(|_| !self.shown);
        troubled.or_else(|| {
            let device = self.letting.asks(profile, told)?;
            let host = || ByteKey(device.host_id.clone());
            let mut buttons = vec![
                button(profile, "Allow", SecretsAct::LetIn(host())),
                button(profile, "Not Now", SecretsAct::NotNow(host())),
            ];
            if self.letting.going(&device.host_id) {
                for one in &mut buttons {
                    one.act = Offer::Disabled(Why::Working);
                }
            }
            Some(SandboxNotice {
                title: words::may_it(&device.name),
                detail: Some(words::all_of_them(device)),
                waits: false,
                starts_from_ms: None,
                buttons,
            })
        })
    }

    fn sheet(&self, profile: &ProfileId, said: &super::Said) -> Option<SecretSheet> {
        let put_away = button(profile, "Cancel", SecretsAct::PutAwaySheet);
        match self.sheet.as_ref()? {
            Sheet::Write(it) => Some(it.sheet(profile, put_away)),
            Sheet::LetIn(host) => {
                let device = said.devices.iter().find(|it| it.host_id == *host)?;
                let host = || ByteKey(host.clone());
                Some(SecretSheet {
                    title: words::may_it(&device.name),
                    words: Some(words::all_of_them(device)),
                    lines: Vec::new(),
                    problem: None,
                    does: button(profile, "Allow", SecretsAct::LetIn(host())),
                    loses: false,
                    put_away: button(profile, "Not Now", SecretsAct::NotNow(host())),
                })
            }
            Sheet::Delete(id) => {
                let held = said.secrets.iter().find(|one| one.id == *id)?;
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
                SecretLine::Description => Some(words::DESCRIPTION.to_owned()),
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
                match (replaces, self.keeps_key.is_some()) {
                    (_, true) => "Leave it empty to keep the key",
                    (true, false) => "Paste the new key",
                    (false, false) => "Paste the key",
                },
                &self.key,
            ),
            line(
                SecretLine::Description,
                "Description",
                "Read-only",
                &self.description,
            ),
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
                true if self.keeps_key.is_some() => format!("Change {}", self.was),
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
