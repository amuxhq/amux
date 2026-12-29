//! The terminal client's storybook: named whole screens, each drawn by the
//! client itself over devices that run in memory.
//!
//! A story is one whole screen a person reaches, in one state that changes
//! how the screen is put together; one piece in one variant (a row kind, an
//! ask card, a message inside an otherwise identical screen) is a component
//! golden in `crate::goldens` instead. Which stories there are, their order
//! and what each shows is `tests/stories.json`, the list the phone's
//! storybook is held to as well: [`all`] draws exactly its terminal
//! stories, in its order, and a test fails when the two differ.
//!
//! Each story builds its devices, agents and accounts with app-world, runs
//! amux's own daemon and agent code on them, and puts a person at the
//! terminal (`crate::seen`) who presses what a person would to get there. The
//! first segment of a name is its group.

use std::any::Any;
use std::sync::LazyLock;

use app_world::shown;
use ratatui::Frame;
use ratatui::layout::Rect;
use serde::Deserialize;
use tui::Theme;

use crate::seen::Seen;

/// The storybook the clients are held to.
const LIST: &str = include_str!("../../../tests/stories.json");

#[derive(Deserialize)]
struct List {
    stories: Vec<Listed>,
}

/// One story of the list.
#[derive(Deserialize)]
pub struct Listed {
    pub name: String,
    pub shows: String,
    pub clients: Vec<String>,
}

static LISTED: LazyLock<Vec<Listed>> = LazyLock::new(|| {
    serde_json::from_str::<List>(LIST)
        .unwrap_or_else(|error| panic!("tests/stories.json: {error}"))
        .stories
});

/// The list's terminal stories, in its order.
pub fn listed() -> impl Iterator<Item = &'static Listed> {
    LISTED
        .iter()
        .filter(|story| story.clients.iter().any(|client| client == "terminal"))
}

/// A story's world with the person at the terminal in it, and what else
/// must stay open for the screen to stay as it is: another device's app
/// half way through pairing.
pub struct Shown {
    /// On the heap: a world is large, and a thread's stack holds many.
    pub seen: Box<Seen>,
    keep: Vec<Box<dyn Any>>,
}

impl From<Seen> for Shown {
    fn from(seen: Seen) -> Self {
        Self {
            seen: Box::new(seen),
            keep: Vec::new(),
        }
    }
}

impl Shown {
    fn keeping(mut self, app: impl Any) -> Self {
        self.keep.push(Box::new(app));
        self
    }
}

pub struct Story {
    pub id: &'static str,
    /// What the story shows, in a sentence, as the list says.
    pub shows: &'static str,
    /// Longer than any screen: a capture also draws it whole, as tall as
    /// it runs, so every line of it can be read.
    pub whole: bool,
    build: fn(Theme) -> Shown,
}

impl Story {
    /// The story's group: the first segment of its name.
    pub fn group(&self) -> &'static str {
        self.id.split('.').next().unwrap_or(self.id)
    }

    /// The screen, made afresh.
    pub fn scene(&self) -> Scene {
        Scene {
            build: self.build,
            shown: None,
        }
    }
}

/// One whole screen, ready to draw at any size. Its world is built the
/// first time it is drawn, and again for another palette, since a
/// terminal's palette is chosen as it starts.
pub struct Scene {
    build: fn(Theme) -> Shown,
    shown: Option<(Theme, Shown)>,
}

impl Scene {
    pub fn draw(&mut self, frame: &mut Frame<'_>, area: Rect, theme: Theme) {
        if self.shown.as_ref().map(|(was, _)| *was) != Some(theme) {
            self.shown = Some((theme, (self.build)(theme)));
        }
        let Some((_, shown)) = self.shown.as_mut() else {
            return;
        };
        shown.seen.resize(area.width, area.height);
        let drawn = shown.seen.draw();
        let buffer = frame.buffer_mut();
        for y in 0..area.height {
            for x in 0..area.width {
                buffer[(area.x + x, area.y + y)] = drawn[(x, y)].clone();
            }
        }
    }
}

/// A story the list's terminal stories name, with what the list says it
/// shows; a name the list lacks is a mistake here.
fn story(id: &'static str, build: fn(Theme) -> Shown) -> Story {
    let shows = listed()
        .find(|listed| listed.name == id)
        .unwrap_or_else(|| panic!("{id} is not a terminal story in tests/stories.json"));
    Story {
        id,
        shows: &shows.shows,
        whole: false,
        build,
    }
}

/// A [`story`] longer than any screen, captured whole as well.
fn whole(id: &'static str, build: fn(Theme) -> Shown) -> Story {
    Story {
        whole: true,
        ..story(id, build)
    }
}

pub(crate) mod chats;
pub use chats::big_review;
mod homes;
mod keys;
mod pages;
mod sandboxes;
mod secrets;
mod setup;
mod world;

/// Every story, in the order the storybook steps through them: the list's.
pub fn all() -> Vec<Story> {
    vec![
        // Setting up.
        story("onboarding.welcome", setup::welcome),
        story("onboarding.welcome-rename", setup::welcome_rename),
        story("onboarding.pair", setup::pair),
        story("onboarding.pair-cant-find", setup::pair_cant_find),
        story(
            "onboarding.pair-through-account",
            setup::pair_through_account,
        ),
        story(
            "onboarding.pair-account-first-tailscale",
            setup::pair_account_first_tailscale,
        ),
        story("onboarding.pair-free-plan", setup::pair_free_plan),
        story("onboarding.pair-over-ssh", setup::pair_over_ssh),
        story("onboarding.pairing", setup::pairing),
        story("onboarding.pair-asked", setup::pair_asked),
        story("onboarding.paired", setup::paired),
        story("onboarding.sign-in", setup::sign_in),
        story("onboarding.sign-in-waiting", setup::sign_in_waiting),
        story("onboarding.sign-in-unopened", setup::sign_in_unopened),
        story("onboarding.welcome-over-ssh", setup::welcome_over_ssh),
        story("onboarding.account-over-ssh", setup::account_over_ssh),
        story("onboarding.sign-in-over-ssh", setup::sign_in_over_ssh),
        story("onboarding.sign-in-offer", setup::sign_in_offer),
        story("onboarding.sign-in-phone", setup::sign_in_phone),
        story("onboarding.repositories", setup::repositories),
        story("onboarding.repositories-add", setup::repositories_add),
        story("onboarding.home-cards", setup::home_cards),
        // The agent list.
        story("fleet.first-run", homes::first_run),
        story("fleet.busy", homes::busy),
        story("fleet.filter", homes::filter),
        story("fleet.no-matches", homes::no_matches),
        story("fleet.settle", homes::settle),
        story("fleet.delete", homes::delete),
        story("fleet.rename", homes::rename),
        story("fleet.finish-setup", homes::finish_setup),
        // Devices.
        story("hosts.list", homes::hosts),
        story("hosts.tools", homes::hosts_tools),
        story("hosts.sign-in", homes::hosts_sign_in),
        story("hosts.sign-in-code", homes::hosts_sign_in_code),
        story("hosts.sign-in-locked", homes::hosts_sign_in_locked),
        story("hosts.empty", homes::hosts_empty),
        // Adding a machine over SSH.
        story("add.machine", homes::add_machine),
        story("add.question", homes::add_question),
        story("add.steps", homes::add_steps),
        story("add.failed", homes::add_failed),
        story("add.done", homes::add_done),
        story("add.done-computer", homes::add_done_computer),
        // Usage.
        whole("usage.overview", pages::usage_overview),
        whole("usage.account", pages::usage_account),
        whole("usage.sandboxes", pages::usage_sandboxes),
        story("usage.today", pages::usage_today),
        story("usage.no-limits", pages::usage_no_limits),
        story("usage.blocked", pages::usage_blocked),
        // Sandboxes.
        story("sandboxes.notice", sandboxes::notice),
        whole("sandboxes.page", sandboxes::page),
        story("sandboxes.repository", sandboxes::repository),
        story("sandboxes.forget-set-up", sandboxes::forget_set_up),
        story("sandboxes.delete-all", sandboxes::delete_all),
        story("sandboxes.none", sandboxes::none),
        story("sandboxes.left-over", sandboxes::left_over),
        story("sandboxes.disconnect", sandboxes::disconnect),
        story("sandboxes.new", sandboxes::new),
        story("sandboxes.new-from", sandboxes::new_from),
        story("sandboxes.new-from-outside", sandboxes::new_from_outside),
        story("sandboxes.new-places", sandboxes::new_places),
        story("sandboxes.new-connect", sandboxes::new_connect),
        story("sandboxes.new-where", sandboxes::new_where),
        story("sandboxes.new-signed-out", sandboxes::new_signed_out),
        story("sandboxes.new-first", sandboxes::new_first),
        story("sandboxes.new-ready", sandboxes::new_ready),
        story("sandboxes.choose-repository", sandboxes::choose_repository),
        story("sandboxes.share-files", sandboxes::share_files),
        story("sandboxes.connect-pro", sandboxes::connect_pro),
        story("sandboxes.edit-file", sandboxes::edit_file),
        story("sandboxes.personal", sandboxes::personal),
        story("sandboxes.import", sandboxes::import),
        story("sandboxes.connect", sandboxes::connect),
        story("sandboxes.connect-typed", sandboxes::connect_typed),
        story("sandboxes.connect-refused", sandboxes::connect_refused),
        story("sandboxes.sign-in", sandboxes::sign_in),
        story("sandboxes.sign-in-code", sandboxes::sign_in_code),
        story("sandboxes.set-up", sandboxes::set_up),
        story("sandboxes.set-up-change", sandboxes::set_up_change),
        story("sandboxes.add-key", sandboxes::add_key),
        story("sandboxes.set-up-ready", sandboxes::set_up_ready),
        story("sandboxes.set-up-script", sandboxes::set_up_script),
        story("sandboxes.chat-memory", sandboxes::chat_memory),
        story("sandboxes.chat-waits", sandboxes::chat_waits),
        story("sandboxes.chat-offline", sandboxes::chat_offline),
        story(
            "sandboxes.chat-getting-ready",
            sandboxes::chat_getting_ready,
        ),
        story(
            "sandboxes.chat-never-answered",
            sandboxes::chat_never_answered,
        ),
        story("sandboxes.chat-pro", sandboxes::chat_pro),
        story(shown::STARTS[0].0, sandboxes::chat_starts::<0>),
        story(shown::STARTS[1].0, sandboxes::chat_starts::<1>),
        story(shown::STARTS[2].0, sandboxes::chat_starts::<2>),
        story(shown::STARTS[3].0, sandboxes::chat_starts::<3>),
        story(shown::STARTS[4].0, sandboxes::chat_starts::<4>),
        story(shown::STARTS[5].0, sandboxes::chat_starts::<5>),
        story(shown::STARTS[6].0, sandboxes::chat_starts::<6>),
        story(shown::STARTS[7].0, sandboxes::chat_starts::<7>),
        story(shown::TOOLS[0].0, sandboxes::tool::<0>),
        story(shown::TOOLS[2].0, sandboxes::tool::<2>),
        story("sandboxes.list", sandboxes::list),
        story("sandboxes.delete", sandboxes::delete),
        story("sandboxes.lost", sandboxes::lost),
        story("sandboxes.replace", sandboxes::replace),
        story("sandboxes.this-computer", sandboxes::this_computer),
        story(
            "sandboxes.this-computer-set-up",
            sandboxes::this_computer_set_up,
        ),
        story("sandboxes.this-computer-on", sandboxes::this_computer_on),
        story(
            "sandboxes.this-computer-change",
            sandboxes::this_computer_change,
        ),
        story(
            "sandboxes.this-computer-turn-off",
            sandboxes::this_computer_turn_off,
        ),
        whole("sandboxes.computers", sandboxes::computers),
        story("sandboxes.computer-set-up", sandboxes::computer_set_up),
        story(
            "sandboxes.computer-wrong-password",
            sandboxes::computer_wrong_password,
        ),
        story("sandboxes.computer-begun", sandboxes::computer_begun),
        story(
            "sandboxes.computer-administrator",
            sandboxes::computer_administrator,
        ),
        story("sandboxes.computer-change", sandboxes::computer_change),
        story("sandboxes.computer-turn-off", sandboxes::computer_turn_off),
        story("sandboxes.new-computer", sandboxes::new_computer),
        story("secrets.page", secrets::page),
        story("secrets.none", secrets::none),
        story("secrets.stranded", secrets::stranded),
        story("secrets.removed", secrets::removed),
        story("secrets.no-vault", secrets::no_vault),
        story("secrets.is-it-yours", secrets::is_it_yours),
        story("secrets.add", secrets::add),
        story("secrets.add-refused", secrets::add_refused),
        story("secrets.replace", secrets::replace),
        story("secrets.delete", secrets::delete),
        story("keys.paste", keys::paste),
        story("keys.pasted", keys::pasted),
        story("keys.paste-two", keys::paste_two),
        story("keys.change", keys::change),
        story("keys.several", keys::several),
        story("keys.command", keys::command),
        story("keys.typed", keys::typed),
        story("keys.new-site", keys::new_site),
        story("keys.elsewhere", keys::elsewhere),
        story("keys.reading", keys::reading),
        story("keys.doing", keys::doing),
        story("keys.asked", keys::asked_with_it),
        story("keys.locked", keys::locked),
        story("keys.fleet", keys::fleet),
        // Pairing.
        story("pair.compare", homes::pair_compare),
        story("pair.nobody", homes::pair_nobody),
        story("pair.nobody-over-ssh", homes::pair_nobody_over_ssh),
        story("pair.asked", homes::pair_asked),
        story("pair.asked-open", homes::pair_asked_open),
        whole("pair.add", homes::pair_add),
        // A new agent.
        story("new-agent.claude", homes::new_agent),
        story("new-agent.browsing", homes::new_agent_browsing),
        story("new-agent.path", homes::new_agent_path),
        story("new-agent.agents", homes::new_agent_agents),
        // Chats.
        story("chat.loading", chats::loading),
        story("chat.working", chats::working),
        story("chat.conversation", chats::conversation),
        whole("chat.markdown", chats::markdown),
        story("chat.formatted", chats::formatted),
        story("chat.asking", chats::asking),
        story("chat.subagents", chats::subagents),
        story("chat.subagent", chats::subagent),
        story("chat.plan", chats::plan),
        story("chat.queued", chats::queued),
        story("chat.acp", chats::acp),
        story("chat.acp-permission", chats::acp_permission),
        story("chat.acp-form", chats::acp_form),
        story("chat.acp-queued", chats::acp_queued),
        story("chat.acp-ended", chats::acp_ended),
        story("chat.away", chats::away),
        story("chat.exited", chats::exited),
        story("chat.signed-out", chats::signed_out),
        story("chat.worktree", sandboxes::chat_worktree),
        story("chat.overview", chats::overview),
        story("chat.overview-stop", chats::overview_stop),
        story("chat.settings", chats::settings),
        story("chat.commands", chats::commands),
        story("chat.commands-typed", chats::commands_typed),
        story("chat.permissions", chats::permissions),
        // Review.
        story("review.page", chats::review_page),
        story("review.full", chats::review_full),
        story("review.since-last", chats::review_since_last),
        story("review.drafts-stale", chats::review_drafts_stale),
        story("review.empty", chats::review_empty),
        story("review.round", chats::review_round),
        story("review.offer", chats::review_offer),
        story("review.search", chats::review_search),
        story("review.beside", chats::review_beside),
        // Files.
        story("files.tree", chats::files_tree),
        story("files.full", chats::files_full),
        story("files.offline", chats::files_offline),
        story("files.refused", chats::files_refused),
        story("file.page", chats::file_page),
        // Settings.
        story("settings.machine", pages::settings_machine),
        story("settings.machine-signed-out", pages::settings_signed_out),
        story("settings.nightly", pages::settings_nightly),
        // Reporting a problem.
        story("report.ready", pages::report_ready),
    ]
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use tui::ColorMode;

    use super::*;

    /// The storybook is the list's terminal stories, by the list's names
    /// and in its order; a difference is named.
    #[test]
    fn the_stories_are_the_lists_terminal_stories_in_its_order() {
        let ours: Vec<&str> = all().iter().map(|story| story.id).collect();
        let listed: Vec<&str> = listed().map(|story| story.name.as_str()).collect();
        let missing: Vec<&&str> = listed.iter().filter(|name| !ours.contains(name)).collect();
        let unlisted: Vec<&&str> = ours.iter().filter(|id| !listed.contains(id)).collect();
        assert!(
            missing.is_empty() && unlisted.is_empty(),
            "tests/stories.json lists terminal stories the storybook lacks: {missing:?}; \
             the storybook has stories the list does not give the terminal: {unlisted:?}"
        );
        if let Some(at) = (0..ours.len()).find(|&at| ours[at] != listed[at]) {
            panic!(
                "story {} is {} in the storybook but {} in tests/stories.json",
                at + 1,
                ours[at],
                listed[at]
            );
        }
    }

    /// Every story draws at every size the storybook offers, in both
    /// shipped palettes; names are unique and each group is contiguous, so
    /// stepping by group visits every story once. A scene is built once a
    /// palette and drawn at each size, as the storybook resizes it, and
    /// the stories are shared among threads, since each builds a world.
    #[test]
    fn every_story_draws_at_every_size() {
        let stories = all();
        let mut seen = std::collections::BTreeSet::new();
        let mut groups: Vec<&str> = Vec::new();
        for story in &stories {
            assert!(seen.insert(story.id), "{} is named twice", story.id);
            if groups.last() != Some(&story.group()) {
                assert!(
                    !groups.contains(&story.group()),
                    "{}'s group is split",
                    story.id
                );
                groups.push(story.group());
            }
        }
        let threads = std::thread::available_parallelism().map_or(4, usize::from);
        let per_thread = stories.len().div_ceil(threads);
        std::thread::scope(|scope| {
            for some in stories.chunks(per_thread) {
                std::thread::Builder::new()
                    .stack_size(64 << 20)
                    .spawn_scoped(scope, move || some.iter().for_each(draws_at_every_size))
                    .expect("a thread starts");
            }
        });
    }

    fn draws_at_every_size(story: &Story) {
        for theme in [
            Theme::dark(ColorMode::TrueColor),
            Theme::light(ColorMode::TrueColor),
        ] {
            let mut scene = story.scene();
            for (width, height) in [(80, 24), (110, 34), (60, 24), (200, 60)] {
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal
                    .draw(|frame| scene.draw(frame, frame.area(), theme))
                    .unwrap();
            }
        }
    }
}
