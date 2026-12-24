//! The pictures people have on their accounts, by their addresses. The app
//! fetches each once; until it is here, or where there is none, an account
//! is drawn by its first letter.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use app_core::accounts::ProfileLine;
use app_desk::DeskScreen;
use gui::paint::Pixels;

use crate::pictures::read;

/// The longest side one is kept at: the largest is drawn 28 points wide.
const LONGEST: u32 = 84;

#[derive(Default)]
pub struct Faces {
    asked: HashSet<String>,
    here: HashMap<String, Arc<Pixels>>,
}

/// One that was fetched and read, by its address.
pub struct Face {
    url: String,
    pixels: Arc<Pixels>,
}

impl Face {
    /// It takes a while. Nothing where this is no picture.
    pub fn read(url: String, bytes: &[u8]) -> Option<Self> {
        let pixels = read(bytes, LONGEST)?;
        Some(Self { url, pixels })
    }
}

impl Faces {
    /// The addresses of those this screen has accounts for, each said once.
    pub fn wanted(&mut self, desk: &DeskScreen) -> Vec<String> {
        let all = desk.pages.accounts.iter().flat_map(|it| &it.accounts);
        let front = desk.pages.account.iter().map(|it| &it.account);
        let urls = all.chain(front).map(|line| &line.picture_url);
        let urls = urls.filter(|url| url.starts_with("https://"));
        let new = urls.filter(|url| self.asked.insert((*url).clone()));
        new.cloned().collect()
    }

    pub fn put(&mut self, face: Face) {
        self.here.insert(face.url, face.pixels);
    }

    pub(crate) fn of(&self, line: &ProfileLine) -> Option<&Arc<Pixels>> {
        self.here.get(&line.picture_url)
    }
}
