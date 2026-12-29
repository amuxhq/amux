use wire::{ByteKey, RequestEffect, RunCommand, ScriptStanding, UseWebsite, WantedSecret};

use super::answering::{Answering, Comes};
use super::asked::{Asked, Saved, Site, Slot, To, alike, all_typed, reads, typed, website};
use super::words;
use crate::asks::AsksAct;
use crate::files::{FilesAct, FilesOf};
use crate::kit::{ChatId, Told};
use crate::review::{ReviewAct, ReviewPlace};
use crate::sandboxes::Known;
use crate::sandboxes::proposal::refused;
use crate::secrets::once::{beside_its_name, opened_by};
use crate::secrets::{SecretLine, SheetLine};
use crate::{Act, AskBody, AskCard, CardState, Choice, ChoiceOutcome, Offer, Why};

/// What a card that asks for a key shows under its title and the agent's
/// reason, drawn from top to bottom as it stands here.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeyView {
    pub lines: Vec<KeyLine>,
    /// Something to know before anything is allowed.
    pub warning: Option<String>,
    /// What is to be known of the project's file it runs. None where that is
    /// what everybody has.
    pub script: Option<KeyScript>,
    /// Each key that is to be chosen or pasted.
    pub slots: Vec<KeySlot>,
    pub tick: Option<KeyTick>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeyScript {
    pub said: String,
    /// It is not as everybody has it, or nobody knows whether it is.
    pub warns: bool,
    /// The file, as its own device writes it.
    pub path: String,
    /// What there is to look at, and where it opens: beside the chat of the
    /// agent that asks, or among the device's own files.
    pub label: String,
    pub open: Offer,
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
    /// Which it is, as its fields and what is picked for it name it.
    pub at: u32,
    /// What it is called, where there are several.
    pub name: String,
    /// The saved ones to choose from.
    pub picks: Vec<KeyPick>,
    /// Where one is pasted, with what it is saved under.
    pub lines: Vec<SheetLine>,
    /// Turns to the saved ones, or back.
    pub other: Option<KeyOther>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeyOther {
    pub label: String,
    pub turn: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeyPick {
    pub name: String,
    /// The websites it is for, and what it can do.
    pub about: String,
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
    /// The web requests being made for it, each in a line. A command that
    /// runs is among its background jobs.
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

/// `text` with each of `keys` named where it goes, and whether anything stands
/// beside them. A key is its placeholder, and what it is called.
fn with_names(text: &str, keys: &[(String, &str)]) -> (String, bool) {
    let mut said = text.to_owned();
    let mut rest = text.to_owned();
    for (written, name) in keys {
        said = said.replace(written, &format!("({})", wire::key_called(name)));
        rest = rest.replace(written, "");
    }
    (said, !rest.trim().is_empty())
}

/// What a request has beside its address and its body: some sites do another
/// thing for a header that says so. Left out are JSON said to be JSON, and a
/// key sent as most are, after one word. `whole` where nothing else is; a read
/// at the key's own site leaves out what is as good as always there.
fn besides(website: &UseWebsite, keys: &[(String, &str)], whole: bool) -> Vec<KeyLine> {
    let header = |header: &wire::HttpHeader| {
        let (said, more) = with_names(&header.value, keys);
        let has_key = said != header.value;
        let name = header.name.to_lowercase();
        let is_usual = match &*name {
            "content-type" => header.value == "application/json",
            "authorization" => header.value.split_once(' ').is_some_and(|(word, key)| {
                word.chars().all(|it| it.is_ascii_alphanumeric())
                    && keys.iter().any(|(written, _)| key == written)
            }),
            _ => false,
        };
        let is_plain = match has_key {
            true => !more,
            false => matches!(&*name, "accept" | "content-type" | "user-agent"),
        };
        (!is_usual && (whole || !is_plain)).then(|| {
            line(
                "With",
                format!("{}: {said}", header.name),
                KeyLineKind::Code,
            )
        })
    };
    let (mut user, mut password) = (None, None);
    if let Some(basic) = &website.basic {
        let shown = |text: &str| {
            let (said, more) = with_names(text, keys);
            more.then_some(said)
        };
        user = shown(&basic.username);
        password = shown(&basic.password).filter(|said| *said != basic.password);
    }
    let headers = website.headers.iter().filter_map(header);
    headers
        .chain(user.map(|user| line("As", user, KeyLineKind::Code)))
        .chain(password.map(|it| line("Password", it, KeyLineKind::Code)))
        .collect()
}

impl Answering {
    /// The saved one that the card is about, though another device opens it.
    fn of<'a>(&self, at: u32, slot: &'a Slot<'a>) -> Option<&'a Saved<'a>> {
        match self.comes(at, slot) {
            Comes::Saved(one) => Some(one),
            Comes::Unchosen => None,
            Comes::Pasted => slot.elsewhere.first(),
        }
    }

    /// What the key that goes where `wanted` is asked for is called: the one
    /// the person chose may be another.
    fn called<'a>(&self, asked: &'a Asked<'a>, wanted: &'a WantedSecret) -> &'a str {
        let mut slots = (0..).zip(&asked.slots);
        let slot = slots.find(|(_, slot)| alike(slot.wanted, wanted));
        let chosen = slot.and_then(|(at, slot)| self.of(at, slot));
        chosen.map_or(&wanted.name, |one| &one.about.name)
    }

    /// Whether a saved key would go to a site it isn't saved for.
    pub(super) fn new_site(&self, asked: &Asked<'_>) -> bool {
        let Some(site) = asked.site() else {
            return false;
        };
        let mut slots = (0..).zip(&asked.slots);
        slots.any(|(at, slot)| self.of(at, slot).is_some_and(|one| !one.is_for(site)))
    }

    /// Whether this is a key that isn't saved, to be pasted.
    fn is_new(&self, at: u32, slot: &Slot<'_>) -> bool {
        slot.is_missing() && matches!(self.comes(at, slot), Comes::Pasted)
    }

    pub(super) fn any_missing(&self, asked: &Asked<'_>) -> bool {
        let mut slots = (0..).zip(&asked.slots);
        slots.any(|(at, slot)| self.is_new(at, slot))
    }

    /// The saved ones to choose from: all of them once the person turned to
    /// them, or those of the name where it alone doesn't say which.
    fn picks<'a>(&self, at: u32, slot: &'a Slot<'a>) -> &'a [Saved<'a>] {
        let of_the_name = slot.named + slot.elsewhere.len();
        match self.is_choosing(at) {
            true => &slot.here,
            false if of_the_name > 1 => &slot.here[..slot.named],
            false => &[],
        }
    }

    /// Where one is pasted.
    fn pastes(&self, at: u32, asked: &Asked<'_>) -> Vec<SheetLine> {
        let slot = &asked.slots[at as usize];
        let typed = self.written.as_ref().map(|written| &written.typed);
        let (Some(typed), Comes::Pasted) = (typed, self.comes(at, slot)) else {
            return Vec::new();
        };
        let line = |line, label: &str, empty: &str, note| {
            Some(SheetLine {
                line,
                label: label.to_owned(),
                empty: empty.to_owned(),
                given: typed.get(&(at, line))?.given(),
                hidden: line == SecretLine::Key,
                note,
            })
        };
        // Where the person can keep it, the box to tick says whether it is.
        let kept = !slot.is_missing() || self.tick(asked).is_some();
        let note = (!kept).then(|| words::NOT_SAVED.to_owned());
        let key = line(SecretLine::Key, "Key", words::PASTE, note);
        if !self.saves(asked) || !slot.is_missing() {
            return key.into_iter().collect();
        }
        let name = typed.get(&(at, SecretLine::Name));
        let name = name.map_or("", |name| name.words().text.trim());
        let taken = asked.is_taken(name, slot);
        let taken = taken.then(|| crate::secrets::taken(name));
        let about = Some(crate::secrets::AGENTS_SEE.to_owned());
        let name = line(SecretLine::Name, "Name", "Hetzner", taken);
        let description = line(SecretLine::Description, "Description", "Read-only", about);
        [key, name, description].into_iter().flatten().collect()
    }

    /// Turns to every saved one, or back to where one is pasted.
    fn other(&self, at: u32, slot: &Slot<'_>) -> Option<&'static str> {
        match (self.is_choosing(at), slot.is_missing()) {
            (true, true) => Some(words::ADD_NEW),
            (true, false) if slot.named == 0 => Some(words::PASTE_IT),
            (true, false) => None,
            (false, _) if slot.here.len() == slot.named => None,
            (false, true) => Some(words::CHOOSE_SAVED),
            (false, false) => Some(words::CHOOSE_ANOTHER),
        }
    }

    fn title(&self, asked: &Asked<'_>) -> String {
        let slots = || (0..).zip(&asked.slots);
        let saved = asked.slots.iter();
        let saved = saved.map(|slot| self.called(asked, slot.wanted).to_owned());
        let saved: Vec<_> = saved.collect();
        if self.new_site(asked) {
            return words::sends(&saved);
        }
        let missing = slots().filter(|(at, slot)| self.is_new(*at, slot));
        let missing: Vec<_> = missing.map(|(_, slot)| slot.wanted.name.clone()).collect();
        if !missing.is_empty() {
            let to = asked.site().map_or("this command", |at| &at.shown);
            return words::needs(&missing, to);
        }
        let unchosen = match &asked.slots[..] {
            [one] => matches!(self.comes(0, one), Comes::Unchosen).then_some(&one.wanted.name),
            _ => None,
        };
        if asked.command().is_some() {
            return match unchosen {
                Some(name) => words::runs_with_one_of(name),
                None => words::runs(&saved),
            };
        }
        if asked.websites().any(|(_, website)| !reads(website)) {
            return words::changes(asked.site().map_or("", |at| &at.shown));
        }
        match unchosen {
            Some(name) => words::uses_one_of(name),
            None => words::uses(&saved),
        }
    }

    /// The person is asked who they are only where a saved key is opened.
    fn allow(&self, asked: &Asked<'_>, chat: &ChatId, told: &Told) -> String {
        let mut slots = (0..).zip(&asked.slots);
        match slots.any(|(at, slot)| matches!(self.comes(at, slot), Comes::Saved(_))) {
            true => crate::secrets::allow(&chat.profile, told),
            false => words::ALLOW.to_owned(),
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
        if let Some(to) = &asked.to {
            choices.push(Choice {
                primary: true,
                ..choice(match to {
                    To::Command(_) => ChoiceOutcome::RunWithKey,
                    To::Site(_) if changes || self.new_site(&asked) => ChoiceOutcome::SendWithKey,
                    To::Site(_) => ChoiceOutcome::AllowKey {
                        label: self.allow(&asked, chat, told),
                    },
                })
            });
            if changes && some_read {
                choices.push(choice(ChoiceOutcome::AllowKeyToRead));
            }
        }
        choices.push(choice(ChoiceOutcome::NotNow));
        let typed = typed(chat, told).map(|(device, _)| device);
        Some(AskCard {
            kind: agent.map(|agent| agent.kind()).unwrap_or_default(),
            state: match self.failed(&asked) {
                Some(why) => refused(why.to_owned()),
                None => CardState::Open,
            },
            key,
            item_key: String::new(),
            position: 1,
            count: match typed {
                Some(_) => all_typed(&chat.profile, told).len(),
                None => asked.cards,
            } as u32,
            body: AskBody::Key {
                title: match asked.to {
                    Some(_) => match typed.clone() {
                        Some(device) => words::typed_on(&device),
                        None => self.title(&asked),
                    },
                    None => words::NEEDS_UPDATE.to_owned(),
                },
                why: match asked.to {
                    Some(_) if typed.is_some() => words::IF_YOU_RAN_IT.to_owned(),
                    Some(_) => asked.requests[0].why.clone(),
                    None => words::CANNOT_SHOW.to_owned(),
                },
            },
            choices,
            // Nobody is there to read one.
            reply_instead: typed.is_none(),
            stops_turn: false,
            default_to_no: self.new_site(&asked),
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
        asked.to.as_ref()?;
        let several = asked.slots.len() > 1;
        let slots = (0..).zip(&asked.slots).filter_map(|(at, slot)| {
            let chosen = match self.comes(at, slot) {
                Comes::Saved(one) => Some(&one.held.id),
                Comes::Unchosen | Comes::Pasted => None,
            };
            let picks = self.picks(at, slot).iter().map(|one| KeyPick {
                name: one.about.name.clone(),
                about: beside_its_name(&one.about),
                picked: Some(&one.held.id) == chosen,
                pick: does(AsksAct::PickKey {
                    ask: ask.clone(),
                    slot: at,
                    secret: ByteKey(one.held.id.clone()),
                }),
            });
            let picks: Vec<_> = picks.collect();
            let lines = self.pastes(at, &asked);
            let other = self.other(at, slot).map(|label| KeyOther {
                label: label.to_owned(),
                turn: does(AsksAct::ChooseKey {
                    ask: ask.clone(),
                    slot: at,
                }),
            });
            let is_shown = !picks.is_empty() || !lines.is_empty() || other.is_some();
            is_shown.then(|| KeySlot {
                at,
                name: match several {
                    true => slot.wanted.name.clone(),
                    false => String::new(),
                },
                picks,
                lines,
                other,
            })
        });
        Some(KeyView {
            slots: slots.collect(),
            lines: self.lines(&asked, chat, told, &does),
            warning: self.warning(&asked, chat, told),
            script: asked.command().and_then(|run| script(run, chat, told)),
            tick: self.tick(&asked).map(|(label, on)| KeyTick {
                label: label.to_owned(),
                on,
                turn: does(AsksAct::TickKey { ask: ask.clone() }),
            }),
        })
    }

    fn lines(
        &self,
        asked: &Asked<'_>,
        chat: &ChatId,
        told: &Told,
        does: &impl Fn(AsksAct) -> Offer,
    ) -> Vec<KeyLine> {
        use KeyLineKind::{Code, Words};
        // Those that are not among the ones to choose from, which say it all.
        let used = (0..).zip(&asked.slots);
        let used = used.filter(|(at, slot)| self.picks(*at, slot).is_empty());
        let used: Vec<_> = used.filter_map(|(at, slot)| self.of(at, slot)).collect();
        let mut lines = match &asked.to {
            Some(To::Site(site)) => self.to_a_site(asked, site, &used),
            Some(To::Command(run)) => self.to_a_command(asked, run, folder(run, chat, told)),
            None => return Vec::new(),
        };
        let mut pages: Vec<&wire::NewSecret> = Vec::new();
        for (at, slot) in (0..).zip(&asked.slots) {
            let new = slot.wanted.new.as_ref();
            let Some(new) = new.filter(|new| self.is_new(at, slot) && !pages.contains(new)) else {
                continue;
            };
            pages.push(new);
            lines.extend(page(&new.get_it_at).map(|host| KeyLine {
                aside: new.advice.clone(),
                open: does(AsksAct::GetKey {
                    ask: asked.key(),
                    slot: at,
                }),
                ..line("Get one", host, Code)
            }));
        }
        let descriptions = used.iter().map(|one| &*one.about.description);
        let descriptions = descriptions.filter(|said| !said.is_empty());
        lines.extend(descriptions.map(|said| line("Description", said, Words)));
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

    /// What a command is run with, and what it may do with the key.
    fn to_a_command(&self, asked: &Asked<'_>, run: &RunCommand, folder: String) -> Vec<KeyLine> {
        use KeyLineKind::{Code, Words};
        let mut lines = vec![
            line("Runs", words::command(run), Code),
            line("In", folder, Words),
        ];
        lines.extend(words::set(run).map(|set| line("With", set, Code)));
        // A command that says which file it starts has said this.
        let names_a_file = run
            .command
            .first()
            .is_some_and(|it| it.contains(['/', '\\']));
        if !run.program.is_empty() && !names_a_file {
            lines.push(KeyLine {
                aside: words::NOT_THE_USUAL.to_owned(),
                ..line("Starts", wire::command_word(&run.program), Code)
            });
        }
        for wanted in asked.requests.iter().flat_map(|request| &request.secrets) {
            let name = self.called(asked, wanted);
            lines.push(line("Gets", words::given(name, wanted), Words));
        }
        lines
    }

    fn to_a_site(&self, asked: &Asked<'_>, site: &Site, used: &[&Saved<'_>]) -> Vec<KeyLine> {
        use KeyLineKind::{Code, Good, Words};
        let changes = asked.websites().any(|(_, website)| !reads(website));
        let several = asked.slots.len() > 1;
        let mut lines = vec![line("Agents see it", "No", Good)];
        let new_site = self.new_site(asked);
        // The title says it of the only one there is.
        if (changes || several) && !new_site {
            let names = used.iter().map(|one| &*one.about.name);
            lines.extend(names.map(|name| line("Key", name, Words)));
        }
        if new_site {
            lines.push(line("New site", &*site.shown, Code));
            let slots = (0..).zip(&asked.slots);
            let others = slots.filter_map(|(at, slot)| self.of(at, slot));
            let others = others.filter(|one| !one.is_for(site));
            let mut websites: Vec<_> = others.flat_map(|one| one.about.websites.clone()).collect();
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
            let (label, said) = match (reads(website), changes || new_site) {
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
            let keys = request.secrets.iter().map(|one| {
                let written = format!("{{{{{}}}}}", one.placeholder);
                (written, self.called(asked, one))
            });
            let keys: Vec<_> = keys.collect();
            lines.extend(besides(website, &keys, changes || new_site));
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
        lines
    }

    fn warning(&self, asked: &Asked<'_>, chat: &ChatId, told: &Told) -> Option<String> {
        let said = told.secrets(&chat.profile).newest();
        let elsewhere = (0..).zip(&asked.slots).find_map(|(at, slot)| {
            let pastes = matches!(self.comes(at, slot), Comes::Pasted);
            let fit = slot.elsewhere.first().filter(|_| pastes)?;
            let devices = opened_by(said?, fit.held).map(|device| device.name.clone());
            let devices: Vec<_> = devices.collect();
            Some(words::opens_elsewhere(&fit.about.name, &devices))
        });
        let new_site = self.new_site(asked).then(|| {
            let slots = asked.slots.iter();
            let names = slots.map(|slot| self.called(asked, slot.wanted).to_owned());
            words::chose_this_site(&names.collect::<Vec<_>>())
        });
        let all: Vec<_> = new_site.into_iter().chain(elsewhere).collect();
        (!all.is_empty()).then(|| all.join(" "))
    }

    /// What can be kept of the answer, and whether it is to be.
    pub(super) fn tick(&self, asked: &Asked<'_>) -> Option<(&'static str, bool)> {
        let keeps = self.written.as_ref().and_then(|written| written.keeps);
        match &asked.slots[..] {
            [one] if self.new_site(asked) && matches!(self.comes(0, one), Comes::Saved(_)) => {
                Some((words::SAVE_SITE, keeps.unwrap_or(false)))
            }
            _ if asked.saves && self.any_missing(asked) => {
                Some((words::SAVE, keeps.unwrap_or(true)))
            }
            _ => None,
        }
    }
}

/// What `path` is from `folder`, both as their own device writes them; empty
/// for the folder itself, and None for what lies elsewhere.
fn within<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(folder.trim_end_matches(['/', '\\']))?;
    (rest.is_empty() || rest.starts_with(['/', '\\'])).then(|| rest.trim_start_matches(['/', '\\']))
}

/// The top of the checkout the agent works in.
fn checkout<'a>(chat: &ChatId, told: &'a Told) -> Option<&'a wire::Checkout> {
    let agent = told.fleet_so_far(&chat.profile)?.agent(&chat.agent)?;
    agent.git()?.checkout.as_deref()
}

/// Where a command runs: by the name of the agent's project, on its device. A
/// card about a command in a terminal has said which device that is.
fn folder(run: &RunCommand, chat: &ChatId, told: &Told) -> String {
    let fleet = told.fleet_so_far(&chat.profile);
    let agent = fleet.and_then(|fleet| fleet.agent(&chat.agent));
    let host = fleet.and_then(|fleet| fleet.host(&chat.agent.host));
    let (Some(fleet), Some(_), Some(host)) = (fleet, agent, host) else {
        return wire::command_word(&run.folder);
    };
    let checkout = checkout(chat, told);
    let project = checkout.and_then(|at| {
        let rest = within(&run.folder, &at.root)?;
        let name = crate::Repository::of_checkout(Some(at), &run.folder)?.name;
        Some(match rest {
            "" => name,
            rest => format!("{name}/{}", rest.replace('\\', "/")),
        })
    });
    let project = project.unwrap_or_else(|| wire::command_word(&run.folder));
    format!("{project}, on {}", fleet.device_name(host))
}

/// What is to be known of the project's file that a command names.
fn script(run: &RunCommand, chat: &ChatId, told: &Told) -> Option<KeyScript> {
    let script = run.script.as_ref()?;
    let sandboxes = Known::of(&chat.profile, told);
    let is_in_one = sandboxes.is_some_and(|all| all.sandbox(&chat.agent.host).is_some());
    let standing = script.standing();
    let (said, label) = match standing {
        // An agent has root in its sandbox, and could have it say anything.
        ScriptStanding::Same | ScriptStanding::Unknown if is_in_one => words::IN_A_SANDBOX,
        ScriptStanding::Unspecified | ScriptStanding::Same => return None,
        ScriptStanding::Changed => words::CHANGED,
        ScriptStanding::NotInGit => words::NOT_IN_GIT,
        ScriptStanding::Unknown => words::NOT_COMPARED,
    };
    let opens = |label: &str, act| KeyScript {
        said: said.to_owned(),
        warns: said != words::IN_A_SANDBOX.0,
        path: script.path.clone(),
        label: label.to_owned(),
        open: Offer::Ready(act),
    };
    let fleet = told.fleet_so_far(&chat.profile)?;
    let is_agents = fleet.agent(&chat.agent).is_some();
    let in_review = checkout(chat, told).and_then(|at| within(&script.path, &at.root));
    if let (ScriptStanding::Changed, Some(path)) = (standing, in_review) {
        let place = ReviewPlace {
            path: path.replace('\\', "/"),
            line: None,
        };
        let review = Act::Review(chat.clone(), ReviewAct::Open(Some(place)));
        return Some(opens(label, review));
    }
    let of = match is_agents {
        true => FilesOf::Agent(chat.clone()),
        false => FilesOf::device(&chat.profile, &chat.agent.host),
    };
    let link = ui_format::FileLink::whole(&script.path);
    let read = Act::Files(of, FilesAct::Open { link, aside: false });
    // A review belongs to a chat, and a terminal has none.
    Some(opens(words::READ_IT, read))
}

impl Slot<'_> {
    /// It asks for a new one, or for one that no device opens any more.
    pub(super) fn is_missing(&self) -> bool {
        self.named == 0 && self.elsewhere.is_empty()
    }
}
