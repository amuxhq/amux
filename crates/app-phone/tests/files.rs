//! A chat's files and a device's own, a page for each folder and file.

use app_core::files::{FileAct, FileFind, FilesAct, FilesOf, FilesPane, Listing};
use app_core::review::ReviewAct;
use app_core::{Act, ReviewRowOf, Tool};
use app_phone::{PhoneConfig, PhoneIntent, PhonePage, SheetKind, Tab};
use ui_format::FileLink;
use wire::ByteKey;

use crate::support::{Pocket, in_pocket, on_each_phone};

/// An agent at work in one folder of a repository on the studio, its chat
/// open.
fn at_work(p: &mut Pocket) -> ChatFiles {
    write_code(p);
    p.studio.repo("code");
    opened(p)
}

/// The same files in no repository: where nothing turns on what Git says,
/// which takes its time.
fn reading(p: &mut Pocket) -> ChatFiles {
    write_code(p);
    opened(p)
}

fn write_code(p: &mut Pocket) {
    p.studio.write("code/README.md", "# Code\n");
    p.studio.write("code/src/login.rs", "fn login() {}\n");
    p.studio.write("code/src/web/page.ts", "export {};\n");
}

/// An agent at work in `~/code/src`, its chat open.
fn opened(p: &mut Pocket) -> ChatFiles {
    let agent = p.studio.agent_in("fix-login", "~/code/src");
    p.w.settle();
    p.open(&agent);
    let chat = p.chat(&agent);
    let card = p.app.screen().chats[&chat].parts.agent.card.as_ref();
    let works_in = card.expect("it is listed").folder.clone();
    ChatFiles { chat, works_in }
}

struct ChatFiles {
    chat: app_core::kit::ChatId,
    /// The folder the agent works in, as its overview opens it.
    works_in: String,
}

impl ChatFiles {
    fn of(&self) -> FilesOf {
        FilesOf::Agent(self.chat.clone())
    }

    fn page(&self, tool: Tool) -> PhonePage {
        PhonePage::Tool(self.chat.clone(), tool)
    }

    fn folder(&self, path: &str) -> PhonePage {
        self.page(Tool::Folder(path.to_owned()))
    }
}

impl Pocket {
    /// Where a path under the studio's home is.
    fn at(&self, path: &str) -> String {
        let mut out = self.studio.home();
        for part in path.split('/').filter(|part| !part.is_empty()) {
            out.push(part);
        }
        out.to_str().expect("it is text").to_owned()
    }

    fn files(&mut self, of: &FilesOf, act: FilesAct) {
        self.go(Act::Files(of.clone(), act));
    }

    /// Taps a folder, or a crumb of the path above.
    fn tap_folder(&mut self, of: &FilesOf, path: &str) {
        let path = self.at(path);
        self.files(of, FilesAct::Folder(path));
    }

    fn open_file(&mut self, of: &FilesOf, path: &str) {
        let link = FileLink::whole(&self.at(path));
        self.files(of, FilesAct::Open { link, aside: false });
    }

    fn looked(&self, of: &FilesOf) -> &FilesPane {
        let files = self.app.screen().files.get(of);
        files.expect("its files are on screen")
    }

    /// The names a folder's page lists.
    fn listed(&self, of: &FilesOf, path: &str) -> Vec<String> {
        let rows = &self.looked(of).rows[&Listing::Folder(path.to_owned())];
        rows.iter().map(|row| row.name.clone()).collect()
    }

    /// The studio's own files, from its home.
    fn of_studio(&self) -> FilesOf {
        FilesOf::Device {
            profile: ByteKey(self.phone.profile()),
            host: ByteKey(self.studio.host_id()),
        }
    }
}

#[test]
fn files_open_over_the_chat_a_page_for_each_folder_and_file_and_back_walks_them() {
    on_each_phone(|mut p| {
        let files = reading(&mut p);
        let of = files.of();
        p.open_over(files.folder(&files.works_in));
        assert_eq!(p.listed(&of, &files.works_in), ["web", "login.rs"]);

        let web = p.at("code/src/web");
        p.tap_folder(&of, "code/src/web");
        assert_eq!(p.listed(&of, &web), ["page.ts"]);
        p.open_file(&of, "code/src/web/page.ts");
        let Some(PhonePage::Tool(_, Tool::File(id))) = p.stack().last().cloned() else {
            panic!("the file is a page: {:?}", p.stack());
        };
        assert_eq!(p.looked(&of).open[0].id, id);
        let pages = [
            PhonePage::Chat(files.chat.clone()),
            files.folder(&files.works_in),
            files.folder(&web),
            files.page(Tool::File(id)),
        ];
        assert_eq!(p.stack(), pages);

        p.back();
        assert_eq!(p.stack(), pages[..3]);
        assert!(p.looked(&of).open.is_empty());
        p.back();
        assert_eq!(p.stack(), pages[..2]);
        assert_eq!(p.listed(&of, &files.works_in), ["web", "login.rs"]);
    });
}

#[test]
fn a_folder_above_is_gone_back_to_where_it_is_beneath_and_not_opened_twice() {
    on_each_phone(|mut p| {
        let files = reading(&mut p);
        let of = files.of();
        p.open_over(files.folder(&files.works_in));
        let start = p.ids();
        p.tap_folder(&of, "code/src/web");

        // The crumb of the folder the files start at, by its whole path.
        p.tap_folder(&of, "code/src");
        assert_eq!(p.ids(), start);

        let code = p.at("code");
        p.tap_folder(&of, "code");
        assert_eq!(p.stack().last(), Some(&files.folder(&code)));
        assert_eq!(p.listed(&of, &code), ["src", "README.md"]);
        p.tap_folder(&of, "code/src");
        assert_eq!(p.ids(), start);
    });
}

#[test]
fn a_change_shown_from_a_file_goes_back_to_the_review_it_was_opened_from() {
    on_each_phone(|mut p| {
        let files = at_work(&mut p);
        let of = files.of();
        p.open_over(files.page(Tool::Review));
        let review = p.ids();
        let changed = FilesAct::OpenChanged {
            path: "src/login.rs".to_owned(),
            line: None,
        };
        p.files(&of, changed);
        let Some(PhonePage::Tool(_, Tool::File(id))) = p.stack().last().cloned() else {
            panic!("the file is a page: {:?}", p.stack());
        };
        p.files(&of, FilesAct::File(id, FileAct::ShowChange));
        assert_eq!(p.ids(), review);
    });
}

#[test]
fn back_puts_the_map_away_before_it_leaves_the_review() {
    on_each_phone(|mut p| {
        let files = at_work(&mut p);
        let review = files.page(Tool::Review);
        p.open_over(review.clone());
        let chat = files.chat.clone();
        let page = |p: &Pocket| {
            let shown = p.app.screen().chats[&chat].parts.review.clone();
            shown.and_then(|it| it.page).expect("the review is shown")
        };
        p.go(Act::Review(chat.clone(), ReviewAct::Map(true)));
        assert!(page(&p).map);
        p.back();
        assert!(!page(&p).map);
        assert_eq!(p.stack().last(), Some(&review));
        p.back();
        assert_ne!(p.stack().last(), Some(&review));
    });
}

#[test]
fn a_phone_with_a_back_of_its_own_lets_go_of_what_is_picked_and_shuts_a_search_first() {
    let mut p = in_pocket(PhoneConfig::android());
    let files = at_work(&mut p);
    p.studio
        .write("code/src/login.rs", "fn login() { todo!() }\n");
    let review = files.page(Tool::Review);
    p.open_over(review.clone());
    let chat = files.chat.clone();
    let picks = |p: &Pocket| {
        let shown = p.app.screen().chats[&chat].parts.review.clone();
        shown.and_then(|it| it.page?.picked).is_some()
    };
    let rows = p.app.screen().chats[&chat].review.clone();
    let line = rows
        .shared()
        .find(|row| matches!(row.of, ReviewRowOf::Line(_)));
    let line = line.expect("a line changed").key.clone();
    p.go(Act::Review(chat.clone(), ReviewAct::Tap(line)));
    assert!(picks(&p));
    p.back();
    assert!(!picks(&p));
    assert_eq!(p.stack().last(), Some(&review));

    let of = files.of();
    p.open_file(&of, "code/src/login.rs");
    let Some(PhonePage::Tool(_, Tool::File(id))) = p.stack().last().cloned() else {
        panic!("the file is a page: {:?}", p.stack());
    };
    let searched = |p: &Pocket| p.looked(&of).open.iter().any(|file| file.search.is_some());
    p.files(&of, FilesAct::File(id, FileAct::Find(FileFind::Open)));
    assert!(searched(&p));
    p.back();
    assert!(!searched(&p));
    assert_eq!(p.stack().last(), Some(&files.page(Tool::File(id))));
    p.back();
    assert_eq!(p.stack().last(), Some(&review));
}

#[test]
fn what_comes_of_files_once_the_person_has_left_them_moves_nothing() {
    on_each_phone(|mut p| {
        let files = reading(&mut p);
        let of = files.of();
        p.open_over(files.folder(&files.works_in));
        p.back();
        p.back();
        p.tap_folder(&of, "code/src/web");
        p.open_file(&of, "code/src/login.rs");
        assert_eq!(p.stack(), []);
    });
}

#[test]
fn a_devices_own_files_open_on_devices_stay_there_and_start_an_agent_in_a_folder() {
    on_each_phone(|mut p| {
        p.studio.write("code/README.md", "# Code\n");
        let of = p.of_studio();
        p.go(PhoneIntent::Tab(Tab::Devices));
        p.open_over(PhonePage::DeviceFiles(
            of.clone(),
            Tool::Folder(String::new()),
        ));
        assert_eq!(p.frame().tab, Tab::Devices);
        assert!(p.listed(&of, "").contains(&"code".to_owned()));
        let code = p.at("code");
        p.tap_folder(&of, "code");
        let pages = [
            PhonePage::DeviceFiles(of.clone(), Tool::Folder(String::new())),
            PhonePage::DeviceFiles(of.clone(), Tool::Folder(code.clone())),
        ];
        assert_eq!(p.stack(), pages);

        // The crumb of home, by its whole path, is the page they started on.
        let ids = p.ids();
        let home = p.studio.home().to_str().expect("it is text").to_owned();
        p.files(&of, FilesAct::Folder(home));
        assert_eq!(p.ids(), ids[..1]);
        p.tap_folder(&of, "code");

        // Away on the other tab and back, the folder is as it was.
        p.go(PhoneIntent::Tab(Tab::Agents));
        assert!(!p.app.screen().files.contains_key(&of));
        p.go(PhoneIntent::Tab(Tab::Devices));
        assert_eq!(p.stack(), pages);
        assert_eq!(p.listed(&of, &code), ["README.md"]);

        let here = p
            .looked(&of)
            .folders
            .iter()
            .find(|folder| folder.path == code);
        let new_agent = here.expect("its page is there").new_agent.clone();
        p.app.press(&new_agent);
        p.w.settle();
        match p.is_iphone() {
            true => assert_eq!(
                (p.stack(), p.sheet()),
                (pages.to_vec(), Some(SheetKind::NewAgent))
            ),
            false => assert_eq!(p.stack().last(), Some(&PhonePage::NewAgent)),
        }
        assert!(p.on_new_agent());
        p.back();
        assert_eq!(p.stack(), pages);
    });
}
