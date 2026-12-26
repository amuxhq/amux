//! What a chat in a sandbox says that no other does: why its agent is not
//! at work, and that it is starting when that takes long. Nothing is said of
//! it sleeping or waking.

use wire::{
    ByteKey, SandboxPower, SandboxProviderKind, SandboxStatus, SandboxStep, SandboxTrouble,
    SetUpStep,
};

use super::{Known, ProviderKind, SandboxNotice, Sandboxes, SandboxesAct, ready, words};
use crate::accounts::AccountsAct;
use crate::kit::{ChatId, Cx, Listening, Ms, ProfileId, Told};
use crate::sandboxes::SandboxButton;
use crate::{Act, ActivityNotice, Offer};

/// How long after a letter its sandbox is still wanted awake.
const TYPING_MS: Ms = 2 * 60 * 1000;
/// How long a message waits before its chat says why.
const SLOW_MS: Ms = 10 * 1000;
/// How long until a sandbox that would not stay awake is asked again.
const AGAIN_MS: Ms = 30 * 1000;

/// One chat's sandbox: kept awake while the person writes to it or uses
/// what is in it, so that what they do next is quick.
#[derive(Debug, Default)]
pub(crate) struct Waking {
    typed: Option<Ms>,
    wanted: Option<Listening<wire::WantAwakeResponse>>,
    /// When it last ended by itself.
    ended: Option<Ms>,
    /// Since when a message has waited for it.
    since: Option<Ms>,
    slow: bool,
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

impl Waking {
    pub(crate) fn typed(&mut self, now: Ms) {
        self.typed = Some(now);
    }

    /// `uses` is whether something that is in the sandbox is on screen: a
    /// terminal, its files or its changes.
    pub(crate) fn settle(&mut self, chat: &ChatId, uses: bool, cx: &mut Cx<'_>) {
        if !in_sandbox(chat, cx.told()) {
            *self = Self::default();
            return;
        }
        let now = cx.now;
        let until = self.typed.map(|typed| typed + TYPING_MS);
        let typing = until.filter(|until| *until > now);
        if let Some(wanted) = &mut self.wanted {
            // What is wrong with it is said by the list of them.
            while cx.next(wanted).is_some() {}
            if cx.ended(wanted).is_some() {
                self.wanted = None;
                self.ended = Some(now);
            }
        }
        if typing.is_some() || uses {
            let again = self.ended.map(|ended| ended + AGAIN_MS);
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
            self.ended = None;
        }
        self.settle_waiting(chat, cx);
    }

    fn settle_waiting(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let waits = cx.told().session(chat).is_some_and(|session| {
            let state = session.state();
            !crate::prompts_underway(state).is_empty() && crate::composer(state).activity.is_none()
        });
        if !waits {
            (self.since, self.slow) = (None, false);
            return;
        }
        let slow_at = *self.since.get_or_insert(cx.now) + SLOW_MS;
        self.slow = slow_at <= cx.now;
        if !self.slow {
            cx.wake(slow_at);
        }
    }

    /// What the chat shows at work while its message waits for the sandbox.
    pub(crate) fn activity(&self) -> Option<ActivityNotice> {
        let since_ms = self.since?;
        Some(match self.slow {
            true => ActivityNotice::StartingSandbox { since_ms },
            false => ActivityNotice::Working { since_ms },
        })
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
    ) -> Option<SandboxNotice> {
        let at = self.provider(id)?;
        let said = Some(at.said.clone()).filter(|said| !said.is_empty());
        self.of_provider(profile, id, at.trouble(), said, sandboxes)
    }

    fn of_provider(
        self,
        profile: &ProfileId,
        id: &[u8],
        trouble: SandboxTrouble,
        said: Option<String>,
        sandboxes: &Sandboxes,
    ) -> Option<SandboxNotice> {
        let name = self.provider_name(id);
        let kind = self.kind(id);
        let pages = kind.and_then(ProviderKind::pages);
        let button = |label: &str, act| sandboxes.button(profile, label, act);
        let go = |label: &str, url: Option<&str>| {
            let url = url.map(|url| button(label, SandboxesAct::GoTo(url.to_owned())));
            url.into_iter().collect()
        };
        let notice = |title: String, detail, buttons| SandboxNotice {
            title,
            detail,
            waits: false,
            buttons,
        };
        Some(match trouble {
            SandboxTrouble::SignIn => {
                let again = kind.map(|kind| button("Reconnect", SandboxesAct::Connect(kind)));
                let detail = Some(words::CARRY_ON.to_owned());
                notice(words::key_ended(&name), detail, again.into_iter().collect())
            }
            SandboxTrouble::Plan => {
                let billing = go("Open Billing", pages.map(|pages| pages.billing));
                notice(words::plan_refuses(&name), said, billing)
            }
            SandboxTrouble::Busy => SandboxNotice {
                waits: true,
                ..notice(
                    words::slow(&name),
                    None,
                    go("Check Status", pages.map(|pages| pages.status)),
                )
            },
            SandboxTrouble::ServerOffline => SandboxNotice {
                waits: true,
                ..notice(words::server_offline(&name), None, Vec::new())
            },
            SandboxTrouble::NeedsPro => {
                let pro = AccountsAct::GetPro(ByteKey(profile.clone()));
                let see = SandboxButton {
                    label: "See Pro".to_owned(),
                    act: Offer::Ready(Act::Accounts(pro)),
                };
                notice(words::needs_pro(&name), None, vec![see])
            }
            _ => return None,
        })
    }

    fn waits_for_a_place(
        self,
        profile: &ProfileId,
        provider: &[u8],
        said: Option<String>,
        sandboxes: &Sandboxes,
    ) -> SandboxNotice {
        let server = self
            .provider(provider)
            .is_some_and(|at| at.kind() == SandboxProviderKind::Server);
        let id = || ByteKey(provider.to_vec());
        let idle = self.idle_longest(provider).is_some();
        let sleep =
            idle.then(|| sandboxes.button(profile, "Sleep One Now", SandboxesAct::SleepOne(id())));
        let raise = server
            .then(|| sandboxes.button(profile, "Raise the Limit", SandboxesAct::RaiseLimit(id())));
        SandboxNotice {
            // A server's words are ours, and say which of its limits it is.
            title: said
                .filter(|_| server)
                .unwrap_or_else(|| words::waits_for_another(server).to_owned()),
            detail: (!idle).then(|| words::NONE_IDLE.to_owned()),
            waits: true,
            buttons: sleep.into_iter().chain(raise).collect(),
        }
    }

    /// The way to a sandbox's chat, where there is one.
    fn to_chat(self, profile: &ProfileId, label: &str, sandbox: &[u8]) -> Option<SandboxButton> {
        self.chat_of(sandbox)?;
        let open = SandboxesAct::OpenChat(ByteKey(sandbox.to_vec()));
        Some(SandboxButton {
            label: label.to_owned(),
            act: ready(profile, open),
        })
    }

    /// What the chat of `sandbox` says of it, if there is anything.
    fn chat_notice(
        self,
        profile: &ProfileId,
        sandbox: &SandboxStatus,
        sandboxes: &Sandboxes,
    ) -> Option<SandboxNotice> {
        let id = || ByteKey(sandbox.sandbox_id.clone());
        let repository = words::repository(&sandbox.repository);
        let trouble = match sandbox.power() {
            SandboxPower::Gone => SandboxTrouble::Gone,
            _ => sandbox.trouble(),
        };
        let put_aside = (sandbox.sandbox_id.clone(), sandbox.trouble);
        if sandboxes.not_now.contains(&put_aside) {
            return None;
        }
        let said = Some(sandbox.said.clone()).filter(|said| !said.is_empty());
        let button = |label: &str, act| sandboxes.button(profile, label, act);
        Some(match trouble {
            trouble if words::of_provider(trouble) => {
                self.of_provider(profile, &sandbox.provider_id, trouble, said, sandboxes)?
            }
            SandboxTrouble::TooManyAwake => {
                self.waits_for_a_place(profile, &sandbox.provider_id, said, sandboxes)
            }
            SandboxTrouble::Gone => SandboxNotice {
                title: words::gone(&self.provider_name(&sandbox.provider_id)),
                detail: None,
                waits: false,
                buttons: vec![button(
                    "Start a New Agent",
                    SandboxesAct::StartAnother(id()),
                )],
            },
            SandboxTrouble::SetUpFailed => {
                let by = self.repository(&sandbox.repository);
                let by = by.map(|at| at.set_up_sandbox_id.as_slice());
                // In the chat that is setting it up there is nowhere to go.
                let by = by.filter(|by| *by != sandbox.sandbox_id);
                let open = by.and_then(|by| self.to_chat(profile, "Open Setup", by));
                SandboxNotice {
                    title: words::not_set_up(repository),
                    detail: said,
                    waits: false,
                    buttons: (open.into_iter())
                        .chain([button("Not Now", SandboxesAct::NotNow(id()))])
                        .collect(),
                }
            }
            SandboxTrouble::OutOfMemory => {
                let next = self.next_size(sandbox);
                let resizes = self
                    .provider(&sandbox.provider_id)
                    .is_some_and(|at| at.resizes);
                let bigger =
                    next.map(|_| button("Use a Bigger Machine", SandboxesAct::UseBigger(id())));
                let not_now = button("Not Now", SandboxesAct::NotNow(id()));
                SandboxNotice {
                    title: words::out_of_memory(sandbox.size.as_ref()),
                    detail: next.map(|to| words::bigger(to, repository, resizes)),
                    waits: false,
                    buttons: bigger.into_iter().chain([not_now]).collect(),
                }
            }
            SandboxTrouble::NeverAnswered => SandboxNotice {
                title: words::NEVER_ANSWERED.to_owned(),
                detail: None,
                waits: false,
                buttons: vec![button("Try Again", SandboxesAct::TryAgain(id()))],
            },
            SandboxTrouble::DiskNearlyFull => SandboxNotice {
                title: words::NEARLY_FULL.to_owned(),
                detail: None,
                waits: false,
                buttons: vec![button("Not Now", SandboxesAct::NotNow(id()))],
            },
            _ if !sandbox.waits_for_sandbox_id.is_empty() => {
                let by = &sandbox.waits_for_sandbox_id;
                let open = self.to_chat(profile, "Open Setup", by);
                let start = SandboxesAct::StartWithoutSetup(id());
                let at = self.repository(&sandbox.repository);
                let step = at.map(|at| at.set_up_step()).unwrap_or_default();
                let needs = at.and_then(|at| self.set_up_needs(at));
                let detail = needs.as_deref().map(words::needs_device);
                SandboxNotice {
                    title: words::waits_for_setup(repository),
                    waits: detail.is_none() && step != SetUpStep::Asking,
                    detail: detail.or_else(|| words::set_up_step(step).map(str::to_owned)),
                    buttons: (open.into_iter())
                        .chain([button("Start Without Setup", start)])
                        .collect(),
                }
            }
            _ if sandbox.step() == SandboxStep::Updating => says(
                words::updating(repository),
                Some(words::UPDATING.to_owned()),
            ),
            _ if sandbox.step() == SandboxStep::SettingUp => {
                says(words::setting_up(repository), None)
            }
            _ => {
                let at = self.repository(&sandbox.repository);
                let at = at.filter(|at| at.set_up_sandbox_id == sandbox.sandbox_id)?;
                let title = words::own_set_up_step(at.set_up_step())?;
                let needs = self.set_up_needs(at);
                SandboxNotice {
                    waits: needs.is_none(),
                    ..says(title.to_owned(), needs.as_deref().map(words::needs_device))
                }
            }
        })
    }
}

/// Something that mends itself, with nothing to do about it.
fn says(title: String, detail: Option<String>) -> SandboxNotice {
    SandboxNotice {
        title,
        detail,
        waits: true,
        buttons: Vec::new(),
    }
}

impl Sandboxes {
    /// What a chat says of the sandbox its agent is in, if it is in one and
    /// there is anything to say.
    pub(crate) fn in_chat(&self, chat: &ChatId, told: &Told) -> Option<SandboxNotice> {
        let known = Known::of(&chat.profile, told)?;
        let sandbox = known.sandbox(&chat.agent.host)?;
        known.chat_notice(&chat.profile, sandbox, self)
    }
}
