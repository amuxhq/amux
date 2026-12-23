//! Files the person picked, pasted or dropped, under the numbers the core
//! knows them by until it asks for their bytes.

use std::collections::HashMap;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use app_core::kit::Effect;
use app_core::message::Picked;
use gui::window::Clip;

#[derive(Default)]
pub struct PickedFiles {
    last: u64,
    held: HashMap<u64, Held>,
    pictures: u32,
}

pub enum Held {
    File(PathBuf),
    Bytes(Vec<u8>),
}

impl Held {
    /// All of it, or of one too large to attach enough to say that it is.
    pub fn read(self) -> Result<Vec<u8>, String> {
        match self {
            Held::File(path) => read_plain(&path, wire::ATTACHMENT_SIZE_LIMIT as u64),
            Held::Bytes(bytes) => Ok(bytes),
        }
    }
}

/// A pipe or a device is not opened: it may hold up whoever does, or never
/// end.
fn read_plain(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let read = || {
        if !std::fs::metadata(path)?.is_file() {
            return Err(io::Error::other("only a plain file can be attached"));
        }
        let mut bytes = Vec::new();
        let file = std::fs::File::open(path)?;
        file.take(limit + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read().map_err(|error| error.to_string())
}

impl PickedFiles {
    /// Gives the core the files of a clip. In the same step it asks for the
    /// bytes of each it takes, so the rest are let go.
    pub fn attach(
        &mut self,
        clip: Clip,
        give: impl FnOnce(Vec<Picked>) -> Vec<Effect>,
    ) -> Vec<Effect> {
        let files = self.clip(clip);
        if files.is_empty() {
            return Vec::new();
        }
        let given: Vec<u64> = files.iter().map(|file| file.source).collect();
        let effects = give(files);
        for source in given {
            let asks =
                |it: &Effect| matches!(it, Effect::ReadFile { source: its } if *its == source);
            if !effects.iter().any(asks) {
                self.held.remove(&source);
            }
        }
        effects
    }

    /// The files of a clip, or its picture where it has none: an app that
    /// copies a file puts a picture of it there as well.
    fn clip(&mut self, clip: Clip) -> Vec<Picked> {
        if !clip.files.is_empty() {
            return self.files(&clip.files);
        }
        let picture = clip.picture.map(|png| {
            self.pictures += 1;
            let name = match self.pictures {
                1 => "Pasted image.png".to_owned(),
                more => format!("Pasted image {more}.png"),
            };
            let size = png.len() as u64;
            Picked {
                source: self.hold(Held::Bytes(png)),
                name,
                mime: "image/png".to_owned(),
                size,
            }
        });
        picture.into_iter().collect()
    }

    /// None of them is looked at yet, since a drive may take long to answer:
    /// the core has each one's true size and kind once it is read.
    fn files(&mut self, paths: &[PathBuf]) -> Vec<Picked> {
        let picked = |path: &PathBuf| Picked {
            source: self.hold(Held::File(path.clone())),
            name: name_of(path),
            mime: app_core::page_mime(&path.to_string_lossy()),
            size: 0,
        };
        paths.iter().map(picked).collect()
    }

    /// A number for something that is no file.
    pub fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// One the core asked for, which it does once.
    pub fn take(&mut self, source: u64) -> Option<Held> {
        self.held.remove(&source)
    }

    fn hold(&mut self, what: Held) -> u64 {
        let source = self.number();
        self.held.insert(source, what);
        source
    }
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_core_asks_for_is_held() {
        let mut held = PickedFiles::default();
        let picture = || Clip {
            picture: Some(vec![1; 8]),
            ..Clip::default()
        };
        // An agent that takes no pictures: nothing is asked for.
        held.attach(picture(), |_| Vec::new());
        assert!(held.held.is_empty());

        let mut source = 0;
        held.attach(picture(), |files| {
            source = files[0].source;
            vec![Effect::ReadFile { source }]
        });
        assert_eq!(held.take(source).unwrap().read(), Ok(vec![1; 8]));
        assert!(held.held.is_empty());
    }

    #[cfg(unix)] // Unix only by nature: a pipe among the files
    #[test]
    fn a_pipe_nobody_writes_to_holds_nothing_up() {
        let pipe = std::env::temp_dir().join(format!("amux-pipe-{}", std::process::id()));
        let _ = std::fs::remove_file(&pipe);
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        let (done, waits) = std::sync::mpsc::channel();
        let clip = Clip {
            files: vec![pipe.clone()],
            ..Clip::default()
        };
        std::thread::spawn(move || {
            PickedFiles::default().attach(clip, |_| Vec::new());
            let _ = done.send(());
        });
        let done = waits.recv_timeout(std::time::Duration::from_secs(2));
        std::fs::remove_file(&pipe).unwrap();
        assert!(done.is_ok(), "it waits for a writer");
    }

    #[test]
    fn only_a_plain_file_is_read_and_no_more_of_it_than_tells_it_is_too_large() {
        let dir = std::env::temp_dir().join(format!("amux-plain-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("file");
        std::fs::write(&file, "seven b").unwrap();
        assert_eq!(read_plain(&file, 7), Ok(b"seven b".to_vec()));
        assert_eq!(read_plain(&file, 4).unwrap().len(), 5);
        assert!(read_plain(&dir, 7).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
