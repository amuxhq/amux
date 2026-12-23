//! Files being brought here off another device. A file's bytes gather in one
//! of their own until all of them are there, so one it replaces is whole
//! until then.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use app_core::ByteKey;
use app_core::kit::{CopySaid, CopyStep, HostNews, Input};
use app_desk::DeskIntent;
use app_driver::Poster;

use crate::kept::InOrder;

#[derive(Default)]
pub struct Copies(HashMap<ByteKey, PathBuf>);

/// A step that goes on to something this does not do itself.
pub enum Then {
    Nothing,
    AskWhere(String),
    /// Hand this to the system to share.
    Share(PathBuf),
}

impl Copies {
    /// `held` answers for the bytes of a file the core has already.
    pub fn step(
        &mut self,
        copy: ByteKey,
        step: CopyStep,
        held: impl FnOnce(&ByteKey) -> Option<Vec<u8>>,
        files: &InOrder,
        core: &Poster<DeskIntent>,
    ) -> Then {
        let say = {
            let (core, copy) = (core.clone(), copy.clone());
            move |said| {
                core.post(Input::Host(HostNews::CopyOut { copy, said }));
            }
        };
        match step {
            CopyStep::Ask { name } => return Then::AskWhere(name),
            CopyStep::Bytes(bytes) => {
                let part = self.part(copy);
                files.then(move || {
                    if let Err(error) = add(&part, &bytes) {
                        say(CopySaid::Failed(error.to_string()));
                    }
                });
            }
            CopyStep::Held(key) => match held(&key) {
                Some(bytes) => {
                    let part = self.part(copy);
                    files.then(move || {
                        if let Err(error) = add(&part, &bytes) {
                            say(CopySaid::Failed(error.to_string()));
                        }
                    });
                }
                None => say(CopySaid::Failed("The file is no longer open.".to_owned())),
            },
            CopyStep::Save { to } => {
                let part = self.done(copy);
                files.then(move || {
                    say(match put(&part, Path::new(&to)) {
                        Ok(()) => CopySaid::Done,
                        Err(error) => CopySaid::Failed(error.to_string()),
                    });
                    let _ = std::fs::remove_file(&part);
                });
            }
            CopyStep::Share { name } => {
                let part = self.done(copy);
                let named = part.with_file_name(crate::outside::plain_name(&name));
                files.then({
                    let named = named.clone();
                    move || {
                        say(match std::fs::rename(&part, &named) {
                            Ok(()) => CopySaid::Done,
                            Err(error) => CopySaid::Failed(error.to_string()),
                        });
                    }
                });
                files.finish();
                return Then::Share(named);
            }
            CopyStep::Drop => {
                let part = self.done(copy);
                files.then(move || {
                    let _ = std::fs::remove_file(part);
                });
            }
        }
        Then::Nothing
    }

    fn part(&mut self, copy: ByteKey) -> PathBuf {
        let made = || crate::outside::own_folder("amux-copies").join("part");
        self.0.entry(copy).or_insert_with(made).clone()
    }

    /// Where its bytes gathered; a file of no bytes has none yet.
    fn done(&mut self, copy: ByteKey) -> PathBuf {
        let part = self.part(copy.clone());
        self.0.remove(&copy);
        part
    }
}

fn add(part: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = part.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = std::fs::File::options()
        .create(true)
        .append(true)
        .open(part)?;
    file.write_all(bytes)
}

/// Beside where it goes first, then into place, since the two may be on
/// different disks.
fn put(part: &Path, to: &Path) -> std::io::Result<()> {
    add(part, &[])?;
    let mut beside = to.as_os_str().to_owned();
    beside.push(".part");
    let beside = PathBuf::from(beside);
    let put = std::fs::copy(part, &beside).and_then(|_| std::fs::rename(&beside, to));
    if put.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    put
}
