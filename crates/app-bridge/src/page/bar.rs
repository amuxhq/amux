//! The bar over a page as the native side takes it, to draw it the system's
//! own way.

use std::sync::Arc;

#[derive(Clone, uniffi::Record)]
pub struct DrawnBar {
    pub title: String,
    pub under: Option<String>,
    /// What is under the title is a path: where it is too long, its start goes.
    pub path: bool,
    /// Said before what is `under` the title.
    pub changed: Option<BarChanged>,
    /// The title stands large at the top of the page until it is scrolled.
    pub large: bool,
    /// The system's own search field is in it, for the list of agents.
    pub searches: bool,
    /// What the page does when it is pulled down from its beginning.
    pub pulls: Option<BarPull>,
    /// What a press on the title does.
    pub opens: Option<Arc<BarAct>>,
    /// What the way back leaves before the place itself.
    pub leaves: Option<Arc<BarAct>>,
    pub start: Vec<BarButton>,
    pub end: Vec<BarButton>,
    /// Under the bar: the agent that started this one. Android's stands on the
    /// page itself.
    pub parent: Option<BarParent>,
}

#[derive(Clone, uniffi::Record)]
pub struct BarParent {
    pub said: String,
    /// It or another of its family waits for the person.
    pub waits: bool,
    pub act: Option<Arc<BarAct>>,
}

/// What is on the page is read again.
#[derive(Clone, uniffi::Record)]
pub struct BarPull {
    pub act: Arc<BarAct>,
    /// It is being read, whoever asked for it.
    pub going: bool,
}

#[derive(Clone, uniffi::Record)]
pub struct BarChanged {
    pub added: u32,
    pub removed: u32,
}

#[derive(Clone, uniffi::Record)]
pub struct BarButton {
    pub shows: BarShows,
    pub name: String,
    /// Off where it has no choices either.
    pub act: Option<Arc<BarAct>>,
    /// In parts, with a line between them.
    pub choices: Vec<Vec<BarChoice>>,
}

#[derive(Clone, uniffi::Record)]
pub struct BarChoice {
    pub shows: BarShows,
    pub name: String,
    pub more: Option<String>,
    pub ticked: bool,
    /// It deletes something.
    pub warns: bool,
    /// It reads the clipboard. iOS lets a menu's own Paste do that without
    /// asking the person first.
    pub pastes: bool,
    /// Off without.
    pub act: Option<Arc<BarAct>>,
}

#[derive(Clone, uniffi::Enum)]
pub enum BarShows {
    /// By its name in `apps/icons`.
    Icon {
        name: String,
    },
    /// `picture` is empty where there is none.
    Account {
        name: String,
        picture: String,
        signed_in: bool,
    },
    Changed {
        of: BarChanged,
    },
}

/// Something the bar over a page can do, as long as the page is there.
#[derive(uniffi::Object)]
pub struct BarAct {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    /// The number of the page, and what is done there.
    pub(super) does: (u64, phone_ui::Do),
}

#[uniffi::export]
impl BarAct {
    /// On the main thread.
    pub fn act(&self) {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        super::drawn::does(self.does.0, self.does.1.clone());
    }
}
