//! Files the person picked, pasted or dropped, under the numbers the core
//! knows them by until it asks for their bytes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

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
    pub fn read(self) -> Result<Vec<u8>, String> {
        match self {
            Held::File(path) => std::fs::read(path).map_err(|error| error.to_string()),
            Held::Bytes(bytes) => Ok(bytes),
        }
    }
}

impl PickedFiles {
    /// The files of a clip, or its picture where it has none: an app that
    /// copies a file puts a picture of it there as well.
    pub fn clip(&mut self, clip: Clip) -> Vec<Picked> {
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

    /// None of them is read yet.
    pub fn files(&mut self, paths: &[PathBuf]) -> Vec<Picked> {
        let picked = |path: &PathBuf| Picked {
            source: self.hold(Held::File(path.clone())),
            name: name_of(path),
            mime: mime_of(path),
            size: std::fs::metadata(path).map_or(0, |file| file.len()),
        };
        paths.iter().map(picked).collect()
    }

    /// One the core asked for, which it does once.
    pub fn take(&mut self, source: u64) -> Option<Held> {
        self.held.remove(&source)
    }

    fn hold(&mut self, what: Held) -> u64 {
        self.last += 1;
        self.held.insert(self.last, what);
        self.last
    }
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// A picture by what it holds, and the rest by their endings.
fn mime_of(path: &Path) -> String {
    match attachments::native_image_at(path) {
        Some(picture) => picture.to_owned(),
        None => app_core::page_mime(&path.to_string_lossy()),
    }
}
