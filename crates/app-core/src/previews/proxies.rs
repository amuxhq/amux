//! Previews' proxies, and the web data previews keep: both are a profile's
//! workspace's, whichever chats its pages are open in.
//!
//! A proxy listens on this device's loopback and opens each connection a
//! web view sends through it on the workspace's device, with the host and
//! port it named. The device refuses what is not itself, so "means the
//! device" is decided there. A workspace's pages share one store of web
//! data, whose proxy setting names one port: the proxy opens with its first
//! page and closes with its last, and keeps its port meanwhile.

use std::collections::{BTreeMap, BTreeSet};

use wire::{ErrorCode, ErrorReason};

use super::{PageProblem, PreviewTarget};
use crate::kit::{Cx, Effect, Follow, ProfileId, ProxySaid};

#[derive(Debug, Default)]
pub struct Proxies {
    open: Vec<Proxy>,
    made: u64,
    /// The workspaces each profile's web data was last said to be kept for.
    kept: BTreeMap<ProfileId, Vec<String>>,
}

#[derive(Debug)]
pub(super) struct Proxy {
    key: u64,
    profile: ProfileId,
    workspace: String,
    pub port: Option<u16>,
    /// What its last connection ran into, when that failed.
    failed: Option<Failed>,
    pub not_opened: Option<String>,
    /// Names of the developer's own that go through it beside `localhost`.
    pub names: BTreeSet<String>,
    /// Its connections were cut while the app was away, since it was last
    /// settled.
    pub cut: bool,
}

#[derive(Debug)]
struct Failed {
    host: String,
    port: u16,
    refused: Option<wire::Error>,
}

impl Proxies {
    /// Opens the workspace's proxy, unless it is open.
    pub(super) fn open(&mut self, profile: &ProfileId, target: &PreviewTarget, cx: &mut Cx<'_>) {
        if self.of(profile, &target.workspace_id).is_some() {
            return;
        }
        self.made += 1;
        let host = target.host_id.0.clone();
        cx.effect(Effect::OpenProxy {
            proxy: self.made,
            profile: profile.clone(),
            host,
        });
        self.open.push(Proxy {
            key: self.made,
            profile: profile.clone(),
            workspace: target.workspace_id.clone(),
            port: None,
            failed: None,
            not_opened: None,
            names: BTreeSet::new(),
            cut: false,
        });
    }

    pub(super) fn of(&self, profile: &ProfileId, workspace: &str) -> Option<&Proxy> {
        let mut open = self.open.iter();
        open.find(|proxy| proxy.profile == *profile && proxy.workspace == workspace)
    }

    /// Sends `host`, a name of the developer's own, through the workspace's
    /// proxy too.
    pub(super) fn allow(&mut self, profile: &ProfileId, workspace: &str, host: &str) {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let ours = host == "localhost" || host.ends_with(".localhost");
        let mut open = self.open.iter_mut();
        let proxy = open.find(|proxy| proxy.profile == *profile && proxy.workspace == workspace);
        if let Some(proxy) = proxy.filter(|_| !host.is_empty() && !ours) {
            proxy.names.insert(host);
        }
    }

    /// Takes what the proxies said.
    pub(crate) fn hear(&mut self, cx: &mut Cx<'_>) {
        for proxy in &mut self.open {
            while let Some(said) = cx.proxied(proxy.key) {
                match said {
                    ProxySaid::Listening(port) => proxy.port = Some(port),
                    ProxySaid::NotOpened(said) => proxy.not_opened = Some(said),
                    ProxySaid::Failed {
                        host,
                        port,
                        refused,
                    } => {
                        proxy.failed = Some(Failed {
                            host,
                            port,
                            refused,
                        })
                    }
                    ProxySaid::Opened => proxy.failed = None,
                    ProxySaid::Cut => proxy.cut = true,
                }
            }
        }
    }

    /// Closes each proxy no page uses: `wanted` names the workspaces that
    /// pages are open in. One still opening is closed too, as the page it
    /// was opened for has gone.
    pub(crate) fn settle(&mut self, wanted: &BTreeSet<(ProfileId, String)>, cx: &mut Cx<'_>) {
        self.open.retain_mut(|proxy| {
            proxy.cut = false;
            let used = wanted.contains(&(proxy.profile.clone(), proxy.workspace.clone()));
            if !used {
                cx.effect(Effect::CloseProxy { proxy: proxy.key });
            }
            used
        });
    }

    /// Says which workspaces each profile's previews keep web data for: those
    /// a row of its fleet carries, settled rows' too, and only once the
    /// fleet has really loaded, so a list empty as the app starts never
    /// reads as none. A profile no longer on this device keeps none.
    pub(crate) fn keep_data(&mut self, cx: &mut Cx<'_>) {
        cx.follow(Follow::Profiles);
        let told = cx.told();
        let Some(listed) = told.profiles().newest() else {
            return;
        };
        let mut keep = BTreeMap::new();
        for profile in &listed.profiles {
            let profile = profile.id.clone();
            if let Some(fleet) = told.fleet(&profile).newest() {
                keep.insert(profile, ui_view::preview_workspaces(fleet));
            }
        }
        let gone: Vec<ProfileId> = self.kept.keys().cloned().collect();
        let gone = gone
            .into_iter()
            .filter(|profile| !(listed.profiles.iter()).any(|listed| listed.id == *profile));
        let gone: Vec<ProfileId> = gone.collect();
        for profile in gone {
            self.kept.remove(&profile);
            cx.effect(Effect::KeepPreviewData {
                profile,
                workspaces: Vec::new(),
            });
        }
        for (profile, workspaces) in keep {
            if self.kept.get(&profile) != Some(&workspaces) {
                cx.effect(Effect::KeepPreviewData {
                    profile: profile.clone(),
                    workspaces: workspaces.clone(),
                });
                self.kept.insert(profile, workspaces);
            }
        }
    }
}

impl Proxy {
    /// Why a page at `url` did not load, when the proxy's last failed
    /// connection was the page's own and not something else it asked for.
    pub fn problem_about(&self, url: &str) -> Option<PageProblem> {
        let failed = self.failed.as_ref()?;
        let (host, port) = host_and_port(url)?;
        let same = host.eq_ignore_ascii_case(&failed.host) && port == failed.port;
        same.then(|| problem_of(failed))
    }
}

/// The host and port `url` connects to.
pub(super) fn host_and_port(url: &str) -> Option<(String, u16)> {
    let (scheme, after) = url.split_once("://")?;
    let authority = after.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, it)| it);
    let (host, port) = match hostport.strip_prefix('[') {
        Some(v6) => {
            let (host, rest) = v6.split_once(']')?;
            (host, rest.strip_prefix(':'))
        }
        None => match hostport.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (hostport, None),
        },
    };
    let secure = scheme.eq_ignore_ascii_case("https");
    let port = match port {
        Some(port) => port.parse().ok()?,
        None if secure => 443,
        None => 80,
    };
    Some((host.to_owned(), port))
}

/// What a connection that failed means for a developer.
fn problem_of(failed: &Failed) -> PageProblem {
    let address = match failed.host.contains(':') {
        true => format!("[{}]:{}", failed.host, failed.port),
        false => format!("{}:{}", failed.host, failed.port),
    };
    let Some(refused) = &failed.refused else {
        return PageProblem::Unreachable;
    };
    match (refused.code(), refused.reason()) {
        (ErrorCode::FailedPrecondition, None) => {
            PageProblem::NothingListening { port: failed.port }
        }
        (ErrorCode::PermissionDenied, Some(ErrorReason::PaymentRequired)) => {
            PageProblem::PlanLapsed
        }
        (ErrorCode::PermissionDenied, None) => PageProblem::NotTheDevice { address },
        (ErrorCode::Unimplemented, _) => PageProblem::TunnelsOff,
        (ErrorCode::FailedPrecondition | ErrorCode::Unavailable, Some(_))
        | (ErrorCode::Unavailable | ErrorCode::Unauthenticated, None) => PageProblem::Unreachable,
        _ => PageProblem::Refused {
            address,
            said: refused.message.clone(),
        },
    }
}
