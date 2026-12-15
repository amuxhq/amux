//! Carries what a core asks for to the daemon, and posts what comes back.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use app_core::kit::{Address, CallId, Effect, Input, Ms, Output, ProfileId, ProxySaid, Request};
use client::tunnels::Opened;
use client::{Clock, Installation, RpcError};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::carry::{self, Says};
use crate::failure;
use crate::places::Places;
use crate::proxies::{self, Proxy};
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
    clock: Arc<dyn Clock>,
    inbox: Mutex<Inbox<I>>,
    wake: Arc<Wake>,
    flying: Mutex<Flying>,
}

struct Inbox<I> {
    came: VecDeque<Input<I>>,
    /// The bell was rung for what is here.
    rung: bool,
}

#[derive(Default)]
struct Flying {
    calls: HashMap<CallId, Call>,
    /// Previews' proxies, each a task that holds its proxy while it serves.
    proxies: HashMap<u64, AbortHandle>,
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
        if let Some(alarm) = self.alarm.take() {
            alarm.abort();
        }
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
                clock,
                inbox: Mutex::new(Inbox {
                    came: VecDeque::new(),
                    rung: false,
                }),
                wake,
                flying: Mutex::default(),
            }),
            runtime,
        }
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
            Output::Effect(effect) => return Some(effect),
        }
        None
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

    /// Everything that came back since this was last asked, oldest first.
    pub fn poll(&self) -> VecDeque<Input<I>> {
        let mut inbox = self.inner.inbox();
        inbox.rung = false;
        std::mem::take(&mut inbox.came)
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

    fn inbox(&self) -> MutexGuard<'_, Inbox<I>> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The bell rings for the first of a burst; whoever it wakes takes the
    /// rest with it.
    fn post(&self, input: Input<I>) {
        let mut inbox = self.inbox();
        inbox.came.push_back(input);
        if !std::mem::replace(&mut inbox.rung, true) {
            drop(inbox);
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
        let end = match self.places.conn(&to).await {
            Ok(conn) => carry::run(conn, request, says, &hear)
                .await
                .map_err(|status| failure::of_call(status.into(), &to)),
            Err(why) => Err(why),
        };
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
