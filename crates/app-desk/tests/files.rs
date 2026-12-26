//! Looking through the files on a device, and bringing them here.

use std::fs;
use std::sync::Arc;

use app_core::devices::DevicesAct;
use app_core::feed::FeedAct;
use app_core::files::{
    FileAct, FileAt, FileContent, FileFind, FileShows, FileView, FilesAct, FilesOf, FilesPane,
    FindAct, FindView, Finder, LineRange, Listing,
};
use app_core::kit::{ChatId, CopySaid, CopyStep, Effect, HostNews, KeysTarget, Kind, Offer};
use app_core::new_agent::RunsIn;
use app_core::{Act, FieldId, FilesProblem, FolderRow, FolderRowOf, LinesChanged, Why};
use app_desk::{DeskIntent, Shows, ToolsAct};
use app_world::{Machine, World};
use ui_format::{AttachmentView, FileLink, FoundRun};
use wire::ByteKey;

use crate::support::{Desk, far_away};

const LOGIN: &str = "fn login() {\n    check();\n}\n\nfn check() {}\n";

/// A repository on another device, with an agent working in one folder of
/// it, whose chat is open.
fn looking() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    let agent = repository(studio);
    w.pair(studio, laptop);
    Desk::open_at(w, studio, laptop, agent)
}

/// The same, with the files on screen.
fn with_files() -> Desk {
    let mut desk = looking();
    desk.show_files();
    desk
}

/// An agent at work in a folder that is in no repository, on another
/// device: where nothing turns on what Git says, which takes its time.
fn reading() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    let agent = in_a_folder(studio);
    w.pair(studio, laptop);
    Desk::open_at(w, studio, laptop, agent)
}

/// The same, all on the device the person is at.
fn reading_here() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let agent = in_a_folder(studio);
    Desk::open_at(w, studio, studio, agent)
}

/// The same, with the files on screen.
fn reading_files() -> Desk {
    let mut desk = reading();
    desk.show_files();
    desk
}

/// Files in no repository, and an agent at work in `~/code/src`.
fn in_a_folder(studio: Machine) -> ui_state::AgentKey {
    write_code(studio);
    studio.agent_in("fix-login", "~/code/src")
}

/// The same files made a repository, the agent at work in the same folder.
fn repository(studio: Machine) -> ui_state::AgentKey {
    write_code(studio);
    studio.write("code/README.md", "# Code\n");
    studio.repo("code");
    studio.agent_in("fix-login", "~/code/src")
}

fn write_code(studio: Machine) {
    let notes = "# Notes\n\nLogging in is in [login](../src/login.rs).\n";
    studio.write("code/docs/notes.md", notes);
    studio.write("code/src/login.rs", LOGIN);
    studio.write("code/src/main.rs", "fn main() {}\n");
    studio.write("code/src/web/page.ts", "export {};\n");
}

impl Desk {
    fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn show_files(&mut self) {
        self.go(self.tools(ToolsAct::Open(Shows::Files)));
    }

    fn tools(&self, act: ToolsAct) -> DeskIntent {
        DeskIntent::Tools(self.chat.clone(), act)
    }

    /// What the tabs beside the chat show, the one in front first.
    fn tabs(&self) -> Vec<Shows> {
        let frame = &self.app.screen().frame;
        let tabs = frame.tools.as_ref().map_or(&[][..], |tools| &tools.tabs);
        let (front, rest): (Vec<_>, Vec<_>) = tabs.iter().partition(|tab| tab.front);
        let tabs = front.into_iter().chain(rest);
        tabs.map(|tab| tab.shows.clone()).collect()
    }

    fn close_files(&mut self) {
        let frame = &self.app.screen().frame;
        let tabs = &frame.tools.as_ref().expect("the chat is on screen").tabs;
        let tab = tabs.iter().find(|tab| tab.shows == Shows::Files);
        let close = tab.expect("files are open").close.clone();
        self.app.press(&close);
        self.w.settle();
    }

    fn of(&self) -> FilesOf {
        FilesOf::Agent(self.chat.clone())
    }

    /// The studio's own files, from its home.
    fn of_studio(&self) -> FilesOf {
        FilesOf::Device {
            profile: ByteKey(self.here.profile()),
            host: ByteKey(self.studio.host_id()),
        }
    }

    fn show_studio(&mut self) {
        let files = DevicesAct::Files(ByteKey(self.studio.host_id()));
        self.go(Act::Devices(ByteKey(self.here.profile()), files));
    }

    fn looked(&self) -> &FilesPane {
        self.looked_at(&self.of())
    }

    fn looked_at(&self, of: &FilesOf) -> &FilesPane {
        let files = self.app.screen().files.get(of);
        files.expect("its files are on screen")
    }

    fn file_act(&mut self, act: FilesAct) {
        self.go(Act::Files(self.of(), act));
    }

    /// Where a path under the studio's home is.
    fn at(&self, path: &str) -> String {
        let mut out = self.studio.home();
        for part in path.split('/').filter(|part| !part.is_empty()) {
            out.push(part);
        }
        out.to_str().expect("it is text").to_owned()
    }

    fn press_folder(&mut self, path: &str) {
        let path = self.at(path);
        self.file_act(FilesAct::Toggle(path));
    }

    fn tree(&self) -> Vec<String> {
        drawn(&self.looked().rows[&Listing::Tree])
    }

    fn open_link(&mut self, link: FileLink) {
        self.file_act(FilesAct::Open { link, aside: false });
    }

    fn open_file(&mut self, path: &str) {
        self.open_link(FileLink::whole(path));
    }

    fn file(&self) -> &FileView {
        let open = &self.looked().open;
        assert_eq!(open.len(), 1, "one file is open: {open:?}");
        &open[0]
    }

    fn on_file(&mut self, act: FileAct) {
        let id = self.file().id;
        self.file_act(FilesAct::File(id, act));
    }

    fn content(&self) -> Arc<FileContent> {
        let id = match &self.file().shows {
            FileShows::Lines(id) | FileShows::Prose(id) => id.clone(),
            FileShows::Picture { content, .. } => content.clone(),
            shows => panic!("it has no contents: {shows:?}"),
        };
        self.app.beside(|core| core.file(&id)).expect("it is held")
    }

    /// The text of the file on screen.
    fn reads(&self) -> String {
        self.content().text().to_owned()
    }

    fn find(&mut self, at: &Finder, act: FindAct) {
        self.file_act(FilesAct::Find(at.clone(), act));
    }

    /// Opens the search of the files and types, with no time passing.
    fn search(&mut self, words: &str) {
        let at = Finder::In(Listing::Tree);
        self.find(&at, FindAct::Open);
        self.type_search(&at, words);
    }

    fn type_search(&mut self, at: &Finder, words: &str) {
        let field = FieldId::FindFiles(self.of(), at.clone());
        self.app.type_into(&field, words);
        self.w.settle();
    }

    fn found(&self) -> &FindView {
        let finds = &self.looked().finds;
        assert_eq!(finds.len(), 1, "one search is open: {finds:?}");
        &finds[0]
    }

    fn names_found(&self) -> Vec<String> {
        let files = self.found().found.files.iter();
        files.map(|file| text(&file.name)).collect()
    }

    /// The lines found, each with its file and its number.
    fn lines_found(&self) -> Vec<String> {
        let files = self.found().found.text.iter();
        let lines = files.flat_map(|file| {
            let lines = file.lines.iter();
            lines.map(move |line| format!("{}:{} {}", file.name, line.line, text(&line.runs)))
        });
        lines.collect()
    }

    fn cut(&mut self) {
        self.w.cut(self.studio, self.here);
        self.w.settle();
    }

    fn mend(&mut self) {
        self.w.mend(self.studio, self.here);
        self.w.settle();
    }

    /// The agent's turn ends, and its device says what it has changed.
    fn agent_changed(&mut self, path: &str, text: &str) {
        self.studio.write(path, text);
        self.agent_says("done");
    }
}

/// Rows as they read: deeper ones further in, an open folder with "v", a
/// closed one with ">", what Git ignores in brackets, and a folder that
/// holds a change with "*".
fn drawn(rows: &[app_core::kit::Shared<FolderRow>]) -> Vec<String> {
    let rows = rows.iter().map(|row| {
        let of = match &row.of {
            FolderRowOf::Folder { open: true } => format!("v {}", row.name),
            FolderRowOf::Folder { open: false } => format!("> {}", row.name),
            FolderRowOf::File { .. } | FolderRowOf::Other => row.name.clone(),
            said => format!("{said:?}"),
        };
        let name = match row.ignored {
            true => format!("({of})"),
            false => of,
        };
        let changed = row.changed;
        let changed = changed.map(|lines| format!(" +{} -{}", lines.added, lines.removed));
        let inside = if row.changed_inside { " *" } else { "" };
        let deep = "  ".repeat(row.depth as usize);
        format!("{deep}{name}{}{inside}", changed.unwrap_or_default())
    });
    rows.collect()
}

fn text(runs: &[FoundRun]) -> String {
    runs.iter().map(|run| run.text.as_str()).collect()
}

fn line(path: &str, line: u32) -> FileLink {
    FileLink {
        line: Some(line),
        ..FileLink::whole(path)
    }
}

// --- looking through folders ------------------------------------------------------

#[test]
fn files_start_at_the_top_of_the_agents_repository_open_down_to_its_folder() {
    let desk = with_files();
    let rows = [
        "> docs",
        "v src",
        "  > web",
        "  login.rs",
        "  main.rs",
        "README.md",
    ];
    assert_eq!(desk.tree(), rows);
    assert_eq!(desk.looked().folders[0].name, "code");
}

#[test]
fn an_agent_in_no_repository_has_its_own_folder() {
    let mut desk = far_away();
    let notes = desk.studio;
    notes.write("plans/today.txt", "sleep\n");
    let agent = notes.agent_in("plan", "~/plans");
    desk.w.settle();
    desk.chat = desk.here.chat(&agent);
    let chat = desk.chat.clone();
    desk.open(&chat);
    desk.show_files();
    assert_eq!(desk.tree(), ["today.txt"]);
    let folder = &desk.looked().folders[0];
    let crumbs: Vec<&str> = folder.crumbs.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(crumbs, ["~", "plans"]);
    assert!(folder.files_aside && !folder.agents_in_folders);
}

#[test]
fn a_devices_own_files_start_at_home_with_nothing_marked_as_changed() {
    let mut desk = looking();
    desk.studio.write("code/src/login.rs", "changed\n");
    desk.show_studio();
    let of = desk.of_studio();
    let pane = desk.looked_at(&of);
    assert_eq!(pane.folders[0].shown, "~");
    let rows = drawn(&pane.rows[&Listing::Tree]);
    assert!(rows.contains(&"> code".to_owned()), "{rows:?}");
    let code = desk.at("code");
    desk.go(Act::Files(of.clone(), FilesAct::Toggle(code)));
    let rows = drawn(&desk.looked_at(&of).rows[&Listing::Tree]);
    assert!(rows.contains(&"  > src".to_owned()), "{rows:?}");
}

#[test]
fn an_agent_is_started_in_a_folder_of_a_device_from_its_files() {
    let mut desk = reading();
    desk.show_studio();
    let of = desk.of_studio();
    let code = desk.at("code");
    let rows = desk.looked_at(&of).rows[&Listing::Tree].clone();
    let row = rows.iter().find(|row| row.path == code);
    let row = row.expect("the folder is listed");
    let start = FilesAct::NewAgent(row.path.clone());
    desk.go(Act::Files(of.clone(), start));
    assert!(desk.app.screen().files.is_empty(), "its files are left");
    let page = desk.app.screen().pages.new_agent.as_ref();
    let folder = page.and_then(|page| page.folder.clone());
    let folder = folder.expect("the page is open on a folder");
    assert_eq!(folder.path, code);
}

#[test]
fn an_agent_started_from_a_folder_inside_a_repository_is_offered_a_workspace() {
    let mut desk = looking();
    desk.show_studio();
    let of = desk.of_studio();
    let code = desk.at("code");
    desk.go(Act::Files(of.clone(), FilesAct::Toggle(code)));
    let src = desk.at("code/src");
    let rows = desk.looked_at(&of).rows[&Listing::Tree].clone();
    let row = rows.iter().find(|row| row.path == src);
    let row = row.expect("the folder is listed");
    let folders = desk.looked_at(&of).folders.clone();
    assert!(folders.iter().all(|folder| folder.agents_in_folders));
    assert!(
        folders.iter().all(|folder| !folder.files_aside),
        "a device's own files have no chat to open beside"
    );
    let start = FilesAct::NewAgent(row.path.clone());
    desk.go(Act::Files(of.clone(), start));
    let page = desk.app.screen().pages.new_agent.clone();
    let page = page.expect("the New Agent page is open");
    let mut places = page.places.iter();
    let worktree = places.any(|at| at.place == RunsIn::NewWorktree);
    assert!(worktree, "it is in a repository");
    assert_eq!(page.folder.map(|folder| folder.path), Some(src));
}

#[test]
fn the_tools_beside_a_chat_and_a_devices_files_name_the_device_they_are_on() {
    let mut desk = looking();
    let tools = desk.app.screen().frame.tools.clone();
    assert_eq!(tools.expect("the chat is on screen").device, "studio");
    desk.show_studio();
    let device = desk.app.screen().frame.device.clone();
    assert_eq!(device.expect("its files are on screen").device, "studio");
}

#[test]
fn a_devices_files_are_searched_from_their_view_and_the_menu_with_the_keys_in_the_search() {
    let mut desk = looking();
    desk.show_studio();
    let of = desk.of_studio();
    let frame = desk.app.screen().frame.clone();
    let device = frame.device.expect("the studio's files are on screen");
    assert_eq!(frame.menu.find, device.find, "the menu searches them too");
    let Offer::Ready(find) = device.find else {
        panic!("its files offer a search: {:?}", device.find);
    };
    desk.go(find);
    let field = FieldId::FindFiles(of.clone(), Finder::In(Listing::Tree));
    assert_eq!(desk.app.keys(), Some(KeysTarget::Field(field.clone())));
    desk.app.type_into(&field, "code");
    desk.w.settle();
    let finds = &desk.looked_at(&of).finds;
    let names = finds.iter().flat_map(|find| &find.found.files);
    let names: Vec<String> = names.map(|name| text(&name.name)).collect();
    assert_eq!(names, ["code"]);
}

#[test]
fn what_git_ignores_is_listed_and_marked_and_gits_own_folder_is_not() {
    let mut desk = looking();
    desk.studio.write("code/.gitignore", "*.log\n");
    desk.studio.write("code/run.log", "");
    desk.show_files();
    let rows = desk.tree();
    assert!(rows.contains(&"(run.log)".to_owned()), "{rows:?}");
    assert!(rows.iter().all(|row| !row.ends_with(".git")), "{rows:?}");
}

#[test]
fn a_changed_file_shows_its_counts_and_a_closed_folder_that_it_holds_one() {
    let mut desk = looking();
    desk.studio.write("code/README.md", "# Code\nmore\n");
    desk.studio.write("code/docs/notes.md", "");
    fs::remove_file(desk.at("code/src/main.rs")).expect("it was there");
    desk.show_files();
    let rows = [
        "> docs *",
        "v src",
        "  > web",
        "  login.rs",
        "README.md +1 -0",
    ];
    assert_eq!(desk.tree(), rows);
}

#[test]
fn what_the_agent_changes_next_shows_without_being_asked_for() {
    let mut desk = with_files();
    desk.agent_changed("code/src/new.rs", "fn new() {}\n");
    assert!(desk.tree().contains(&"  new.rs +1 -0".to_owned()));
}

#[test]
fn a_devices_own_folders_move_only_when_they_are_read_again() {
    let mut desk = reading();
    desk.show_studio();
    let of = desk.of_studio();
    desk.agent_changed("later.txt", "");
    let has = |desk: &Desk| {
        let rows = drawn(&desk.looked_at(&of).rows[&Listing::Tree]);
        rows.contains(&"later.txt".to_owned())
    };
    assert!(!has(&desk));
    let refresh = desk.looked_at(&of).refresh.press.clone();
    desk.app.press(&refresh);
    desk.w.settle();
    assert!(has(&desk));
}

#[test]
fn folders_stay_open_and_a_file_where_it_was_while_the_person_is_elsewhere() {
    let mut desk = reading_files();
    desk.press_folder("code/src/web");
    desk.open_file("login.rs");
    let left = FileAt { row: 2, below: -3 };
    desk.on_file(FileAct::At(left));
    let was = desk.tree();
    desk.leave();
    desk.w.advance(60 * 60 * 1000);
    let chat = desk.chat.clone();
    desk.open(&chat);
    assert_eq!(desk.tree(), was);
    assert_eq!(desk.reads(), LOGIN);
    assert_eq!(desk.file().left_at, Some(left));
}

#[test]
fn opening_a_file_opens_the_tree_down_to_it() {
    let mut desk = reading_files();
    desk.open_file("web/page.ts");
    assert!(desk.tree().contains(&"  page.ts".to_owned()));
}

#[test]
fn a_folder_of_the_path_above_opens_in_the_tree_and_one_outside_becomes_its_top() {
    let mut desk = with_files();
    desk.press_folder("code/src");
    desk.open_file("web/page.ts");
    let crumbs = &desk.file().crumbs;
    let names: Vec<&str> = crumbs.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["code", "src", "web", "page.ts"]);
    let docs = desk.at("code/docs");
    desk.file_act(FilesAct::Folder(docs));
    assert!(desk.tree().contains(&"  notes.md".to_owned()));

    desk.studio.write("plans/today.txt", "");
    let plans = desk.at("plans");
    desk.file_act(FilesAct::Folder(plans));
    assert_eq!(desk.tree(), ["today.txt"]);
}

#[test]
fn a_folder_that_cannot_be_listed_says_why_in_its_place_and_is_asked_for_when_opened_again() {
    let mut desk = reading_files();
    desk.studio.write("aside/page.ts", "");
    let (docs, aside) = (desk.at("code/src/web"), desk.at("aside/web"));
    fs::rename(&docs, &aside).expect("it is moved away");
    desk.press_folder("code/src/web");
    let rows = desk.tree();
    assert_eq!(rows[1], "  Problem { problem: Gone }");
    assert!(rows.contains(&"login.rs".to_owned()), "the rest is there");
    fs::rename(&aside, &docs).expect("it is back");
    desk.press_folder("code/src/web");
    desk.press_folder("code/src/web");
    assert_eq!(desk.tree()[1], "  page.ts");
}

#[test]
fn files_opened_while_the_device_is_away_list_themselves_once_it_is_back() {
    let mut desk = reading();
    desk.cut();
    desk.show_files();
    assert_eq!(desk.tree(), ["Problem { problem: Offline }"]);
    desk.mend();
    assert!(desk.tree().contains(&"login.rs".to_owned()));
}

#[test]
fn reading_again_while_the_device_is_away_keeps_what_was_listed_and_says_so() {
    let mut desk = reading_files();
    let was = desk.tree();
    desk.cut();
    assert_eq!(desk.tree(), was);
    assert_eq!(desk.looked().folders[0].not_again, None);
    desk.file_act(FilesAct::Refresh);
    assert_eq!(desk.tree(), was);
    let why = desk.looked().folders[0].not_again.clone();
    assert_eq!(why, Some(FilesProblem::Offline));

    desk.studio.write("code/src/new.rs", "");
    desk.mend();
    assert_eq!(desk.looked().folders[0].not_again, None);
    assert!(desk.tree().iter().any(|row| row.contains("new.rs")));
}

#[test]
fn a_folder_that_went_is_said_to_be_gone_when_it_is_read_again() {
    let mut desk = reading_files();
    desk.press_folder("code/src/web");
    assert!(desk.tree().contains(&"  page.ts".to_owned()));
    fs::remove_dir_all(desk.at("code/src/web")).expect("it was there");
    desk.file_act(FilesAct::Refresh);
    let rows = desk.tree();
    assert!(!rows.contains(&"  page.ts".to_owned()), "{rows:?}");
}

#[test]
fn reading_again_reads_the_folders_the_counts_the_search_and_the_file() {
    let mut desk = with_files();
    desk.open_file("login.rs");
    desk.search("spare");
    desk.w.advance(250);
    assert!(desk.names_found().is_empty() && desk.lines_found().is_empty());
    desk.studio.write("code/src/spare.rs", "let spare = 1;\n");
    desk.studio.write("code/src/login.rs", "fn other() {}\n");
    let held = desk.w.hold_reply(&desk.app, Kind::ListFolder, desk.studio);
    let refresh = desk.looked().refresh.press.clone();
    desk.app.press(&refresh);
    desk.w.until_held(&held);
    assert!(desk.looked().refresh.going);
    desk.w.release(held);
    desk.w.settle();
    desk.w.advance(0);
    assert!(!desk.looked().refresh.going);
    assert!(desk.tree().contains(&"  spare.rs +1 -0".to_owned()));
    assert_eq!(desk.names_found(), ["spare.rs"]);
    assert_eq!(desk.lines_found(), ["spare.rs:1 let spare = 1;"]);
    assert_eq!(desk.reads(), "fn other() {}\n");
}

#[test]
fn a_folder_gone_to_opens_in_the_files_beside_the_chat() {
    let mut desk = reading();
    let docs = desk.at("code/docs");
    desk.file_act(FilesAct::Folder(docs));
    assert_eq!(desk.tabs(), [Shows::Files]);
    assert_eq!(
        desk.tree(),
        ["notes.md"],
        "outside the agent's folder, it is the top"
    );
}

// --- searching ------------------------------------------------------------------

#[test]
fn a_search_with_nothing_typed_offers_what_changed_and_what_was_opened_lately() {
    let mut desk = looking();
    desk.studio.write("code/src/login.rs", "fn other() {}\n");
    desk.show_files();
    desk.open_file("main.rs");
    desk.open_file("login.rs");
    desk.search("");
    assert_eq!(desk.names_found(), ["login.rs"]);
    let lately = desk.found().found.lately.iter();
    let lately: Vec<String> = lately.map(|file| text(&file.name)).collect();
    assert_eq!(lately, ["main.rs"], "one that changed is said once");
}

#[test]
fn names_are_found_as_they_are_typed_and_the_lines_that_hold_the_words_after_a_moment() {
    let mut desk = with_files();
    desk.search("check");
    assert!(desk.found().all, "all of the repository is searched");
    assert!(desk.lines_found().is_empty());
    assert!(desk.found().found.searching);
    desk.w.advance(249);
    assert!(desk.lines_found().is_empty());
    desk.w.advance(1);
    let lines = ["login.rs:2 check();", "login.rs:5 fn check() {}"];
    assert_eq!(desk.lines_found(), lines);
    assert!(!desk.found().found.searching);
    let find = desk.found().at.clone();
    desk.find(&find, FindAct::Close);
    desk.search("mai");
    assert_eq!(desk.names_found(), ["main.rs"], "with no time passing");
}

#[test]
fn words_typed_on_keep_the_lines_that_still_hold_them_and_take_no_answer_to_the_old_ones() {
    let mut desk = with_files();
    desk.search("che");
    desk.w.advance(250);
    assert_eq!(desk.lines_found().len(), 2);
    let late = desk.w.hold_reply(&desk.app, Kind::SearchText, desk.studio);
    let at = Finder::In(Listing::Tree);
    desk.type_search(&at, "ck");
    desk.w.advance(250);
    desk.type_search(&at, "() {");
    assert_eq!(desk.lines_found(), ["login.rs:5 fn check() {}"]);
    desk.w.release(late);
    desk.w.settle();
    assert_eq!(desk.lines_found(), ["login.rs:5 fn check() {}"]);
    desk.w.advance(250);
    assert_eq!(desk.lines_found(), ["login.rs:5 fn check() {}"]);
}

#[test]
fn a_search_cleared_leaves_nothing_in_its_field_and_shows_the_folders() {
    let mut desk = with_files();
    desk.search("main");
    let at = Finder::In(Listing::Tree);
    desk.find(&at, FindAct::Clear);
    let field = FieldId::FindFiles(desk.of(), at);
    assert_eq!(desk.app.written(&field).text, "");
    assert_eq!(desk.found().words.words.text, "");
}

#[test]
fn a_search_typed_before_the_repository_is_known_runs_once_it_is() {
    let mut desk = looking();
    let first = desk.w.hold_reply(&desk.app, Kind::ListFolder, desk.studio);
    desk.app
        .press_stale(desk.tools(ToolsAct::Open(Shows::Files)));
    desk.w.until_held(&first);
    // What the search says it looks through does not change as that comes.
    assert!(desk.looked().folders[0].repository);
    desk.search("login");
    desk.w.advance(1000);
    assert!(desk.names_found().is_empty());
    desk.w.release(first);
    desk.w.settle();
    assert_eq!(desk.names_found(), ["login.rs"]);
    assert_eq!(desk.lines_found().len(), 2);
}

#[test]
fn outside_a_repository_a_search_goes_through_the_names_listed() {
    let mut desk = looking();
    desk.studio.write("plans/today.txt", "today\n");
    desk.show_files();
    let of = desk.of_studio();
    desk.show_studio();
    let at = Finder::In(Listing::Tree);
    let open = FilesAct::Find(at.clone(), FindAct::Open);
    desk.go(Act::Files(of.clone(), open));
    let field = FieldId::FindFiles(of.clone(), at);
    desk.app.type_into(&field, "plan");
    desk.w.advance(1000);
    let find = &desk.looked_at(&of).finds[0];
    assert!(!find.all);
    let names: Vec<String> = find.found.files.iter().map(|it| text(&it.name)).collect();
    assert_eq!(names, ["plans"]);
    assert!(find.found.text.is_empty() && !find.found.searching);
}

#[test]
fn every_line_found_in_a_file_shows_when_it_is_asked_for() {
    let mut desk = looking();
    desk.studio.write("code/many.txt", &"again\n".repeat(6));
    desk.show_files();
    desk.search("again");
    desk.w.advance(250);
    assert_eq!(
        (desk.lines_found().len(), desk.found().found.text[0].more),
        (4, 2)
    );
    let (at, path) = (
        desk.found().at.clone(),
        desk.found().found.text[0].path.clone(),
    );
    desk.find(&at, FindAct::Whole(path));
    assert_eq!(desk.lines_found().len(), 6);
}

#[test]
fn a_line_found_opens_its_file_there_and_the_search_is_still_there_to_come_back_to() {
    let mut desk = with_files();
    desk.search("check");
    desk.w.advance(250);
    let found = &desk.found().found.text[0];
    let link = line(&found.path, found.lines[0].line);
    desk.open_link(link);
    let here = Some(LineRange { first: 2, last: 2 });
    assert_eq!((desk.file().opens_at, desk.file().picked), (here, here));
    assert_eq!(desk.lines_found().len(), 2);
    let close = desk.found().close.clone();
    desk.app.press(&close);
    desk.search("");
    assert_eq!(desk.found().found.words, "", "the next one starts empty");
}

#[test]
fn the_arrows_choose_among_what_a_search_found_and_the_first_opens_with_none_chosen() {
    let mut desk = with_files();
    let at = Finder::In(Listing::Tree);
    let go = FindAct::Go { aside: false };
    desk.search("login");
    desk.w.advance(250);
    assert_eq!((desk.names_found().len(), desk.lines_found().len()), (1, 2));
    desk.find(&at, go.clone());
    assert_eq!(
        (&*desk.file().name, desk.file().opens_at),
        ("login.rs", None)
    );
    for (on, chosen) in [(false, 2), (true, 2), (false, 1), (true, 2)] {
        desk.find(&at, FindAct::Choose(on));
        assert_eq!(desk.found().chosen, Some(chosen));
    }
    let last = desk.found().found.text.last().expect("lines in two files");
    let last = (last.path.clone(), last.lines[0].line);
    desk.find(&at, go);
    let opened = desk.file().opens_at.map(|lines| lines.first);
    assert_eq!((desk.file().path.clone(), opened), (last.0, Some(last.1)));
    desk.type_search(&at, "x");
    assert_eq!(desk.found().chosen, None);
}

#[test]
fn with_nothing_typed_the_arrows_go_through_the_tree_and_open_what_they_come_to() {
    let mut desk = with_files();
    let at = Finder::In(Listing::Tree);
    let go = FindAct::Go { aside: false };
    desk.search("");
    let before = desk.tree();
    desk.find(&at, go.clone());
    assert_eq!(desk.tree(), before, "nothing was chosen");
    desk.find(&at, FindAct::Choose(true));
    desk.find(&at, go);
    assert_ne!(desk.tree(), before, "the folder opened, or closed");
    desk.find(&at, FindAct::Choose(false));
    assert_eq!(desk.found().chosen, Some(0));
}

#[test]
fn a_folder_gone_to_brings_the_folders_up_over_an_open_file_until_another_opens() {
    let mut desk = with_files();
    let over = |desk: &Desk| {
        let tools = desk.app.screen().frame.tools.as_ref();
        tools.expect("beside the chat").list_over
    };
    desk.open_file("main.rs");
    assert!(!over(&desk));
    desk.file_act(FilesAct::Folder(desk.at("code/docs")));
    assert!(over(&desk));
    desk.open_file("login.rs");
    assert!(!over(&desk));
}

#[test]
fn a_devices_folders_come_up_over_its_open_file_to_be_searched_and_go_as_one_opens() {
    let mut desk = looking();
    desk.show_studio();
    let of = desk.of_studio();
    let over = |desk: &Desk| {
        let device = desk.app.screen().frame.device.as_ref();
        device.expect("its files are on screen").list_over
    };
    let find = desk.app.screen().frame.menu.find.clone();
    desk.app.press(&find);
    desk.w.settle();
    assert!(over(&desk));
    let open = FilesAct::Open {
        link: FileLink::whole(&desk.at("code/README.md")),
        aside: false,
    };
    desk.go(Act::Files(of, open));
    assert!(!over(&desk));
}

#[test]
fn steps_through_the_matches_in_a_file_start_again_with_other_words() {
    let mut desk = reading();
    desk.open_file("login.rs");
    let find = desk.file().find.clone();
    desk.app.press(&find);
    let field = FieldId::FileSearch(desk.of(), desk.file().id);
    let at = |desk: &Desk| desk.file().search.as_ref().map(|search| search.at);
    desk.app.type_into(&field, "check");
    for (on, now) in [(true, 1), (false, 0), (false, -1)] {
        desk.on_file(FileAct::Find(FileFind::Step(on)));
        assert_eq!(at(&desk), Some(now));
    }
    desk.app.type_into(&field, "(");
    assert_eq!(at(&desk), Some(0));
}

#[test]
fn words_selected_in_a_file_are_searched_for_whether_its_search_is_open_or_not() {
    let mut desk = reading();
    desk.open_file("login.rs");
    for words in ["check", "login"] {
        desk.on_file(FileAct::Find(FileFind::For(words.to_owned())));
        let search = desk.file().search.as_ref().expect("it is open");
        assert_eq!((&*search.words.words.text, search.at), (words, 0));
        desk.on_file(FileAct::Find(FileFind::Step(true)));
    }
}

#[test]
fn a_search_over_the_chat_opens_a_file_and_is_gone() {
    let mut desk = reading();
    desk.find(&Finder::Over, FindAct::Open);
    desk.type_search(&Finder::Over, "mai");
    assert_eq!(desk.names_found(), ["main.rs"]);
    let path = desk.found().found.files[0].path.clone();
    desk.file_act(FilesAct::Open {
        link: FileLink::whole(&path),
        aside: true,
    });
    assert_eq!(desk.reads(), "fn main() {}\n");
    assert!(desk.looked().finds.is_empty());
    assert!(desk.looked().folders.is_empty(), "it has a tab of its own");
    let tools = desk.app.screen().frame.tools.as_ref();
    let front = tools.and_then(|tools| tools.tabs.iter().find(|tab| tab.front));
    assert_eq!(front.expect("its tab").name, "main.rs");
}

#[test]
fn a_search_over_the_chat_left_leaves_nothing_behind() {
    let mut desk = reading();
    desk.find(&Finder::Over, FindAct::Open);
    let close = desk.found().close.clone();
    desk.app.press(&close);
    assert!(desk.app.screen().files.is_empty());
}

#[test]
fn a_search_that_failed_runs_again_once_the_device_is_back() {
    let mut desk = with_files();
    desk.cut();
    desk.search("check");
    desk.w.advance(250);
    assert_eq!(desk.found().found.problem, Some(FilesProblem::Offline));
    desk.mend();
    desk.w.advance(0);
    assert_eq!(desk.found().found.problem, None);
    assert_eq!(desk.lines_found().len(), 2);
}

// --- opening a file --------------------------------------------------------------

#[test]
fn a_path_an_agent_wrote_is_from_its_folder_and_else_from_the_top_of_its_repository() {
    let mut desk = looking();
    desk.open_file("login.rs");
    assert_eq!(desk.reads(), LOGIN);
    desk.open_file("src/main.rs");
    assert_eq!(desk.reads(), "fn main() {}\n");
    assert_eq!(desk.file().path, desk.at("code/src/main.rs"));
}

#[test]
fn a_file_opened_again_is_as_it_is_now() {
    let mut desk = reading();
    desk.open_file("login.rs");
    desk.studio.write("code/src/login.rs", "fn other() {}\n");
    desk.open_file("login.rs");
    assert_eq!(desk.reads(), "fn other() {}\n");
}

#[test]
fn a_file_opens_at_the_lines_named_and_at_its_end_where_it_got_shorter() {
    let mut desk = reading();
    desk.open_link(FileLink {
        last_line: Some(3),
        ..line("login.rs", 2)
    });
    let named = Some(LineRange { first: 2, last: 3 });
    assert_eq!((desk.file().opens_at, desk.file().picked), (named, named));
    desk.open_link(line("login.rs", 400));
    assert_eq!(desk.file().opens_at, Some(LineRange { first: 5, last: 5 }));
}

#[test]
fn prose_opens_as_it_reads_unless_a_line_is_named_with_its_source_one_press_away() {
    let mut desk = reading();
    desk.open_file("../docs/notes.md");
    assert!(matches!(desk.file().shows, FileShows::Prose(_)));
    assert!(desk.content().prose().plain_text().starts_with("Notes"));
    let turn = desk.file().turn.clone();
    desk.app.press(&turn);
    assert!(matches!(desk.file().shows, FileShows::Lines(_)));
    desk.open_link(line("../docs/notes.md", 3));
    assert!(matches!(desk.file().shows, FileShows::Lines(_)));
    let third = Some(LineRange { first: 3, last: 3 });
    assert_eq!((desk.file().opens_at, desk.file().picked), (third, third));
}

#[test]
fn a_file_opened_from_the_step_that_changed_it_is_at_the_change_with_nothing_picked() {
    let mut desk = reading();
    let of = FilesOf::Agent(desk.chat.clone());
    let link = line("../docs/notes.md", 3);
    desk.app
        .press_stale(Act::Files(of, FilesAct::OpenStep(link)));
    desk.w.settle();
    let third = Some(LineRange { first: 3, last: 3 });
    assert_eq!((desk.file().opens_at, desk.file().picked), (third, None));
}

#[test]
fn finding_in_prose_turns_it_to_its_source_where_every_match_can_be_lit() {
    let mut desk = reading();
    desk.open_file("../docs/notes.md");
    assert!(matches!(desk.file().shows, FileShows::Prose(_)));
    let find = desk.file().find.clone();
    desk.app.press(&find);
    desk.w.settle();
    assert!(desk.file().search.is_some());
    assert!(matches!(desk.file().shows, FileShows::Lines(_)));
}

#[test]
fn an_html_file_opens_as_a_page_unless_a_line_is_named_or_it_cannot_be_read() {
    let mut desk = reading();
    desk.studio.write("code/src/demo.html", "<p>Hello</p>\n");
    desk.open_file("demo.html");
    assert!(desk.app.screen().files.is_empty());
    assert_eq!(desk.tabs(), [Shows::Page(1)]);
    desk.open_link(line("demo.html", 1));
    assert_eq!(desk.reads(), "<p>Hello</p>\n");
    desk.open_file("gone.html");
    assert_eq!(desk.file().shows, FileShows::Not(FilesProblem::Gone));
}

#[test]
fn a_devices_own_html_file_opens_as_a_file() {
    let mut desk = reading();
    desk.studio.write("demo.html", "<p>Hello</p>\n");
    desk.show_studio();
    let (of, link) = (desk.of_studio(), FileLink::whole(&desk.at("demo.html")));
    desk.go(Act::Files(
        of.clone(),
        FilesAct::Open { link, aside: false },
    ));
    let shows = &desk.looked_at(&of).open[0].shows;
    assert!(matches!(shows, FileShows::Lines(_)), "{shows:?}");
}

#[test]
fn a_file_that_cannot_be_read_says_why_and_is_read_when_asked_again() {
    let mut desk = reading();
    desk.open_file("../docs");
    assert_eq!(desk.file().shows, FileShows::Not(FilesProblem::NotAFile));
    desk.open_file("later.rs");
    assert_eq!(desk.file().shows, FileShows::Not(FilesProblem::Gone));
    desk.studio.write("code/src/later.rs", "late\n");
    let again = desk.file().again.clone();
    desk.app.press(&again);
    desk.w.settle();
    assert_eq!(desk.reads(), "late\n");
}

#[test]
fn a_file_asked_for_while_the_device_is_away_is_read_when_asked_again_and_not_before() {
    let mut desk = reading();
    desk.cut();
    desk.open_file("login.rs");
    let away = FileShows::Not(FilesProblem::Offline);
    assert_eq!(desk.file().shows, away);
    desk.mend();
    assert_eq!(desk.file().shows, away);
    desk.on_file(FileAct::Again);
    assert_eq!(desk.reads(), LOGIN);
}

#[test]
fn only_the_start_of_a_very_long_file_is_shown_and_it_says_how_long_it_is() {
    let mut desk = reading();
    let text = "a line of it\n".repeat(700_000);
    desk.studio.write("code/src/all.txt", &text);
    desk.open_file("all.txt");
    assert!(desk.file().cut);
    assert_eq!(desk.file().size, text.len() as u64);
    assert_eq!(desk.content().bytes().len(), 8 << 20);
    assert_eq!(desk.file().share, Offer::Hidden, "only all of it is shared");
}

#[test]
fn a_file_is_shown_as_what_it_holds() {
    let mut desk = reading();
    let picture = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    fs::write(desk.at("code/src/logo.png"), picture).expect("it is written");
    fs::write(desk.at("code/src/all.zip"), b"PK\0\0").expect("it is written");
    desk.studio.write("code/src/empty.rs", "");
    desk.open_file("logo.png");
    assert!(matches!(&desk.file().shows, FileShows::Picture { mime, .. } if mime == "image/png"));
    assert_eq!(desk.content().bytes(), picture);
    desk.open_file("all.zip");
    assert_eq!(
        (&desk.file().shows, desk.file().size),
        (&FileShows::Nothing, 4)
    );
    desk.open_file("empty.rs");
    assert_eq!(desk.file().shows, FileShows::Empty);
}

#[test]
fn a_file_comes_with_its_colours_and_the_function_each_line_is_in() {
    let mut desk = reading();
    desk.open_file("login.rs");
    let content = desk.content();
    assert_eq!(content.code().lines.len(), 5);
    let scopes = content.scopes();
    assert_eq!(ui_format::scope_at(&scopes, 2), ["fn login"]);
}

// --- while a file is open ----------------------------------------------------------

#[test]
fn a_file_stays_as_it_was_read_while_the_marks_beside_it_follow_the_agent() {
    let mut desk = looking();
    desk.open_file("login.rs");
    assert_eq!(desk.file().changed, None);
    desk.agent_changed("code/src/login.rs", &format!("// new\n{LOGIN}"));
    assert_eq!(desk.reads(), LOGIN);
    let one = LinesChanged {
        added: 1,
        removed: 0,
    };
    assert_eq!(desk.file().changed, Some(one));
    assert_eq!(
        (desk.file().marks[0].start, desk.file().marks[0].count),
        (1, 1)
    );
}

#[test]
fn a_file_read_again_keeps_the_readers_place_and_one_that_cannot_be_stays_and_says_why() {
    let mut desk = reading();
    desk.open_file("login.rs");
    let at = FileAt { row: 4, below: 0 };
    desk.on_file(FileAct::At(at));
    let now = format!("{LOGIN}// new\n");
    desk.studio.write("code/src/login.rs", &now);
    desk.on_file(FileAct::Again);
    assert_eq!((desk.reads(), desk.file().left_at), (now.clone(), Some(at)));
    fs::remove_file(desk.at("code/src/login.rs")).expect("it was there");
    desk.on_file(FileAct::Again);
    assert_eq!(desk.reads(), now);
    assert_eq!(desk.file().not_again, Some(FilesProblem::Gone));
}

#[test]
fn a_file_read_again_that_did_not_change_is_not_drawn_afresh() {
    let mut desk = reading();
    desk.open_file("login.rs");
    let shows = desk.file().shows.clone();
    desk.on_file(FileAct::Again);
    assert_eq!(desk.file().shows, shows);
    desk.studio.write("code/src/login.rs", "fn other() {}\n");
    desk.on_file(FileAct::Again);
    assert_ne!(desk.file().shows, shows);
}

#[test]
fn of_two_readings_the_one_asked_for_last_stands() {
    let mut desk = reading();
    desk.open_file("login.rs");
    let first = desk.w.hold_reply(&desk.app, Kind::ReadFile, desk.studio);
    desk.on_file(FileAct::Again);
    assert!(desk.file().reading);
    desk.studio.write("code/src/login.rs", "fn other() {}\n");
    desk.on_file(FileAct::Again);
    assert_eq!(desk.reads(), "fn other() {}\n");
    desk.w.release(first);
    desk.w.settle();
    assert_eq!(desk.reads(), "fn other() {}\n");
}

#[test]
fn another_file_takes_the_place_of_one_still_being_read_and_aside_it_has_its_own() {
    let mut desk = reading_files();
    let first = desk.w.hold_reply(&desk.app, Kind::ReadFile, desk.studio);
    desk.open_file("login.rs");
    assert_eq!(desk.file().shows, FileShows::Reading);
    desk.open_file("main.rs");
    desk.w.release(first);
    desk.w.settle();
    assert_eq!(desk.reads(), "fn main() {}\n");
    let link = FileLink::whole("login.rs");
    desk.file_act(FilesAct::Open { link, aside: true });
    assert_eq!(desk.file().name, "login.rs");
    assert_eq!(desk.tabs(), [Shows::File(desk.file().id), Shows::Files]);
    desk.show_files();
    assert_eq!(desk.file().name, "main.rs", "still beside the folders");
}

#[test]
fn a_file_aside_in_front_is_searched_in_itself_with_the_keys_in_its_search() {
    let mut desk = looking();
    let link = FileLink::whole("login.rs");
    desk.file_act(FilesAct::Open { link, aside: true });
    let id = desk.file().id;
    let find = desk.tools(ToolsAct::Find);
    assert_eq!(
        desk.app.screen().frame.menu.find,
        Offer::Ready(find.clone())
    );
    desk.go(find);
    let field = FieldId::FileSearch(desk.of(), id);
    assert_eq!(desk.app.keys(), Some(KeysTarget::Field(field.clone())));
    assert!(
        desk.looked().finds.is_empty(),
        "its folders are not searched"
    );
    desk.app.type_into(&field, "check");
    desk.w.settle();
    let search = desk.file().search.clone().expect("its search is open");
    assert_eq!(search.words.words.text, "check");
    let found = desk.content().find(&search.words.words.text);
    let places: Vec<(u32, u32)> = found.places.iter().map(|at| (at.line, at.start)).collect();
    assert_eq!(places, [(2, 4), (5, 3)]);
    let Offer::Ready(close) = search.close else {
        panic!("the search can be closed: {:?}", search.close);
    };
    desk.go(close);
    assert_eq!(desk.file().search, None);
}

#[test]
fn prose_and_its_source_each_keep_the_readers_place() {
    let mut desk = reading();
    desk.open_file("../docs/notes.md");
    let (page, source) = (FileAt { row: 1, below: -8 }, FileAt { row: 3, below: 0 });
    desk.on_file(FileAct::At(page));
    desk.on_file(FileAct::Turn);
    assert_eq!(desk.file().left_at, None);
    desk.on_file(FileAct::At(source));
    desk.on_file(FileAct::Turn);
    assert_eq!(desk.file().left_at, Some(page));
    desk.on_file(FileAct::Turn);
    assert_eq!(desk.file().left_at, Some(source));
}

#[test]
fn lines_picked_stretch_from_the_first_and_the_only_one_picked_is_let_go() {
    let mut desk = reading();
    desk.open_file("login.rs");
    let mut pick = |line, stretch| {
        desk.on_file(FileAct::Pick { line, stretch });
        desk.file().picked.map(|lines| (lines.first, lines.last))
    };
    assert_eq!(pick(3, true), Some((3, 3)));
    assert_eq!(pick(5, true), Some((3, 5)));
    assert_eq!(pick(1, true), Some((1, 3)));
    assert_eq!(pick(2, false), Some((2, 2)));
    assert_eq!(pick(2, true), None);
}

#[test]
fn lines_picked_join_what_is_being_written_and_are_let_go() {
    let mut desk = looking();
    desk.type_words("look at");
    desk.open_link(FileLink {
        last_line: Some(3),
        ..line("login.rs", 2)
    });
    let refer = desk.file().refer.clone();
    desk.app.press(&refer);
    desk.w.settle();
    assert_eq!(desk.written(), "look at src/login.rs:2-3 ");
    assert_eq!(desk.file().picked, None);
    assert!(desk.heard().is_empty(), "nothing is sent");
}

#[test]
fn lines_picked_are_copied_as_they_are_where_no_agent_can_be_told_of_them() {
    let mut desk = reading();
    desk.show_studio();
    let of = desk.of_studio();
    let link = FileLink {
        last_line: Some(2),
        ..line(&desk.at("code/src/login.rs"), 1)
    };
    desk.go(Act::Files(
        of.clone(),
        FilesAct::Open { link, aside: false },
    ));
    let file = &desk.looked_at(&of).open[0];
    assert_eq!(file.refer, Offer::Hidden);
    let copy = file.copy.clone();
    desk.app.effects();
    desk.app.press(&copy);
    let copied = Effect::Copy("fn login() {\n    check();".to_owned());
    assert_eq!(desk.app.effects(), [copied]);
}

#[test]
fn a_changed_files_counts_lead_to_its_change() {
    let mut desk = looking();
    desk.open_file("login.rs");
    assert_eq!(desk.file().show_change, Offer::Hidden);
    desk.agent_changed("code/src/login.rs", "fn other() {}\n");
    let show = desk.file().show_change.clone();
    desk.app.press(&show);
    assert_eq!(desk.tabs()[0], Shows::Review);
}

#[test]
fn a_file_closed_leaves_the_chat_as_it_was() {
    let mut desk = reading();
    desk.show_files();
    desk.type_words("half");
    desk.open_file("login.rs");
    let close = desk.file().close.clone();
    desk.app.press(&close);
    assert!(desk.looked().open.is_empty());
    assert_eq!(desk.written(), "half");
}

// --- taking a file elsewhere -----------------------------------------------------

/// What the platform is told of one copy.
fn steps(desk: &mut Desk) -> Vec<CopyStep> {
    let effects = desk.app.effects().into_iter();
    let steps = effects.filter_map(|effect| match effect {
        Effect::CopyOut { step, .. } => Some(step),
        _ => None,
    });
    steps.collect()
}

/// Presses Save and says where it is to go.
fn save_to(desk: &mut Desk, to: &str) -> ByteKey {
    let save = desk.file().save.clone();
    desk.app.effects();
    desk.app.press(&save);
    let effects = desk.app.effects();
    let [Effect::CopyOut { copy, step }] = &effects[..] else {
        panic!("they are asked where: {effects:?}");
    };
    assert!(matches!(step, CopyStep::Ask { .. }));
    say(desk, copy, CopySaid::To(to.to_owned()));
    copy.clone()
}

fn say(desk: &mut Desk, copy: &ByteKey, said: CopySaid) {
    let copy = copy.clone();
    desk.app.host(HostNews::CopyOut { copy, said });
}

/// A file nothing is drawn of, of which only the start is read.
fn with_an_archive() -> (Desk, Vec<u8>) {
    let mut desk = reading();
    let bytes: Vec<u8> = (0..600_000u32).map(|at| (at % 251) as u8).collect();
    fs::write(desk.at("code/src/all.zip"), &bytes).expect("it is written");
    desk.open_file("all.zip");
    (desk, bytes)
}

#[test]
fn a_copy_of_a_file_is_the_whole_of_it_however_little_is_shown() {
    let (mut desk, bytes) = with_an_archive();
    let copy = save_to(&mut desk, "/tmp/all.zip");
    assert_eq!(desk.file().save, Offer::Disabled(Why::Working));
    desk.w.settle();
    let mut steps = steps(&mut desk);
    let to = "/tmp/all.zip".to_owned();
    assert_eq!(steps.pop(), Some(CopyStep::Save { to }));
    let bytes_sent = steps.iter().map(|step| match step {
        CopyStep::Bytes(bytes) => bytes.len(),
        step => panic!("it is all bytes: {step:?}"),
    });
    assert_eq!(bytes_sent.sum::<usize>(), bytes.len());
    say(&mut desk, &copy, CopySaid::Done);
    assert!(desk.looked().failed.is_empty());
    assert!(desk.file().save.ready().is_some());
}

#[test]
fn a_copy_cut_short_takes_the_place_of_nothing_and_says_why() {
    let (mut desk, _) = with_an_archive();
    let held = desk.w.hold_reply(&desk.app, Kind::ReadFile, desk.studio);
    save_to(&mut desk, "/tmp/all.zip");
    desk.w.until_held(&held);
    desk.w.lose(held);
    desk.w.settle();
    let steps = steps(&mut desk);
    assert_eq!(steps.last(), Some(&CopyStep::Drop));
    assert!(!steps.iter().any(|it| matches!(it, CopyStep::Save { .. })));
    let failed = desk.looked().failed[0].clone();
    assert_eq!(
        (failed.name.as_str(), failed.why),
        ("all.zip", FilesProblem::Offline)
    );
    desk.app.press(&failed.put_away);
    assert!(desk.looked().failed.is_empty());
}

#[test]
fn a_copy_goes_on_after_the_chat_is_left() {
    let (mut desk, _) = with_an_archive();
    let held = desk.w.hold_reply(&desk.app, Kind::ReadFile, desk.studio);
    save_to(&mut desk, "/tmp/all.zip");
    desk.w.until_held(&held);
    desk.close_files();
    desk.leave();
    desk.w.advance(60 * 60 * 1000);
    desk.w.release(held);
    desk.w.settle();
    assert!(matches!(
        steps(&mut desk).last(),
        Some(CopyStep::Save { .. })
    ));
}

#[test]
fn a_file_is_shared_under_its_name_as_a_whole() {
    let mut desk = reading();
    desk.open_file("login.rs");
    let share = desk.file().share.clone();
    desk.app.effects();
    desk.app.press(&share);
    let steps_taken = steps(&mut desk);
    let [CopyStep::Held(held), CopyStep::Share { name }] = &steps_taken[..] else {
        panic!("it is here already: {steps_taken:?}");
    };
    assert_eq!(name, "login.rs");
    let shared = desk.app.beside(|core| core.file(held));
    assert_eq!(shared.expect("it is held").text(), LOGIN);

    fs::write(desk.at("code/src/all.zip"), b"PK\0\0").expect("it is written");
    desk.open_file("all.zip");
    let share = desk.file().share.clone();
    desk.app.press(&share);
    desk.w.settle();
    let name = "all.zip".to_owned();
    let brought = [
        CopyStep::Bytes(b"PK\0\0".to_vec()),
        CopyStep::Share { name },
    ];
    assert_eq!(steps(&mut desk), brought);
}

#[test]
fn a_file_on_this_device_opens_in_an_editor_and_shows_in_its_folder() {
    let mut desk = reading_here();
    fs::write(desk.at("code/src/all.zip"), b"PK\0\0").expect("it is written");
    desk.open_file("login.rs");
    assert_eq!(desk.file().save, Offer::Hidden);
    let edit = desk.file().edit.clone();
    desk.app.effects();
    desk.app.press(&edit);
    let path = desk.at("code/src/login.rs");
    assert_eq!(desk.app.effects(), [Effect::EditFile(path)]);
    desk.open_file("all.zip");
    assert_eq!(desk.file().edit, Offer::Hidden);
    let reveal = desk.file().reveal.clone();
    desk.app.press(&reveal);
    let path = desk.at("code/src/all.zip");
    assert_eq!(desk.app.effects(), [Effect::RevealFile(path)]);

    let mut desk = reading();
    desk.open_file("login.rs");
    let file = desk.file();
    assert_eq!((&file.edit, &file.reveal), (&Offer::Hidden, &Offer::Hidden));
}

// --- a file sent with a message ------------------------------------------------

/// A chat on another device where the person sent a file, opened again
/// by an app that has not brought it here yet.
fn with_an_attachment() -> (Desk, wire::BlobRef) {
    let mut desk = far_away();
    desk.type_words("see ");
    desk.pick_as("The plan", "text/markdown", 5, None);
    desk.file_is(Ok(b"hello"));
    let blob = match &desk.composer().chips[0].view {
        AttachmentView::File(blob) => blob.clone(),
        chip => panic!("a file: {chip:?}"),
    };
    desk.press_send();
    desk.w.settle();
    (desk.quit_and_open(), blob)
}

impl Desk {
    fn open_attachment(&mut self, blob: &wire::BlobRef) {
        let open = FeedAct::Open(blob.clone());
        self.app.press_stale(Act::Feed(self.chat.clone(), open));
    }

    fn shown(&mut self) -> Vec<String> {
        let effects = self.app.effects().into_iter();
        let shown = effects.filter_map(|effect| match effect {
            Effect::ShowFile(file) => Some(file.name),
            _ => None,
        });
        shown.collect()
    }
}

#[test]
fn a_file_sent_opens_once_however_often_it_is_pressed_under_a_name_a_file_has() {
    let (mut desk, blob) = with_an_attachment();
    let held = desk.hold_request(Kind::GetBlob);
    desk.open_attachment(&blob);
    desk.w.until_held(&held);
    desk.open_attachment(&blob);
    desk.w.settle();
    assert_eq!(desk.shown(), Vec::<String>::new());
    desk.w.release(held);
    desk.w.settle();
    assert_eq!(desk.shown(), ["The plan.md"]);
    assert_eq!(desk.pane().feed.opening, None);
}

#[test]
fn a_file_sent_does_not_open_once_the_person_has_gone_elsewhere() {
    let (mut desk, blob) = with_an_attachment();
    let held = desk.hold_request(Kind::GetBlob);
    desk.open_attachment(&blob);
    desk.w.until_held(&held);
    desk.leave();
    desk.open(&desk.chat.clone());
    desk.w.release(held);
    desk.w.settle();
    assert_eq!(desk.shown(), Vec::<String>::new());
}

#[test]
fn a_file_sent_that_could_not_be_brought_says_why_and_comes_when_asked_again() {
    let (mut desk, blob) = with_an_attachment();
    let held = desk.hold_reply(Kind::GetBlob);
    desk.open_attachment(&blob);
    desk.w.until_held(&held);
    desk.w.lose(held);
    desk.w.settle();
    let opening = desk.pane().feed.opening.clone().expect("it says why");
    assert!(opening.failed.is_some());
    assert_eq!(desk.shown(), Vec::<String>::new());
    desk.app.press(&opening.again);
    desk.w.settle();
    assert_eq!(desk.shown(), ["The plan.md"]);
}

#[test]
fn a_file_sent_does_not_open_over_a_file_of_the_device_opened_since() {
    let (mut desk, blob) = with_an_attachment();
    desk.studio.write("todo.md", "- ship\n");
    let held = desk.hold_request(Kind::GetBlob);
    desk.open_attachment(&blob);
    desk.w.until_held(&held);
    desk.show_files();
    desk.open_file("todo.md");
    desk.w.release(held);
    desk.w.settle();
    assert_eq!(desk.shown(), Vec::<String>::new());
    assert_eq!(desk.file().path, desk.at("todo.md"));
}

// --- an agent's own subagent ------------------------------------------------------

#[test]
fn a_subagent_inside_an_agent_has_its_files_copied_not_sent_and_no_change_to_review() {
    let mut desk = looking();
    desk.agent_changed("code/src/login.rs", "fn other() {}\n");
    let inside = desk.studio.starts_inside(&desk.agent, "look-around");
    desk.w.settle();
    desk.chat = ChatId {
        profile: desk.chat.profile.clone(),
        agent: inside,
    };
    desk.open(&desk.chat.clone());
    desk.show_files();
    desk.open_link(line("login.rs", 1));
    let file = desk.file().clone();
    assert_eq!(file.refer, Offer::Disabled(Why::TakesNoMessage));
    assert_eq!(file.show_change, Offer::Hidden);
    desk.app.effects();
    desk.app.press(&file.copy);
    let copied = Effect::Copy("fn other() {}".to_owned());
    assert_eq!(desk.app.effects(), [copied]);
}

#[test]
fn a_link_in_prose_is_from_the_folder_of_its_file() {
    let mut desk = reading();
    desk.studio
        .write("code/docs/guide.md", "See the [notes](notes.md).\n");
    desk.open_file("../docs/guide.md");
    let prose = desk.content().prose();
    let runs = prose.blocks.iter().flat_map(|block| match block {
        ui_format::ProseBlock::Paragraph { text } => text.clone(),
        _ => Vec::new(),
    });
    let link = runs.filter_map(|run| run.file).next().expect("it links");
    desk.open_link(link);
    assert!(desk.reads().starts_with("# Notes"));
}
