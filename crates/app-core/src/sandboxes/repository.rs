//! One repository's sandboxes: the page that lists them, what there is to do
//! about how they are set up, and what is asked before any is deleted.

use ui_state::Stopped;
use wire::{ByteKey, Filing, SandboxPower, SandboxStatus, SetUpStanding};

use super::view::SandboxSheet;
use super::{Known, Sandboxes, SandboxesAct, Sheet, words};
use crate::fleet::{SandboxGoes, SandboxGoing};
use crate::kit::{Cx, ProfileId};
use crate::{Button, Offer, Why};

/// The page, from top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct RepositoryPage {
    /// Back to the page about sandboxes.
    pub back: Button,
    pub name: String,
    /// "9 sandboxes, 21 GB on this Mac".
    pub line: String,
    pub groups: Vec<SandboxGroup>,
}

/// Those that stand alike.
#[derive(Clone, Debug, PartialEq)]
pub struct SandboxGroup {
    pub title: String,
    pub rows: Vec<SandboxRow>,
    /// Said under it.
    pub foot: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SandboxRow {
    /// The sandbox's id, or the provider's of what the next one starts from.
    pub id: ByteKey,
    /// The agent's program; none for what the next one starts from.
    pub program: Option<String>,
    pub name: String,
    /// Where it is and how it stands: "This Mac · since yesterday".
    pub line: String,
    /// To its chat.
    pub open: Option<Offer>,
    pub button: Button,
}

/// One thing to do, in a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuRow {
    pub button: Button,
    /// Said under it, where there is the room.
    pub said: Option<String>,
    /// A line is between it and those before it.
    pub apart: bool,
}

impl MenuRow {
    fn new(button: Button) -> Self {
        Self {
            button,
            said: None,
            apart: false,
        }
    }
}

/// What a sandbox's person is still to do with it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    Awake,
    Asleep,
    /// They are done with every chat in it.
    Settled,
}

/// Some sandboxes about to be deleted, asked one after another what would be
/// lost: each is woken for it.
#[derive(Debug)]
pub(super) struct Deleting {
    going: Vec<(Vec<u8>, SandboxGoing)>,
    /// The next is the last.
    to_ask: Vec<Vec<u8>>,
    /// The provider that is to be disconnected once they are gone.
    then: Option<Vec<u8>>,
}

impl Deleting {
    pub(super) fn begin(mut sandboxes: Vec<Vec<u8>>, then: Option<Vec<u8>>) -> Self {
        sandboxes.reverse();
        Self {
            going: Vec::new(),
            to_ask: sandboxes,
            then,
        }
    }

    pub(super) fn settle(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        loop {
            if let Some((_, going)) = self.going.last_mut() {
                going.settle(cx);
                if going.is_looking() {
                    return;
                }
            }
            let Some(next) = self.to_ask.pop() else {
                return;
            };
            let known = Known::of(profile, cx.told());
            // Another device may have deleted it meanwhile.
            if let Some(at) = known.and_then(|known| known.sandbox(&next)) {
                let going = SandboxGoing::begin(profile, at.power(), &next, cx);
                self.going.push((next, going));
            }
        }
    }

    fn is_looking(&self) -> bool {
        !self.to_ask.is_empty()
            || self
                .going
                .last()
                .is_some_and(|(_, going)| going.is_looking())
    }
}

impl<'a> Known<'a> {
    fn sandboxes_of(self, repository: &str) -> impl Iterator<Item = &'a SandboxStatus> {
        let all = self.said.sandboxes.iter();
        all.filter(move |one| one.repository == repository)
    }

    fn group(self, sandbox: &SandboxStatus) -> Stands {
        match () {
            () if self.is_settled(sandbox) => Stands::Settled,
            () if super::once::is_awake(sandbox) => Stands::Awake,
            () => Stands::Asleep,
        }
    }

    fn is_settled(self, sandbox: &SandboxStatus) -> bool {
        let mut chats = self.chats_in(&sandbox.sandbox_id).peekable();
        chats.peek().is_some() && chats.all(|chat| chat.filing() == Filing::Closed)
    }

    fn chats_in(self, sandbox: &'a [u8]) -> impl Iterator<Item = &'a wire::Agent> {
        let roots = self.fleet.into_iter().flat_map(|fleet| fleet.roots());
        roots.filter(move |chat| chat.host_id == sandbox)
    }

    /// Since when nothing goes on there, or its person is done with it, where
    /// that is known.
    fn since(self, sandbox: &SandboxStatus) -> Option<i64> {
        if self.is_settled(sandbox) {
            let chats = self.chats_in(&sandbox.sandbox_id);
            return chats
                .map(|chat| chat.filed_at_ms)
                .max()
                .filter(|at| *at > 0);
        }
        self.at_rest_since(&sandbox.sandbox_id)
    }

    /// How a sandbox stands, under a title that says whether it is awake,
    /// asleep or settled; nothing where there is no more to say.
    fn stands_there(
        self,
        sandbox: &SandboxStatus,
        stopped: Option<&Stopped>,
        now: &jiff::Zoned,
    ) -> Vec<String> {
        let since = || self.since(sandbox);
        match (self.group(sandbox), sandbox.power()) {
            (_, SandboxPower::Gone) => vec!["gone".to_owned()],
            (Stands::Settled, _) => {
                match (words::stays(&sandbox.unpushed), sandbox.deletes_at_ms) {
                    (Some(stays), _) => {
                        let long = since().map(|at| words::for_so_long(at, now));
                        long.into_iter().chain([stays]).collect()
                    }
                    (None, Some(at)) => vec![words::goes_in(at, now)],
                    (None, None) => Vec::new(),
                }
            }
            (Stands::Awake, _) => {
                let memory = sandbox.held_memory_mib.filter(|mib| *mib > 0);
                memory.map(words::of_memory).into_iter().collect()
            }
            (Stands::Asleep, SandboxPower::Asleep) => {
                let since = since().map(|at| words::since_or_so_long(at, now));
                since.into_iter().collect()
            }
            (Stands::Asleep, _) => vec![waits(stopped, now)],
        }
    }

    /// The same where nothing else says whether it is awake: "awake, needs
    /// you", "asleep since yesterday", "asleep 3 weeks, 1 commit not pushed".
    pub(super) fn stands(
        self,
        sandbox: &SandboxStatus,
        stopped: Option<&Stopped>,
        now: &jiff::Zoned,
    ) -> String {
        let mut said = match sandbox.power() {
            _ if stopped.is_some() => waits(stopped, now),
            SandboxPower::Awake => "awake".to_owned(),
            SandboxPower::Asleep => match self.at_rest_since(&sandbox.sandbox_id) {
                Some(at) => format!("asleep {}", words::since_or_so_long(at, now)),
                None => "asleep".to_owned(),
            },
            _ => waits(stopped, now),
        };
        let agents = self.fleet.into_iter().flat_map(|fleet| fleet.agents());
        let mut there = agents.filter(|agent| agent.host_id == sandbox.sandbox_id);
        if there.any(|agent| ui_state::attention(agent) == ui_state::Attention::NeedsYou) {
            said.push_str(", needs you");
        }
        // What one that is up has not pushed yet is its work.
        if let Some(work) = words::unpushed_in_short(&sandbox.unpushed)
            && sandbox.power() != SandboxPower::Awake
        {
            said.push_str(&format!(", {work} not pushed"));
        }
        said
    }
}

/// What one that is to start waits for.
fn waits(stopped: Option<&Stopped>, now: &jiff::Zoned) -> String {
    match stopped {
        Some(stopped) => match stopped.starts_from_ms {
            Some(from) => format!("{} {}", stopped.words, words::from_when(from, now)),
            None => stopped.words.clone(),
        },
        None => "starting".to_owned(),
    }
}

impl Sandboxes {
    pub(super) fn repository_page(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
        address: &str,
        now: &jiff::Zoned,
    ) -> Option<RepositoryPage> {
        let at = known.repository(address)?;
        let all: Vec<_> = known.sandboxes_of(address).collect();
        let stopped = known.stopped();
        let row = |sandbox: &SandboxStatus| {
            let id = || ByteKey(sandbox.sandbox_id.clone());
            let chat = known.chat_of(&sandbox.sandbox_id);
            let agent = chat.as_ref().and_then(|chat| known.fleet?.agent(chat));
            let place = known.computer(&sandbox.sandbox_provider_id, true);
            let stands = known.stands_there(sandbox, stopped.get(&sandbox.sandbox_id), now);
            SandboxRow {
                id: id(),
                program: agent.map(|agent| agent.provider.clone()),
                name: match agent {
                    Some(agent) => ui_state::shown_name(agent).to_owned(),
                    None => words::repository(address).to_owned(),
                },
                line: [place]
                    .into_iter()
                    .chain(stands)
                    .collect::<Vec<_>>()
                    .join(" · "),
                open: agent.map(|_| super::ready(profile, SandboxesAct::OpenChat(id()))),
                button: self.button(profile, "Delete…", SandboxesAct::DeleteSandbox(id())),
            }
        };
        let group = |title: &str, stands: Stands, foot: Option<&str>| {
            let mut those: Vec<_> = all
                .iter()
                .filter(|one| known.group(one) == stands)
                .collect();
            // Each says since when, and the newest is what they look for.
            those.sort_by_key(|one| std::cmp::Reverse(known.since(one)));
            SandboxGroup {
                title: title.to_owned(),
                rows: those.into_iter().map(|one| row(one)).collect(),
                foot: foot.map(str::to_owned),
            }
        };
        let prepared = at.at.iter().filter_map(|there| {
            let provider = || ByteKey(there.sandbox_provider_id.clone());
            let build = SandboxesAct::BuildCleanCopy {
                repository: address.to_owned(),
                provider: provider(),
            };
            let mut button = self.button(profile, "Build a Clean One", build);
            if there.standing() == SetUpStanding::Working {
                button.act = Offer::Disabled(Why::Working);
            }
            let place = known.computer(&there.sandbox_provider_id, true);
            let age = words::so_old(there.copy_made_at_ms?, now);
            let takes = there.copy_disk_bytes.map(words::gigabytes);
            Some(SandboxRow {
                id: provider(),
                program: None,
                name: "For the next sandbox".to_owned(),
                line: [place, age]
                    .into_iter()
                    .chain(takes)
                    .collect::<Vec<_>>()
                    .join(" · "),
                open: None,
                button,
            })
        });
        let prepared = SandboxGroup {
            title: "Prepared".to_owned(),
            rows: prepared.collect(),
            foot: None,
        };
        let mut groups = vec![
            group("Awake", Stands::Awake, None),
            group("Asleep", Stands::Asleep, None),
            group("Settled", Stands::Settled, Some(words::THESE_GO)),
            prepared,
        ];
        groups.retain(|group| !group.rows.is_empty());
        let mut takes: Vec<(&[u8], u64)> = Vec::new();
        for one in &all {
            let Some(bytes) = one.disk_bytes else {
                continue;
            };
            match takes
                .iter_mut()
                .find(|(at, _)| *at == one.sandbox_provider_id)
            {
                Some((_, sum)) => *sum += bytes,
                None => takes.push((&one.sandbox_provider_id, bytes)),
            }
        }
        let takes = takes.into_iter().filter(|(_, bytes)| *bytes > 0);
        let takes = takes.map(|(at, bytes)| {
            format!(
                "{} on {}",
                words::gigabytes(bytes),
                known.computer(at, false)
            )
        });
        let count = words::how_many_sandboxes(all.len()).unwrap_or("No sandboxes".to_owned());
        Some(RepositoryPage {
            back: self.button(profile, "Sandboxes", SandboxesAct::Back),
            name: words::repository(address).to_owned(),
            line: [count]
                .into_iter()
                .chain(takes)
                .collect::<Vec<_>>()
                .join(", "),
            groups,
        })
    }

    /// What there is to do about a repository, and how its new sandboxes are
    /// set up.
    pub(super) fn repository_menu(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
        at: &wire::SandboxRepositoryStatus,
    ) -> Vec<MenuRow> {
        let address = || at.address.clone();
        let does = |label: &str, act| MenuRow::new(self.button(profile, label, act));
        let mut menu = Vec::new();
        if let Some(set_up) = &at.set_up {
            if set_up.script.is_some() {
                menu.push(does(
                    "View Setup Script",
                    SandboxesAct::ViewScript(address()),
                ));
            }
            let chat = set_up.chat.as_ref().map(|chat| &chat.host_id);
            if let Some(host) = chat.filter(|host| known.chat_of(host).is_some()) {
                let open = SandboxesAct::OpenChat(ByteKey(host.clone()));
                menu.push(does("Open the Chat That Made It", open));
            }
            // Where its next one starts, else where one is kept.
            let there = known.provider(&at.usual_sandbox_provider_id);
            let there = there.map(|there| &there.sandbox_provider_id);
            let there = there.or_else(|| Some(&at.at.first()?.sandbox_provider_id));
            if let (Some(provider), Some(_)) = (there, &set_up.script) {
                let build = SandboxesAct::BuildCleanCopy {
                    repository: address(),
                    provider: ByteKey(provider.clone()),
                };
                menu.push(MenuRow {
                    said: Some("Next sandboxes start from it".to_owned()),
                    ..does("Build a Clean Copy", build)
                });
            }
        }
        if at.set_up.is_some() || at.refused_script {
            menu.push(does(
                "Forget This Setup…",
                SandboxesAct::ForgetSetUp(address()),
            ));
        }
        // They are read from the checkout of the device in hand, and a phone
        // has none.
        let here = known.fleet.and_then(|fleet| fleet.here());
        if !here.is_some_and(|host| host.platform().is_phone()) {
            menu.push(MenuRow {
                apart: !menu.is_empty(),
                ..does("Add a File…", SandboxesAct::FindFiles(address()))
            });
        }
        menu
    }

    /// Everything the person has at this provider, asked about one after
    /// another.
    pub(super) fn all_at(known: Known<'_>, provider: &[u8]) -> Vec<Vec<u8>> {
        let all = known.said.sandboxes.iter();
        let there = all.filter(|one| one.sandbox_provider_id == provider);
        there.map(|one| one.sandbox_id.clone()).collect()
    }

    /// Whether a sandbox is being deleted, as its provider's key is needed for
    /// until it is.
    pub(super) fn is_deleting(&self) -> bool {
        let mut doing = self.doing.iter();
        doing.any(|one| matches!(one.act, SandboxesAct::DeleteSandbox(_)))
    }

    pub(super) fn deleting_sheet(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
        it: &Deleting,
        sheet: &mut SandboxSheet,
    ) {
        let name = |id: &[u8]| {
            let of = || Some(words::repository(&known.sandbox(id)?.repository).to_owned());
            known.chat_name(id).or_else(of).unwrap_or_default()
        };
        let ids = it
            .going
            .iter()
            .map(|(id, _)| id)
            .chain(it.to_ask.iter().rev());
        let ids: Vec<_> = ids.collect();
        let count = ids.len();
        sheet.title = match (&it.then, &ids[..]) {
            (None, [one]) => format!("Delete “{}”?", name(one)),
            (then, _) => {
                let at = then.as_ref().map(|at| known.provider_name(at));
                words::delete_all(count, &at.unwrap_or_default())
            }
        };
        sheet.words.push(words::deletes(count));
        let done = it.going.iter().filter(|(_, going)| !going.is_looking());
        let mut unknown = Vec::new();
        for (id, going) in done {
            let goes = SandboxGoes::of(going);
            match goes.unpushed.is_empty() {
                false => sheet.losses.push((name(id), goes.unpushed.join(", "))),
                true if going.is_unknown() => unknown.push((name(id), goes.words)),
                true => {}
            }
        }
        match () {
            () if it.is_looking() => sheet.working = Some(words::CHECKING.to_owned()),
            () if !sheet.losses.is_empty() => sheet.words.push(match count {
                1 => words::LOSES.to_owned(),
                _ => "This isn’t pushed, and goes with them:".to_owned(),
            }),
            () if unknown.is_empty() => sheet.words.push(match count {
                1 => words::NOTHING_UNPUSHED.to_owned(),
                _ => "Everything in them is pushed.".to_owned(),
            }),
            () => {}
        }
        sheet.losses.extend(unknown);
        sheet.loses = true;
        sheet.buttons.push(Button {
            label: "Delete".to_owned(),
            act: match it.is_looking() {
                true => Offer::Disabled(Why::Working),
                false => super::ready(profile, SandboxesAct::Confirm),
            },
        });
    }

    /// Deletes them, and goes back to what they stood in the way of.
    pub(super) fn delete(&mut self, profile: &ProfileId, it: Deleting, cx: &mut Cx<'_>) {
        if it.is_looking() {
            self.sheet = Some(Sheet::Delete(it));
            return;
        }
        for (sandbox_id, _) in it.going {
            let known = Known::of(profile, cx.told());
            let name = known.and_then(|known| known.chat_name(&sandbox_id));
            let act = SandboxesAct::DeleteSandbox(ByteKey(sandbox_id.clone()));
            let delete = wire::DeleteSandboxRequest { sandbox_id };
            let sent = super::Sent::Delete(cx.profile(profile).change(delete));
            let what = name.map_or("The sandbox".to_owned(), |name| format!("“{name}”"));
            self.goes(act, format!("{what} wasn’t deleted."), sent);
        }
        self.sheet = it.then.map(Sheet::Disconnect);
    }
}
