//! Looking through the files on a device, and bringing them here.

use std::fs;
use std::sync::Arc;

use app_core::files::{
    FileAct, FileAt, FileContent, FileShows, FileView, FilesAct, FilesOf, FilesPane, FindAct,
    FindView, Finder, LineRange, Listing,
};
use app_core::kit::{CopySaid, CopyStep, Effect, HostNews, Kind, Offer};
use app_core::{Act, FieldId, Page, Tool, Why};
use app_desk::DeskIntent;
use app_world::{Machine, World};
use ui_view::{FileLink, FilesProblem, FolderRow, FolderRowOf, FoundRun, LinesChanged};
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

/// The same, all on the device the person is at.
fn looking_here() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let agent = repository(studio);
    Desk::open_at(w, studio, studio, agent)
}

fn repository(studio: Machine) -> ui_state::AgentKey {
    let notes = "# Notes\n\nLogging in is in [login](../src/login.rs).\n";
    studio.write("code/README.md", "# Code\n");
    studio.write("code/docs/notes.md", notes);
    studio.write("code/src/login.rs", LOGIN);
    studio.write("code/src/main.rs", "fn main() {}\n");
    studio.write("code/src/web/page.ts", "export {};\n");
    studio.repo("code");
    studio.agent_in("fix-login", "~/code/src")
}

/// The same, with the files on screen.
fn with_files() -> Desk {
    let mut desk = looking();
    desk.show_files();
    desk
}

impl Desk {
    fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn show_files(&mut self) {
        self.go(DeskIntent::OpenTool(Tool::Files));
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
        self.go(DeskIntent::OpenFilesOf {
            profile: ByteKey(self.here.profile()),
            host: ByteKey(self.studio.host_id()),
        });
    }

    fn files(&self) -> &FilesPane {
        self.files_of(&self.of())
    }

    fn files_of(&self, of: &FilesOf) -> &FilesPane {
        let files = self.app.screen().files.get(of);
        files.expect("its files are on screen")
    }

    fn file_act(&mut self, act: FilesAct) {
        self.go(Act::Files(self.of(), act));
    }

    /// Where a path under the studio's home is.
    fn at(&self, path: &str) -> String {
        let home = fs::canonicalize(self.studio.home()).expect("the studio has a home");
        home.join(path).to_str().expect("it is text").to_owned()
    }

    fn press_folder(&mut self, path: &str) {
        let path = self.at(path);
        self.file_act(FilesAct::Toggle(path));
    }

    fn tree(&self) -> Vec<String> {
        drawn(&self.files().rows[&Listing::Tree])
    }

    fn open_link(&mut self, link: FileLink) {
        self.file_act(FilesAct::Open { link, aside: false });
    }

    fn open_file(&mut self, path: &str) {
        self.open_link(FileLink::whole(path));
    }

    fn file(&self) -> &FileView {
        let open = &self.files().open;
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
        let finds = &self.files().finds;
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
    assert_eq!(desk.files().folders[0].name, "code");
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
    let folder = &desk.files().folders[0];
    let crumbs: Vec<&str> = folder.crumbs.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(crumbs, ["~", "plans"]);
}
