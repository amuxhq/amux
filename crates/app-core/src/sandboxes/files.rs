//! The files Git does not have in this device's checkout of a repository, and
//! which of them its sandboxes are to get.

use std::collections::BTreeMap;

use super::view::AddsFile;
use super::{FileTick, words};
use crate::Offer;
use crate::kit::{Asked, Cx, Edit, Failure, Field, ProfileId};

/// What a person changed of what was picked for them, by a file's path.
pub(crate) type Turned = BTreeMap<String, bool>;

#[derive(Debug)]
pub(crate) struct RepositoryFiles {
    pub(crate) repository: String,
    asked: Option<Asked<wire::FindFilesResponse>>,
    found: Option<Result<wire::FindFilesResponse, Failure>>,
    pub(crate) turned: Turned,
    /// Files they named themselves, being looked at.
    adding: Vec<Option<Asked<wire::FindFileResponse>>>,
    /// Why the last of those cannot be shared.
    not_added: Option<String>,
    typed: Field,
}

impl RepositoryFiles {
    /// `turned` is what the person changed when these were looked for before.
    pub(crate) fn find(
        profile: &ProfileId,
        repository: String,
        turned: Turned,
        cx: &mut Cx<'_>,
    ) -> Self {
        let find = wire::FindFilesRequest {
            repository: repository.clone(),
        };
        // One they named themselves is not among those that are found.
        let on = turned.iter().filter(|(_, on)| **on);
        let on = on.map(|(path, _)| path.clone()).collect();
        let mut files = Self {
            asked: Some(cx.profile(profile).ask(find)),
            repository,
            found: None,
            turned,
            adding: Vec::new(),
            not_added: None,
            typed: Field::default(),
        };
        files.add(profile, on, cx);
        files
    }

    pub(crate) fn settle(&mut self, cx: &mut Cx<'_>) {
        if let Some(came) = cx.landed(&mut self.asked) {
            self.found = Some(came);
        }
        // Those named are put among those found.
        if self.found.is_none() {
            return;
        }
        for asked in &mut self.adding {
            match (cx.landed(asked), &mut self.found) {
                (Some(Ok(wire::FindFileResponse { file: Some(file) })), Some(Ok(found))) => {
                    self.turned.insert(file.path.clone(), true);
                    if found.files.iter().all(|held| held.path != file.path) {
                        found.files.push(file);
                    }
                }
                (Some(Err(why)), _) => self.not_added = Some(why.to_string()),
                _ => {}
            }
        }
        self.adding.retain(Option::is_some);
    }

    pub(crate) fn looking(&self) -> bool {
        self.found.is_none()
    }

    /// Whether what there is to share is known.
    pub(crate) fn settled(&self) -> bool {
        !self.looking() && self.adding.is_empty()
    }

    pub(crate) fn failed(&self) -> Option<String> {
        let found = self.found.as_ref()?;
        let failed = found.as_ref().err().map(ToString::to_string);
        failed.or_else(|| self.not_added.clone())
    }

    fn files(&self) -> &[wire::FoundFile] {
        match &self.found {
            Some(Ok(found)) => &found.files,
            _ => &[],
        }
    }

    pub(crate) fn turn(&mut self, path: String, on: bool) {
        self.turned.insert(path, on);
    }

    fn on(&self, file: &wire::FoundFile) -> bool {
        let turned = self.turned.get(&file.path).copied();
        turned.unwrap_or(file.unpicked_because.is_empty())
    }

    pub(super) fn typed(&mut self, edit: Edit) {
        self.not_added = None;
        self.typed.edit(edit);
    }

    pub(super) fn add_typed(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let path = self.typed.words().text.trim().to_owned();
        if !path.is_empty() {
            self.typed = Field::default();
            self.add(profile, vec![path], cx);
        }
    }

    /// Adds files of the checkout the person named, once each is seen to be
    /// one that can be shared.
    pub(crate) fn add(&mut self, profile: &ProfileId, paths: Vec<String>, cx: &mut Cx<'_>) {
        self.not_added = None;
        for path in paths {
            let find = wire::FindFileRequest {
                repository: self.repository.clone(),
                path,
            };
            self.adding.push(Some(cx.profile(profile).ask(find)));
        }
    }

    /// How one is added; not where this device has no checkout to add from.
    pub(crate) fn adds(&self) -> Option<AddsFile> {
        let found = self.found.as_ref()?.as_ref().ok()?;
        (!found.root.is_empty()).then(|| AddsFile {
            root: found.root.clone(),
            given: self.typed.given(),
        })
    }

    /// Those to share.
    pub(crate) fn picked(&self) -> Vec<String> {
        let picked = self.files().iter().filter(|file| self.on(file));
        picked.map(|file| file.path.clone()).collect()
    }

    pub(crate) fn ticks(&self, turn: impl Fn(String, bool) -> Offer) -> Vec<FileTick> {
        let files = self.files().iter();
        files
            .map(|file| FileTick {
                path: file.path.clone(),
                on: self.on(file),
                said: Some(file.unpicked_because.clone()).filter(|it| !it.is_empty()),
                turn: turn(file.path.clone(), !self.on(file)),
            })
            .collect()
    }

    /// Said where there is nothing to tick.
    pub(super) fn nothing_found(&self) -> String {
        let name = words::repository(&self.repository);
        match self.adds() {
            Some(_) => format!("{name} has no .env file here, or any other amux knows of."),
            None => format!(
                "This device has no checkout of {name} that amux knows of. On a computer that \
                 has one, add its folder in Settings, under Repositories."
            ),
        }
    }
}
