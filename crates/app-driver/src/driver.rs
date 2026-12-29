//! Carries what a core asks for to the daemon, and posts what comes back.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use app_core::accounts::{AccountNews, DeletionWent};
use app_core::kit::{
    Address, CallId, CloudCall, CloudWent, Effect, Failure, HostNews, Input, LetInWent, Ms, Output,
    ProfileId, ProxySaid, Request, Response,
};
use client::tunnels::Opened;
use client::{Clock, Installation, RpcError};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::carry::{self, Says};
use crate::failure;
use crate::hosted::{AccountCall, Hosted, Session};
use crate::places::Places;
use crate::proxies::{self, Proxy};
use crate::vaults::{Chip, Vaults};
use crate::wake::Wake;

/// The outside, as one core reaches it: every call on a runtime of its own
/// threads, and an inbox of what they bring.
///
/// Order is promised within one call and nowhere else: what a stream said
/// comes as it was said, and its end last; what is written on a stream that
/// goes both ways goes as it was written, whatever was written before it
/// opened included.
pub struct Driver<I> {
    inner: Arc<Inner<I>>,
    runtime: Handle,
}

struct Inner<I> {
    places: Places,
    hosted: Option<Arc<dyn Hosted>>,
    vaults: Option<Vaults>,
    clock: Arc<dyn Clock>,
    /// What came back, oldest first.
    inbox: Mutex<VecDeque<Input<I>>>,
    wake: Arc<Wake>,
    flying: Mutex<Flying>,
}

#[derive(Default)]
struct Flying {
    calls: HashMap<CallId, Call>,
    /// Previews' proxies, each a task that holds its proxy while it serves.
    proxies: HashMap<u64, AbortHandle>,
    /// The profiles whose vaults this app guards.
    guarding: HashMap<ProfileId, AbortHandle>,
    alarm: Option<AbortHandle>,
    stopped: bool,
}

struct Call {
    task: AbortHandle,
    says: mpsc::UnboundedSender<Request>,
}

impl Flying {
    fn let_go(&mut self) {
        for (_, call) in self.calls.drain() {
            call.task.abort();
        }
        for (_, proxy) in self.proxies.drain() {
            proxy.abort();
        }
        for (_, guarding) in self.guarding.drain() {
            guarding.abort();
        }
        if let Some(alarm) = self.alarm.take() {
            alarm.abort();
        }
    }
}

/// How long an app that is ending waits for what was written to be kept, where
/// the daemon does not answer.
pub const SAVES_WITHIN: Duration = Duration::from_secs(2);

/// How long until this app says again that it guards vaults, once its daemon
/// went away or was not there.
const GUARDS_AGAIN_MS: Ms = 2_000;

/// Posts an input from any thread: what was read, or found out, away from
/// the thread that steps the core.
pub struct Poster<I>(Arc<Inner<I>>);

impl<I> Clone for Poster<I> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<I> Poster<I> {
    pub fn post(&self, input: Input<I>) {
        self.0.post(input);
    }
}

impl<I: Send + 'static> Driver<I> {
    /// A driver of the daemon behind `installation`, over a socket or in
    /// this process, making its calls on `runtime`. It rings `wake` when
    /// something waits for [`Driver::poll`].
    pub fn new(
        installation: Installation,
        runtime: Handle,
        clock: Arc<dyn Clock>,
        wake: Arc<Wake>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                places: Places::new(installation),
                hosted: None,
                vaults: None,
                clock,
                inbox: Mutex::default(),
                wake,
                flying: Mutex::default(),
            }),
            runtime,
        }
    }

    /// A driver of an installation the app hosts, which carries what only
    /// such an app does as well (see [`Hosted`]).
    pub fn hosting(mut self, hosted: Arc<dyn Hosted>) -> Self {
        let inner = Arc::get_mut(&mut self.inner).expect("nothing holds a driver being made");
        inner.hosted = Some(hosted);
        self
    }

    /// A driver of an app that can keep what opens the person's secrets on
    /// this device: locked by its `chip`, in files in `folder`. Its core is
    /// to be told that it can.
    pub fn guarding(mut self, chip: Arc<dyn Chip>, folder: PathBuf) -> Self {
        let inner = Arc::get_mut(&mut self.inner).expect("nothing holds a driver being made");
        inner.vaults = Some(Vaults::new(chip, folder));
        self
    }

    /// The time, to step a core with.
    pub fn now(&self) -> Ms {
        self.inner.clock.now_ms()
    }

    pub fn wake(&self) -> &Arc<Wake> {
        &self.inner.wake
    }

    /// Does what the core asked, or hands back what only the platform can
    /// do. A preview's proxy is carried here, like a call, since it opens
    /// its connections over the profile's client. Never waits. Outputs are to be carried in the order the core gave
    /// them: a cancel that overtook its call would leave the call open.
    pub fn carry(&self, output: Output) -> Option<Effect> {
        let mut flying = self.inner.flying();
        if flying.stopped {
            return None;
        }
        match output {
            Output::Call { call, to, request } => self.start(&mut flying, call, to, request, false),
            Output::Open { call, to, request } => self.start(&mut flying, call, to, request, true),
            Output::Write { call, request } => {
                if let Some(open) = flying.calls.get(&call) {
                    // Nobody reads one that has just ended.
                    let _ = open.says.send(request);
                }
            }
            Output::Cancel { call } => {
                if let Some(call) = flying.calls.remove(&call) {
                    call.task.abort();
                }
            }
            Output::Wake(at) => {
                let alarm = at.map(|at| {
                    let inner = self.inner.clone();
                    let ring = async move {
                        inner.clock.sleep_until(at).await;
                        inner.post(Input::Due);
                    };
                    self.runtime.spawn(ring).abort_handle()
                });
                if let Some(before) = std::mem::replace(&mut flying.alarm, alarm) {
                    before.abort();
                }
            }
            Output::Record { profile, event } => {
                if let Some(hosted) = self.inner.hosted.as_ref() {
                    hosted.record(profile.as_ref(), event);
                }
            }
            Output::Effect(Effect::OpenProxy {
                proxy,
                profile,
                host,
            }) => {
                let task = self.inner.clone().proxy(proxy, profile, host);
                let task = self.runtime.spawn(task).abort_handle();
                if let Some(before) = flying.proxies.insert(proxy, task) {
                    before.abort();
                }
            }
            Output::Effect(Effect::CloseProxy { proxy }) => {
                if let Some(task) = flying.proxies.remove(&proxy) {
                    task.abort();
                }
            }
            Output::Effect(Effect::GuardSecrets { profile, own }) => {
                let task = self.inner.clone().guard(profile.clone(), own);
                let task = self.runtime.spawn(task).abort_handle();
                if let Some(before) = flying.guarding.insert(profile, task) {
                    before.abort();
                }
            }
            Output::Effect(Effect::SayWhatOpens { profile }) => {
                let inner = self.inner.clone();
                self.runtime.spawn_blocking(move || {
                    if let Some(vaults) = &inner.vaults {
                        vaults.say_what_opens(&profile);
                    }
                });
            }
            Output::Effect(Effect::LetIn {
                profile,
                own,
                to,
                why,
            }) => {
                let inner = self.inner.clone();
                self.answer(async move {
                    let went = inner.let_in(&profile, [&own, &to], &why).await;
                    HostNews::LetIn { profile, to, went }
                });
            }
            Output::Effect(effect) => match self.inner.hosted.clone() {
                Some(hosted) => return self.host(&hosted, effect),
                None => return Some(effect),
            },
        }
        None
    }

    /// Carries what an app that hosts its installation does itself, and
    /// hands back the rest. An account service call is made as the
    /// profile's account, with the sign-in its installation holds.
    fn host(&self, hosted: &Arc<dyn Hosted>, effect: Effect) -> Option<Effect> {
        let as_account = |call: CloudCall, profile: &ProfileId, made: AccountCall| {
            let went = hosted
                .session(profile)
                .map(|session| hosted.account(session, made));
            self.answer(async move {
                let went = match went {
                    Some(went) => went.await,
                    None => CloudWent::SignedOut,
                };
                HostNews::Cloud { call, went }
            });
        };
        match effect {
            Effect::Sharing {
                telemetry,
                auto_reports,
            } => hosted.sharing(telemetry, auto_reports),
            Effect::WantNotifications { profile, key } => hosted.want_notifications(&profile, key),
            Effect::RegisterDevice {
                profile,
                host,
                device,
            } => as_account(
                CloudCall::RegisterDevice(profile.clone()),
                &profile,
                AccountCall::RegisterDevice { host, device },
            ),
            Effect::RemoveDevice { profile, host } => as_account(
                CloudCall::RemoveDevice(profile.clone()),
                &profile,
                AccountCall::RemoveDevice { host },
            ),
            Effect::RecordPurchase { profile, purchase } => as_account(
                CloudCall::RecordPurchase(profile.clone(), purchase.id.clone()),
                &profile,
                AccountCall::RecordPurchase(purchase),
            ),
            Effect::RefreshEntitlement { profile } => {
                let went = hosted.refresh_entitlement(&profile);
                let call = CloudCall::RefreshEntitlement(profile);
                self.answer(async move {
                    let went = went.await;
                    HostNews::Cloud { call, went }
                });
            }
            Effect::DeleteAccount { profile, email } => {
                let deleting = hosted
                    .session(&profile.0)
                    .map(|session| hosted.delete_account(session, email));
                self.answer(async move {
                    let went = match deleting {
                        Some(deleting) => deleting.await,
                        // Signed in nowhere, so the service takes no sign-in
                        // of it.
                        None => DeletionWent::Unrecognised,
                    };
                    HostNews::Account(AccountNews::Deletion(went))
                });
            }
            Effect::EndSession {
                service,
                session_token,
            } => {
                let ending = hosted.end_session(Session {
                    service,
                    token: session_token,
                });
                self.runtime.spawn(ending);
            }
            other => return Some(other),
        }
        None
    }

    /// Posts what `news` comes to, once it has.
    fn answer(&self, news: impl Future<Output = HostNews> + Send + 'static) {
        let inner = self.inner.clone();
        self.runtime
            .spawn(async move { inner.post(Input::Host(news.await)) });
    }

    fn start(&self, flying: &mut Flying, call: CallId, to: Address, request: Request, opens: bool) {
        let (says, said) = mpsc::unbounded_channel();
        let task = self
            .runtime
            .spawn(self.inner.clone().make(call, to, request, opens, said))
            .abort_handle();
        // The task cannot end before this is kept: ending takes the lock
        // held here.
        flying.calls.insert(call, Call { task, says });
    }

    /// Posts what the platform brought rather than a call, from any thread.
    pub(crate) fn post(&self, input: Input<I>) {
        self.inner.post(input);
    }

    /// A way for another thread to post what it did.
    pub fn poster(&self) -> Poster<I> {
        Poster(self.inner.clone())
    }

    /// Everything that came back since this was last asked, oldest first.
    pub fn poll(&self) -> VecDeque<Input<I>> {
        std::mem::take(&mut self.inner.inbox())
    }

    /// The oldest thing that came back. The bell rings again only for what
    /// comes once this has given none.
    pub(crate) fn next(&self) -> Option<Input<I>> {
        self.inner.inbox().pop_front()
    }

    /// Lets every call go and carries nothing more. Whoever waits at the
    /// bell is told to stop.
    pub fn stop(&self) {
        let mut flying = self.inner.flying();
        flying.stopped = true;
        flying.let_go();
        drop(flying);
        self.inner.wake.stop();
    }
}

impl<I> Drop for Driver<I> {
    /// The calls keep what they are made with alive, so they are ended
    /// rather than left to end.
    fn drop(&mut self) {
        self.inner.flying().let_go();
    }
}

impl<I> Inner<I> {
    fn flying(&self) -> MutexGuard<'_, Flying> {
        self.flying.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn inbox(&self) -> MutexGuard<'_, VecDeque<Input<I>>> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The bell rings for the first of a burst; whoever it wakes takes the
    /// rest with it.
    fn post(&self, input: Input<I>) {
        let mut inbox = self.inbox();
        let first = inbox.is_empty();
        inbox.push_back(input);
        drop(inbox);
        if first {
            self.wake.ring();
        }
    }

    /// Opens a preview's proxy to `host` and serves it until the task is
    /// aborted, which drops the proxy and ends its connections. A connection
    /// that opens is said only after one failed: the core keeps the last
    /// failure until then.
    async fn proxy(self: Arc<Self>, proxy: u64, profile: ProfileId, host: Vec<u8>)
    where
        I: Send + 'static,
    {
        let said = |said| self.post(Input::Proxy { proxy, said });
        let opened = async {
            let client = self
                .places
                .profile(&profile)
                .await
                .map_err(|why| why.to_string())?;
            let tunnels = client.tunnels(&host).map_err(|why| why.to_string())?;
            let (listener, port) = proxies::bind().await.map_err(|why| why.to_string())?;
            Ok::<_, String>((tunnels, listener, port))
        };
        let (tunnels, listener, port) = match opened.await {
            Ok(opened) => opened,
            Err(why) => return said(ProxySaid::NotOpened(why)),
        };
        said(ProxySaid::Listening(port));
        let failing = Arc::new(AtomicBool::new(false));
        let (telling, cutting) = (self.clone(), self.clone());
        let observe = Arc::new(move |opened: Opened| {
            let said = match opened.outcome {
                Ok(()) if failing.swap(false, Ordering::SeqCst) => ProxySaid::Opened,
                Ok(()) => return,
                Err(error) => {
                    failing.store(true, Ordering::SeqCst);
                    ProxySaid::Failed {
                        host: opened.host,
                        port: opened.port,
                        refused: match error {
                            RpcError::Refused(why) => Some(why),
                            _ => None,
                        },
                    }
                }
            };
            telling.post(Input::Proxy { proxy, said });
        });
        let cut = Arc::new(move || {
            cutting.post(Input::Proxy {
                proxy,
                said: ProxySaid::Cut,
            });
        });
        let _serving = Proxy::serve(listener, port, tunnels, observe, cut);
        std::future::pending::<()>().await;
    }

    /// Guards the profile's vaults for as long as this app runs.
    async fn guard(self: Arc<Self>, profile: ProfileId, own: Vec<u8>) {
        let Some(vaults) = &self.vaults else { return };
        loop {
            if let Ok(client) = self.places.profile(&profile).await {
                // However it ended, it is begun again.
                let _ = vaults.guard(&client, &profile, &own).await;
            }
            let again = self.clock.now_ms() + GUARDS_AGAIN_MS;
            self.clock.sleep_until(again).await;
        }
    }

    async fn let_in(&self, profile: &ProfileId, hosts: [&[u8]; 2], why: &str) -> LetInWent {
        let client = match self.places.profile(profile).await {
            Ok(client) => client,
            Err(why) => return LetInWent::Failed(why.to_string()),
        };
        match &self.vaults {
            Some(vaults) => vaults.let_in(&client, profile, hosts, why).await,
            None => LetInWent::Failed("this device opens no secrets".to_owned()),
        }
    }

    /// Has this device's guard do its part of saving a secret, where there is
    /// one. The answer, when there is nothing left to send.
    async fn save(&self, to: &Address, request: &mut Request) -> Result<Option<Response>, Failure> {
        let (Address::Profile(profile), Some(vaults)) = (to, &self.vaults) else {
            return Ok(None);
        };
        let client = self.places.profile(profile).await?;
        let saved = vaults.save(&client, profile, request).await;
        saved.map_err(|why| failure::of_secret(why, to))
    }

    async fn call(
        &self,
        to: &Address,
        mut request: Request,
        says: Says,
        hear: &(dyn Fn(Response) + Send + Sync),
    ) -> Result<Option<Response>, Failure> {
        if matches!(request, Request::SaveSecret(_))
            && let Some(answer) = self.save(to, &mut request).await?
        {
            return Ok(Some(answer));
        }
        let conn = self.places.conn(to).await?;
        let request = match (request, to, &self.vaults) {
            (Request::AnswerApproval(answer), Address::Host(profile, _), Some(vaults)) => {
                let client = self.places.profile(profile).await?;
                let opened = vaults.opens(&client, profile, &answer).await;
                let opened = opened.map_err(|why| failure::of_secret(why, to))?;
                let made = carry::answer_with(conn, *answer, &opened).await;
                return made.map(Some).map_err(|error| failure::of_call(error, to));
            }
            (request, ..) => request,
        };
        let made = carry::run(conn, request, says, hear).await;
        made.map_err(|error| failure::of_call(error, to))
    }

    async fn make(
        self: Arc<Self>,
        call: CallId,
        to: Address,
        request: Request,
        opens: bool,
        says: Says,
    ) where
        I: Send,
    {
        let hear = |event| self.post(Input::Event { call, event });
        let end = self.call(&to, request, says, &hear).await;
        self.flying().calls.remove(&call);
        self.post(match end {
            Ok(Some(answer)) => Input::Answer {
                call,
                result: Ok(answer),
            },
            Ok(None) => Input::Ended { call, why: None },
            Err(why) if opens => Input::Ended {
                call,
                why: Some(why),
            },
            Err(why) => Input::Answer {
                call,
                result: Err(why),
            },
        });
    }
}
