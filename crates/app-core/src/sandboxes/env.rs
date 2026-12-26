//! The .env files this device's checkout of a repository has, and which of
//! them its sandboxes are to get.

use std::collections::BTreeMap;

use super::{EnvTick, words};
use crate::Offer;
use crate::kit::{Asked, Cx, Failure, ProfileId};

#[derive(Debug)]
pub(crate) struct EnvFiles {
    pub(crate) repository: String,
    asked: Option<Asked<wire::FindEnvFilesResponse>>,
    found: Option<Result<wire::FindEnvFilesResponse, Failure>>,
    /// What the person changed of what was picked for them.
    turned: BTreeMap<String, bool>,
}

impl EnvFiles {
    pub(crate) fn find(profile: &ProfileId, repository: String, cx: &mut Cx<'_>) -> Self {
        let find = wire::FindEnvFilesRequest {
            repository: repository.clone(),
        };
        Self {
            asked: Some(cx.profile(profile).ask(find)),
            repository,
            found: None,
            turned: BTreeMap::new(),
        }
    }

    pub(crate) fn settle(&mut self, cx: &mut Cx<'_>) {
        if let Some(came) = cx.landed(&mut self.asked) {
            self.found = Some(came);
        }
    }

    pub(crate) fn looking(&self) -> bool {
        self.found.is_none()
    }

    pub(super) fn failed(&self) -> Option<String> {
        let found = self.found.as_ref()?;
        found.as_ref().err().map(ToString::to_string)
    }

    fn files(&self) -> &[wire::FoundEnvFile] {
        match &self.found {
            Some(Ok(found)) => &found.files,
            _ => &[],
        }
    }

    pub(crate) fn has_script(&self) -> bool {
        matches!(&self.found, Some(Ok(found)) if found.has_script)
    }

    pub(crate) fn turn(&mut self, path: String, on: bool) {
        self.turned.insert(path, on);
    }

    fn on(&self, file: &wire::FoundEnvFile) -> bool {
        self.turned.get(&file.path).copied().unwrap_or(file.picked)
    }

    /// Those to share.
    pub(crate) fn picked(&self) -> Vec<String> {
        let picked = self.files().iter().filter(|file| self.on(file));
        picked.map(|file| file.path.clone()).collect()
    }

    pub(crate) fn ticks(&self, turn: impl Fn(String, bool) -> Offer) -> Vec<EnvTick> {
        let files = self.files().iter();
        files
            .map(|file| EnvTick {
                path: file.path.clone(),
                on: self.on(file),
                said: (!file.picked).then(|| words::LOOKS_LIKE_PRODUCTION.to_owned()),
                turn: turn(file.path.clone(), !self.on(file)),
            })
            .collect()
    }
}
