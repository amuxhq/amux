//! An agent's files on the phone: searched from a folder, prose and its
//! source, lines picked, a search in a file, a picture, and a file that is
//! gone.

use app_core::files::{
    FileAct, FileFind, FileShows, FileView, FilesAct, FilesOf, FindAct, Finder, Listing,
};
use app_core::{Act, FieldId, Tool};
use app_phone::{PhoneIntent, PhonePage};
use app_world::World;
use ui_format::FileLink;

use crate::pocket::{ChatPocket, PHONE, Scene, Screens};

pub const SCENES: &[Scene] = &[found, opened];

const README: &str = "# Relay

The relay hands bytes from one device to another when neither can reach the
other by itself.

## Running it

```sh
cargo run -p relay -- --listen 127.0.0.1:7400
```

- `--listen` is where devices **connect**
- `--store` keeps [what it knows of them](docs/STORE.md) between runs

| Flag | Usually |
| --- | --- |
| `--listen` | `0.0.0.0:7400` |
| `--store` | `~/.relay` |
";

const LINK: &str = "use std::time::Duration;

/// A link between two devices, by way of the relay.
pub struct Link {
    /// How long a side may be silent before the link is taken to be gone.
    silent: Duration,
    settled: bool,
}

impl Link {
    pub fn new(silent: Duration) -> Self {
        Self { silent, settled: false }
    }

    /// The other side has said hello, and the link may be used.
    pub fn settle(&mut self) {
        self.settled = true;
    }

    pub fn is_settled(&self) -> bool {
        self.settled
    }

    pub fn is_gone(&self, since_heard: Duration) -> bool {
        self.settled && since_heard > self.silent
    }
}
";

/// A chat in a repository, and its files.
fn looking() -> (ChatPocket, FilesOf) {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let phone = w.phone(PHONE);
    w.pair(phone, studio);
    studio.write("relay/README.md", README);
    studio.write("relay/src/link.rs", LINK);
    studio.write("relay/src/links/settled.rs", "pub struct Settled;\n");
    studio.write(
        "relay/tests/link_settles.rs",
        "#[test]\nfn link_settles() {}\n",
    );
    let picture = studio.home().join("relay/docs/route.png");
    std::fs::create_dir_all(picture.parent().expect("it is in a folder")).expect("it is made");
    std::fs::write(picture, ROUTE).expect("the picture is written");
    studio.repo("relay");
    let agent = studio.agent_in("relay-link", "~/relay");
    let mut cp = ChatPocket::with(w, studio, phone, agent);
    cp.go(PhoneIntent::Open(PhonePage::Chat(cp.chat.clone())));
    let of = FilesOf::Agent(cp.chat.clone());
    (cp, of)
}

fn found(screens: &Screens) {
    let (mut cp, of) = looking();
    let folder = cp.studio.home().join("relay").display().to_string();
    let page = Tool::Folder(folder.clone());
    cp.go(PhoneIntent::Open(PhonePage::Tool(cp.chat.clone(), page)));
    let finder = Finder::In(Listing::Folder(folder));
    cp.go(Act::Files(
        of.clone(),
        FilesAct::Find(finder.clone(), FindAct::Open),
    ));
    let field = FieldId::FindFiles(of, finder);
    cp.p.app.type_into(&field, "settle");
    cp.p.w.settle();
    cp.p.w.advance(1_000);
    cp.write(screens, "files.found");
}

fn opened(screens: &Screens) {
    let (mut cp, of) = looking();
    let opens = |cp: &mut ChatPocket, path: &str| -> u64 {
        let path = cp.studio.home().join("relay").join(path);
        let link = FileLink::whole(path.to_str().expect("it is text"));
        cp.go(Act::Files(
            of.clone(),
            FilesAct::Open { link, aside: false },
        ));
        shown(cp, &of).id
    };
    let does = |id, act| Act::Files(of.clone(), FilesAct::File(id, act));

    let readme = opens(&mut cp, "README.md");
    assert!(matches!(shown(&cp, &of).shows, FileShows::Prose(_)));
    cp.write(screens, "files.prose");
    cp.go(does(readme, FileAct::Turn));
    assert!(matches!(shown(&cp, &of).shows, FileShows::Lines(_)));
    cp.write(screens, "files.source");
    cp.p.back();

    let link = opens(&mut cp, "src/link.rs");
    for (line, stretch) in [(10, false), (13, true)] {
        cp.go(does(link, FileAct::Pick { line, stretch }));
    }
    cp.write(screens, "files.picked");
    cp.go(does(link, FileAct::LetGo));
    cp.go(does(link, FileAct::Find(FileFind::Open)));
    let field = FieldId::FileSearch(of.clone(), link);
    cp.p.app.type_into(&field, "settled");
    cp.p.w.settle();
    cp.go(does(link, FileAct::Find(FileFind::Step(true))));
    cp.write(screens, "files.find");
    cp.p.back();

    opens(&mut cp, "docs/route.png");
    assert!(matches!(shown(&cp, &of).shows, FileShows::Picture { .. }));
    cp.write(screens, "files.picture");
    cp.p.back();

    opens(&mut cp, "docs/STORE.md");
    assert!(matches!(shown(&cp, &of).shows, FileShows::Not(_)));
    cp.write(screens, "files.gone");
}

/// The file on the page in front.
fn shown<'a>(cp: &'a ChatPocket, of: &FilesOf) -> &'a FileView {
    let screen = cp.p.app.screen();
    let page = screen.frame.stack.last().map(|it| &it.page);
    let Some(PhonePage::Tool(_, Tool::File(id))) = page else {
        panic!("no file is open");
    };
    let mut open = screen.files[of].open.iter();
    open.find(|file| file.id == *id).expect("it is open")
}

const ROUTE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x01, 0x40, 0x00, 0x00, 0x00, 0xc8, 0x02, 0x03, 0x00, 0x00, 0x00, 0xe4, 0x6a, 0xd0,
    0x38, 0x00, 0x00, 0x00, 0x0c, 0x50, 0x4c, 0x54, 0x45, 0x1b, 0x5e, 0x8c, 0xf2, 0xb1, 0x34, 0xe9,
    0xe4, 0xd8, 0x3a, 0x8f, 0x6a, 0x57, 0x9d, 0x0b, 0x0a, 0x00, 0x00, 0x00, 0xe9, 0x49, 0x44, 0x41,
    0x54, 0x78, 0xda, 0xed, 0xd8, 0xc1, 0x0d, 0x84, 0x30, 0x0c, 0x44, 0x51, 0xb2, 0x12, 0x25, 0xd0,
    0x0f, 0x25, 0xe4, 0x80, 0xfb, 0xe3, 0x4c, 0x93, 0x80, 0x56, 0xbb, 0x22, 0x5c, 0xb0, 0x8c, 0xe6,
    0x90, 0x28, 0x7f, 0x0a, 0x78, 0xc2, 0x31, 0x02, 0x3b, 0xc3, 0x40, 0x08, 0x21, 0x84, 0x10, 0x42,
    0xfa, 0xcc, 0x64, 0x66, 0x4a, 0x6f, 0x3c, 0x3d, 0x5b, 0x74, 0x5e, 0xb2, 0x6f, 0xb2, 0xf6, 0x01,
    0x95, 0x8f, 0x68, 0xbf, 0xcc, 0xda, 0x8a, 0x75, 0x35, 0x4f, 0x7f, 0xd0, 0xc4, 0x15, 0xab, 0x6a,
    0x4e, 0x17, 0x98, 0x95, 0x3d, 0xd6, 0xf5, 0xf9, 0x3a, 0x42, 0xd1, 0x21, 0xca, 0xc1, 0xc2, 0x93,
    0x74, 0x25, 0x95, 0x60, 0xae, 0x11, 0x1c, 0x4b, 0x70, 0x11, 0xf7, 0x44, 0xd2, 0x95, 0xfa, 0xc1,
    0x9b, 0xa7, 0x78, 0x6f, 0xaa, 0x07, 0xd3, 0x1d, 0xcc, 0x80, 0x80, 0x80, 0x80, 0x8d, 0x80, 0x1d,
    0x7e, 0xb1, 0x7b, 0xfc, 0x2f, 0xcb, 0x67, 0x9b, 0xfa, 0xc7, 0x39, 0xf9, 0x04, 0xdb, 0xc0, 0xd0,
    0xee, 0xef, 0x29, 0x9f, 0xed, 0x29, 0x6b, 0x7c, 0x93, 0x0a, 0x82, 0xfe, 0xae, 0x17, 0x05, 0xdd,
    0x6d, 0x34, 0x0a, 0xba, 0xfb, 0x72, 0x14, 0x74, 0x37, 0xfa, 0x30, 0xe8, 0xdd, 0x39, 0x84, 0x41,
    0xef, 0x56, 0x24, 0x0c, 0x7a, 0xf7, 0x36, 0x71, 0xd0, 0xb9, 0x59, 0x7a, 0x01, 0x3e, 0x07, 0x10,
    0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0xb0, 0x29, 0x70,
    0x17, 0x07, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10,
    0x10, 0x10, 0x10, 0xf0, 0x5d, 0x0e, 0x64, 0xa8, 0xf2, 0x55, 0xe4, 0x5d, 0x5c, 0xc2, 0x00, 0x00,
    0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];
