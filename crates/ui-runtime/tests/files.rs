//! A person on the laptop looks through the desk's files: two real nodes on
//! a loopback link, the desk with a repository and an agent in it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use client::{Client, Surface, SystemClock};
use net_harness::{AgentDecl, HostDecl, Net, Topology};
use provider_fakes::script::Step;
use support::until_within;
use ui_runtime::Fleet;
use ui_runtime::files::Files;
use ui_view::{FileBody, FileLink, FilesDelta, FilesProblem, FolderRowOf, FoundRun, LinesChanged};

use crate::support;

const PATIENCE: Duration = Duration::from_secs(20);

const MAIN: &str = "use std::io;\n\nfn main() {\n    let needle = 1;\n}\n";

fn topology(agent: bool) -> Topology {
    let files = [
        ("site/README.md", "# The site\n"),
        ("site/src/app/main.rs", MAIN),
        ("site/src/app/lib.rs", "pub struct Needle;\n"),
        ("site/.gitignore", "target\n"),
    ];
    let topology = Topology::new()
        .host_decl(HostDecl {
            name: "desk".to_owned(),
            repositories: vec!["site".to_owned()],
            files: (files.iter())
                .map(|(path, text)| (path.to_string(), text.to_string()))
                .collect(),
            ..HostDecl::default()
        })
        .host("laptop")
        .link("desk", "laptop");
    if !agent {
        return topology;
    }
    topology.agent(AgentDecl {
        repository: Some("site".to_owned()),
        ..AgentDecl::new("coder", "desk")
            .prompt("Tidy up.")
            .steps(vec![
                Step::Text {
                    chunks: vec!["Tidied.".to_owned()],
                },
                Step::TurnEnd,
                Step::Text {
                    chunks: vec!["Added a file.".to_owned()],
                },
                Step::TurnEnd,
            ])
    })
}

struct Look {
    net: Net,
    fleet: Fleet,
    files: Arc<Files>,
    /// Each part as it last moved.
    now: FilesDelta,
    moved: tokio::sync::watch::Receiver<()>,
    site: PathBuf,
}

impl Look {
    async fn at(net: Net, agent: Option<&str>) -> Look {
        let client = Client::in_memory(net.entrance("laptop").unwrap(), Surface::Mac);
        let fleet = Fleet::connect(client, SystemClock).await.unwrap();
        let desk = net.host("desk").unwrap();
        let host = desk.host_id.as_bytes().to_vec();
        let site = desk.work.with_file_name("repositories").join("site");
        let site = std::fs::canonicalize(site).unwrap();
        until_within(PATIENCE, fleet.changed(), || {
            let state = fleet.state();
            let there = state.host(&host)?.trusted()?.reach.is_some();
            let key = agent.map(|name| net.agent(name).unwrap().id);
            let listed = key.is_none_or(|id| state.find(id.as_bytes()).is_some());
            (there && listed).then_some(())
        })
        .await;
        let key = agent.map(|name| {
            let id = net.agent(name).unwrap().id;
            let state = fleet.state();
            ui_state::agent_key(state.find(id.as_bytes()).unwrap())
        });
        let files = fleet.files(&host, key.as_ref());
        let moved = files.changed();
        Look {
            net,
            fleet,
            files,
            now: FilesDelta::default(),
            moved,
            site,
        }
    }

    fn take(&mut self) {
        let delta = self.files.take();
        let now = &mut self.now;
        now.tree = delta.tree.or(now.tree.take());
        now.found = delta.found.or(now.found.take());
        now.choices = delta.choices.or(now.choices.take());
        now.marks.extend(delta.marks);
        for page in delta.folders {
            now.folders.retain(|held| held.asked != page.asked);
            now.folders.push(page);
        }
    }

    /// Waits for what has moved to show what `seen` looks for.
    async fn see<T>(&mut self, what: &str, seen: impl Fn(&FilesDelta) -> Option<T>) -> T {
        let found = tokio::time::timeout(PATIENCE, async {
            loop {
                self.take();
                if let Some(found) = seen(&self.now) {
                    return found;
                }
                self.moved.changed().await.unwrap();
            }
        })
        .await;
        found.unwrap_or_else(|_| panic!("never saw {what}: {:#?}", self.now))
    }

    fn path(&self, below: &str) -> String {
        self.site.join(below).to_string_lossy().into_owned()
    }
}

fn rows(delta: &FilesDelta) -> Vec<String> {
    let tree = delta.tree.iter().flat_map(|tree| &tree.rows);
    tree.map(|row| {
        let mark = match &row.of {
            FolderRowOf::Folder { open: true } => "v ",
            FolderRowOf::Folder { open: false } => "> ",
            FolderRowOf::File { .. } => "",
            of => return format!("{of:?}"),
        };
        let changed = match row.changed {
            Some(LinesChanged { added, removed }) => format!(" +{added} -{removed}"),
            None if row.changed_inside => " *".to_owned(),
            None => String::new(),
        };
        let depth = "  ".repeat(row.depth as usize);
        format!("{depth}{mark}{}{changed}", row.name)
    })
    .collect()
}

fn text(runs: &[FoundRun]) -> String {
    (runs.iter())
        .map(|run| match run.lit {
            true => format!("[{}]", run.text),
            false => run.text.clone(),
        })
        .collect()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_for_a_new_agent_is_found_by_its_path() {
    let net = Net::start(topology(false)).await.unwrap();
    let mut look = Look::at(net, None).await;
    let above = look.site.parent().unwrap().to_string_lossy().into_owned();

    look.files.choose(&format!("{above}/si"), None);
    let site = look.path("");
    let site = site.trim_end_matches('/').to_owned();
    let choice = look
        .see("the repository offered", |now| {
            now.choices.as_ref()?.folders.first().cloned()
        })
        .await;
    assert_eq!((choice.path.as_str(), choice.takes), (site.as_str(), true));
    assert!(choice.in_repository && choice.mark.is_some());

    // Its whole path can be taken as it stands, and one inside it opens.
    look.files.choose(&format!("{site}/"), None);
    let choices = look
        .see("what is in it", |now| {
            now.choices.clone().filter(|it| it.take.is_some())
        })
        .await;
    assert_eq!(choices.take.unwrap().path, site);
    let names: Vec<String> = choices.folders.iter().map(|it| text(&it.name)).collect();
    assert_eq!(names, ["src/app"]);
    assert!(!choices.folders[0].takes && choices.folders[0].in_repository);

    look.files.choose(&format!("{above}/nowhere"), None);
    let missing = look
        .see("that it leads nowhere", |now| {
            now.choices.as_ref()?.missing.clone()
        })
        .await;
    assert!(missing.ends_with("/nowhere"), "{missing}");
    look.net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_of_a_device_searches_from_the_folder_it_shows() {
    let net = Net::start(topology(false)).await.unwrap();
    let mut look = Look::at(net, None).await;
    let site = look.path("").trim_end_matches('/').to_owned();
    let above = look.site.parent().unwrap().to_string_lossy().into_owned();
    let listed = |path: &str| {
        let path = path.to_owned();
        move |now: &FilesDelta| {
            let page = now.folders.iter().find(|page| page.asked == path)?;
            let loading = |row: &ui_view::FolderRow| matches!(row.of, FolderRowOf::Loading);
            (!page.rows.iter().any(loading)).then_some(page.repository)
        }
    };

    // Outside a repository its rows are narrowed.
    look.files.browse(&above);
    assert!(!look.see("the folder above", listed(&above)).await);
    look.files.search_from(&above, "si");
    look.see("the repository by name", |now| {
        let files = &now.found.as_ref()?.files;
        files
            .iter()
            .any(|it| it.folder && it.path == site)
            .then_some(())
    })
    .await;

    // Inside one all of it is searched, with the same words.
    look.files.browse(&site);
    assert!(look.see("the repository", listed(&site)).await);
    look.files.search_from(&site, "main");
    let main = look.path("src/app/main.rs");
    look.see("a file of the repository", |now| {
        let files = &now.found.as_ref()?.files;
        files.iter().any(|it| it.path == main).then_some(())
    })
    .await;

    // The page the look began on is still the device's home.
    look.files.browse("");
    let home = look
        .see("home", |now| {
            let page = now.folders.iter().find(|page| page.asked.is_empty())?;
            (!page.path.is_empty()).then(|| page.path.clone())
        })
        .await;
    assert_ne!(home, site);
    assert!(!site.starts_with(&home), "the test's repository is not under home");
    look.net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn files_on_another_device_are_browsed_searched_and_read() {
    let net = Net::start(topology(true)).await.unwrap();
    net.settle("coder").await.unwrap();
    let mut look = Look::at(net, Some("coder")).await;
    write(&look.site.join("target/junk.txt"), "needle\n");
    let main = look.path("src/app/main.rs");
    write(Path::new(&main), &MAIN.replace("= 1", "= 2"));

    // A search can open before the folder it is in is known.
    look.files.search(Some("needle"));
    look.files.begin().await;
    look.see("the lines of a search begun first", |now| {
        let found = now.found.as_ref()?;
        (!found.searching && found.lines_total == 2).then_some(())
    })
    .await;
    look.files.search(None);
    // A page asked for by no path is of the folder the tree shows.
    look.files.browse("");
    let top = look.path("").trim_end_matches('/').to_owned();
    look.see("the top on a page", |now| {
        let page = now.folders.iter().find(|page| page.asked.is_empty())?;
        (page.path == top && page.repository && page.rows.len() == 4).then_some(())
    })
    .await;
    look.see("the tree", |now| {
        let rows = rows(now);
        (rows.len() == 4 && rows[0] == "> src/app *").then_some(())
    })
    .await;
    assert!(look.now.tree.as_ref().unwrap().repository);

    // A file opens by a path as the agent writes it, with the tree open
    // down to it and its changed line marked.
    let link = FileLink {
        path: "src/app/main.rs".into(),
        line: Some(4),
        last_line: None,
    };
    let page = look.files.read(&link).await.unwrap();
    assert_eq!((page.path.as_str(), page.line), (main.as_str(), Some(4)));
    assert_eq!(page.place, "src/app/main.rs");
    let crumbs: Vec<&str> = page.crumbs.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(crumbs, ["site", "src", "app", "main.rs"]);
    assert_eq!(ui_view::scope_at(&page.scopes, 4), ["fn main"]);
    assert!(matches!(page.body, FileBody::Text { .. }));
    let marks = look
        .see("the changed line", |now| now.marks.last().cloned())
        .await;
    assert_eq!(
        marks.changed,
        Some(LinesChanged {
            added: 1,
            removed: 1
        })
    );
    assert_eq!((marks.lines[0].start, marks.lines[0].count), (4, 1));
    look.see("the tree opened to it", |now| {
        let rows = rows(now);
        let there = rows.contains(&"  main.rs +1 -1".to_owned());
        (there && rows[0] == "v src/app").then_some(())
    })
    .await;

    // Names come from here, and lines from the device.
    look.files.search(Some(""));
    let found = look
        .see("the change offered", |now| now.found.clone())
        .await;
    assert_eq!(found.files[0].path, main);
    look.files.search(Some("needle"));
    let found = look
        .see("the lines", |now| {
            (now.found.clone()).filter(|it| !it.searching && it.lines_total == 2)
        })
        .await;
    let lines: Vec<String> = (found.text.iter())
        .flat_map(|file| file.lines.iter().map(|line| text(&line.runs)))
        .collect();
    assert_eq!(lines, ["pub struct [Needle];", "let [needle] = 2;"]);
    look.files.search(Some("app/ma"));
    look.see("a name narrowed by its folder", |now| {
        let found = now.found.as_ref()?;
        (found.files.len() == 1 && text(&found.files[0].name) == "[ma]in.rs").then_some(())
    })
    .await;
    look.files.search(None);

    let copy = look.site.with_file_name("copy.rs");
    look.files.save(&main, &copy).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(&copy).unwrap(),
        MAIN.replace("= 1", "= 2")
    );

    // A file of another repository is named by its whole path: from its own
    // top it would read as one of the agent's.
    let other = look.site.with_file_name("other");
    write(&other.join("src/app/main.rs"), MAIN);
    let made = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&other)
        .status()
        .unwrap();
    assert!(made.success());
    let other = other.join("src/app/main.rs").canonicalize().unwrap();
    let other = other.to_str().unwrap();
    let page = look.files.read(&FileLink::whole(other)).await.unwrap();
    assert_eq!(page.place, other);

    let gone = look.files.read(&FileLink::whole("src/gone.rs")).await;
    assert_eq!(gone.unwrap_err(), FilesProblem::Gone);

    // What the agent changes next shows without being asked for.
    write(&look.site.join("new.txt"), "one\ntwo\n");
    look.net.send("coder", "One more.").await.unwrap();
    look.see("the new file", |now| {
        rows(now)
            .contains(&"new.txt +2 -0".to_owned())
            .then_some(())
    })
    .await;

    // A device that leaves keeps what is shown of it, and is asked again
    // when it is back.
    look.net.sever_link("desk", "laptop").unwrap();
    let there = look.fleet.changed();
    until_within(PATIENCE, there, || {
        let state = look.fleet.state();
        let reach = state.host(look.files.host())?.trusted()?.reach.clone()?;
        matches!(reach, wire::trusted::Reach::Offline(_)).then_some(())
    })
    .await;
    let path = look.path("target");
    look.files.toggle(&path);
    look.see("that the device is away", |now| {
        let rows = rows(now);
        rows.contains(&"Problem { problem: Offline }".to_owned())
            .then_some(())
    })
    .await;
    look.net.restore_link("desk", "laptop").await.unwrap();
    look.see("the folder once the device is back", |now| {
        rows(now).contains(&"  junk.txt".to_owned()).then_some(())
    })
    .await;
    look.net.shutdown().await.unwrap();
}
