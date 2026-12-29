//! How the window's columns share its width: the list, the chat, and the
//! tools beside it.
//!
//! In a window too narrow for all three at their widths the tools give way
//! to their narrowest first, then the list to its own, then the list steps
//! aside, so that the chat is always wide enough to read. Asked for there, it
//! has the chat's place until the person goes on to one. The lists of
//! devices and accounts are the only way to what is beside them, and stand
//! above it instead.

use app_desk::{DeskIntent, DeskScreen, Rail, SidebarAct};
use gui::window::Around;

use crate::Do;
use crate::theme::*;

/// The widths the person dragged the columns to, without the line at the
/// edge of each. The app keeps them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Widths {
    pub sidebar: f32,
    pub tools: f32,
}

impl Default for Widths {
    fn default() -> Self {
        Self {
            sidebar: 256.0,
            tools: 520.0,
        }
    }
}

const SIDEBAR_LEAST: f32 = 220.0;
const SIDEBAR_MOST: f32 = 420.0;
const TOOLS_MOST: f32 = 900.0;

/// How far to each side of its line an edge is grabbed.
pub const GRAB: f32 = 4.0;

impl Widths {
    /// With the list's edge dragged until its grip starts here.
    pub fn sidebar_to(self, x: f32) -> Self {
        let sidebar = (x + GRAB - RAIL_WIDTH).clamp(SIDEBAR_LEAST, SIDEBAR_MOST);
        Self { sidebar, ..self }
    }

    /// The same for the tools' edge, in a window this wide.
    pub fn tools_to(self, x: f32, window: f32) -> Self {
        let tools = (window - GAP - x - GRAB - 1.0).clamp(TOOLS_LEAST, TOOLS_MOST);
        Self { tools, ..self }
    }
}

/// The columns on screen, each with the line at its edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Columns {
    /// Nothing while the list is not on screen.
    pub sidebar: f32,
    /// There is room for the list, wanted or not.
    pub fits: bool,
    /// The list stands over the middle, having no room beside it.
    pub stacked: bool,
    /// The list has the middle's place, having no room beside it.
    pub alone: bool,
    /// Nothing while no tools are open.
    pub tools: f32,
    /// The chat has room beside the tools, wanted there or not.
    pub beside: bool,
    /// The tools stand over the chat.
    pub wide: bool,
    /// What the middle is left with.
    pub middle: f32,
}

impl Columns {
    pub fn of(desk: &DeskScreen, around: &Around, widths: Widths) -> Self {
        let tools = desk.frame.tools.as_ref().filter(|tools| tools.open);
        let open = tools.map(|tools| tools.wide);
        let window = around.width as f32 / around.scale;
        // These pages have no list beside them.
        let alone = matches!(desk.frame.rail, Rail::Sandboxes | Rail::Secrets);
        let on = desk.frame.sidebar.on && !alone;
        let columns = Self::share(window, on, open, widths);
        if columns.fits || !on {
            return columns;
        }
        match desk.frame.rail == Rail::Agents {
            false => Self {
                stacked: true,
                ..columns
            },
            true if desk.frame.sidebar.alone => Self {
                sidebar: window - RAIL_WIDTH - GAP,
                alone: true,
                middle: 0.0,
                ..columns
            },
            true => columns,
        }
    }

    /// `tools` is whether open ones are to stand over the chat. They do
    /// anyway in a window narrower than the least for both, as one is on a
    /// small screen where everything is large.
    fn share(window: f32, list: bool, tools: Option<bool>, widths: Widths) -> Self {
        let room = window - RAIL_WIDTH - GAP;
        let beside = room >= CHAT_LEAST + TOOLS_LEAST + 1.0;
        let wide = tools.is_some_and(|wide| wide || !beside);
        let middle = if wide { 0.0 } else { CHAT_LEAST };
        let least = tools.map_or(0.0, |_| TOOLS_LEAST + 1.0);
        let left = room - middle - least;
        // With room for only one of the chat and the tools there is none in
        // the title row for a list beside it either.
        let fits = left > SIDEBAR_LEAST && (tools.is_none() || beside);
        let sidebar = match list && fits {
            true => (widths.sidebar + 1.0).min(left),
            false => 0.0,
        };
        let tools = match tools {
            None => 0.0,
            Some(_) if wide => room - sidebar,
            Some(_) => (widths.tools + 1.0).min(room - sidebar - middle).max(least),
        };
        Self {
            sidebar,
            fits,
            stacked: false,
            alone: false,
            tools,
            beside,
            wide,
            middle: (room - sidebar - tools).max(0.0),
        }
    }

    /// What the core does not know yet: that the list of agents has no room
    /// beside the rest, or has it again.
    pub fn news(&self, desk: &DeskScreen) -> Option<Do> {
        let frame = &desk.frame;
        let listed = frame.windows.main && frame.rail == Rail::Agents;
        let other = listed && frame.sidebar.fits != self.fits;
        other.then(|| DeskIntent::Sidebar(SidebarAct::Fits(self.fits)).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_window_takes_from_the_tools_then_the_list_and_never_from_the_chat() {
        let widths = Widths::default();
        let share = |window, tools| Columns::share(window, true, tools, widths);
        let all = share(1400.0, Some(false));
        assert_eq!((all.sidebar, all.tools), (257.0, 521.0));
        let less = share(1100.0, Some(false));
        assert_eq!((less.sidebar, less.middle), (257.0, CHAT_LEAST));
        assert_eq!(less.tools, 1100.0 - 58.0 - 257.0 - CHAT_LEAST);
        let least = share(1010.0, Some(false));
        assert_eq!((least.tools, least.middle), (341.0, CHAT_LEAST));
        assert_eq!(least.sidebar, 231.0);
        let aside = share(999.0, Some(false));
        assert!(!aside.fits);
        assert_eq!((aside.sidebar, aside.tools), (0.0, 521.0));
        // As narrow as the window goes, with tools and without.
        let smallest = share(52.0 + 380.0 + 341.0 + 6.0, Some(false));
        assert_eq!((smallest.middle, smallest.tools), (CHAT_LEAST, 341.0));
        assert_eq!(share(52.0 + 380.0 + 6.0, None).middle, CHAT_LEAST);
        // Narrower still there is room for one of the two.
        let less = share(640.0, Some(false));
        assert_eq!((less.beside, less.wide, less.sidebar), (false, true, 0.0));
        assert_eq!(less.tools, 640.0 - 58.0);
        let wide = share(1100.0, Some(true));
        assert_eq!((wide.middle, wide.sidebar), (0.0, 257.0));
    }
}
