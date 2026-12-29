use std::collections::{BTreeMap, BTreeSet};

use wire::{ByteKey, SandboxTrouble, SetUpStanding};

use super::connect::Stage;
use super::personal::{PersonalPage, PersonalRow};
use super::repository::{MenuRow, RepositoryPage};
use super::rules::lacks_pro;
use super::text::SharedText;
use super::{Known, MachineSize, Over, ProviderKind, Sandboxes, SandboxesAct, Sheet, ready, words};
use crate::accounts::{AccountsAct, Standing};
use crate::kit::{Given, ProfileId, Told};
use crate::{Act, Button, Notice, Offer, Why};

/// The trial of Pro an account that isn't made yet will have.
const NEW_TRIAL_DAYS: u32 = 7;

/// The page about sandboxes. Those of one repository are on a page over it.
#[derive(Clone, Debug, PartialEq)]
pub struct SandboxesPage {
    pub profile: ByteKey,
    /// The daemon has not said yet.
    pub loading: bool,
    /// What a sandbox is, while nothing is connected.
    pub about: Option<String>,
    pub providers: Vec<ProviderGroup>,
    pub repositories: Vec<RepositoryRow>,
    pub sign_ins: Vec<SignInRow>,
    /// What every agent is told, and their skills; and all of it in place of
    /// the rest while it is open.
    pub personal: PersonalRow,
    pub personal_page: Option<PersonalPage>,
    /// The same of one repository's sandboxes.
    pub repository_page: Option<RepositoryPage>,
    /// Said under the sign-ins.
    pub reads_everything: String,
    /// Paired devices nobody has said are this person's.
    pub yours: Vec<Notice>,
    /// Machines in the person's accounts that no device of theirs knows, a
    /// group for each account.
    pub unknown: Vec<UnknownGroup>,
}

/// What sandboxes run on, and could, the same wherever it is listed: the
/// person's own computers, or the clouds.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderGroup {
    pub title: String,
    pub rows: Vec<ProviderRow>,
    /// Said under it.
    pub foot: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderRow {
    /// Its provider's id; for a company that is not connected, its name.
    pub provider: ByteKey,
    /// What it is, for one of the person's own computers. A cloud otherwise.
    pub computer: Option<wire::Platform>,
    pub name: String,
    /// How it stands: what it is like, whose account it is, what is in use
    /// there, or why it can't.
    pub line: String,
    /// It is getting ready, and nobody has to do anything.
    pub at_work: bool,
    /// The line is about something that went wrong.
    pub failed: bool,
    /// It can't run them, and is there to say why.
    pub cannot: bool,
    pub notice: Option<Notice>,
    /// Has sandboxes run on it.
    pub button: Option<Button>,
    /// What there is to do with one they run on.
    pub menu: Vec<Button>,
    /// Who else changes it, where this person can't.
    pub note: Option<String>,
}

impl ProviderRow {
    pub(super) fn new(provider: Vec<u8>, name: String, line: String) -> Self {
        Self {
            provider: ByteKey(provider),
            computer: None,
            name,
            line,
            at_work: false,
            failed: false,
            cannot: false,
            notice: None,
            button: None,
            menu: Vec::new(),
            note: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepositoryRow {
    pub address: String,
    pub name: String,
    pub mark: Option<crate::Repository>,
    /// How far it is from sandboxes starting ready.
    pub line: String,
    /// "9 sandboxes"; none with no sandboxes, or where something else is said
    /// in its place.
    pub count: Option<String>,
    /// To the page of its sandboxes, where there is anything on it.
    pub open: Option<Offer>,
    pub changed: Option<SetUpChanged>,
    /// It could not be set up, said before its line, which is why.
    pub trouble: Option<String>,
    /// To the chat that says more of why.
    pub why: Option<Button>,
    pub menu: Vec<MenuRow>,
    /// "New ones get 8 GB"; none before it can be set up.
    pub new_ones_get: Option<String>,
    /// The sizes its new sandboxes can have.
    pub sizes: Vec<SizeChoice>,
    /// The files its sandboxes get.
    pub files: Vec<SharedFileRow>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SharedFileRow {
    pub path: String,
    /// When it was changed, and whether an agent's lines were added to it.
    pub changed: String,
    /// Where it is not what a sandbox works with.
    pub said: Option<String>,
    /// Opens it to be changed, or taken away.
    pub edit: Button,
}

/// A setup that is another than it was not long ago: the words, and then the
/// chat it was changed in, by its title.
#[derive(Clone, Debug, PartialEq)]
pub struct SetUpChanged {
    pub words: String,
    pub chat: Button,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SizeChoice {
    pub name: String,
    pub chosen: bool,
    pub pick: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SignInRow {
    pub program: String,
    /// An agent's program, rather than where the repositories are.
    pub agent: bool,
    pub name: String,
    pub line: String,
    /// Not where it stopped working or was never signed in.
    pub works: bool,
    /// It worked, and has stopped.
    pub stopped: bool,
    pub sign_in: Button,
    /// Where this device has an API key for it.
    pub use_key: Option<Button>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnknownGroup {
    pub title: String,
    pub rows: Vec<UnknownRow>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnknownRow {
    /// What its provider calls it.
    pub machine: String,
    /// The repository it is of, where that is known.
    pub name: String,
    /// "3 weeks old"; empty where nobody says.
    pub line: String,
    pub recover: Button,
    /// Asks first.
    pub delete: Button,
}

/// A file there is to share.
#[derive(Clone, Debug, PartialEq)]
pub struct FileTick {
    pub path: String,
    pub on: bool,
    /// Why it was not ticked.
    pub said: Option<String>,
    pub turn: Offer,
}

/// Any other file of this device's checkout can be added to those there are to
/// tick.
#[derive(Clone, Debug, PartialEq)]
pub struct AddsFile {
    /// Where the checkout is.
    pub root: String,
    /// Its path, where it is typed.
    pub given: Given,
}

/// Something asked over whatever is on screen, drawn from top to bottom as
/// it stands here.
#[derive(Clone, Debug, PartialEq)]
pub struct SandboxSheet {
    pub title: String,
    pub words: Vec<String>,
    /// Everything there is to choose among.
    pub providers: Vec<ProviderGroup>,
    /// To be given to a page that asks for it.
    pub code: Option<String>,
    /// How much of a computer they may have.
    pub amounts: Vec<Amount>,
    /// Said under those.
    pub foot: Option<String>,
    /// To be run on a computer, and what is said over it.
    pub command: Option<String>,
    pub command_words: Option<String>,
    /// Files shown whole: each one's path, and what is in it.
    pub files: Vec<(String, String)>,
    /// Said over the ticks.
    pub ticks_title: Option<String>,
    pub ticks: Vec<FileTick>,
    pub adds: Option<AddsFile>,
    /// What would be lost: in which chat, and how much of it.
    pub losses: Vec<(String, String)>,
    pub text: Option<SheetText>,
    pub field: Option<SheetField>,
    /// Set apart from the rest: what to know before going on.
    pub note: Option<SheetNote>,
    /// What is on its way.
    pub working: Option<String>,
    pub problem: Option<String>,
    /// The first is what the sheet is for, unless that is being waited for.
    pub buttons: Vec<Button>,
    /// The first loses something for good.
    pub loses: bool,
    /// It goes on by itself once something is done elsewhere: no button is
    /// what to press.
    pub waits: bool,
    /// Another thing to do with what the sheet is about, apart from those.
    pub aside: Option<Button>,
    pub put_away: Button,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetField {
    pub label: String,
    pub given: Given,
    /// It is a key or a password: nobody else is to see it.
    pub secret: bool,
    /// Said under it.
    pub note: Option<String>,
    /// Shown in it while it is empty, in place of its label over it.
    pub hint: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetNote {
    pub title: String,
    pub words: String,
}

/// A text of many lines to be changed, as wide as the sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetText {
    /// What it is, for whoever does not see it.
    pub name: String,
    pub given: Given,
    /// Where [`super::keys`] finds one, it is dots but on the line the person
    /// is on.
    pub hides_keys: bool,
    /// Said under it.
    pub note: Option<String>,
}

/// How much of one thing, out of what there is.
#[derive(Clone, Debug, PartialEq)]
pub struct Amount {
    pub name: String,
    /// What comes of the one that is chosen.
    pub said: String,
    pub choices: Vec<SizeChoice>,
}

impl Amount {
    pub fn chosen(&self) -> &str {
        let chosen = self.choices.iter().find(|it| it.chosen);
        chosen.map_or("", |it| &it.name)
    }
}

/// What there is about sandboxes wherever the person is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SandboxesAround {
    /// This daemon runs them: the way to their page is shown.
    pub offered: bool,
    pub sheet: Option<SandboxSheet>,
}

impl Sandboxes {
    /// What sandboxes run on and could: this device and the person's others,
    /// and then the companies, those connected and those not.
    pub(crate) fn providers(&self, profile: &ProfileId, known: Known<'_>) -> Vec<ProviderGroup> {
        let clouds = wire::clouds::CLOUDS.iter().flat_map(|cloud| {
            let held = known.said.providers.iter();
            let held = held.filter(|at| at.kind() == cloud.kind);
            let mut rows: Vec<_> = held.map(|at| self.account(profile, known, at)).collect();
            if let (true, Some(kind)) = (rows.is_empty(), ProviderKind::of(cloud.kind)) {
                rows.push(ProviderRow {
                    button: Some(self.button(profile, "Connect", SandboxesAct::Connect(kind))),
                    ..ProviderRow::new(
                        cloud.name.into(),
                        cloud.name.to_owned(),
                        kind.traits().to_owned(),
                    )
                });
            }
            rows
        });
        let group = |title: &str, rows| ProviderGroup {
            title: title.to_owned(),
            rows,
            foot: None,
        };
        let mut groups = vec![
            group("On Your Devices", self.computers(profile, known)),
            group("In the Cloud", clouds.collect()),
        ];
        groups.retain(|group| !group.rows.is_empty());
        groups
    }

    /// A company's account that sandboxes run on.
    fn account(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
        at: &wire::SandboxProviderStatus,
    ) -> ProviderRow {
        let id = || ByteKey(at.sandbox_provider_id.clone());
        let all = known.said.sandboxes.iter();
        let there = all.filter(|one| one.sandbox_provider_id == at.sandbox_provider_id);
        let awake = there.filter(|one| super::once::is_awake(one)).count();
        let line = [
            Some(at.label.clone()).filter(|label| !label.is_empty()),
            (awake > 0).then(|| format!("{awake} awake")),
        ];
        let line: Vec<String> = line.into_iter().flatten().collect();
        let line = match line.is_empty() {
            true => "Connected".to_owned(),
            false => line.join(" · "),
        };
        ProviderRow {
            notice: known.provider_notice(profile, &at.sandbox_provider_id, self),
            menu: vec![self.button(profile, "Disconnect…", SandboxesAct::Disconnect(id()))],
            ..ProviderRow::new(
                at.sandbox_provider_id.clone(),
                known.provider_name(&at.sandbox_provider_id),
                line,
            )
        }
    }

    pub fn page(&self, profile: &ProfileId, told: &Told) -> SandboxesPage {
        let mut page = SandboxesPage {
            profile: ByteKey(profile.clone()),
            loading: true,
            about: None,
            providers: Vec::new(),
            repositories: Vec::new(),
            sign_ins: Vec::new(),
            personal: PersonalRow {
                title: words::PERSONAL.to_owned(),
                line: String::new(),
                edit: self.button(profile, "Edit", SandboxesAct::OpenPersonal),
            },
            personal_page: None,
            repository_page: None,
            reads_everything: words::READS_EVERYTHING.to_owned(),
            yours: Vec::new(),
            unknown: Vec::new(),
        };
        let Some(known) = Known::of(profile, told) else {
            return page;
        };
        let said = known.said;
        page.loading = false;
        page.about = (said.providers.is_empty()).then(|| words::WHAT_ONE_IS.to_owned());
        page.providers = self.providers(profile, known);
        page.repositories = (said.repositories.iter())
            .map(|at| self.repository(profile, known, at))
            .collect();
        page.sign_ins = words::programs()
            // One that has no sign-in of its own is there for its keys.
            .filter(|program| {
                let mut held = known.said.sign_ins.iter();
                words::signs_in(program)
                    || held.any(|at| at.program == *program)
                    || known.key_here(program).is_some()
            })
            .map(|program| self.sign_in(profile, known, program))
            .collect();
        page.personal = self.personal_row(profile, known);
        page.personal_page = self.personal_page(profile, known);
        page.yours = self.yours(profile, known);
        if let Some(Over::Repository(address)) = &self.over {
            let now = jiff::Zoned::now();
            page.repository_page = self.repository_page(profile, known, address, &now);
        }
        page.unknown = self.unknown(profile, known);
        page
    }

    fn unknown(&self, profile: &ProfileId, known: Known<'_>) -> Vec<UnknownGroup> {
        let now = jiff::Zoned::now();
        let mut found: BTreeMap<&[u8], Vec<UnknownRow>> = BTreeMap::new();
        for machine in &known.said.unknown_machines {
            let provider = || ByteKey(machine.sandbox_provider_id.clone());
            let name = || machine.name.clone();
            let recover = SandboxesAct::Recover {
                provider: provider(),
                name: name(),
            };
            let delete = SandboxesAct::DeleteUnknownMachine {
                provider: provider(),
                name: name(),
            };
            let age = machine.made_at_ms.map(|at| words::so_old(at, &now));
            let rows = found.entry(&machine.sandbox_provider_id).or_default();
            rows.push(UnknownRow {
                machine: name(),
                name: match machine.repository.is_empty() {
                    true => name(),
                    false => words::repository(&machine.repository).to_owned(),
                },
                line: age.unwrap_or_default(),
                recover: self.button(profile, "Recover", recover),
                delete: self.button(profile, "Delete…", delete),
            });
        }
        let groups = found.into_iter();
        groups
            .map(|(provider, rows)| UnknownGroup {
                title: words::nobody_knows(rows.len(), &known.provider_name(provider)),
                rows,
            })
            .collect()
    }

    fn repository(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
        at: &wire::SandboxRepositoryStatus,
    ) -> RepositoryRow {
        let address = || at.address.clone();
        let open = |label: &str, chat: &wire::AgentRef| {
            known.chat_of(&chat.host_id)?;
            let open = SandboxesAct::OpenChat(ByteKey(chat.host_id.clone()));
            Some(self.button(profile, label, open))
        };
        let script = at.set_up.as_ref();
        let ready_on = at.at.iter().filter(|at| at.copy_made_at_ms.is_some());
        let ready_on = ready_on.map(|at| known.computer(&at.sandbox_provider_id, false));
        let ready_on: Vec<_> = ready_on.collect();
        let anywhere = |standing| at.at.iter().any(|at| at.standing() == standing);
        let line = match () {
            () if !at.not_set_up.is_empty() => at.not_set_up.clone(),
            () if !ready_on.is_empty() => words::starts_ready(&ready_on),
            () if anywhere(SetUpStanding::Working) => words::GETTING_READY.to_owned(),
            () if anywhere(SetUpStanding::Lost) && script.is_some() => words::NONE_KEPT.to_owned(),
            () if script.is_some() => words::SETS_ITSELF_UP.to_owned(),
            () if at.sets_up_first => "Set up with its first sandbox".to_owned(),
            () => "Isn’t set up".to_owned(),
        };
        let by = script.and_then(|script| script.chat.as_ref());
        let changed = script.filter(|script| script.changed).and_then(|script| {
            let day = crate::devices::list::day_words(script.saved_at_ms, &jiff::Zoned::now())?;
            let chat = by.filter(|_| day == "today")?;
            let named = known.chat_of(&chat.host_id)?;
            let title = ui_state::shown_name(known.fleet?.agent(&named)?);
            Some(SetUpChanged {
                words: words::set_up_changed(&day),
                chat: open(title, chat)?,
            })
        });
        let why = at.not_set_up_chat.as_ref();
        let why = why.and_then(|chat| open("Open Chat", chat));
        // A size is one of the provider its next sandbox runs on.
        let mut providers = known.said.providers.iter();
        let usual =
            (providers.clone()).find(|one| one.sandbox_provider_id == at.usual_sandbox_provider_id);
        let usual = usual.or_else(|| providers.next());
        let sizes: BTreeSet<MachineSize> = (usual.iter().flat_map(|at| &at.sizes))
            .map(MachineSize::from)
            .collect();
        let default = || usual?.default_size.as_ref();
        let chosen = at.size.as_ref().or_else(default);
        let all = known.said.sandboxes.iter();
        let count = all.filter(|one| one.repository == at.address).count();
        let kept = at.at.iter().any(|at| at.copy_made_at_ms.is_some());
        let shows = SandboxesAct::OpenRepository(address());
        RepositoryRow {
            open: (count > 0 || kept).then(|| ready(profile, shows)),
            count: words::how_many_sandboxes(count)
                .filter(|_| changed.is_none() && at.not_set_up.is_empty()),
            new_ones_get: chosen
                .filter(|_| at.not_set_up.is_empty() && !sizes.is_empty())
                .map(words::new_ones_get),
            changed,
            trouble: (!at.not_set_up.is_empty()).then(|| words::NOT_SET_UP.to_owned()),
            why,
            name: words::repository(&at.address).to_owned(),
            mark: crate::Repository::of(Some(&at.address), ""),
            line,
            menu: self.repository_menu(profile, known, at),
            sizes: (sizes.into_iter())
                .map(|size| {
                    let set = SandboxesAct::SetSize {
                        repository: address(),
                        size,
                    };
                    SizeChoice {
                        name: words::size(&size.into()),
                        chosen: chosen.map(MachineSize::from) == Some(size),
                        pick: self.button(profile, "", set).act,
                    }
                })
                .collect(),
            files: (at.files.iter())
                .map(|file| {
                    let edit = SandboxesAct::EditText(SharedText::File {
                        repository: address(),
                        path: file.path.clone(),
                    });
                    let now = jiff::Zoned::now();
                    SharedFileRow {
                        changed: words::changed(file.changed_at_ms, file.from_agent, &now),
                        path: file.path.clone(),
                        said: (file.in_git).then(|| words::GIT_HAS.to_owned()),
                        edit: self.button(profile, "Edit", edit),
                    }
                })
                .collect(),
            address: address(),
        }
    }

    fn sign_in(&self, profile: &ProfileId, known: Known<'_>, program: &str) -> SignInRow {
        let mut sign_ins = known.said.sign_ins.iter();
        let at = sign_ins.find(|at| at.program == program);
        let works = at.is_some_and(|at| at.works);
        let renewed_by = at.and_then(|at| {
            let fleet = known.fleet?;
            Some(fleet.device_name(fleet.host(&at.renewed_by_host_id)?))
        });
        let label = if works { "Sign In Again" } else { "Sign In" };
        let mut sign_in = self.signs_in(profile, known, label, program);
        if !words::signs_in(program) {
            sign_in.act = Offer::Hidden;
        }
        SignInRow {
            program: program.to_owned(),
            agent: program != words::GITHUB,
            name: words::program(program).to_owned(),
            line: match at {
                Some(at) if works => {
                    let now = jiff::Timestamp::now().as_millisecond();
                    words::signed_in(at, renewed_by.as_deref(), now)
                }
                at => {
                    let stands = at.map_or("Not signed in", |_| words::SIGNED_OUT);
                    let blocked = known
                        .no_sign_in(program)
                        .filter(|_| words::signs_in(program));
                    let more = match (blocked, known.gives_own(program)) {
                        (Some(why), _) => format!(". {}", words::sign_in_waits(&why)),
                        (None, Some(this)) => format!(". {}", words::shares_the_one_of(this)),
                        (None, None) => String::new(),
                    };
                    format!("{stands}{more}")
                }
            },
            works,
            stopped: at.is_some() && !works,
            sign_in,
            use_key: known.key_here(program).map(|_| {
                let share = SandboxesAct::ShareKey(program.to_owned());
                self.button(profile, words::USE_KEY, share)
            }),
        }
    }

    fn yours(&self, profile: &ProfileId, known: Known<'_>) -> Vec<Notice> {
        let Some(fleet) = known.fleet else {
            return Vec::new();
        };
        let hosts = fleet.hosts().filter(|host| host.asks_whose());
        hosts
            .map(|host| {
                let device = ByteKey(host.host_id().to_vec());
                let answer = |yours| SandboxesAct::Yours {
                    device: device.clone(),
                    yours,
                };
                Notice {
                    title: format!("Is {} yours?", fleet.device_name(host)),
                    detail: Some(words::IF_IT_IS_YOURS.to_owned()),
                    asks: true,
                    buttons: vec![
                        self.button(profile, "It’s Mine", answer(true)),
                        self.button(profile, "Not Mine", answer(false)),
                    ],
                    ..Notice::default()
                }
            })
            .collect()
    }

    pub fn around(&self, profile: &ProfileId, told: &Told) -> SandboxesAround {
        let known = Known::of(profile, told);
        SandboxesAround {
            offered: known.is_some(),
            sheet: self.sheet(profile, told),
        }
    }

    /// Whose the devices are that nobody has said, once something would be
    /// shared with one: a computer a person types `amux secret run` on has to
    /// be asked about where they have only secrets.
    pub(crate) fn questions(&self, profile: &ProfileId, told: &Told) -> Vec<Notice> {
        let Some(known) = Known::of(profile, told) else {
            return Vec::new();
        };
        let shares = !known.said.providers.is_empty()
            || !known.said.sign_ins.is_empty()
            || crate::secrets::any(profile, told);
        match shares {
            true => self.yours(profile, known),
            false => Vec::new(),
        }
    }

    /// What was not done, and what stopped working and only the person can
    /// mend.
    pub(crate) fn states(&self, profile: &ProfileId, told: &Told) -> Vec<Notice> {
        let mut notices = Vec::new();
        if let Some((title, why)) = self.troubles.front() {
            notices.push(Notice {
                title: title.clone(),
                detail: Some(why.clone()),
                buttons: vec![self.button(profile, "OK", SandboxesAct::PutAwayTrouble)],
                ..Notice::default()
            });
        }
        if let Some(known) = Known::of(profile, told) {
            let stopped = known.said.sign_ins.iter().filter(|at| !at.works);
            notices.extend(stopped.map(|at| Notice {
                title: words::signed_out(&at.program),
                buttons: vec![self.signs_in(profile, known, "Sign In", &at.program)],
                ..Notice::default()
            }));
            let ended = known.said.providers.iter();
            let ended = ended.filter(|at| at.trouble() == SandboxTrouble::SignIn);
            notices
                .extend(ended.filter_map(|at| {
                    known.provider_notice(profile, &at.sandbox_provider_id, self)
                }));
        }
        notices
    }

    pub(super) fn sheet(&self, profile: &ProfileId, told: &Told) -> Option<SandboxSheet> {
        let (known, account) = (Known::of(profile, told), lacks_pro(profile, told));
        let button = |label: &str, act| self.button(profile, label, act);
        let mut sheet = SandboxSheet {
            title: String::new(),
            words: Vec::new(),
            providers: Vec::new(),
            code: None,
            amounts: Vec::new(),
            foot: None,
            command: None,
            command_words: None,
            files: Vec::new(),
            ticks_title: None,
            ticks: Vec::new(),
            adds: None,
            losses: Vec::new(),
            text: None,
            field: None,
            note: None,
            working: None,
            problem: None,
            buttons: Vec::new(),
            loses: false,
            waits: false,
            aside: None,
            put_away: button("Cancel", SandboxesAct::PutAwaySheet),
        };
        let provider = |id: &[u8]| {
            let name = known.map(|known| known.provider_name(id));
            name.unwrap_or_default()
        };
        match self.sheet.as_ref()? {
            Sheet::Where => {
                sheet.title = words::WHERE.to_owned();
                sheet.providers = self.providers(profile, known?);
                if self.moves.is_some() {
                    // It waits on a computer already.
                    let is_cloud = |row: &ProviderRow| row.computer.is_none();
                    sheet
                        .providers
                        .retain(|group| group.rows.iter().all(is_cloud));
                }
                for group in &mut sheet.providers {
                    // What there is to do with one is on their page.
                    group.rows.iter_mut().for_each(|row| row.menu.clear());
                    if group.rows.iter().all(|row| row.computer.is_none()) {
                        group.foot = Some(words::THEY_GO_ON.to_owned());
                    }
                }
            }
            Sheet::Pro(to) => {
                sheet.title = format!("Connect {}", to.name());
                sheet.words.push(words::cloud_needs_pro(to.company()));
                sheet.note = Some(SheetNote {
                    title: "What Pro adds".to_owned(),
                    words: words::PRO_ADDS.to_owned(),
                });
                sheet.buttons.extend(account.map(|account| {
                    let id = || ByteKey(profile.clone());
                    let (days, act) = match Standing::of(account) {
                        Standing::Free => (account.trial_days, AccountsAct::GetPro(id())),
                        standing => {
                            let new = standing == Standing::NoAccount;
                            let days = if new {
                                NEW_TRIAL_DAYS
                            } else {
                                account.trial_days
                            };
                            (days, AccountsAct::SignIn(Some(id())))
                        }
                    };
                    Button {
                        label: words::try_pro(days),
                        act: Offer::Ready(Act::Accounts(act)),
                    }
                }));
                sheet.put_away.label = "Not Now".to_owned();
            }
            Sheet::Connect(it) => {
                sheet.title = format!("Connect {}", it.to.name());
                if it.page.is_some() {
                    sheet.words.push(it.to.make_a_key(self.takes_copied));
                }
                let beware = it.to.beware().map(|words| SheetNote {
                    title: "Worth knowing".to_owned(),
                    words: words.to_owned(),
                });
                sheet.note = beware;
                if it.waits() {
                    let key = it.to.key();
                    let or = if self.takes_copied {
                        "Or paste"
                    } else {
                        "Paste"
                    };
                    sheet.field = Some(SheetField {
                        label: match it.to {
                            ProviderKind::Sprites => "Token".to_owned(),
                            _ => "API key".to_owned(),
                        },
                        given: it.key.given(),
                        secret: true,
                        note: Some(words::KEY_IS_SHARED.to_owned()),
                        hint: Some(format!("{or} the {key} here")),
                    });
                    sheet.waits = it.key.words().text.trim().is_empty();
                    if !sheet.waits {
                        let connect = button("Connect", SandboxesAct::SendKey);
                        sheet.buttons.push(connect);
                    } else if self.takes_copied {
                        sheet.working = Some(format!("Waiting for you to copy the {key}"));
                    }
                    let open = button("Open Again", SandboxesAct::OpenKeyPage);
                    sheet.buttons.push(open);
                }
                match &it.stage {
                    Stage::Opening => sheet.working = Some("Opening the page…".to_owned()),
                    Stage::Checking => sheet.working = Some("Connecting…".to_owned()),
                    Stage::Waiting => {}
                    Stage::Refused(said) => {
                        sheet.problem = Some(words::key_refused(said));
                        sheet.working = None;
                    }
                    Stage::Failed(words) => {
                        sheet.problem = Some(words.clone());
                        let again = SandboxesAct::Connect(it.to);
                        sheet.buttons.push(button("Try Again", again));
                    }
                }
            }
            Sheet::SignIn(it) => {
                let fleet = told.fleet_so_far(profile);
                self.sign_in_sheet(profile, it, fleet, &mut sheet);
                let waits = known.and_then(|known| known.no_sign_in(&it.program));
                if it.waits_to_start() && waits == Some(Why::GettingReady) {
                    sheet.working = Some(words::sign_in_waits(&Why::GettingReady).to_owned());
                }
            }
            Sheet::Files(files) => {
                let name = words::repository(&files.repository);
                sheet.title = format!("Share Files of {name}");
                sheet.ticks =
                    files.ticks(|path, on| ready(profile, SandboxesAct::TurnFile { path, on }));
                sheet.problem = files.failed();
                if files.looking() {
                    sheet.working = Some("Looking for them…".to_owned());
                    return Some(sheet);
                }
                sheet.adds = files.adds();
                if files.failed().is_none() && sheet.ticks.is_empty() {
                    sheet.words.push(files.nothing_found());
                }
                if sheet.adds.is_some() {
                    let gets = format!("Every sandbox of {name} gets those you tick.");
                    sheet.words.push(gets);
                    sheet.words.push(words::READS_EVERYTHING.to_owned());
                    sheet.ticks_title = Some(words::GIT_HAS_NOT.to_owned());
                    sheet.buttons.push(match files.picked().is_empty() {
                        true => Button {
                            label: "Share".to_owned(),
                            act: Offer::Disabled(Why::NotFilledIn),
                        },
                        false => button("Share", SandboxesAct::ShareFiles),
                    });
                }
            }
            Sheet::Disconnect(id) => {
                let name = provider(id);
                sheet.title = format!("Disconnect {name}?");
                let known = known?;
                let count = known.count_on(id);
                sheet.words.push(known.stay_when_disconnected(id));
                sheet.loses = true;
                let mut disconnect = button("Disconnect", SandboxesAct::Confirm);
                if self.is_deleting() {
                    disconnect.act = Offer::Disabled(Why::Working);
                } else if count > 0 {
                    let first = match count {
                        1 => "Delete It First…",
                        _ => "Delete Them First…",
                    };
                    let all = SandboxesAct::DeleteAllAt(ByteKey(id.clone()));
                    sheet.aside = Some(button(first, all));
                }
                sheet.buttons.push(disconnect);
            }
            Sheet::Delete(it) => self.deleting_sheet(profile, known?, it, &mut sheet),
            Sheet::ForgetSetUp(address) => {
                sheet.title = format!("Forget How {} Is Set Up?", words::repository(address));
                sheet.words.push(words::FORGETS.to_owned());
                sheet.loses = true;
                sheet
                    .buttons
                    .push(button("Forget It", SandboxesAct::Confirm));
            }
            Sheet::DeleteUnknownMachine { provider: id, .. } => {
                sheet.title = "Delete This Sandbox?".to_owned();
                sheet.words.push(format!(
                    "Everything in it goes from {}. No device of yours knows what that is.",
                    provider(id)
                ));
                sheet.loses = true;
                sheet.buttons.push(button("Delete", SandboxesAct::Confirm));
            }
            Sheet::Script(address) => {
                let at = known.and_then(|known| known.repository(address));
                let script = at.and_then(|at| at.set_up.as_ref()?.script.as_ref())?;
                sheet.title = format!("How {} Is Set Up", words::repository(address));
                let files = [
                    (".agents/setup", &script.setup),
                    (".agents/resume", &script.resume),
                ];
                let files = files.into_iter().filter(|(_, text)| !text.is_empty());
                sheet.files = files
                    .map(|(path, text)| (path.to_owned(), text.trim_end().to_owned()))
                    .collect();
                sheet.put_away.label = "Done".to_owned();
            }
            Sheet::Text(it) => {
                sheet.title = it.of.title();
                sheet.words.push(it.of.about());
                sheet.problem = it.problem();
                let is_open = it.is_open();
                if it.is_loading() || it.is_saving() {
                    let working = if it.is_saving() {
                        "Saving…"
                    } else {
                        "Opening it…"
                    };
                    sheet.working = Some(working.to_owned());
                }
                if is_open {
                    let hides_keys = it.of.holds_keys();
                    let has_keys = hides_keys && !super::keys(&it.typed.words().text).is_empty();
                    sheet.text = Some(SheetText {
                        name: sheet.title.clone(),
                        given: it.typed.given(),
                        hides_keys,
                        note: has_keys.then(|| words::KEYS_SHOW.to_owned()),
                    });
                    sheet.buttons.push(button("Save", SandboxesAct::SaveText));
                }
                if !it.is_loading() && !it.is_saving() {
                    let remove = SandboxesAct::RemoveText(it.of.clone());
                    sheet.aside = Some(button("Remove…", remove));
                }
            }
            Sheet::RemoveText(of) => {
                sheet.title = match of {
                    SharedText::Instructions => "Remove Your Instructions?".to_owned(),
                    of => format!("Remove {}?", of.title()),
                };
                sheet.words.push(words::removes(of));
                sheet.loses = true;
                sheet.buttons.push(button("Remove", SandboxesAct::Confirm));
            }
            Sheet::Import(it) => {
                let here = known.and_then(|known| known.fleet?.here()?.platform().this());
                let this = here.map_or("This Computer", |this| this.name);
                sheet.title = format!("Import from {this}");
                sheet.problem = it.problem();
                sheet.working = it.working().map(str::to_owned);
                if sheet.working.is_some() {
                    return Some(sheet);
                }
                sheet.amounts.extend(it.choice(profile));
                sheet.ticks = it.ticks(profile);
                sheet.ticks_title = (!sheet.ticks.is_empty()).then(|| "Skills".to_owned());
                if sheet.amounts.is_empty() && sheet.ticks.is_empty() {
                    if sheet.problem.is_none() {
                        sheet.words.push(words::NOTHING_PERSONAL.to_owned());
                    }
                    return Some(sheet);
                }
                sheet.words.push(words::COPIED_ONCE.to_owned());
                sheet.buttons.push(match it.request() {
                    None => Button {
                        label: "Import".to_owned(),
                        act: Offer::Disabled(Why::NotFilledIn),
                    },
                    Some(_) => button("Import", SandboxesAct::ImportPersonal),
                });
            }
            Sheet::Device(it) => {
                let known = known?;
                let host = known.fleet?.host(&it.host)?;
                self.device_sheet(profile, known, it, host, &mut sheet)?;
            }
            Sheet::TurnOff(id) => {
                let known = known?;
                sheet.title = format!("Turn Off Sandboxes on {}?", known.provider_name(id));
                let there = known.said.sandboxes.iter();
                let there = there.filter(|one| one.sandbox_provider_id == *id);
                sheet.losses = there
                    .filter_map(|one| {
                        let loses = words::unpushed_in_short(&one.unpushed)?;
                        let named = known.chat_name(&one.sandbox_id);
                        let repository = || words::repository(&one.repository).to_owned();
                        Some((named.unwrap_or_else(repository), loses))
                    })
                    .collect();
                let used_gb = known.held(id).map_or(0, |held| held.used_disk_gb);
                sheet.words.push(words::turning_off_deletes(
                    known.count_on(id),
                    used_gb,
                    sheet.losses.len(),
                ));
                sheet.loses = true;
                sheet
                    .buttons
                    .push(button("Turn Off", SandboxesAct::Confirm));
            }
        }
        Some(sheet)
    }

    /// The field of the sheet that is up, by what is typed in it.
    pub(crate) fn field(
        profile: &ByteKey,
        sheet: &SandboxSheet,
    ) -> Option<(crate::FieldId, Given)> {
        if let Some(adds) = &sheet.adds {
            let id = crate::FieldId::SandboxFile(profile.clone());
            return Some((id, adds.given.clone()));
        }
        if let Some(text) = &sheet.text {
            let id = crate::FieldId::SandboxText(profile.clone());
            return Some((id, text.given.clone()));
        }
        let field = sheet.field.as_ref()?;
        let id = match field.secret {
            true => crate::FieldId::SandboxKey(profile.clone()),
            false => crate::FieldId::SandboxCode(profile.clone()),
        };
        Some((id, field.given.clone()))
    }
}
