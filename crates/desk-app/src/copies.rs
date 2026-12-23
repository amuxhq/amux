//! Files the app writes for others: copies brought here off another device,
//! to be saved or shared, and files of a chat's to be opened.
//!
//! One thread does all the writing, and tells the screens when there is
//! something to share or open. Each copy gathers in a new file that is its
//! own, beside where it is to go, so what it replaces is whole until all of
//! it is there. The first thing to go wrong with a copy is told, and is the
//! end of it.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use app_core::ByteKey;
use app_core::files::FileContent;
use app_core::kit::{CopySaid, CopyStep, HostNews, Input};
use app_desk::DeskIntent;
use app_driver::Poster;

use crate::kept::{self, InOrder};
use crate::outside::{Ready, lock};
use crate::system;

#[derive(Clone)]
pub struct Copies {
    files: InOrder,
    going: Arc<Mutex<Going>>,
    core: Poster<DeskIntent>,
    ready: Sender<Ready>,
}

impl Copies {
    pub fn new(
        files: InOrder,
        kept: &Path,
        core: Poster<DeskIntent>,
        ready: Sender<Ready>,
    ) -> Self {
        let copies = Self {
            files,
            going: Arc::new(Mutex::new(Going::new(kept))),
            core,
            ready,
        };
        copies.then(|going, copies| {
            let (own, beside) = going.left();
            let copies = copies.clone();
            // Some may be on a drive that is slow to answer, or never does.
            std::thread::spawn(move || {
                for folder in own {
                    let _ = std::fs::remove_dir_all(folder);
                }
                for left in beside.into_iter().filter(|left| cleared(left)) {
                    copies.then(move |going, _| going.forget(&left));
                }
            });
        });
        copies
    }

    fn then(&self, job: impl FnOnce(&mut Going, &Self) + Send + 'static) {
        let copies = self.clone();
        self.files
            .then(move || job(&mut lock(&copies.going), &copies));
    }

    fn say(&self, copy: ByteKey, said: CopySaid) {
        let news = HostNews::CopyOut { copy, said };
        self.core.post(Input::Host(news));
    }

    /// Tells what went wrong, if anything did that was not told before.
    fn tell<T>(&self, copy: ByteKey, came: Option<io::Result<T>>) -> Option<T> {
        match came? {
            Ok(done) => Some(done),
            Err(error) => {
                self.say(copy, CopySaid::Failed(error.to_string()));
                None
            }
        }
    }

    /// The person said where it is to go, or nowhere.
    pub fn to(&self, copy: ByteKey, to: Option<PathBuf>) {
        let Some(to) = to else {
            return self.say(copy, CopySaid::Nowhere);
        };
        self.then(move |going, copies| {
            let began = going.begin(&copy, &to);
            if copies.tell(copy.clone(), began).is_some() {
                let to = to.to_string_lossy().into_owned();
                copies.say(copy, CopySaid::To(to));
            }
        });
    }

    /// `held` answers for a file the core has already.
    pub fn step(
        &self,
        copy: ByteKey,
        step: CopyStep,
        held: impl FnOnce(&ByteKey) -> Option<Arc<FileContent>>,
    ) {
        match step {
            // The system asks, and `to` hears of it.
            CopyStep::Ask { .. } => {}
            CopyStep::Bytes(bytes) => self.then(move |going, copies| {
                let added = going.add(&copy, &bytes);
                copies.tell(copy, added);
            }),
            CopyStep::Held(key) => {
                let held = held(&key);
                self.then(move |going, copies| {
                    let added = match &held {
                        Some(held) => going.add(&copy, held.bytes()),
                        None => going.fail(&copy, "The file is no longer open."),
                    };
                    copies.tell(copy, added);
                });
            }
            CopyStep::Save { to } => self.then(move |going, copies| {
                let saved = going.save(&copy, Path::new(&to));
                if copies.tell(copy.clone(), saved).is_some() {
                    copies.say(copy, CopySaid::Done);
                }
            }),
            CopyStep::Share { name } => self.then(move |going, copies| {
                let named = going.name(&copy, &name);
                if let Some(file) = copies.tell(copy.clone(), named) {
                    copies.say(copy, CopySaid::Done);
                    copies.ready(Ready::Share(file));
                }
            }),
            CopyStep::Drop => self.then(move |going, _| going.stop(&copy)),
        }
    }

    /// Has a file of a chat's opened.
    pub fn open(&self, name: String, bytes: Arc<[u8]>) {
        self.then(move |going, copies| match going.write(&name, &bytes) {
            Ok(file) => copies.ready(Ready::Open(file)),
            Err(error) => eprintln!("could not show {name}: {error}"),
        });
    }

    fn ready(&self, what: Ready) {
        let _ = self.ready.send(what);
        system::wake();
    }
}

/// The copies under way, as the thread that writes them knows them.
struct Going {
    /// None once something went wrong with it, or it was stopped: nothing
    /// more comes of it, and nothing more is told.
    copies: HashMap<ByteKey, Option<Part>>,
    /// What is shared or opened has a folder of its own in here. Others read
    /// it for as long as they like, so it stays until the app next starts.
    own: PathBuf,
    /// Names each file that gathers in a folder of the person's, for the app
    /// to clear when it next starts, had it no time to.
    list: PathBuf,
    /// Those an earlier run left.
    left: Vec<PathBuf>,
}

/// A copy as it gathers. Its file goes with it, unless it was put in place.
struct Part {
    path: PathBuf,
    file: Option<File>,
}

impl Part {
    fn new(path: PathBuf) -> io::Result<Self> {
        let file = File::options().write(true).create_new(true).open(&path)?;
        let file = Some(file);
        Ok(Self { path, file })
    }

    fn add(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.as_mut().map_or(Ok(()), |it| it.write_all(bytes))
    }

    fn put(mut self, to: &Path) -> io::Result<()> {
        // A drive elsewhere may say only now that it had no room.
        if let Some(file) = self.file.take()
            && let Err(error) = file.sync_all()
            && !cannot_sync(&error)
        {
            return Err(error);
        }
        os::fs::rename_patiently(&self.path, to)?;
        // What has its name next is not ours.
        self.path = PathBuf::new();
        Ok(())
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        // Windows removes no file that is open.
        self.file = None;
        if !self.path.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Whether it says that such a drive cannot be asked, rather than that
/// something was not written.
fn cannot_sync(error: &io::Error) -> bool {
    use io::ErrorKind::{InvalidInput, Unsupported};
    const ENOTSUP: i32 = 45;
    let mac = cfg!(target_os = "macos") && error.raw_os_error() == Some(ENOTSUP);
    mac || matches!(error.kind(), Unsupported | InvalidInput)
}

/// Around the name of a file that gathers in a folder of the person's.
const BEFORE: &str = ".amux-";
const AFTER: &str = ".part";

fn new_name() -> io::Result<String> {
    let mut random = [0; 8];
    aws_lc_rs::rand::fill(&mut random).map_err(|_| io::Error::other("no random numbers"))?;
    Ok(format!("{:016x}", u64::from_ne_bytes(random)))
}

impl Going {
    fn new(kept: &Path) -> Self {
        Self {
            copies: HashMap::new(),
            own: kept.join("out"),
            list: kept::file(kept, "desk/copies"),
            left: Vec::new(),
        }
    }

    /// What an earlier run left: folders of its own, and files in the
    /// person's. Asked before anything is written.
    fn left(&mut self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let listed = std::fs::read_to_string(&self.list).unwrap_or_default();
        self.left = listed.lines().map(PathBuf::from).collect();
        let own = std::fs::read_dir(&self.own).into_iter().flatten();
        let own = own.filter_map(|entry| Some(entry.ok()?.path()));
        (own.collect(), self.left.clone())
    }

    fn forget(&mut self, left: &Path) {
        let before = self.left.len();
        self.left.retain(|it| it != left);
        if self.left.len() != before {
            self.keep_list(None);
        }
    }

    fn keep_list(&self, new: Option<&Path>) {
        let parts = self.copies.values().flatten().map(|part| &*part.path);
        let parts = parts.filter(|path| !path.starts_with(&self.own));
        let all = parts.chain(new).chain(self.left.iter().map(|it| &**it));
        let list: String = all.map(|path| format!("{}\n", path.display())).collect();
        let list = Some(list.as_bytes()).filter(|list| !list.is_empty());
        if let Err(error) = kept::keep(&self.list, list) {
            eprintln!("could not keep the list of copies: {error}");
        }
    }

    /// Does the next thing to a copy, which goes on with the part that comes
    /// of it. None where it had come to nothing before.
    fn go<T>(
        &mut self,
        copy: &ByteKey,
        act: impl FnOnce(Part) -> io::Result<(Option<Part>, T)>,
    ) -> Option<io::Result<T>> {
        let part = match self.copies.remove(copy) {
            Some(None) => {
                self.copies.insert(copy.clone(), None);
                return None;
            }
            Some(Some(part)) => Ok(part),
            // One to be shared is told of by its first bytes.
            None => self
                .own_folder()
                .and_then(|own| Part::new(own.join("part"))),
        };
        let listed = part
            .as_ref()
            .is_ok_and(|part| !part.path.starts_with(&self.own));
        let (part, came) = match part.and_then(act) {
            Ok((part, done)) => (part.map(Some), Ok(done)),
            Err(error) => (Some(None), Err(error)),
        };
        let goes_on = matches!(part, Some(Some(_)));
        if let Some(part) = part {
            self.copies.insert(copy.clone(), part);
        }
        if listed && !goes_on {
            self.keep_list(None);
        }
        Some(came)
    }

    fn begin(&mut self, copy: &ByteKey, to: &Path) -> Option<io::Result<()>> {
        if self.copies.contains_key(copy) {
            return None;
        }
        let made = new_name().and_then(|name| {
            let part = to.with_file_name(format!("{BEFORE}{name}{AFTER}"));
            self.keep_list(Some(&part));
            Part::new(part)
        });
        let (part, came) = match made {
            Ok(part) => (Some(part), Ok(())),
            Err(error) => (None, Err(error)),
        };
        self.copies.insert(copy.clone(), part);
        if came.is_err() {
            self.keep_list(None);
        }
        Some(came)
    }

    fn add(&mut self, copy: &ByteKey, bytes: &[u8]) -> Option<io::Result<()>> {
        self.go(copy, |mut part| {
            part.add(bytes)?;
            Ok((Some(part), ()))
        })
    }

    fn fail(&mut self, copy: &ByteKey, why: &str) -> Option<io::Result<()>> {
        self.go(copy, |_| Err(io::Error::other(why)))
    }

    fn save(&mut self, copy: &ByteKey, to: &Path) -> Option<io::Result<()>> {
        self.go(copy, |part| part.put(to).map(|()| (None, ())))
    }

    /// Gives a copy to be shared its name.
    fn name(&mut self, copy: &ByteKey, name: &str) -> Option<io::Result<PathBuf>> {
        self.go(copy, |part| {
            let named = part.path.with_file_name(plain_name(name));
            part.put(&named)?;
            Ok((None, named))
        })
    }

    fn stop(&mut self, copy: &ByteKey) {
        // The person may yet say where it was to go.
        self.copies.insert(copy.clone(), None);
        self.keep_list(None);
    }

    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        let file = self.own_folder()?.join(plain_name(name));
        let mut part = Part::new(file.clone())?;
        part.add(bytes)?;
        part.put(&file)?;
        Ok(file)
    }

    /// A new folder, that nothing else is in.
    fn own_folder(&self) -> io::Result<PathBuf> {
        os::fs::create_private_dir(&self.own)?;
        let folder = self.own.join(new_name()?);
        std::fs::create_dir(&folder)?;
        Ok(folder)
    }
}

/// Removes what an earlier run left, and says whether there is no more of it
/// to do. A drive that is not there now may be back another time.
fn cleared(left: &Path) -> bool {
    let name = left.file_name().unwrap_or_default().to_string_lossy();
    if !name.starts_with(BEFORE) || !name.ends_with(AFTER) {
        return true;
    }
    let there = || left.parent().is_some_and(Path::is_dir);
    match std::fs::remove_file(left) {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::NotFound && there(),
    }
}

/// The last part of a name another device gave, so a file called by it stays
/// in its folder, without the signs no file on Windows can be called by.
fn plain_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    match last {
        "" | "." | ".." => "file".to_owned(),
        last => last.replace([':', '*', '?', '"', '<', '>', '|'], "_"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the person's, with the app's own beside it.
    struct Disk(PathBuf);

    impl Disk {
        fn new() -> Self {
            let disk = std::env::temp_dir().join(format!("amux-copies-{}", new_name().unwrap()));
            std::fs::create_dir_all(disk.join("theirs")).unwrap();
            Self(disk)
        }

        fn going(&self) -> Going {
            Going::new(&self.0.join("kept"))
        }

        fn at(&self, name: &str) -> PathBuf {
            self.0.join("theirs").join(name)
        }

        fn names(&self) -> Vec<String> {
            let all = std::fs::read_dir(self.0.join("theirs")).unwrap();
            let all = all.map(|it| it.unwrap().file_name().into_string().unwrap());
            let mut all: Vec<_> = all.collect();
            all.sort();
            all
        }
    }

    impl Drop for Disk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn copy(number: u8) -> ByteKey {
        ByteKey(vec![number])
    }

    #[test]
    fn a_saved_file_replaces_the_one_named_and_no_other() {
        let (disk, one) = (Disk::new(), copy(1));
        let (to, beside) = (disk.at("report.pdf"), disk.at("report.pdf.part"));
        std::fs::write(&to, "old").unwrap();
        std::fs::write(&beside, "theirs").unwrap();
        let mut going = disk.going();
        going.begin(&one, &to).unwrap().unwrap();
        going.add(&one, b"new ").unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "old");
        going.add(&one, b"one").unwrap().unwrap();
        going.save(&one, &to).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new one");
        assert_eq!(std::fs::read_to_string(&beside).unwrap(), "theirs");
        assert_eq!(disk.names(), ["report.pdf", "report.pdf.part"]);
        assert!(!going.list.exists());
    }

    #[test]
    fn what_goes_wrong_is_said_once_and_replaces_nothing() {
        let (disk, one) = (Disk::new(), copy(1));
        let to = disk.at("good.txt");
        std::fs::write(&to, "good").unwrap();
        let mut going = disk.going();
        going.begin(&one, &to).unwrap().unwrap();
        going.add(&one, b"half").unwrap().unwrap();
        // As a disk with no room left does.
        let part = going.copies.get_mut(&one).unwrap().as_mut().unwrap();
        part.file = Some(File::open(&part.path).unwrap());
        assert!(going.add(&one, b"the rest").unwrap().is_err());
        assert!(going.add(&one, b"more").is_none());
        assert!(going.save(&one, &to).is_none());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "good");
        assert_eq!(disk.names(), ["good.txt"]);

        let shared = copy(2);
        going.fail(&shared, "it is gone").unwrap().unwrap_err();
        assert!(going.name(&shared, "it.txt").is_none());

        let nowhere = disk.at("missing/it.txt");
        assert!(going.begin(&copy(3), &nowhere).unwrap().is_err());
        assert!(going.save(&copy(3), &nowhere).is_none());
    }

    #[test]
    fn a_copy_stopped_leaves_nothing_even_where_its_place_comes_later() {
        let (disk, one) = (Disk::new(), copy(1));
        let mut going = disk.going();
        going.begin(&one, &disk.at("it.txt")).unwrap().unwrap();
        going.stop(&one);
        going.stop(&copy(2));
        assert!(going.begin(&copy(2), &disk.at("it.txt")).is_none());
        assert_eq!(disk.names(), [""; 0]);
    }

    #[test]
    fn what_a_run_that_was_cut_short_left_is_cleared_and_nothing_else() {
        let (disk, one) = (Disk::new(), copy(1));
        let mut cut = disk.going();
        cut.begin(&one, &disk.at("it.txt")).unwrap().unwrap();
        cut.add(&one, b"half").unwrap().unwrap();
        cut.write("seen.md", b"seen").unwrap();
        std::mem::forget(cut);
        let theirs = disk.at(".amux-notes");
        std::fs::write(&theirs, "theirs").unwrap();

        let mut next = disk.going();
        let (own, mut beside) = next.left();
        assert_eq!((own.len(), beside.len()), (1, 1));
        assert!(own[0].starts_with(&next.own));
        // One on a drive that is not there now is tried another time.
        let away = disk.at("away/.amux-1.part");
        next.left.push(away.clone());
        beside.extend([theirs, away.clone()]);
        for left in beside.iter().filter(|left| cleared(left)) {
            next.forget(left);
        }
        assert_eq!(disk.names(), [".amux-notes"]);
        assert_eq!(disk.going().left().1, [away]);
    }

    #[test]
    fn each_file_shared_or_opened_has_a_folder_of_its_own() {
        let disk = Disk::new();
        let mut going = disk.going();
        for number in 1..=2 {
            going.add(&copy(number), &[number]).unwrap().unwrap();
        }
        let file = |going: &mut Going, number| going.name(&copy(number), "a/it").unwrap().unwrap();
        let (first, second) = (file(&mut going, 1), file(&mut going, 2));
        let opened = going.write("it", &[3]).unwrap();
        for (at, holds) in [(first, 1), (second, 2), (opened, 3)] {
            assert!(at.ends_with("it"));
            assert_eq!(std::fs::read(at).unwrap(), [holds]);
        }
        // One of no bytes is a file all the same.
        let empty = file(&mut going, 4);
        assert_eq!(std::fs::read(empty).unwrap(), [0; 0]);
    }

    #[test]
    fn a_file_another_device_named_stays_in_its_folder() {
        for (name, stays) in [
            ("notes.md", "notes.md"),
            ("../../.zshrc", ".zshrc"),
            (r"..\..\run.cmd", "run.cmd"),
            ("C:run.cmd", "C_run.cmd"),
            ("a/..", "file"),
        ] {
            assert_eq!(plain_name(name), stays);
        }
    }
}
