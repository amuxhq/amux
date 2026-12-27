use wire::{ByteKey, RequestEffect};

use super::answering::Answering;
use super::asked::{Asked, Fit, Slot, reads, website};
use super::words;
use crate::asks::AsksAct;
use crate::kit::{ChatId, Field, Given, Told};
use crate::sandboxes::proposal::refused;
use crate::secrets::once::opened_by;
use crate::{Act, AskBody, AskCard, CardState, Choice, ChoiceOutcome, Offer, Why};

/// What a card that asks for a key shows under its title and the agent's
/// reason, drawn from top to bottom as it stands here.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeyView {
    pub lines: Vec<KeyLine>,
    /// Something to know before anything is allowed.
    pub warning: Option<String>,
    /// Each key that is to be chosen or pasted.
    pub slots: Vec<KeySlot>,
    pub tick: Option<KeyTick>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeyLine {
    /// Empty where it goes on from the line before.
    pub label: String,
    pub said: String,
    pub kind: KeyLineKind,
    /// Said after it, quieter.
    pub aside: String,
    /// All that is sent with it, to be read whole. Empty for nothing.
    pub sent: String,
    /// Opens the page it names.
    pub open: Offer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum KeyLineKind {
    Words,
    /// As a person hopes it is.
    Good,
    /// An address, or something sent, letter for letter.
    Code,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeySlot {
    /// Which it is, as its field and what is picked for it name it.
    pub at: u32,
    /// What it is called, where there are several.
    pub name: String,
    /// The saved ones to choose from.
    pub picks: Vec<KeyPick>,
    /// Where one is pasted. It is not shown as it is typed.
    pub field: Option<Given>,
    pub empty: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeyPick {
    pub name: String,
    pub description: String,
    pub picked: bool,
    pub pick: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeyTick {
    pub label: String,
    pub on: bool,
    pub turn: Offer,
}

/// What a chat's agent is allowed just now, over the message.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyUse {
    /// What is being done for it, each in a line.
    pub doing: Vec<String>,
    /// What it can go on reading, until it is done or the person stops it.
    pub reading: Option<String>,
    pub stop: Offer,
}

/// What a chat says of keys in use; none while there are none.
pub(crate) fn in_use(chat: &ChatId, stopping: bool, told: &Told) -> Option<KeyUse> {
    let fleet = told.fleet_so_far(&chat.profile)?;
    let asked = fleet.agent(&chat.agent)?.approvals.as_ref()?;
    let doing = asked.doing.iter().filter_map(website);
    let doing: Vec<_> = doing.map(words::whole_request).collect();
    let sites: Vec<_> = asked.reading.iter().map(|one| one.host.clone()).collect();
    if doing.is_empty() && sites.is_empty() {
        return None;
    }
    Some(KeyUse {
        doing,
        stop: match (sites.is_empty(), stopping) {
            (true, _) => Offer::Hidden,
            (false, true) => Offer::Disabled(Why::Working),
            (false, false) => Offer::Ready(Act::Asks(chat.clone(), AsksAct::StopKeys)),
        },
        reading: (!sites.is_empty()).then(|| words::can_read(&sites)),
    })
}

fn line(label: &str, said: impl Into<String>, kind: KeyLineKind) -> KeyLine {
    KeyLine {
        label: label.to_owned(),
        said: said.into(),
        kind,
        aside: String::new(),
        sent: String::new(),
        open: Offer::Hidden,
    }
}

/// The host name of a page, which is all that is shown of one an agent chose.
pub(super) fn page(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let site = rest.split(['/', '?', '#']).next()?;
    (!site.is_empty() && !site.contains('@') && crate::feed::opens(url)).then_some(site)
}

/// What a request has beside its address, its body and the key: some sites
/// do another thing for a header that says so.
fn besides(website: &wire::UseWebsite) -> Vec<KeyLine> {
    const USUAL: [&str; 4] = ["accept", "authorization", "content-type", "user-agent"];
    let headers = website.headers.iter().filter(|header| {
        !USUAL.contains(&&*header.name.to_lowercase()) && !header.value.contains("{{")
    });
    let headers = headers.map(|header| format!("{}: {}", header.name, header.value));
    let user = website.basic.iter().map(|basic| &basic.username);
    let user = user.filter(|user| !user.is_empty() && !user.contains("{{"));
    let headers = headers.map(|said| line("With", said, KeyLineKind::Code));
    headers
        .chain(user.map(|user| line("As", user.clone(), KeyLineKind::Code)))
        .collect()
}

impl Answering {
    /// The one that is to be used, or the likely one.
    pub(super) fn picked<'a>(&self, at: usize, slot: &'a Slot<'a>) -> Option<&'a Fit<'a>> {
        let written = self.written.as_ref();
        let picked = written.and_then(|written| written.picked.get(&(at as u32)));
        let picked = picked.and_then(|id| slot.fits.iter().find(|fit| fit.held.id == *id));
        picked.or_else(|| slot.likely())
    }

    fn title(&self, asked: &Asked<'_>) -> String {
        let all = |of: &dyn Fn(usize, &Slot<'_>) -> String| -> Vec<String> {
            let slots = asked.slots.iter().enumerate();
            slots.map(|(at, slot)| of(at, slot)).collect()
        };
        let wanted = all(&|_, slot| slot.wanted.name.clone());
        let saved = all(&|at, slot| {
            let fit = self.picked(at, slot).or(slot.elsewhere.first());
            fit.map_or_else(|| slot.wanted.name.clone(), |fit| fit.about.name.clone())
        });
        if asked.new_site() {
            return words::sends(&saved);
        }
        let missing = asked.slots.iter().filter(|slot| slot.missing());
        let missing: Vec<_> = missing.map(|slot| slot.wanted.name.clone()).collect();
        if !missing.is_empty() {
            let site = asked.at.as_ref().map_or("", |at| &at.shown);
            return words::needs(&missing, site);
        }
        if asked.websites().any(|(_, website)| !reads(website)) {
            return words::changes(&wanted);
        }
        match &asked.slots[..] {
            [one] if one.fits.len() > 1 => words::uses_one_of(&one.wanted.name),
            _ => words::uses(&saved),
        }
    }

    pub(crate) fn card(&self, chat: &ChatId, told: &Told) -> Option<AskCard> {
        let asked = Asked::first(chat, self.guards, told)?;
        let key = asked.key();
        if let Some(sent) = self.sending(&key) {
            return Some(AskCard {
                state: CardState::Sending,
                ..sent.card.clone()
            });
        }
        let fleet = told.fleet_so_far(&chat.profile);
        let agent = fleet.and_then(|fleet| fleet.agent(&chat.agent));
        let changes = asked.websites().any(|(_, website)| !reads(website));
        let some_read = asked.websites().any(|(_, website)| reads(website));
        let choice = |outcome| Choice::new(outcome, crate::asks::ask::Answer::Key);
        let mut choices = Vec::new();
        if asked.at.is_some() {
            choices.push(Choice {
                primary: true,
                ..choice(match changes || asked.new_site() {
                    true => ChoiceOutcome::SendWithKey,
                    false => ChoiceOutcome::AllowKey,
                })
            });
            if changes && some_read {
                choices.push(choice(ChoiceOutcome::AllowKeyToRead));
            }
        }
        choices.push(choice(ChoiceOutcome::NotNow));
        Some(AskCard {
            kind: agent.map(|agent| agent.kind()).unwrap_or_default(),
            state: match self.failed(&asked) {
                Some(why) => refused(why.to_owned()),
                None => CardState::Open,
            },
            key,
            item_key: String::new(),
            position: 1,
            count: asked.cards as u32,
            body: AskBody::Key {
                title: match asked.at {
                    Some(_) => self.title(&asked),
                    None => words::NEEDS_UPDATE.to_owned(),
                },
                why: match asked.at {
                    Some(_) => asked.requests[0].why.clone(),
                    None => words::CANNOT_SHOW.to_owned(),
                },
            },
            choices,
            reply_instead: true,
            stops_turn: false,
            default_to_no: asked.new_site(),
        })
    }

    /// `does` is what an act comes to on this card as it stands.
    pub(crate) fn view(
        &self,
        chat: &ChatId,
        told: &Told,
        does: impl Fn(AsksAct) -> Offer,
    ) -> Option<KeyView> {
        let asked = Asked::first(chat, self.guards, told)?;
        let ask = asked.key();
        if let Some(sent) = self.sending(&ask) {
            return Some(sent.view.clone());
        }
        asked.at.as_ref()?;
        let slots = asked.slots.iter().enumerate();
        let shown = slots.filter(|(_, slot)| slot.pastes() || slot.fits.len() > 1);
        let several = asked.slots.len() > 1;
        let slots = shown.map(|(at, slot)| {
            let number = at as u32;
            let picked = self.picked(at, slot).map(|fit| &fit.held.id);
            let picks = slot.fits.iter().map(|fit| KeyPick {
                name: fit.about.name.clone(),
                description: fit.about.description.clone(),
                picked: Some(&fit.held.id) == picked,
                pick: does(AsksAct::PickKey {
                    ask: ask.clone(),
                    slot: number,
                    secret: ByteKey(fit.held.id.clone()),
                }),
            });
            let written = self.written.as_ref();
            let typed = written.and_then(|written| written.typed.get(&number));
            KeySlot {
                at: number,
                name: match several {
                    true => slot.wanted.name.clone(),
                    false => String::new(),
                },
                picks: picks.collect(),
                field: typed.filter(|_| slot.pastes()).map(Field::given),
                empty: words::PASTE.to_owned(),
            }
        });
        Some(KeyView {
            slots: slots.collect(),
            lines: self.lines(&asked, &does),
            warning: self.warning(&asked, chat, told),
            tick: self.tick(&asked).map(|(label, on)| KeyTick {
                label: label.to_owned(),
                on,
                turn: does(AsksAct::TickKey { ask: ask.clone() }),
            }),
        })
    }

    fn lines(&self, asked: &Asked<'_>, does: &impl Fn(AsksAct) -> Offer) -> Vec<KeyLine> {
        use KeyLineKind::{Code, Good, Words};
        let Some(site) = &asked.at else {
            return Vec::new();
        };
        let changes = asked.websites().any(|(_, website)| !reads(website));
        let several = asked.slots.len() > 1;
        let mut lines = vec![line("Agents see it", "No", Good)];
        let of = |at, slot| self.picked(at, slot).or(slot.elsewhere.first());
        // The title says it of the only one there is.
        if (changes || several) && !asked.new_site() {
            let slots = asked.slots.iter().enumerate();
            let used = slots.filter(|(_, slot)| slot.fits.len() < 2);
            lines.extend(
                used.filter_map(|(at, slot)| Some(line("Key", &*of(at, slot)?.about.name, Words))),
            );
        }
        if asked.new_site() {
            lines.push(line("New site", &*site.shown, Code));
            let fits = asked.slots.iter().filter(|slot| slot.new_site);
            let fits = fits.filter_map(|slot| slot.fits.first().or(slot.elsewhere.first()));
            let mut websites: Vec<_> = fits.flat_map(|fit| fit.about.websites.clone()).collect();
            websites.dedup();
            lines.push(match websites.is_empty() {
                true => line("Saved for", crate::secrets::COMMANDS, Words),
                false => line("Saved for", websites.join(", "), Code),
            });
        } else if !changes {
            lines.push(line("Only sent to", &*site.shown, Code));
        }
        let first = &asked.requests[0].why;
        for (request, website) in asked.websites() {
            let (label, said) = match (reads(website), changes || asked.new_site()) {
                (true, false) => ("First", words::request(website)),
                (true, true) if changes => ("Reads", words::whole_request(website)),
                (true, true) => ("Sends", words::request(website)),
                (false, _) => ("Sends", words::whole_request(website)),
            };
            lines.push(KeyLine {
                aside: match request.why == *first {
                    true => String::new(),
                    false => request.why.clone(),
                },
                sent: website.body.clone(),
                ..line(label, said, Code)
            });
            lines.extend(besides(website));
        }
        let has = |effect| {
            asked
                .websites()
                .any(|(_, website)| website.effect() == effect)
        };
        if changes {
            lines.push(line("After that", words::READS_AFTER, Words));
        } else {
            if has(RequestEffect::Reads) {
                lines.push(line("It can", words::UNTIL_DONE, Words));
            }
            if has(RequestEffect::Queries) {
                lines.push(line("It can", words::QUERIES_UNTIL_DONE, Words));
            }
        }
        for (at, slot) in (0..).zip(&asked.slots) {
            let wanted = slot.wanted;
            let mut before = asked.slots[..at as usize].iter().filter(|it| it.missing());
            let said = before.any(|it| {
                (&it.wanted.get_it_at, &it.wanted.advice) == (&wanted.get_it_at, &wanted.advice)
            });
            let host = page(&wanted.get_it_at).filter(|_| slot.missing() && !said);
            lines.extend(host.map(|host| KeyLine {
                aside: wanted.advice.clone(),
                open: does(AsksAct::GetKey {
                    ask: asked.key(),
                    slot: at,
                }),
                ..line("Get one", host, Code)
            }));
        }
        let slots = asked.slots.iter().enumerate();
        let descriptions = slots.filter(|(_, slot)| slot.fits.len() < 2);
        let descriptions =
            descriptions.filter_map(|(at, slot)| Some(&of(at, slot)?.about.description));
        let descriptions = descriptions.filter(|said| !said.is_empty());
        lines.extend(descriptions.map(|said| line("Description", &**said, Words)));
        // A label is said once for the lines it goes on over.
        let mut last = String::new();
        for one in &mut lines {
            match one.label == last {
                true => one.label.clear(),
                false => last.clone_from(&one.label),
            }
        }
        lines
    }

    fn warning(&self, asked: &Asked<'_>, chat: &ChatId, told: &Told) -> Option<String> {
        let said = told.secrets(&chat.profile).newest();
        let elsewhere = asked.slots.iter().find_map(|slot| {
            let fit = slot.elsewhere.first()?;
            let devices = opened_by(said?, fit.held).map(|device| device.name.clone());
            let devices: Vec<_> = devices.collect();
            Some(words::opens_elsewhere(&fit.about.name, &devices))
        });
        let new_site = asked.new_site().then(|| {
            let slots = asked.slots.iter();
            let names = slots.map(|slot| slot.wanted.name.clone());
            words::chose_this_site(&names.collect::<Vec<_>>())
        });
        let all: Vec<_> = new_site.into_iter().chain(elsewhere).collect();
        (!all.is_empty()).then(|| all.join(" "))
    }

    /// What can be kept of the answer, and whether it is to be.
    pub(super) fn tick(&self, asked: &Asked<'_>) -> Option<(&'static str, bool)> {
        let keeps = self.written.as_ref().and_then(|written| written.keeps);
        let missing = asked.slots.iter().any(Slot::missing);
        match &asked.slots[..] {
            [one] if one.new_site && !one.pastes() => {
                Some((words::SAVE_SITE, keeps.unwrap_or(false)))
            }
            _ if missing && asked.saves => Some((words::SAVE, keeps.unwrap_or(true))),
            _ => None,
        }
    }
}

impl Slot<'_> {
    /// Nothing the person saved fits.
    pub(super) fn missing(&self) -> bool {
        self.pastes() && self.elsewhere.is_empty()
    }
}
