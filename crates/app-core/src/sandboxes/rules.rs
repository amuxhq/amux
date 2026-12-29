use wire::{SandboxPower, SandboxTrouble, SubscribeSandboxesResponse as Said};

use super::connect::Connecting;
use super::device::{Choosing, Done};
use super::files::{RepositoryFiles, Turned};
use super::personal::{Importing, Personal};
use super::repository::Deleting;
use super::signing::{For, Signing};
use super::text::Writing;
use super::{
    Doing, Known, Over, ProviderKind, Sandboxes, SandboxesAct, Sent, Sheet, Trying, words,
};
use crate::accounts::Standing;
use crate::body::News;
use crate::kit::{ChatId, Cx, Effect, Follow, Outcome, ProfileId, Told};

/// Whether the person may be sent there from what is shown here.
fn may_go(url: &str, known: Known<'_>) -> bool {
    let mut status = wire::clouds::CLOUDS.iter().map(|cloud| cloud.status_page);
    let mut billing = known
        .companies()
        .map(|at| known.billing(&at.sandbox_provider_id));
    status.any(|one| one == url) || billing.any(|one| one == Some(url))
}

/// How the account stands, where it doesn't have what sandboxes in the cloud
/// need; none too while that isn't known.
pub(super) fn lacks_pro<'a>(profile: &ProfileId, told: &'a Told) -> Option<&'a wire::Profile> {
    let account = crate::accounts::profile(profile, told)?;
    matches!(
        Standing::of(account),
        Standing::NoAccount | Standing::SignedOut | Standing::Free
    )
    .then_some(account)
}

impl Sandboxes {
    pub fn act(&mut self, profile: &ProfileId, act: SandboxesAct, cx: &mut Cx<'_>) -> Option<News> {
        // One thing is asked for once.
        if self.busy(&act) {
            return None;
        }
        match act {
            SandboxesAct::Open => return Some(News::OpenSandboxes),
            SandboxesAct::AddProvider => self.sheet = Some(Sheet::Where),
            SandboxesAct::Connect(kind) => self.connect(profile, kind, cx),
            SandboxesAct::OpenKeyPage => self.connecting(|it| it.open_page(cx)),
            SandboxesAct::KeyTyped(edit) => match &mut self.sheet {
                Some(Sheet::Device(it)) => it.typed(edit),
                _ => self.connecting(|it| it.typed(edit)),
            },
            SandboxesAct::SendKey => self.connecting(|it| it.send(cx)),
            SandboxesAct::Copied(text) => self.connecting(|it| it.copied(&text, cx)),
            SandboxesAct::Disconnect(id) => self.sheet = Some(Sheet::Disconnect(id.0)),
            SandboxesAct::SignIn(program) => {
                self.begin_sign_in(profile, program, For::Sandboxes, cx);
            }
            SandboxesAct::ShareKey(program) => {
                self.begin_sign_in(profile, program, For::SandboxesWithKey, cx);
            }
            SandboxesAct::SignInOn { device, program } => {
                self.begin_sign_in(profile, program, For::Device(device.0), cx);
            }
            SandboxesAct::OpenSignInPage => self.signing(|it| it.open_page(cx)),
            SandboxesAct::AnswerTyped(edit) => self.signing(|it| it.typed(edit)),
            SandboxesAct::SendAnswer => self.signing(|it| it.send(cx)),
            SandboxesAct::SetSize { repository, size } => {
                let set = wire::SetRepositorySizeRequest {
                    repository: repository.clone(),
                    size: Some(size.into()),
                };
                let sent = Sent::Size(cx.profile(profile).change(set));
                let name = words::repository(&repository);
                let not_done = format!("The size for {name} wasn’t changed.");
                self.goes(SandboxesAct::SetSize { repository, size }, not_done, sent);
            }
            SandboxesAct::ViewScript(repository) => {
                self.sheet = Some(Sheet::Script(repository));
            }
            SandboxesAct::BuildCleanCopy {
                repository,
                provider,
            } => {
                let build = wire::BuildCleanCopyRequest {
                    repository: repository.clone(),
                    sandbox_provider_id: provider.0.clone(),
                };
                let sent = Sent::CleanCopy(cx.profile(profile).change(build));
                let name = words::repository(&repository);
                let not_done = format!("No clean copy of {name} was built.");
                let act = SandboxesAct::BuildCleanCopy {
                    repository,
                    provider,
                };
                self.goes(act, not_done, sent);
            }
            SandboxesAct::ForgetSetUp(repository) => {
                self.sheet = Some(Sheet::ForgetSetUp(repository));
            }
            SandboxesAct::DeleteSandbox(id) => {
                self.sheet = Some(Sheet::Delete(Deleting::begin(vec![id.0], None)));
            }
            SandboxesAct::DeleteAllAt(provider) => {
                let known = Known::of(profile, cx.told())?;
                let all = Self::all_at(known, &provider.0);
                self.sheet = Some(Sheet::Delete(Deleting::begin(all, Some(provider.0))));
            }
            SandboxesAct::FindFiles(repository) => {
                self.sheet = Some(Sheet::Files(RepositoryFiles::find(
                    profile,
                    repository,
                    Turned::new(),
                    cx,
                )));
            }
            SandboxesAct::TurnFile { path, on } => {
                if let Some(Sheet::Files(files)) = &mut self.sheet {
                    files.turn(path, on);
                }
            }
            SandboxesAct::AddFiles(paths) => {
                if let Some(Sheet::Files(files)) = &mut self.sheet {
                    files.add(profile, paths, cx);
                }
            }
            SandboxesAct::FileTyped(edit) => {
                if let Some(Sheet::Files(files)) = &mut self.sheet {
                    files.typed(edit);
                }
            }
            SandboxesAct::AddTyped => {
                if let Some(Sheet::Files(files)) = &mut self.sheet {
                    files.add_typed(profile, cx);
                }
            }
            SandboxesAct::ShareFiles => {
                if let Some(Sheet::Files(files)) = &self.sheet {
                    let (repository, paths) = (files.repository.clone(), files.picked());
                    if !paths.is_empty() {
                        self.sheet = None;
                        self.share_files(profile, repository, paths, cx);
                    }
                }
            }
            SandboxesAct::EditText(of) => {
                let writing = Writing::begin(profile, of, cx);
                self.sheet = Some(Sheet::Text(Box::new(writing)));
            }
            SandboxesAct::TextTyped(edit) => {
                if let Some(Sheet::Text(it)) = &mut self.sheet {
                    it.typed(edit);
                }
            }
            SandboxesAct::SaveText => {
                if let Some(Sheet::Text(it)) = &mut self.sheet
                    && it.save(profile, cx)
                {
                    self.sheet = None;
                }
            }
            SandboxesAct::RemoveText(of) => self.sheet = Some(Sheet::RemoveText(of)),
            SandboxesAct::OpenPersonal => {
                self.personal.get_or_insert_default();
                self.over = Some(Over::Personal);
            }
            SandboxesAct::OpenRepository(address) => self.over = Some(Over::Repository(address)),
            SandboxesAct::Back => self.over = None,
            SandboxesAct::InstructionsTyped(edit) => {
                if let Some(personal) = &mut self.personal {
                    personal.instructions.typed(edit);
                }
            }
            SandboxesAct::SaveInstructions => {
                if let Some(personal) = &mut self.personal {
                    personal.instructions.save(profile, cx);
                }
            }
            SandboxesAct::UndoInstructions => {
                if let Some(personal) = &mut self.personal {
                    personal.instructions.undo();
                }
            }
            SandboxesAct::FindPersonal => {
                let importing = Importing::find(profile, cx);
                self.sheet = Some(Sheet::Import(Box::new(importing)));
            }
            SandboxesAct::PickText(text) => self.importing(|it| it.pick(text)),
            SandboxesAct::TurnSkill { name, on } => self.importing(|it| it.turn(name, on)),
            SandboxesAct::ImportPersonal => self.importing(|it| it.send(profile, cx)),
            SandboxesAct::OpenChat(sandbox) => {
                let known = Known::of(profile, cx.told())?;
                return known.chat_of(&sandbox.0).map(|agent| {
                    News::OpenChat(ChatId {
                        profile: profile.clone(),
                        agent,
                    })
                });
            }
            SandboxesAct::UseBigger(sandbox) => {
                let bigger = wire::UseBiggerMachineRequest {
                    sandbox_id: sandbox.0.clone(),
                };
                let sent = Sent::Bigger(cx.profile(profile).change(bigger));
                let not_done = "The sandbox is as large as it was.".to_owned();
                self.goes(SandboxesAct::UseBigger(sandbox), not_done, sent);
            }
            SandboxesAct::TryAgain(sandbox) => {
                let want = wire::WantAwakeRequest {
                    sandbox_id: sandbox.0.clone(),
                };
                let wanted = cx.profile(profile).listen(want);
                self.trying.retain(|one| one.sandbox != sandbox.0);
                self.trying.push(Trying {
                    sandbox: sandbox.0,
                    wanted,
                    answered: false,
                });
            }
            SandboxesAct::NotNow(sandbox) => {
                let known = Known::of(profile, cx.told())?;
                let trouble = known.sandbox(&sandbox.0)?.trouble;
                self.not_now.insert((sandbox.0, trouble));
            }
            SandboxesAct::AskAgent(sandbox) => {
                let known = Known::of(profile, cx.told())?;
                let held = known.sandbox(&sandbox.0)?;
                let text = match held.trouble() {
                    SandboxTrouble::SetUpFailed => {
                        words::fix_the_setup(words::repository(&held.repository))
                    }
                    SandboxTrouble::DiskNearlyFull => words::CLEAR_SPACE.to_owned(),
                    _ => return None,
                };
                let agent = known.chat_of(&sandbox.0)?;
                self.not_now.insert((sandbox.0, held.trouble));
                let chat = ChatId {
                    profile: profile.clone(),
                    agent,
                };
                return Some(News::WriteTo { chat, text });
            }
            SandboxesAct::RunInCloud(sandbox) => {
                match Known::of(profile, cx.told())?.cloud_that_works() {
                    Some(provider) => self.run_elsewhere(profile, sandbox.0, provider, cx),
                    None => {
                        self.moves = Some(sandbox.0);
                        self.sheet = Some(Sheet::Where);
                    }
                }
            }
            SandboxesAct::StartAnother(sandbox) => {
                let known = Known::of(profile, cx.told())?;
                let agent = known.chat_of(&sandbox.0)?;
                return Some(News::NewAgentLike(ChatId {
                    profile: profile.clone(),
                    agent,
                }));
            }
            SandboxesAct::SleepOne(provider) => {
                let known = Known::of(profile, cx.told())?;
                let sandbox_id = known.idle_longest(&provider.0)?.sandbox_id.clone();
                let sleep = wire::SleepNowRequest { sandbox_id };
                let sent = Sent::Sleep(cx.profile(profile).change(sleep));
                let not_done = "No sandbox was put to sleep.".to_owned();
                self.goes(SandboxesAct::SleepOne(provider), not_done, sent);
            }
            SandboxesAct::SetUpOnDevice(host) => {
                self.sheet = Some(Sheet::Device(Box::new(Choosing::of(host.0, false))));
            }
            SandboxesAct::ChangeOnDevice(host) => {
                self.sheet = Some(Sheet::Device(Box::new(Choosing::of(host.0, true))));
            }
            SandboxesAct::GiveMemory(gb) => self.sheet_of_device(|it| it.memory_gb = Some(gb)),
            SandboxesAct::GiveDisk(gb) => self.sheet_of_device(|it| it.disk_gb = Some(gb)),
            SandboxesAct::SendOnDevice => {
                if let Some(Sheet::Device(it)) = &mut self.sheet {
                    it.send(profile, cx);
                }
            }
            SandboxesAct::TurnOffOnDevice(host) => self.sheet = Some(Sheet::TurnOff(host.0)),
            SandboxesAct::CopyCommand => {
                let command = self.sheet(profile, cx.told())?.command?;
                cx.effect(Effect::Copy(command));
                if let Some(Sheet::Device(it)) = &mut self.sheet {
                    it.copied = true;
                    let device = wire::ByteKey(it.host.clone());
                    // Whoever has an administrator set it up for them says so.
                    let yours = SandboxesAct::Yours {
                        device,
                        yours: true,
                    };
                    return self.act(profile, yours, cx);
                }
            }
            SandboxesAct::Recover { provider, name } => {
                let recover = wire::RecoverUnknownMachineRequest {
                    sandbox_provider_id: provider.0.clone(),
                    name: name.clone(),
                };
                let sent = Sent::Recover(cx.profile(profile).change(recover));
                let not_done = format!("{name} wasn’t recovered.");
                self.goes(SandboxesAct::Recover { provider, name }, not_done, sent);
            }
            SandboxesAct::DeleteUnknownMachine { provider, name } => {
                let provider = provider.0;
                self.sheet = Some(Sheet::DeleteUnknownMachine { provider, name });
            }
            SandboxesAct::Yours { device, yours } => {
                let here = cx.told().fleet_so_far(profile)?.here();
                if here.is_some_and(|here| here.host_id() == device.0) {
                    return None;
                }
                let set = wire::SetDeviceYoursRequest {
                    host_id: device.0.clone(),
                    yours,
                };
                let sent = Sent::Yours(cx.profile(profile).change(set));
                let not_done = "Your answer wasn’t kept.".to_owned();
                self.goes(SandboxesAct::Yours { device, yours }, not_done, sent);
            }
            SandboxesAct::GoTo(url) => {
                if Known::of(profile, cx.told()).is_some_and(|known| may_go(&url, known)) {
                    cx.effect(Effect::OpenUrl(url));
                }
            }
            SandboxesAct::Confirm => self.confirm(profile, cx),
            SandboxesAct::PutAwaySheet => self.sheet = None,
            SandboxesAct::PutAwayTrouble => drop(self.troubles.pop_front()),
        }
        None
    }

    fn run_elsewhere(
        &mut self,
        profile: &ProfileId,
        sandbox_id: Vec<u8>,
        sandbox_provider_id: Vec<u8>,
        cx: &mut Cx<'_>,
    ) {
        let act = SandboxesAct::RunInCloud(wire::ByteKey(sandbox_id.clone()));
        let run = wire::RunElsewhereRequest {
            sandbox_id,
            sandbox_provider_id,
        };
        let sent = Sent::Elsewhere(cx.profile(profile).change(run));
        self.goes(act, "The sandbox still waits where it is.".to_owned(), sent);
    }

    fn connecting(&mut self, act: impl FnOnce(&mut Connecting)) {
        if let Some(Sheet::Connect(connecting)) = &mut self.sheet {
            act(connecting);
        }
    }

    fn sheet_of_device(&mut self, act: impl FnOnce(&mut Choosing)) {
        if let Some(Sheet::Device(it)) = &mut self.sheet
            && it.waits()
        {
            act(it);
        }
    }

    fn begin_sign_in(&mut self, profile: &ProfileId, program: String, to: For, cx: &mut Cx<'_>) {
        if let Some(signing) = Signing::begin(profile, program, to, cx) {
            self.sheet = Some(Sheet::SignIn(Box::new(signing)));
        }
    }

    fn signing(&mut self, act: impl FnOnce(&mut Signing)) {
        if let Some(Sheet::SignIn(signing)) = &mut self.sheet {
            act(signing);
        }
    }

    fn importing(&mut self, act: impl FnOnce(&mut Importing)) {
        if let Some(Sheet::Import(it)) = &mut self.sheet {
            act(it);
        }
    }

    fn connect(&mut self, profile: &ProfileId, to: ProviderKind, cx: &mut Cx<'_>) {
        // Nothing there would be reached without it, which is said before they
        // make an account or a key.
        self.sheet = Some(match lacks_pro(profile, cx.told()) {
            Some(_) => Sheet::Pro(to),
            None => Sheet::Connect(Box::new(Connecting::begin(profile, to, cx))),
        });
    }

    pub(super) fn goes(&mut self, act: SandboxesAct, not_done: String, sent: Sent) {
        self.doing.push(Doing {
            act,
            not_done,
            done: None,
            sent,
        });
    }

    /// Keeps these files of this device's checkout for the repository's
    /// sandboxes.
    pub(crate) fn share_files(
        &mut self,
        profile: &ProfileId,
        repository: String,
        paths: Vec<String>,
        cx: &mut Cx<'_>,
    ) {
        let count = paths.len();
        let share = wire::ShareFilesRequest {
            repository: repository.clone(),
            paths,
        };
        let sent = Sent::ShareFiles(cx.profile(profile).change(share));
        let name = words::repository(&repository);
        self.doing.push(Doing {
            act: SandboxesAct::ShareFiles,
            not_done: format!("The files of {name} weren’t shared."),
            done: Some(words::shared(count, name)),
            sent,
        });
    }

    fn confirm(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        match self.sheet.take() {
            Some(Sheet::Disconnect(id)) => {
                let known = Known::of(profile, cx.told());
                let name = known.map(|known| known.provider_name(&id));
                let disconnect = wire::DisconnectSandboxProviderRequest {
                    sandbox_provider_id: id.clone(),
                };
                let sent: Outcome<_> = cx.profile(profile).change(disconnect);
                let not_done = format!("{} is still connected.", name.unwrap_or_default());
                let act = SandboxesAct::Disconnect(wire::ByteKey(id));
                self.goes(act, not_done, Sent::Disconnect(sent));
            }
            Some(Sheet::Delete(it)) => self.delete(profile, it, cx),
            Some(Sheet::ForgetSetUp(repository)) => {
                let forget = wire::ForgetSetUpRequest {
                    repository: repository.clone(),
                };
                let sent = Sent::ForgetSetUp(cx.profile(profile).change(forget));
                let name = words::repository(&repository);
                let not_done = format!("How {name} is set up wasn’t forgotten.");
                self.goes(SandboxesAct::ForgetSetUp(repository), not_done, sent);
            }
            Some(Sheet::DeleteUnknownMachine { provider, name }) => {
                let delete = wire::DeleteUnknownMachineRequest {
                    sandbox_provider_id: provider.clone(),
                    name: name.clone(),
                };
                let sent = Sent::DeleteUnknownMachine(cx.profile(profile).change(delete));
                let not_done = format!("{name} wasn’t deleted.");
                let provider = wire::ByteKey(provider);
                self.goes(
                    SandboxesAct::DeleteUnknownMachine { provider, name },
                    not_done,
                    sent,
                );
            }
            Some(Sheet::TurnOff(host)) => {
                let known = Known::of(profile, cx.told());
                let name = known.map(|known| known.computer(&host, false));
                let off = wire::TurnOffSandboxesRequest {};
                let sent = Sent::TurnOff(cx.host(profile, &host).change(off));
                let not_done = format!(
                    "Sandboxes on {} weren’t turned off.",
                    name.unwrap_or_default()
                );
                let act = SandboxesAct::TurnOffOnDevice(wire::ByteKey(host));
                self.goes(act, not_done, sent);
            }
            Some(Sheet::RemoveText(of)) => {
                let sent = Sent::RemoveText(cx.profile(profile).change(of.forget()));
                let not_done = format!("{} wasn’t removed.", of.called());
                self.goes(SandboxesAct::RemoveText(of), not_done, sent);
            }
            // Nothing else is a question.
            other => self.sheet = other,
        }
    }

    /// `current` is whether this is the profile in front, `shown` whether the
    /// page is, and `takes_copied` whether this app can see what was copied.
    pub fn settle(
        &mut self,
        profile: &ProfileId,
        current: bool,
        shown: bool,
        takes_copied: bool,
        cx: &mut Cx<'_>,
    ) -> Vec<News> {
        self.takes_copied = takes_copied;
        if current {
            cx.follow(Follow::Sandboxes(profile.clone()));
        } else {
            self.sheet = None;
        }
        let known = Known::of(profile, cx.told());
        let is_gone =
            |address: &str| known.is_some_and(|known| known.repository(address).is_none());
        self.over.take_if(|over| match over {
            _ if !shown => true,
            Over::Personal => false,
            Over::Repository(address) => is_gone(address),
        });
        if matches!(self.over, Some(Over::Repository(_))) {
            // It says how long each has been asleep.
            cx.wake(cx.now + 60_000);
        }
        let changed = |personal: &Personal| personal.instructions.is_changed();
        if !self.is_on_personal() && !self.personal.as_ref().is_some_and(changed) {
            self.personal = None;
        }
        if let Some(personal) = &mut self.personal {
            personal.settle(profile, cx);
        }
        let mut news = Vec::new();
        self.hear(&mut news, cx);
        self.try_again(cx);
        if let Some(Sheet::Pro(to)) = &self.sheet
            && lacks_pro(profile, cx.told()).is_none()
        {
            self.connect(profile, *to, cx);
        }
        match &mut self.sheet {
            Some(Sheet::Connect(connecting)) => {
                if let Some(provider) = connecting.settle(profile, cx) {
                    self.sheet = None;
                    match self.moves.take() {
                        Some(sandbox) => self.run_elsewhere(profile, sandbox, provider, cx),
                        None => news.push(News::SandboxesConnected {
                            profile: profile.clone(),
                            provider,
                        }),
                    }
                }
            }
            Some(Sheet::SignIn(signing)) => {
                if signing.settle(profile, cx) {
                    news.push(News::SignedIn {
                        profile: profile.clone(),
                        device: signing.device().map(<[u8]>::to_vec),
                        program: signing.program.clone(),
                    });
                    self.sheet = None;
                }
            }
            Some(Sheet::Files(files)) => files.settle(cx),
            Some(Sheet::Delete(it)) => it.settle(profile, cx),
            Some(Sheet::Text(it)) => {
                if it.settle(cx) {
                    self.sheet = None;
                }
            }
            Some(Sheet::Import(it)) => {
                if it.settle(cx) {
                    self.sheet = None;
                }
            }
            Some(Sheet::Device(it)) => {
                let host = it.host.clone();
                match it.settle(profile, cx) {
                    None => {}
                    Some(Done::Begun) => {
                        let yours = SandboxesAct::Yours {
                            device: wire::ByteKey(host),
                            yours: true,
                        };
                        news.extend(self.act(profile, yours, cx));
                    }
                    Some(Done::SetUp) => {
                        self.sheet = None;
                        news.push(News::SandboxesConnected {
                            profile: profile.clone(),
                            provider: host,
                        });
                    }
                    Some(Done::PutAway) => self.sheet = None,
                }
            }
            _ => {}
        }
        if self.sheet.is_none() {
            self.moves = None;
        }
        if let Some(known) = Known::of(profile, cx.told()) {
            self.level(known.said);
        }
        news
    }

    /// Whether a page is over the one about sandboxes.
    pub fn is_over(&self) -> bool {
        self.over.is_some()
    }

    pub(super) fn is_on_personal(&self) -> bool {
        matches!(self.over, Some(Over::Personal))
    }

    /// What was put aside is so for as long as it is wrong, and no longer.
    fn level(&mut self, said: &Said) {
        self.not_now.retain(|(sandbox, trouble)| {
            let mut sandboxes = said.sandboxes.iter();
            *trouble != SandboxTrouble::Unspecified as i32
                && sandboxes.any(|one| one.sandbox_id == *sandbox && one.trouble == *trouble)
        });
    }

    /// Holds what is tried again until it is up, or its person has to do
    /// something first.
    fn try_again(&mut self, cx: &mut Cx<'_>) {
        self.trying.retain_mut(|one| {
            while let Some(now) = cx.next(&mut one.wanted) {
                if now.power() == SandboxPower::Awake || words::is_hopeless(now.trouble()) {
                    return false;
                }
                one.answered = now.trouble() != SandboxTrouble::Unspecified;
            }
            cx.ended(&one.wanted).is_none()
        });
    }

    fn hear(&mut self, news: &mut Vec<News>, cx: &mut Cx<'_>) {
        let mut at = 0;
        while at < self.doing.len() {
            let Some(came) = self.doing[at].sent.heard(cx) else {
                at += 1;
                continue;
            };
            let Doing { not_done, done, .. } = self.doing.remove(at);
            match came {
                Ok(()) => news.extend(done.map(News::FilesShared)),
                Err(why) => self.troubles.push_back((not_done, why.to_string())),
            }
        }
    }
}
