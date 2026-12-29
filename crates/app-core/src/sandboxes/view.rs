use std::collections::BTreeSet;

use wire::{ByteKey, SandboxPower, SandboxTrouble, SetUpStanding};

use super::connect::Stage;
use super::personal::{PersonalPage, PersonalRow};
use super::text::SharedText;
use super::{
    Known, MachineSize, ProviderKind, SandboxButton, SandboxNotice, Sandboxes, SandboxesAct, Sheet,
    ready, words,
};
use crate::kit::{Given, ProfileId, Told};
use crate::{Offer, Why};

/// The page about sandboxes. It lists no sandbox: each has its chat.
#[derive(Clone, Debug, PartialEq)]
pub struct SandboxesPage {
    pub profile: ByteKey,
    /// The daemon has not said yet.
    pub loading: bool,
    /// What a sandbox is, while nothing is connected.
    pub about: Option<String>,
    pub providers: Vec<ProviderRow>,
    /// Those that can be connected.
    pub offers: Vec<ProviderOffer>,
    pub repositories: Vec<RepositoryRow>,
    pub sign_ins: Vec<SignInRow>,
    /// What every agent is told, and their skills; and all of it in place of
    /// the rest while it is open.
    pub personal: PersonalRow,
    pub personal_page: Option<PersonalPage>,
    /// Said under the sign-ins.
    pub reads_everything: String,
    /// Paired devices nobody has said are this person's.
    pub yours: Vec<YoursRow>,
    /// Machines in the person's accounts that no device of theirs knows,
    /// and what is said over them.
    pub unknown: Vec<UnknownRow>,
    pub unknown_title: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderRow {
    pub provider: ByteKey,
    pub kind: Option<ProviderKind>,
    pub name: String,
    /// The account, as the provider names it; or how a server stands.
    pub account: String,
    /// The server is getting ready, and nobody has to do anything.
    pub at_work: bool,
    /// The line is about something that went wrong.
    pub failed: bool,
    pub notice: Option<SandboxNotice>,
    /// Asks first. A server is there for as long as sandboxes are on there.
    pub button: Option<SandboxButton>,
    /// What else there is to do with it.
    pub menu: Vec<SandboxButton>,
    /// Who else changes it, where this person can't.
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderOffer {
    pub kind: ProviderKind,
    /// Which of the person's own it is.
    pub server: Option<ByteKey>,
    pub name: String,
    pub about: String,
    /// None on a server that can't.
    pub connect: Option<SandboxButton>,
    /// The same in a new agent's menu, "Connect boat…", where it goes there.
    pub choose: Option<String>,
    /// It was tried, and `about` is why it isn't one.
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepositoryRow {
    pub address: String,
    pub name: String,
    pub mark: Option<crate::Repository>,
    /// How far it is from sandboxes starting ready.
    pub line: String,
    /// "2 awake, 9 asleep"; none with no sandboxes, or where something else is
    /// said in its place.
    pub count: Option<String>,
    pub changed: Option<SetUpChanged>,
    /// It could not be set up, said before its line, which is why.
    pub trouble: Option<String>,
    /// To the chat that says more of why.
    pub why: Option<SandboxButton>,
    pub buttons: Vec<SandboxButton>,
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
    pub edit: SandboxButton,
}

/// A setup that is another than it was not long ago: the words, and then the
/// chat it was changed in, by its title.
#[derive(Clone, Debug, PartialEq)]
pub struct SetUpChanged {
    pub words: String,
    pub chat: SandboxButton,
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
    pub sign_in: SandboxButton,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UnknownRow {
    pub name: String,
    pub provider: String,
    pub recover: SandboxButton,
    /// Asks first.
    pub delete: SandboxButton,
}

#[derive(Clone, Debug, PartialEq)]
pub struct YoursRow {
    pub device: ByteKey,
    pub title: String,
    pub detail: String,
    pub yes: SandboxButton,
    pub no: SandboxButton,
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
    /// To be given to a page that asks for it.
    pub code: Option<String>,
    /// How much of a server they may have.
    pub amounts: Vec<Amount>,
    /// To be run on a server, and what is said over it.
    pub command: Option<String>,
    pub command_words: Option<String>,
    /// Files shown whole: each one's path, and what is in it.
    pub files: Vec<(String, String)>,
    /// Said over the ticks.
    pub ticks_title: Option<String>,
    pub ticks: Vec<FileTick>,
    pub adds: Option<AddsFile>,
    pub text: Option<SheetText>,
    pub field: Option<SheetField>,
    /// What is on its way.
    pub working: Option<String>,
    pub problem: Option<String>,
    /// The first is what the sheet is for.
    pub buttons: Vec<SandboxButton>,
    /// The first loses something for good.
    pub loses: bool,
    /// Another thing to do with what the sheet is about, apart from those.
    pub aside: Option<SandboxButton>,
    pub put_away: SandboxButton,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetField {
    pub label: String,
    pub given: Given,
    /// It is a key or a password: nobody else is to see it.
    pub secret: bool,
    /// Said under it.
    pub note: Option<String>,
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
    /// What stopped working and only the person can mend, said once; and
    /// whether another device may use their secrets.
    pub notices: Vec<SandboxNotice>,
}

impl Sandboxes {
    /// What there is to connect for somebody starting an agent.
    pub(crate) fn offers(&self, profile: &ProfileId, known: Known<'_>) -> Vec<ProviderOffer> {
        let accounts = [ProviderKind::Boat, ProviderKind::Sprites, ProviderKind::E2b];
        let has = |kind: ProviderKind| {
            let mut providers = known.said.providers.iter();
            providers.any(|at| at.kind() == kind.wire())
        };
        let accounts = accounts.into_iter().filter(|kind| !has(*kind));
        let offers = accounts.map(|kind| ProviderOffer {
            kind,
            server: None,
            name: kind.name().to_owned(),
            about: kind.about().to_owned(),
            connect: Some(self.button(profile, "Connect", SandboxesAct::Connect(kind))),
            choose: Some(format!("Connect {}…", kind.name())),
            failed: false,
        });
        let servers = self.servers(profile, known).into_iter();
        // What costs nothing more comes first.
        let servers = servers.filter(|it| it.choose.is_some());
        servers.chain(offers).collect()
    }

    pub fn page(&self, profile: &ProfileId, told: &Told) -> SandboxesPage {
        let mut page = SandboxesPage {
            profile: ByteKey(profile.clone()),
            loading: true,
            about: None,
            providers: Vec::new(),
            offers: Vec::new(),
            repositories: Vec::new(),
            sign_ins: Vec::new(),
            personal: PersonalRow {
                title: words::PERSONAL.to_owned(),
                line: String::new(),
                edit: self.button(profile, "Edit", SandboxesAct::OpenPersonal),
            },
            personal_page: None,
            reads_everything: words::READS_EVERYTHING.to_owned(),
            yours: Vec::new(),
            unknown: Vec::new(),
            unknown_title: None,
        };
        let Some(known) = Known::of(profile, told) else {
            return page;
        };
        let said = known.said;
        page.loading = false;
        page.about = said.providers.is_empty().then(|| {
            "A sandbox is a machine of its own for one piece of work. Its agent goes on with \
             your devices off."
                .to_owned()
        });
        page.providers = (said.providers.iter())
            .map(|at| self.provider(profile, known, at))
            .collect();
        let (failed, offers): (Vec<_>, _) =
            (self.offers(profile, known).into_iter()).partition(|it| it.failed);
        page.providers
            .extend(failed.into_iter().map(|it| ProviderRow {
                provider: it.server.unwrap_or_default(),
                kind: Some(it.kind),
                name: it.name,
                account: it.about,
                at_work: false,
                failed: true,
                notice: None,
                button: it.connect,
                menu: Vec::new(),
                note: None,
            }));
        page.offers = offers;
        let cannot = self.servers(profile, known).into_iter();
        page.offers.extend(cannot.filter(|it| it.choose.is_none()));
        page.repositories = (said.repositories.iter())
            .map(|at| self.repository(profile, known, at))
            .collect();
        page.sign_ins = words::programs()
            .map(|program| self.sign_in(profile, known, program))
            .collect();
        page.personal = self.personal_row(profile, known);
        page.personal_page = self.personal_page(profile, known);
        page.yours = self.yours(profile, known);
        page.unknown = (said.unknown_machines.iter())
            .map(|machine| {
                let provider = || ByteKey(machine.provider_id.clone());
                let name = || machine.name.clone();
                let recover = SandboxesAct::Recover {
                    provider: provider(),
                    name: name(),
                };
                let delete = SandboxesAct::DeleteMachine {
                    provider: provider(),
                    name: name(),
                };
                UnknownRow {
                    name: name(),
                    provider: known.provider_name(&machine.provider_id),
                    recover: self.button(profile, "Recover", recover),
                    delete: self.button(profile, "Delete", delete),
                }
            })
            .collect();
        page.unknown_title =
            (!page.unknown.is_empty()).then(|| words::from_another_setup(page.unknown.len()));
        page
    }

    fn provider(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
        at: &wire::SandboxProviderStatus,
    ) -> ProviderRow {
        let id = || ByteKey(at.provider_id.clone());
        let mut it = ProviderRow {
            provider: id(),
            kind: ProviderKind::of(at.kind()),
            name: known.provider_name(&at.provider_id),
            account: at.label.clone(),
            at_work: false,
            failed: false,
            notice: known.provider_notice(profile, &at.provider_id, self),
            button: None,
            menu: Vec::new(),
            note: None,
        };
        match it.kind {
            Some(ProviderKind::Server) => self.server_row(profile, known, &mut it),
            _ => {
                let disconnect = self.button(profile, "Disconnect", SandboxesAct::Disconnect(id()));
                it.button = Some(disconnect);
            }
        }
        it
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
        let line = match at.copy_standing() {
            _ if !at.not_set_up.is_empty() => at.not_set_up.clone(),
            _ if !at.copies.is_empty() => words::STARTS_READY.to_owned(),
            SetUpStanding::Working => words::GETTING_READY.to_owned(),
            SetUpStanding::Lost if script.is_some() => words::NONE_KEPT.to_owned(),
            _ if script.is_some() => words::SETS_ITSELF_UP.to_owned(),
            _ if at.sets_up_first => "Set up with its first sandbox".to_owned(),
            _ => "Isn’t set up".to_owned(),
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
        let view = script.map(|_| {
            let view = SandboxesAct::ViewScript(address());
            self.button(profile, "View Script", view)
        });
        let its = by.and_then(|chat| open("Open Its Chat", chat));
        let why = at.not_set_up_chat.as_ref();
        let why = why.and_then(|chat| open("Open Chat", chat));
        let find = SandboxesAct::FindFiles(address());
        let share = self.button(profile, "Share Files", find);
        // They are read from the checkout of the device in hand, and a phone
        // has none.
        let here = known.fleet.and_then(|fleet| fleet.here());
        let checks_out = !here.is_some_and(|host| host.platform().is_phone());
        let providers = known.said.providers.iter();
        let sizes: BTreeSet<MachineSize> = (providers.clone().flat_map(|at| &at.sizes))
            .map(MachineSize::from)
            .collect();
        let default = || providers.clone().find_map(|at| at.default_size.as_ref());
        let chosen = at.size.as_ref().or_else(default).map(MachineSize::from);
        let all = known.said.sandboxes.iter();
        let sandboxes = || all.clone().filter(|one| one.repository == at.address);
        let awake = sandboxes().filter(|one| super::once::is_awake(one)).count();
        let asleep = sandboxes().filter(|one| one.power() == SandboxPower::Asleep);
        let asleep = asleep.count();
        RepositoryRow {
            count: words::counted_awake(awake, asleep)
                .filter(|_| changed.is_none() && at.not_set_up.is_empty()),
            changed,
            trouble: (!at.not_set_up.is_empty()).then(|| words::NOT_SET_UP.to_owned()),
            why,
            name: words::repository(&at.address).to_owned(),
            mark: crate::Repository::of(Some(&at.address), ""),
            line,
            buttons: (view.into_iter().chain(its))
                .chain(checks_out.then_some(share))
                .collect(),
            sizes: (sizes.into_iter())
                .map(|size| {
                    let set = SandboxesAct::SetSize {
                        repository: address(),
                        size,
                    };
                    SizeChoice {
                        name: words::size(&size.into()),
                        chosen: chosen == Some(size),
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
        SignInRow {
            program: program.to_owned(),
            agent: program != words::GITHUB,
            name: words::program(program).to_owned(),
            line: match (at, renewed_by) {
                (None, _) => "Not signed in".to_owned(),
                (Some(_), _) if !works => "Signed out".to_owned(),
                (Some(_), Some(device)) => format!("Signed in, renewed by {device}"),
                (Some(_), None) => "Signed in".to_owned(),
            },
            works,
            stopped: at.is_some() && !works,
            sign_in: self.button(
                profile,
                if works { "Sign In Again" } else { "Sign In" },
                SandboxesAct::SignIn(program.to_owned()),
            ),
        }
    }

    fn yours(&self, profile: &ProfileId, known: Known<'_>) -> Vec<YoursRow> {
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
                YoursRow {
                    title: format!("Is {} yours?", fleet.device_name(host)),
                    detail: "Your own devices hold your sandboxes’ sign-ins, keys and shared \
                             files, so each can start and wake them."
                        .to_owned(),
                    yes: self.button(profile, "It’s Mine", answer(true)),
                    no: self.button(profile, "It’s Someone Else’s", answer(false)),
                    device,
                }
            })
            .collect()
    }

    pub fn around(&self, profile: &ProfileId, told: &Told) -> SandboxesAround {
        let known = Known::of(profile, told);
        let mut notices = Vec::new();
        if let Some((title, why)) = self.troubles.front() {
            notices.push(SandboxNotice {
                title: title.clone(),
                detail: Some(why.clone()),
                waits: false,
                starts_from_ms: None,
                buttons: vec![self.button(profile, "OK", SandboxesAct::PutAwayTrouble)],
            });
        }
        if let Some(known) = known {
            let stopped = known.said.sign_ins.iter().filter(|at| !at.works);
            notices.extend(stopped.map(|at| SandboxNotice {
                title: words::signed_out(&at.program),
                detail: None,
                waits: false,
                starts_from_ms: None,
                buttons: vec![self.button(
                    profile,
                    "Sign In",
                    SandboxesAct::SignIn(at.program.clone()),
                )],
            }));
            let ended = known.said.providers.iter();
            let ended = ended.filter(|at| at.trouble() == SandboxTrouble::SignIn);
            notices.extend(
                ended.filter_map(|at| known.provider_notice(profile, &at.provider_id, self)),
            );
            // It matters once something would be shared.
            let shares = !known.said.providers.is_empty() || !known.said.sign_ins.is_empty();
            let asks = self.yours(profile, known).into_iter().filter(|_| shares);
            notices.extend(asks.map(|row| SandboxNotice {
                title: row.title,
                detail: Some(row.detail),
                waits: false,
                starts_from_ms: None,
                buttons: vec![row.yes, row.no],
            }));
        }
        SandboxesAround {
            offered: known.is_some(),
            sheet: self.sheet(profile, known),
            notices,
        }
    }

    pub(super) fn sheet(
        &self,
        profile: &ProfileId,
        known: Option<Known<'_>>,
    ) -> Option<SandboxSheet> {
        let button = |label: &str, act| self.button(profile, label, act);
        let mut sheet = SandboxSheet {
            title: String::new(),
            words: Vec::new(),
            code: None,
            amounts: Vec::new(),
            command: None,
            command_words: None,
            files: Vec::new(),
            ticks_title: None,
            ticks: Vec::new(),
            adds: None,
            text: None,
            field: None,
            working: None,
            problem: None,
            buttons: Vec::new(),
            loses: false,
            aside: None,
            put_away: button("Cancel", SandboxesAct::PutAwaySheet),
        };
        let provider = |id: &[u8]| {
            let name = known.map(|known| known.provider_name(id));
            name.unwrap_or_default()
        };
        match self.sheet.as_ref()? {
            Sheet::Connect(it) => {
                let off = |why, label: &str| SandboxButton {
                    label: label.to_owned(),
                    act: Offer::Disabled(why),
                };
                sheet.title = format!("Connect {}", it.to.name());
                if it.page.is_some() {
                    sheet.words.push(it.to.make_a_key().to_owned());
                }
                sheet.words.push(words::KEY_IS_SHARED.to_owned());
                sheet.words.extend(it.to.beware().map(str::to_owned));
                sheet.field = it.waits().then(|| SheetField {
                    label: match it.to {
                        ProviderKind::Sprites => "Token".to_owned(),
                        _ => "API key".to_owned(),
                    },
                    given: it.key.given(),
                    secret: true,
                    note: None,
                });
                if it.waits() {
                    let connect = match it.key.words().text.trim().is_empty() {
                        true => off(Why::NothingWritten, "Connect"),
                        false => button("Connect", SandboxesAct::SendKey),
                    };
                    let open = button("Open the Page Again", SandboxesAct::OpenKeyPage);
                    sheet.buttons.extend([connect, open]);
                }
                match &it.stage {
                    Stage::Opening => sheet.working = Some("Opening the page…".to_owned()),
                    Stage::Checking => sheet.working = Some("Connecting…".to_owned()),
                    Stage::Waiting => {}
                    Stage::Refused(said) => {
                        sheet.problem = Some(words::key_refused(said));
                    }
                    Stage::Failed(words) => {
                        sheet.problem = Some(words.clone());
                        let again = SandboxesAct::Connect(it.to);
                        sheet.buttons.push(button("Try Again", again));
                    }
                }
            }
            Sheet::SignIn(it) => {
                let name = words::program(&it.program);
                sheet.title = format!("Sign In to {name} for Sandboxes");
                let own = "This is a sign-in of its own, so the one on your devices stays as it is. \
                     Every sandbox gets it.";
                sheet.words.push(own.to_owned());
                match (&it.failed, &it.page) {
                    (Some(words), _) => {
                        sheet.problem = Some(words.clone());
                        let again = SandboxesAct::SignIn(it.program.clone());
                        sheet.buttons.push(button("Try Again", again));
                    }
                    (None, None) => sheet.working = Some("Starting the sign-in…".to_owned()),
                    (None, Some(page)) => {
                        let open = format!("Open {name}’s Page");
                        let open = button(&open, SandboxesAct::OpenSignInPage);
                        if !page.code.is_empty() {
                            sheet.words.push(format!("Give {name}’s page this code."));
                            sheet.code = Some(page.code.clone());
                            sheet
                                .buttons
                                .push(button("Copy Code", SandboxesAct::CopyCode));
                        }
                        if page.wants_answer {
                            let paste = "When its page shows a code, paste it here.";
                            sheet.words.push(paste.to_owned());
                            sheet.field = Some(SheetField {
                                label: "Code".to_owned(),
                                given: it.answer.given(),
                                secret: false,
                                note: None,
                            });
                        }
                        let answered = !it.answer.words().text.trim().is_empty();
                        if it.checking {
                            sheet.working = Some("Checking the code…".to_owned());
                        } else if answered && page.wants_answer {
                            let send = button("Sign In", SandboxesAct::SendAnswer);
                            sheet.buttons.insert(0, send);
                        } else {
                            sheet.working = Some(format!("Waiting for {name}…"));
                        }
                        // What is there to do first is what is drawn loudest.
                        match answered {
                            true => sheet.buttons.push(open),
                            false => sheet.buttons.insert(0, open),
                        }
                        sheet.problem = Some(page.said.clone()).filter(|said| !said.is_empty());
                    }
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
                        true => SandboxButton {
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
                let stay = match known.map_or(0, |known| known.count_on(id)) {
                    0 => "None of your sandboxes are there.".to_owned(),
                    1 => "The sandbox there stays, and can’t be used until you connect again."
                        .to_owned(),
                    count => format!(
                        "The {count} sandboxes there stay, and can’t be used until you connect \
                         again."
                    ),
                };
                sheet.words.push(stay);
                let disconnect = button("Disconnect", SandboxesAct::Confirm);
                sheet.buttons.push(disconnect);
            }
            Sheet::DeleteMachine { provider: id, name } => {
                sheet.title = format!("Delete {name}?");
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
                    None => SandboxButton {
                        label: "Import".to_owned(),
                        act: Offer::Disabled(Why::NotFilledIn),
                    },
                    Some(_) => button("Import", SandboxesAct::ImportPersonal),
                });
            }
            Sheet::Server(it) => {
                let host = known?.fleet?.host(&it.host)?;
                self.server_sheet(profile, it, host, &mut sheet)?;
            }
            Sheet::TurnOff(id) => {
                sheet.title = format!("Turn Off Sandboxes on {}?", provider(id));
                sheet.words.push(match known.map_or(0, |known| known.count_on(id)) {
                    0 => "It has none now.".to_owned(),
                    1 => "This deletes its sandbox and the sandbox’s chats, with any work that \
                          isn’t pushed."
                        .to_owned(),
                    count => format!(
                        "This deletes its {count} sandboxes and their chats, with any work that \
                         isn’t pushed."
                    ),
                });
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
