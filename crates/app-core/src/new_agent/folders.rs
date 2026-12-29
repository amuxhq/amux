//! Choosing the folder an agent starts in: among those used on a device or
//! on every device at once, by words that find one, by a path completed as
//! it is typed, or by walking from home.

use std::collections::{BTreeMap, HashMap};

use wire::{ByteKey, HostEntry};

use super::{Folder, NewAgent, NewAgentAct, WhyNot};
use crate::kit::{Asked, Cx, Edit, Failure, Field, Given, Outcome, ProfileId, Told, Words};
use crate::{
    Act, FileCrumb, FilesProblem, FolderChoice, FolderChoices, Folders, Listed, Offer, Why,
};

/// What a person does in the chooser.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FoldersAct {
    /// Opens it on the folders of one device, or on those of every device.
    Open(Option<ByteKey>),
    Typed(Edit),
    /// Looks in a folder.
    LookIn {
        device: ByteKey,
        path: String,
        shown: String,
    },
    /// Walks from the device's home.
    Browse,
    /// To the folder above, and from home to the folders used.
    Up,
    /// Moves what Return takes down the list, or up it.
    Move(i32),
    /// The agent starts in this one.
    Take {
        device: ByteKey,
        path: String,
        in_repository: bool,
    },
    /// Asks the device again for what it could not show.
    AskAgain,
    /// Keeps a folder among its device's repositories, or no longer.
    Keep {
        device: ByteKey,
        path: String,
        kept: bool,
    },
    /// Takes a folder off its device's list until an agent starts there
    /// again.
    Remove {
        device: ByteKey,
        path: String,
    },
    Close,
}

#[derive(Debug, Default)]
pub(super) struct Choosing {
    /// The device whose folders are listed; none for every device.
    on: Option<Vec<u8>>,
    words: Field,
    /// The folder walked to.
    inside: Option<String>,
    /// What Return takes, once the person has moved it; the first until
    /// then. Held by what it is, so it stays there as the list changes.
    lit: Option<Lit>,
    walks: BTreeMap<Vec<u8>, Walk>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Lit {
    Folder(Vec<u8>, String),
    Browse,
    Take,
}

/// What one device answered, for as long as the chooser is open.
#[derive(Debug, Default)]
struct Walk {
    folders: Folders,
    /// The canonical path of each folder asked for by another.
    canonical: HashMap<String, String>,
    asked: BTreeMap<String, Asked<wire::ListFolderResponse>>,
    /// How often the device had come online when it was last asked.
    links: u64,
}

#[derive(Debug)]
pub(super) enum FolderChange {
    Keep(Outcome<wire::PinFolderResponse>),
    Remove(Outcome<wire::RemoveFolderResponse>),
}

/// The folders to choose from.
#[derive(Clone, Debug, PartialEq)]
pub struct FoldersView {
    pub words: Given,
    /// Where they are from: every device first, where there are several,
    /// then each.
    pub places: Vec<FolderPlace>,
    pub groups: Vec<FolderGroup>,
    /// The folder being looked in.
    pub inside: Option<FileCrumb>,
    pub up: Offer,
    pub browse: Offer,
    pub browse_lit: bool,
    /// The folder being looked in, or typed in full, taken as it is.
    pub take: Option<TakeFolder>,
    /// The path typed leads nowhere.
    pub missing: Option<String>,
    /// Why the device cannot show the folder.
    pub problem: Option<FilesProblem>,
    pub ask_again: Offer,
    pub loading: bool,
    /// What Return does: takes what is lit, or looks in it.
    pub enter: Offer,
    /// Looks in what is lit, also where Return would take it.
    pub look_in: Offer,
    /// Puts the chooser away, taking nothing.
    pub close: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FolderPlace {
    /// None for every device.
    pub device: Option<ByteKey>,
    pub name: String,
    /// What kind of device it is; none for every device.
    pub platform: Option<wire::Platform>,
    pub shown: bool,
    pub reachable: bool,
    /// How many of its folders the words found.
    pub found: Option<u32>,
    pub show: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FolderGroup {
    pub of: FolderGroupOf,
    pub rows: Vec<PlaceRow>,
}

/// What a group of folders is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderGroupOf {
    /// Where agents started lately, on every device in reach.
    LatelyEverywhere,
    /// The repositories kept on the device.
    Kept,
    /// Where agents started lately on it, then chats outside amux.
    Lately,
    /// What the words found on one device.
    Found(ByteKey),
    /// What is in the folder being looked in.
    Inside,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaceRow {
    pub device: ByteKey,
    pub folder: FolderChoice,
    /// Return takes this one.
    pub lit: bool,
    /// The agent starts in it as things stand.
    pub chosen: bool,
    /// Takes it, or looks in one that was never used.
    pub press: Offer,
    pub look_in: Offer,
    /// Keeps it among the device's repositories, or no longer.
    pub keep: Offer,
    pub let_go: Offer,
    /// Takes it off the device's list.
    pub remove: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TakeFolder {
    pub folder: FolderChoice,
    pub lit: bool,
    pub take: Offer,
}

impl Choosing {
    fn typed(&self) -> &str {
        self.words.words().text.trim()
    }

    /// The folder of a device to look in, when words or a walk name one.
    fn wants(&self) -> Option<String> {
        match crate::typed_path(self.typed()) {
            Some((folder, _)) => Some(folder),
            None if self.typed().is_empty() => self.inside.clone(),
            None => None,
        }
    }

    fn look_in(&mut self, device: Vec<u8>, path: String, shown: &str) {
        self.on = Some(device);
        self.lit = None;
        if self.typed().is_empty() {
            self.inside = Some(path);
            return;
        }
        // With words there, they go on from the folder: what is listed is
        // always what they say.
        let slash = if shown.contains('\\') { '\\' } else { '/' };
        let shown = shown.trim_end_matches(slash);
        self.words.give(Words::plain(format!("{shown}{slash}")));
    }
}

impl Walk {
    fn settle(
        &mut self,
        profile: &ProfileId,
        host: &HostEntry,
        links: u64,
        wanted: Option<&str>,
        cx: &mut Cx<'_>,
    ) {
        let asked = std::mem::take(&mut self.asked);
        for (path, call) in asked {
            let mut call = Some(call);
            match cx.landed(&mut call) {
                Some(answer) => self.answered(&path, answer),
                None => self.asked.extend(call.map(|call| (path, call))),
            }
        }
        if links != self.links {
            self.links = links;
            self.forget_problems();
        }
        // Home, to write the others as they are written there.
        for path in ["~"].into_iter().chain(wanted) {
            let at = self.canonical.get(path).map_or(path, String::as_str);
            if self.folders.listed.contains_key(at) || self.asked.contains_key(path) {
                continue;
            }
            let call = cx
                .host(profile, host.host_id())
                .ask(wire::ListFolderRequest {
                    path: path.to_owned(),
                });
            self.asked.insert(path.to_owned(), call);
        }
    }

    fn answered(&mut self, asked: &str, answer: Result<wire::ListFolderResponse, Failure>) {
        let (path, listed) = match answer {
            Ok(answer) => {
                let path = answer.path.clone();
                if asked == "~" {
                    self.folders.home = Some(path.clone());
                }
                self.canonical.insert(asked.to_owned(), path.clone());
                let answer = Some(answer);
                (
                    path,
                    Listed {
                        answer,
                        ..Listed::default()
                    },
                )
            }
            Err(why) => {
                let refused = match &why {
                    Failure::Refused(error) => Some(error),
                    Failure::NotSent(_) | Failure::Unsure(_) => None,
                };
                let problem = Some(FilesProblem::of(refused, true));
                (
                    asked.to_owned(),
                    Listed {
                        problem,
                        ..Listed::default()
                    },
                )
            }
        };
        self.folders.listed.insert(path, listed);
    }

    fn forget_problems(&mut self) {
        self.folders
            .listed
            .retain(|_, listed| listed.problem.is_none());
    }

    /// The folders used on the device, those kept and then the others.
    fn used(&self, host: &HostEntry) -> (Vec<FolderChoice>, Vec<FolderChoice>) {
        let home = self.folders.home.as_deref();
        let of = |kept: bool| {
            (host.folders.iter())
                .filter(|folder| (folder.kind() == wire::FolderKind::Pinned) == kept)
                .map(|folder| crate::used_folder(folder, home))
                .collect()
        };
        (of(true), of(false))
    }

    /// What to offer of the device for what is typed or walked to.
    fn choices(&self, host: &HostEntry, choosing: &Choosing) -> FolderChoices {
        let words = choosing.typed();
        let used = self.used(host);
        let mut choices = FolderChoices::default();
        let walked = choosing.inside.clone().filter(|_| words.is_empty());
        let (folder, start) = match (crate::typed_path(words), walked) {
            (Some(typed), _) => typed,
            (None, Some(inside)) => (inside, String::new()),
            (None, None) if words.is_empty() => {
                (choices.folders, choices.recent) = used;
                return choices;
            }
            (None, None) => {
                let all = used.0.into_iter().chain(used.1).collect();
                choices.folders = crate::find_used(all, words);
                return choices;
            }
        };
        let path = self.canonical.get(&folder).unwrap_or(&folder).clone();
        choices.inside = Some(FileCrumb {
            name: self.folders.shown(&path),
            path: path.clone(),
        });
        if words.is_empty() && self.folders.home.as_ref() != Some(&path) {
            choices.above = Some(crate::parent(&path));
        }
        let whole = || match start.is_empty() {
            true => self.folders.shown(&path),
            false => self.folders.shown(&crate::child(&path, &start)),
        };
        match self.folders.listed.get(&path) {
            None => {
                choices.loading = true;
                return choices;
            }
            Some(Listed {
                problem: Some(FilesProblem::Gone | FilesProblem::NotAFolder),
                ..
            }) => {
                choices.missing = Some(whole());
                return choices;
            }
            Some(Listed {
                problem: Some(problem),
                ..
            }) => {
                choices.problem = Some(problem.clone());
                return choices;
            }
            Some(_) => {}
        }
        choices.folders = self.folders.choices(&path, &start);
        for choice in &mut choices.folders {
            // One used before is marked as it is elsewhere.
            let mut before = used.0.iter().chain(&used.1);
            if let Some(used) = before.find(|used| used.path == choice.path) {
                (choice.takes, choice.mark) = (true, used.mark.clone());
            }
        }
        let exact = crate::child(&path, &start);
        choices.take = match start.is_empty() {
            true => Some(self.folders.taking(&path)),
            false => (choices.folders.iter())
                .find(|choice| choice.path == exact)
                .cloned(),
        };
        if choices.folders.is_empty() && choices.take.is_none() {
            choices.missing = Some(whole());
        }
        choices
    }
}

impl NewAgent {
    pub(super) fn choose(&mut self, profile: &ProfileId, act: FoldersAct, cx: &mut Cx<'_>) {
        match act {
            FoldersAct::Open(on) => {
                self.not_changed = None;
                let on = on.map(|on| on.0);
                match &mut self.choosing {
                    Some(choosing) => {
                        // A path is of one device.
                        let path = crate::typed_path(choosing.typed()).is_some();
                        if on.is_none() && path {
                            choosing.words.clear();
                        }
                        choosing.inside = None;
                        choosing.lit = None;
                        choosing.on = on;
                    }
                    None => {
                        self.choosing = Some(Choosing {
                            on: on.or_else(|| self.alone_or_unused(profile, cx.told())),
                            ..Choosing::default()
                        });
                    }
                }
            }
            FoldersAct::Close => {
                self.choosing = None;
                self.not_changed = None;
            }
            FoldersAct::Take {
                device,
                path,
                in_repository,
            } => {
                self.in_folder(device.0, path, Some(in_repository));
                self.choosing = None;
            }
            FoldersAct::Keep { device, path, kept } => {
                self.not_changed = None;
                let pin = wire::PinFolderRequest { path, pinned: kept };
                let outcome = cx.host(profile, &device.0).change(pin);
                self.changes.push(FolderChange::Keep(outcome));
            }
            FoldersAct::Remove { device, path } => {
                self.not_changed = None;
                let remove = wire::RemoveFolderRequest { path };
                let outcome = cx.host(profile, &device.0).change(remove);
                self.changes.push(FolderChange::Remove(outcome));
            }
            FoldersAct::Move(by) => self.move_lit(profile, by, cx.told()),
            FoldersAct::Typed { .. }
            | FoldersAct::LookIn { .. }
            | FoldersAct::Browse
            | FoldersAct::Up
            | FoldersAct::AskAgain => {
                let page = self.page.device.id().cloned();
                let Some(choosing) = &mut self.choosing else {
                    return;
                };
                match act {
                    FoldersAct::Typed(edit) => {
                        choosing.words.edit(edit);
                        choosing.lit = None;
                        let path = crate::typed_path(choosing.typed()).is_some();
                        if path && choosing.on.is_none() {
                            choosing.on = page;
                        }
                    }
                    FoldersAct::LookIn {
                        device,
                        path,
                        shown,
                    } => choosing.look_in(device.0, path, &shown),
                    FoldersAct::Browse => {
                        choosing.inside = Some("~".to_owned());
                        choosing.lit = None;
                    }
                    FoldersAct::Up => {
                        let walk = choosing.on.as_ref().and_then(|on| choosing.walks.get(on));
                        let inside = choosing.inside.take();
                        choosing.lit = None;
                        if let (Some(walk), Some(inside)) = (walk, inside) {
                            let at = walk.canonical.get(&inside).unwrap_or(&inside);
                            let home = inside == "~" || walk.folders.home.as_ref() == Some(at);
                            choosing.inside = (!home).then(|| crate::parent(at));
                        }
                    }
                    _ => {
                        for walk in choosing.walks.values_mut() {
                            walk.forget_problems();
                        }
                    }
                }
            }
        }
    }

    /// The chooser opens on every device only where there are several, and
    /// something was used on one of them.
    fn alone_or_unused(&self, profile: &ProfileId, told: &Told) -> Option<Vec<u8>> {
        let hosts = super::rules::devices(profile, told);
        let used = |host: &&&HostEntry| {
            host.reachable() && host.folders.iter().any(|at| at.last_used_ms.is_some())
        };
        let everywhere = hosts.len() > 1 && hosts.iter().any(|host| used(&host));
        (!everywhere).then(|| self.page.device.id().cloned())?
    }

    pub(super) fn settle_folders(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let mut not_changed = None;
        self.changes.retain_mut(|change| {
            let landed = match change {
                FolderChange::Keep(outcome) => cx.heard(outcome).map(|done| done.err()),
                FolderChange::Remove(outcome) => cx.heard(outcome).map(|done| done.err()),
            };
            if let Some(Some(why)) = &landed {
                not_changed = Some(WhyNot::from(why));
            }
            landed.is_none()
        });
        if not_changed.is_some() {
            self.not_changed = not_changed;
        }
        let Some(choosing) = &mut self.choosing else {
            return;
        };
        let wanted = choosing.wants();
        let hosts: Vec<(HostEntry, u64)> = super::rules::devices(profile, cx.told())
            .into_iter()
            .filter(|host| match &choosing.on {
                Some(on) => host.host_id() == on,
                None => host.reachable(),
            })
            .map(|host| {
                (
                    host.clone(),
                    super::rules::links(profile, host.host_id(), cx.told()),
                )
            })
            .collect();
        for (host, links) in hosts {
            let walk = choosing.walks.entry(host.host_id().to_vec()).or_default();
            walk.settle(profile, &host, links, wanted.as_deref(), cx);
        }
    }

    // --- what is shown ------------------------------------------------------

    /// Where Back goes while the chooser is open: up from the folder looked
    /// in, else out of the chooser.
    pub fn back(&self, profile: &ProfileId, told: &Told) -> Option<Act> {
        if self.choosing_from {
            return Some(super::view::act(profile, NewAgentAct::ChoosingFrom(false)));
        }
        if self.choosing_repository.is_some() {
            return Some(super::view::act(
                profile,
                NewAgentAct::ChoosingRepository(false),
            ));
        }
        let view = self.folders_view(profile, told)?;
        let up = view.up.ready().filter(|_| view.inside.is_some());
        up.or(view.close.ready()).cloned()
    }

    pub(super) fn folders_view(&self, profile: &ProfileId, told: &Told) -> Option<FoldersView> {
        let choosing = self.choosing.as_ref()?;
        let of = |act: FoldersAct| super::view::act(profile, NewAgentAct::Folders(act));
        let hosts = super::rules::devices(profile, told);
        let fleet = told.fleet(profile).newest();
        let called =
            |host: &HostEntry| fleet.map_or_else(String::new, |fleet| fleet.device_name(host));
        let nothing = Walk::default();
        let choices = |host: &HostEntry| {
            let walk = choosing.walks.get(host.host_id()).unwrap_or(&nothing);
            walk.choices(host, choosing)
        };
        let row = |host: &HostEntry, folder: FolderChoice| self.row(profile, host, folder);
        let mut groups = Vec::new();
        let mut group = |of: FolderGroupOf, rows: Vec<PlaceRow>| {
            if !rows.is_empty() {
                groups.push(FolderGroup { of, rows });
            }
        };
        let typed = !choosing.typed().is_empty();
        let mut one = FolderChoices::default();
        let mut found = BTreeMap::new();
        let on = choosing.on.as_ref();
        let on = on.and_then(|on| hosts.iter().find(|host| host.host_id() == on));
        match on {
            Some(host) => {
                one = choices(host);
                let rows = |folders: &[FolderChoice]| {
                    folders.iter().cloned().map(|at| row(host, at)).collect()
                };
                let device = ByteKey(host.host_id().to_vec());
                let first = match (&one.inside, typed) {
                    (Some(_), _) => FolderGroupOf::Inside,
                    (None, true) => FolderGroupOf::Found(device),
                    (None, false) => FolderGroupOf::Kept,
                };
                group(first, rows(&one.folders));
                group(FolderGroupOf::Lately, rows(&one.recent));
            }
            None if typed => {
                for host in hosts.iter().filter(|host| host.reachable()) {
                    let folders = choices(host).folders;
                    found.insert(host.host_id().to_vec(), folders.len() as u32);
                    let rows = folders.into_iter().map(|at| row(host, at)).collect();
                    let device = ByteKey(host.host_id().to_vec());
                    group(FolderGroupOf::Found(device), rows);
                }
            }
            None => {
                let mut lately: Vec<(i64, PlaceRow)> = Vec::new();
                for host in hosts.iter().filter(|host| host.reachable()) {
                    let walk = choosing.walks.get(host.host_id()).unwrap_or(&nothing);
                    let home = walk.folders.home.as_deref();
                    lately.extend(host.folders.iter().filter_map(|folder| {
                        let choice = crate::used_folder(folder, home);
                        Some((folder.last_used_ms?, row(host, choice)))
                    }));
                }
                lately.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
                let rows = lately.into_iter().map(|(_, row)| row).collect();
                group(FolderGroupOf::LatelyEverywhere, rows);
            }
        }
        let browse = match on {
            Some(host) if one.inside.is_none() && !typed && host.reachable() => {
                Offer::Ready(of(FoldersAct::Browse))
            }
            _ => Offer::Hidden,
        };
        let take = on.zip(one.take.clone()).map(|(host, folder)| TakeFolder {
            take: self.take(profile, host, &folder),
            lit: false,
            folder,
        });
        let mut view = FoldersView {
            words: choosing.words.given(),
            places: places(choosing, &hosts, called, &found, &of),
            groups,
            up: match one.inside.is_some() && !typed {
                true => Offer::Ready(of(FoldersAct::Up)),
                false => Offer::Hidden,
            },
            inside: one.inside,
            browse,
            browse_lit: false,
            take,
            missing: one.missing,
            ask_again: match &one.problem {
                Some(_) => Offer::Ready(of(FoldersAct::AskAgain)),
                None => Offer::Hidden,
            },
            problem: one.problem,
            loading: one.loading,
            enter: Offer::Hidden,
            look_in: Offer::Hidden,
            close: Offer::Ready(of(FoldersAct::Close)),
        };
        view.light(choosing.lit.as_ref());
        Some(view)
    }

    fn take(&self, profile: &ProfileId, host: &HostEntry, folder: &FolderChoice) -> Offer {
        if !host.reachable() {
            return Offer::Disabled(Why::OutOfReach);
        }
        Offer::Ready(super::view::act(
            profile,
            NewAgentAct::Folders(FoldersAct::Take {
                device: ByteKey(host.host_id().to_vec()),
                path: folder.path.clone(),
                in_repository: folder.in_repository,
            }),
        ))
    }

    fn row(&self, profile: &ProfileId, host: &HostEntry, folder: FolderChoice) -> PlaceRow {
        let device = ByteKey(host.host_id().to_vec());
        let offer = |act: FoldersAct| match host.reachable() {
            true => Offer::Ready(super::view::act(profile, NewAgentAct::Folders(act))),
            false => Offer::Disabled(Why::OutOfReach),
        };
        let look_in = offer(FoldersAct::LookIn {
            device: device.clone(),
            path: folder.path.clone(),
            shown: folder.shown.clone(),
        });
        let listed = host.folders.iter().find(|at| at.path == folder.path);
        let kept = listed.map(|at| at.kind() == wire::FolderKind::Pinned);
        let keep = |kept: bool| {
            offer(FoldersAct::Keep {
                device: device.clone(),
                path: folder.path.clone(),
                kept,
            })
        };
        let chosen = self.page.device.id().is_some_and(|on| on == host.host_id())
            && (self.page.folder.as_ref()).is_some_and(|at| at.path == folder.path);
        PlaceRow {
            lit: false,
            chosen,
            press: match folder.takes {
                true => self.take(profile, host, &folder),
                false => look_in.clone(),
            },
            look_in,
            keep: match kept {
                Some(false) => keep(true),
                _ => Offer::Hidden,
            },
            let_go: match kept {
                Some(true) => keep(false),
                _ => Offer::Hidden,
            },
            remove: match kept {
                Some(false) => offer(FoldersAct::Remove {
                    device: device.clone(),
                    path: folder.path.clone(),
                }),
                _ => Offer::Hidden,
            },
            device,
            folder,
        }
    }

    fn move_lit(&mut self, profile: &ProfileId, by: i32, told: &Told) {
        let Some(view) = self.folders_view(profile, told) else {
            return;
        };
        let stops = view.stops();
        let at = stops.iter().position(|stop| view.is_lit(stop)).unwrap_or(0);
        let to = at.saturating_add_signed(by as isize);
        let to = to.min(stops.len().saturating_sub(1));
        if let Some(choosing) = &mut self.choosing {
            choosing.lit = stops.into_iter().nth(to);
        }
    }
}

impl FoldersView {
    /// Everything Return could take, down the list.
    fn stops(&self) -> Vec<Lit> {
        let rows = self.groups.iter().flat_map(|group| &group.rows);
        let rows = rows.filter(|row| row.press.ready().is_some());
        let mut stops: Vec<Lit> = rows
            .map(|row| Lit::Folder(row.device.0.clone(), row.folder.path.clone()))
            .collect();
        stops.extend(self.browse.ready().map(|_| Lit::Browse));
        stops.extend(self.take.as_ref().map(|_| Lit::Take));
        stops
    }

    fn is_lit(&self, stop: &Lit) -> bool {
        match stop {
            Lit::Browse => self.browse_lit,
            Lit::Take => self.take.as_ref().is_some_and(|take| take.lit),
            Lit::Folder(device, path) => {
                let mut rows = self.groups.iter().flat_map(|group| &group.rows);
                rows.any(|row| row.lit && row.device.0 == *device && row.folder.path == *path)
            }
        }
    }

    /// Lights what was lit, or the first when that is gone.
    fn light(&mut self, lit: Option<&Lit>) {
        let stops = self.stops();
        let still = lit.filter(|lit| stops.contains(lit));
        let Some(lit) = still.or(stops.first()) else {
            return;
        };
        match lit {
            Lit::Browse => {
                self.browse_lit = true;
                (self.enter, self.look_in) = (self.browse.clone(), self.browse.clone());
            }
            Lit::Take => {
                if let Some(take) = &mut self.take {
                    take.lit = true;
                    self.enter = take.take.clone();
                }
            }
            Lit::Folder(device, path) => {
                let mut rows = self.groups.iter_mut().flat_map(|group| &mut group.rows);
                if let Some(row) =
                    rows.find(|row| row.device.0 == *device && row.folder.path == *path)
                {
                    row.lit = true;
                    (self.enter, self.look_in) = (row.press.clone(), row.look_in.clone());
                }
            }
        }
    }
}

/// Where folders can be listed from; nothing to choose where there is one
/// device.
fn places(
    choosing: &Choosing,
    hosts: &[&HostEntry],
    called: impl Fn(&HostEntry) -> String,
    found: &BTreeMap<Vec<u8>, u32>,
    of: &impl Fn(FoldersAct) -> Act,
) -> Vec<FolderPlace> {
    if hosts.len() < 2 {
        return Vec::new();
    }
    let everywhere = FolderPlace {
        device: None,
        name: String::new(),
        platform: None,
        shown: choosing.on.is_none(),
        reachable: true,
        found: None,
        show: Offer::Ready(of(FoldersAct::Open(None))),
    };
    let each = hosts.iter().map(|host| {
        let id = host.host_id().to_vec();
        FolderPlace {
            name: called(host),
            platform: Some(super::rules::platform(host)),
            shown: choosing.on.as_ref() == Some(&id),
            reachable: host.reachable(),
            found: found.get(&id).copied(),
            show: Offer::Ready(of(FoldersAct::Open(Some(ByteKey(id.clone()))))),
            device: Some(ByteKey(id)),
        }
    });
    [everywhere].into_iter().chain(each).collect()
}

/// Whether the folder is in a repository, where anybody has said.
pub(super) fn in_repository(folder: &Folder, host: Option<&HostEntry>) -> Option<bool> {
    folder.in_repository.or_else(|| {
        let mut listed = host?.folders.iter();
        let listed = listed.find(|at| at.path == folder.path)?;
        Some(listed.checkout.is_some())
    })
}
