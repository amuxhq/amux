//! What a chat in a sandbox says that no other does: why its agent is not
//! at work, and that it is starting when that takes long. Nothing is said of
//! it sleeping or waking.

use std::collections::BTreeMap;

use ui_state::{FleetState, Stopped};
use wire::{ByteKey, SandboxPower, SandboxStatus, SandboxStep, SandboxTrouble};

use super::{Known, ProviderKind, SandboxWait, Sandboxes, SandboxesAct, SharedText, words};
use crate::accounts::AccountsAct;
use crate::kit::{ChatId, Cx, Listening, Ms, ProfileId, SessionFollow, Told};
use crate::{Act, ActivityNotice, Button, Notice, Offer};

/// How long after a letter its sandbox is still wanted awake.
const TYPING_MS: Ms = 2 * 60 * 1000;
/// How long a message waits before its chat says why.
const SLOW_MS: Ms = 10 * 1000;
/// How long one is starting before that is said to take long.
const LONG_MS: Ms = 60 * 1000;
/// How long until a sandbox is wanted again, once the daemon that was asked
/// has gone: while it is only typed to, and while a message waits.
const AGAIN_MS: Ms = 30 * 1000;
const SOON_MS: Ms = 1000;

/// One chat's sandbox: kept awake while the person writes to it or uses
/// what is in it, so that what they do next is quick, and while a message
/// waits for it.
#[derive(Debug, Default)]
pub(crate) struct Waking {
    typed: Option<Ms>,
    wanted: Option<Listening<wire::WantAwakeResponse>>,
    /// How it stands, as the daemon said since it is wanted.
    said: Option<wire::WantAwakeResponse>,
    /// The daemon knows of no such sandbox.
    unknown: bool,
    /// When it last ended by itself.
    ended: Option<Ms>,
    held: Held,
    /// The same for a terminal, files, changes or a page on screen.
    tools: Held,
    /// One of those was asked for, and the sandbox has not been up since.
    asked: bool,
}

/// Whether the chat's agent is in a sandbox.
pub(crate) fn in_sandbox(chat: &ChatId, told: &Told) -> bool {
    let host = told
        .fleet_so_far(&chat.profile)
        .and_then(|fleet| fleet.host(&chat.agent.host));
    match host {
        Some(host) => host.is_sandbox(),
        // One just asked for is listed among them first.
        None => Known::of(&chat.profile, told)
            .is_some_and(|known| known.sandbox(&chat.agent.host).is_some()),
    }
}

/// The computer the chat's sandbox is on, by its name, while that is offline:
/// nothing is sent there, as to any other agent's.
pub(crate) fn offline(chat: &ChatId, told: &Told) -> Option<String> {
    let known = Known::of(&chat.profile, told)?;
    let sandbox = known.sandbox(&chat.agent.host)?;
    (known.is_offline(&sandbox.sandbox_provider_id) && sandbox.power() != SandboxPower::Awake)
        .then(|| known.provider_name(&sandbox.sandbox_provider_id))
}

impl Waking {
    pub(crate) fn held(&self) -> &Held {
        &self.held
    }

    pub(crate) fn tools(&self) -> &Held {
        &self.tools
    }

    pub(crate) fn typed(&mut self, now: Ms) {
        self.typed = Some(now);
    }

    /// `uses` is whether something that is in the sandbox is on screen: a
    /// terminal, its files, its changes or a page it serves. Says whether what
    /// was refused of those is to be asked for again: the sandbox could not
    /// start then, and is up now.
    pub(crate) fn settle(&mut self, chat: &ChatId, uses: bool, cx: &mut Cx<'_>) -> bool {
        if !in_sandbox(chat, cx.told()) {
            *self = Self::default();
            return false;
        }
        let now = cx.now;
        let until = self.typed.map(|typed| typed + TYPING_MS);
        let typing = until.filter(|until| *until > now);
        if let Some(wanted) = &mut self.wanted {
            // What is wrong with it is said by the list of them.
            while let Some(said) = cx.next(wanted) {
                self.said = Some(said);
            }
            if let Some(why) = cx.ended(wanted) {
                self.unknown = why.is_some_and(|why| !why.may_pass());
                self.wanted = None;
                self.said = None;
                self.ended = Some(now);
            }
        }
        cx.hold(chat, self.holds(chat, cx.told()));
        let waits = cx.told().session(chat).is_some_and(SessionFollow::waits);
        if typing.is_some() || uses || waits {
            let after = if waits { SOON_MS } else { AGAIN_MS };
            let again = self.ended.map(|ended| ended + after);
            match again.filter(|again| *again > now) {
                Some(again) => cx.wake(again),
                None if self.wanted.is_none() => {
                    let want = wire::WantAwakeRequest {
                        sandbox_id: chat.agent.host.clone(),
                    };
                    self.wanted = Some(cx.profile(&chat.profile).listen(want));
                }
                None => {}
            }
            if let Some(until) = typing {
                cx.wake(until);
            }
        } else {
            self.wanted = None;
            self.said = None;
            self.ended = None;
        }
        self.settle_waiting(chat, cx);
        let up = self.up(chat, cx.told());
        let waits = uses && up == Some(false);
        self.tools.settle(waits, chat, cx);
        self.asked |= waits;
        up == Some(true) && std::mem::take(&mut self.asked)
    }

    /// Whether the sandbox is up, once it is known of.
    fn up(&self, chat: &ChatId, told: &Told) -> Option<bool> {
        let known = Known::of(&chat.profile, told)?;
        let listed = known.sandbox(&chat.agent.host)?.power();
        let said = self.said.as_ref().map(|said| said.power());
        Some(listed == SandboxPower::Awake || said == Some(SandboxPower::Awake))
    }

    /// Whether what is sent waits here. Not where waiting gets nowhere: the
    /// daemon then refuses it at once, and says why.
    fn holds(&self, chat: &ChatId, told: &Told) -> bool {
        let said = self.said.as_ref();
        self.up(chat, told) == Some(false)
            && offline(chat, told).is_none()
            && !self.unknown
            && !said.is_some_and(|said| words::is_hopeless(said.trouble()))
    }

    fn settle_waiting(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let waits = cx.told().session(chat).is_some_and(|session| {
            let state = session.state();
            !crate::prompts_underway(state).is_empty() && crate::composer(state).activity.is_none()
        });
        self.held.settle(waits, chat, cx);
    }
}

/// Something that waits for a sandbox to be up: the line it says so with, its
/// clock, and that it takes long.
#[derive(Debug, Default)]
pub(crate) struct Held {
    /// Since when it has waited.
    since: Option<Ms>,
    slow: bool,
    /// The sandbox has been starting for a while, with nothing to show for
    /// it and nothing said against it.
    long: bool,
}

impl Held {
    pub(crate) fn settle(&mut self, waits: bool, chat: &ChatId, cx: &mut Cx<'_>) {
        let known = Known::of(&chat.profile, cx.told());
        let sandbox = known.and_then(|known| known.sandbox(&chat.agent.host));
        let moves = sandbox.is_some_and(moves);
        let starting = sandbox
            .filter(|_| !moves)
            .and_then(|it| it.starting_since_ms);
        // What waited was taken by the sandbox, which has to be set up yet.
        if !waits && !(moves && self.since.is_some()) {
            *self = Self::default();
            return;
        }
        let slow_at = *self.since.get_or_insert(cx.now) + SLOW_MS;
        let long_at = starting.map(|since| since + LONG_MS);
        self.slow = slow_at <= cx.now;
        self.long = long_at.is_some_and(|at| at <= cx.now);
        for at in [Some(slow_at), long_at].into_iter().flatten() {
            if at > cx.now {
                cx.wake(at);
            }
        }
    }

    /// What is shown at work while something waits for `sandbox`, or it is
    /// being set up.
    pub(crate) fn line(&self, sandbox: Option<&SandboxStatus>) -> Option<ActivityNotice> {
        let step = sandbox.filter(|it| moves(it));
        let since_ms = match (self.since, step) {
            (Some(since_ms), _) if !self.slow => return Some(ActivityNotice::Working { since_ms }),
            (Some(since_ms), _) => since_ms,
            // Its message was sent from elsewhere, and nobody here knows when.
            (None, Some(_)) => 0,
            (None, None) => return None,
        };
        let repository = sandbox.map_or("", |it| words::repository(&it.repository));
        let step = step.map_or(SandboxStep::Unspecified, |it| it.step());
        Some(ActivityNotice::StartingSandbox {
            since_ms,
            words: words::starting(step, repository),
        })
    }
}

/// Whether it is up and being made ready for its agent.
fn moves(sandbox: &SandboxStatus) -> bool {
    use SandboxStep::{Cloning, SettingUp, Updating};
    matches!(sandbox.step(), Cloning | SettingUp | Updating)
}

fn trouble(sandbox: &SandboxStatus) -> SandboxTrouble {
    match sandbox.power() {
        SandboxPower::Gone => SandboxTrouble::Gone,
        _ => sandbox.trouble(),
    }
}

impl Known<'_> {
    /// What is wrong with a provider, for whatever would start on it; none
    /// while nothing is.
    pub(crate) fn provider_notice(
        self,
        profile: &ProfileId,
        id: &[u8],
        sandboxes: &Sandboxes,
    ) -> Option<Notice> {
        let at = self.provider(id)?;
        let waits = self.said.sandboxes.iter();
        let mut waits =
            waits.filter(|one| one.sandbox_provider_id == id && one.trouble == at.trouble);
        let wrong = Wrong {
            trouble: at.trouble(),
            said: &at.said,
            starts_from_ms: at.starts_from_ms,
            sandbox: waits.next().map(|one| &*one.sandbox_id),
        };
        self.of_provider(profile, id, wrong, sandboxes)
    }

    /// What stops the agents of each sandbox, for a list of them: what their
    /// chats say of it, in fewer words. A sandbox asleep that nobody wants
    /// stops nobody, whatever is wrong with its account.
    pub(crate) fn stopped(self) -> BTreeMap<Vec<u8>, Stopped> {
        let of = |one: &SandboxStatus| {
            let trouble = trouble(one);
            let wanted = one.power() == SandboxPower::Starting;
            if words::of_provider(trouble) && !wanted {
                return None;
            }
            let [starts, provider] =
                [true, false].map(|starts| self.computer(&one.sandbox_provider_id, starts));
            let from = one.starts_from_ms;
            let (by, words) = words::stopped(trouble, &starts, &provider, from.is_some())?;
            let stopped = Stopped {
                by,
                words,
                starts_from_ms: from,
            };
            Some((one.sandbox_id.clone(), stopped))
        };
        self.said.sandboxes.iter().filter_map(of).collect()
    }

    fn of_provider(
        self,
        profile: &ProfileId,
        id: &[u8],
        wrong: Wrong<'_>,
        sandboxes: &Sandboxes,
    ) -> Option<Notice> {
        let name = self.provider_name(id);
        let kind = self.kind(id);
        let cloud = kind.and_then(ProviderKind::cloud);
        let button = |label: &str, act| sandboxes.button(profile, label, act);
        // The page it can be mended on, and once it is, one more try.
        let go = |label: &str, url: Option<&str>| {
            let url = url.map(|url| button(label, SandboxesAct::GoTo(url.to_owned())));
            let again = |id: &[u8]| SandboxesAct::TryAgain(ByteKey(id.to_vec()));
            let again = wrong.sandbox.map(|id| button("Try Now", again(id)));
            url.into_iter().chain(again).collect()
        };
        let notice = |title: String, detail, buttons| Notice {
            title,
            detail,
            buttons,
            ..Notice::default()
        };
        let said = self.provider_says(id, wrong.said);
        Some(match wrong.trouble {
            SandboxTrouble::SignIn => {
                let again = kind.map(|kind| button("Reconnect", SandboxesAct::Connect(kind)));
                notice(words::key_ended(&name), None, again.into_iter().collect())
            }
            SandboxTrouble::Plan => {
                let billing = go("Open Billing", self.billing(id));
                notice(words::plan_refuses(&name), said, billing)
            }
            SandboxTrouble::StartsUsed => Notice {
                waits: true,
                starts_from_ms: wrong.starts_from_ms,
                ..notice(
                    words::starts_used(&name),
                    None,
                    go("Open Billing", self.billing(id)),
                )
            },
            SandboxTrouble::Busy => Notice {
                waits: true,
                ..notice(
                    words::slow(&name),
                    said,
                    go("Check Status", cloud.map(|cloud| cloud.status_page)),
                )
            },
            SandboxTrouble::DeviceOffline => Notice {
                waits: true,
                ..notice(
                    words::computer_offline(&self.computer(id, true)),
                    None,
                    Vec::new(),
                )
            },
            SandboxTrouble::DeviceGettingReady => {
                let downloaded = self.held(id).and_then(|held| held.downloaded_percent);
                let here = self.fleet.and_then(FleetState::here);
                let window = here.is_some_and(|here| !here.platform().is_phone());
                Notice {
                    waits: true,
                    ..notice(
                        words::computer_unready(&self.computer(id, false)),
                        words::meanwhile(downloaded, window),
                        Vec::new(),
                    )
                }
            }
            SandboxTrouble::NeedsPro => {
                let pro = AccountsAct::GetPro(ByteKey(profile.clone()));
                let see = Button {
                    label: "Get Pro".to_owned(),
                    act: Offer::Ready(Act::Accounts(pro)),
                };
                let there = cloud.map(|cloud| words::still_there(cloud.company));
                notice(words::needs_pro(&name), there, vec![see])
            }
            _ => return None,
        })
    }

    /// What the provider said, as its words. A computer of the person's is amux
    /// too, which says it itself.
    fn provider_says(self, id: &[u8], said: &str) -> Option<String> {
        let said = Some(said).filter(|said| !said.is_empty());
        said.map(|said| match self.kind(id) {
            Some(ProviderKind::Device) | None => said.to_owned(),
            Some(kind) => words::provider_says(kind.name(), said),
        })
    }

    fn waits_for_a_place(
        self,
        profile: &ProfileId,
        sandbox: &SandboxStatus,
        sandboxes: &Sandboxes,
    ) -> Notice {
        let provider = &*sandbox.sandbox_provider_id;
        let id = || ByteKey(provider.to_vec());
        let button = |label: &str, act| sandboxes.button(profile, label, act);
        let notice = |title: String, detail: Option<String>, buttons| Notice {
            title,
            detail,
            waits: true,
            buttons,
            ..Notice::default()
        };
        let held = self.held(provider);
        // An administrator's limit is theirs to raise.
        let raise = held
            .filter(|held| !held.by_administrator)
            .map(|_| button("Raise the Limit", SandboxesAct::ChangeOnDevice(id())));
        if let Some(held) = held.filter(|held| held.short_disk_gb > 0) {
            return match held.wanted_free_gb {
                0 => notice(
                    words::disk_used_up(held.disk_gb),
                    Some(words::MORE_DISK.to_owned()),
                    raise.into_iter().collect(),
                ),
                wanted => notice(
                    words::disk_nearly_full(&self.computer(provider, true)),
                    Some(words::sleep_until_free(wanted, held.used_disk_gb)),
                    vec![button("Show Sandboxes", SandboxesAct::Open)],
                ),
            };
        }
        let idle = self.idle_longest(provider);
        let sleep = idle.map(|one| {
            let name = self.chat_name(&one.sandbox_id);
            let label = name.map_or_else(|| "Sleep One Now".to_owned(), |name| words::sleep(&name));
            button(&label, SandboxesAct::SleepOne(id()))
        });
        let title = match held {
            Some(_) => words::short_of_memory(&self.computer(provider, true)),
            None => words::WAITS_FOR_ANOTHER.to_owned(),
        };
        let none = idle.is_none().then(|| words::NONE_IDLE.to_owned());
        // One with files of its own stays where they are.
        let elsewhere = (held.is_some() && sandbox.is_unmade).then(|| {
            let run = SandboxesAct::RunInCloud(ByteKey(sandbox.sandbox_id.clone()));
            button("Run It in the Cloud", run)
        });
        notice(title, none, elsewhere.into_iter().chain(sleep).collect())
    }

    /// What the chat of `sandbox` says of it, if there is anything.
    fn chat_notice(
        self,
        profile: &ProfileId,
        sandbox: &SandboxStatus,
        sandboxes: &Sandboxes,
    ) -> Option<Notice> {
        let id = || ByteKey(sandbox.sandbox_id.clone());
        let repository = words::repository(&sandbox.repository);
        let trouble = trouble(sandbox);
        let put_aside = (sandbox.sandbox_id.clone(), sandbox.trouble);
        if sandboxes.not_now.contains(&put_aside) {
            return None;
        }
        let said = Some(sandbox.said.clone()).filter(|said| !said.is_empty());
        let button = |label: &str, act| sandboxes.button(profile, label, act);
        Some(match trouble {
            trouble if words::of_provider(trouble) => {
                let wrong = Wrong {
                    trouble,
                    said: &sandbox.said,
                    starts_from_ms: sandbox.starts_from_ms,
                    sandbox: Some(&sandbox.sandbox_id),
                };
                self.of_provider(profile, &sandbox.sandbox_provider_id, wrong, sandboxes)?
            }
            SandboxTrouble::TooManyAwake => self.waits_for_a_place(profile, sandbox, sandboxes),
            SandboxTrouble::Paused => Notice {
                title: words::paused(&self.computer(&sandbox.sandbox_provider_id, false)),
                detail: Some(words::CONTINUES.to_owned()),
                waits: true,
                ..Notice::default()
            },
            SandboxTrouble::Gone => Notice {
                title: words::lost(&self.computer(&sandbox.sandbox_provider_id, true)),
                buttons: vec![button(
                    match self.pushed_branch(&sandbox.sandbox_id) {
                        Some(_) => "Start from Its Branch",
                        None => "Start a New Agent",
                    },
                    SandboxesAct::StartAnother(id()),
                )],
                ..Notice::default()
            },
            SandboxTrouble::SetUpFailed => Notice {
                title: words::not_set_up(repository),
                detail: said,
                buttons: vec![button(
                    "Ask the Agent to Fix It",
                    SandboxesAct::AskAgent(id()),
                )],
                ..Notice::default()
            },
            SandboxTrouble::OutOfMemory => {
                let next = self.next_size(sandbox);
                let resizes = self
                    .provider(&sandbox.sandbox_provider_id)
                    .is_some_and(|at| at.resizes);
                let bigger =
                    next.map(|_| button("Use a Bigger Machine", SandboxesAct::UseBigger(id())));
                let not_now = button("Not Now", SandboxesAct::NotNow(id()));
                Notice {
                    title: words::out_of_memory(sandbox.size.as_ref()),
                    detail: next.map(|to| words::bigger(to, repository, resizes)),
                    buttons: bigger.into_iter().chain([not_now]).collect(),
                    ..Notice::default()
                }
            }
            SandboxTrouble::EndedForMemory => {
                let bigger = self
                    .next_size(sandbox)
                    .map(|_| button("Use a Bigger Machine", SandboxesAct::UseBigger(id())));
                Notice {
                    title: words::ENDED_FOR_MEMORY.to_owned(),
                    detail: Some(words::LOST_WHAT_RAN.to_owned()),
                    buttons: bigger.into_iter().collect(),
                    ..Notice::default()
                }
            }
            // Mostly for its size, which the provider's own words say.
            SandboxTrouble::Refused => {
                let plan = sandbox.plan.as_ref().zip(sandbox.size.as_ref());
                let holds = plan.and_then(|(plan, _)| plan.holds);
                let smaller = self.smaller_size(sandbox).filter(|_| holds.is_none());
                let smaller = smaller.map(|size| {
                    let set = SandboxesAct::SetSize {
                        repository: sandbox.repository.clone(),
                        size: size.into(),
                    };
                    button(&words::smaller(size), set)
                });
                let name = self.provider_name(&sandbox.sandbox_provider_id);
                let billing = plan.and_then(|_| self.billing(&sandbox.sandbox_provider_id));
                let billing =
                    billing.map(|page| button("Open Billing", SandboxesAct::GoTo(page.to_owned())));
                // The next is had once they pay for more, or another goes.
                let again = holds.map(|_| button("Try Now", SandboxesAct::TryAgain(id())));
                let cloud = self
                    .kind(&sandbox.sandbox_provider_id)
                    .and_then(ProviderKind::cloud);
                let (title, detail) = match plan {
                    Some((plan, size)) if holds.is_some() => {
                        let company = cloud.map_or(&*name, |cloud| cloud.company);
                        let more = words::NO_FEE_AND_MORE.to_owned();
                        (words::plan_lacks(company, plan, size), Some(more))
                    }
                    Some((plan, size)) => (words::plan_lacks(&name, plan, size), None),
                    None => (
                        words::refused(&name),
                        self.provider_says(&sandbox.sandbox_provider_id, &sandbox.said),
                    ),
                };
                Notice {
                    title,
                    detail,
                    buttons: smaller.into_iter().chain(billing).chain(again).collect(),
                    ..Notice::default()
                }
            }
            SandboxTrouble::NeverAnswered => Notice {
                title: words::NEVER_ANSWERED.to_owned(),
                buttons: vec![button("Try Again", SandboxesAct::TryAgain(id()))],
                ..Notice::default()
            },
            SandboxTrouble::DiskNearlyFull => Notice {
                title: words::nearly_full(sandbox.nearly_full.as_ref()),
                buttons: vec![button(
                    "Ask the Agent to Clear Space",
                    SandboxesAct::AskAgent(id()),
                )],
                ..Notice::default()
            },
            _ => return None,
        })
    }
}

/// What is wrong with an account, as the daemon said it.
#[derive(Clone, Copy)]
struct Wrong<'a> {
    trouble: SandboxTrouble,
    said: &'a str,
    starts_from_ms: Option<i64>,
    /// One that waits for it, to try once more.
    sandbox: Option<&'a [u8]>,
}

/// What stands between a chat, or something else in a sandbox, and the
/// sandbox.
#[derive(Debug, Default)]
pub(crate) struct Between {
    pub(crate) line: Option<ActivityNotice>,
    pub(crate) notice: Option<Notice>,
    pub(crate) lacks: Option<Lacks>,
}

/// What amux could not bring to a sandbox that is being set up, for the person
/// to add where it is needed.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Lacks {
    /// Ends before what is pressed, with code between backticks.
    pub said: String,
    pub add: Button,
}

impl Lacks {
    /// All of it, where what is pressed stands elsewhere.
    pub fn whole(&self) -> String {
        format!("{} {}.", self.said, self.add.label)
    }
}

impl Known<'_> {
    /// Whether a sandbox of the repository may lack a `.env`. Only until it is
    /// set up: nobody can tell from here whether it needs one, and later ones do
    /// without as the first did.
    pub(super) fn may_lack_env(self, repository: &str) -> bool {
        let held = self.repository(repository);
        held.is_none_or(|it| it.sets_up_first && it.files.is_empty())
    }

    fn lacks(self, profile: &ProfileId, sandbox: &SandboxStatus) -> Option<Lacks> {
        let address = &sandbox.repository;
        let here = self.fleet.and_then(|fleet| fleet.here());
        let mut folders = here.iter().flat_map(|here| &here.folders);
        let remote = |at: &wire::Folder| {
            let checkout = at.checkout.as_ref()?;
            Some(checkout.remote.as_ref()? == address)
        };
        // A device with a checkout of it was shown what Git does not have.
        let was_asked = folders.any(|at| remote(at) == Some(true));
        let add = SandboxesAct::EditText(SharedText::File {
            repository: address.clone(),
            path: ".env".to_owned(),
        });
        (self.may_lack_env(address) && !was_asked).then(|| Lacks {
            said: words::has_no_env(words::repository(address)),
            add: Button {
                label: "add it".to_owned(),
                act: Offer::Ready(Act::Sandboxes(ByteKey(profile.clone()), add)),
            },
        })
    }
}

impl Sandboxes {
    /// What is said of the sandbox `chat` is in, if it is in one and there is
    /// anything to say: to whatever of it is `held` until that is up.
    pub(crate) fn between(&self, chat: &ChatId, held: &Held, told: &Told) -> Between {
        let known = Known::of(&chat.profile, told);
        let at = known.and_then(|known| Some((known, known.sandbox(&chat.agent.host)?)));
        let notice = at.and_then(|(known, it)| known.chat_notice(&chat.profile, it, self));
        // What is wrong stands in place of it being on its way.
        if notice.is_some() {
            return Between {
                notice,
                ..Between::default()
            };
        }
        let long = at.filter(|_| held.long).map(|(known, sandbox)| {
            let id = &sandbox.sandbox_provider_id;
            let status = known.kind(id).and_then(ProviderKind::cloud);
            let status = status.map(|cloud| SandboxesAct::GoTo(cloud.status_page.to_owned()));
            let status = status.map(|go| self.button(&chat.profile, "Check Status", go));
            Notice {
                title: words::takes_long(&known.computer(id, true)),
                waits: true,
                buttons: status.into_iter().collect(),
                ..Notice::default()
            }
        });
        Between {
            line: held.line(at.map(|(_, it)| it)),
            notice: long,
            lacks: at.and_then(|(known, it)| known.lacks(&chat.profile, it)),
        }
    }

    /// What stands where a terminal, files, changes or a page of `chat` would
    /// be, while its sandbox is not up: what the chat says of a message that
    /// waits.
    pub(crate) fn instead_of_tools(
        &self,
        chat: &ChatId,
        held: &Held,
        told: &Told,
    ) -> Option<SandboxWait> {
        held.since?;
        let Between { line, notice, .. } = self.between(chat, held, told);
        // Before it is slow, a tool says that it opens, as it always does.
        let starting = line.filter(|line| !matches!(line, ActivityNotice::Working { .. }));
        (starting.is_some() || notice.is_some()).then_some(SandboxWait { starting, notice })
    }
}
