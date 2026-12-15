//! What only the terminal's own machine can do for the core: the
//! clipboard, the browser, the files the core keeps between runs, and the
//! files the person attaches.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use app_core::kit::{Effect, FileBytes};
use app_core::message::Picked;

/// The person's machine, as the core asks things of it.
pub struct Host {
    /// Where what the core keeps between runs lives, one file a name.
    kept: PathBuf,
    /// Copies go to the system's clipboard too, not only the terminal's.
    system_clipboard: bool,
    /// Files attached and not yet read, by the number the core knows each
    /// by.
    attached: HashMap<u64, Attached>,
    next: u64,
}

enum Attached {
    Bytes(Vec<u8>),
    Path(PathBuf),
}

/// What became of an effect the core asked for.
pub(crate) enum Done {
    Nothing,
    /// Read for the core, to hand back on its own turn.
    Kept(String, Option<Vec<u8>>),
    FileRead(u64, Result<FileBytes, String>),
    /// Start again as the amux that took this one's place.
    Restart,
    /// Something the person should hear about.
    Notice(String),
}

impl Host {
    pub fn new(kept: PathBuf, system_clipboard: bool) -> Self {
        Self {
            kept,
            system_clipboard,
            attached: HashMap::new(),
            next: 1,
        }
    }

    pub(crate) fn effect(&mut self, effect: Effect) -> Done {
        match effect {
            Effect::OpenUrl(url) => match open_url(&url) {
                Ok(()) => Done::Nothing,
                Err(error) => Done::Notice(format!("could not open the link: {error}")),
            },
            Effect::Copy(text) => self.copy(&text),
            Effect::ReadFile { source } | Effect::ReadPicture { source, .. } => {
                let read = match self.attached.remove(&source) {
                    Some(Attached::Bytes(bytes)) => Ok(FileBytes::of(bytes)),
                    Some(Attached::Path(path)) => std::fs::read(&path)
                        .map(FileBytes::of)
                        .map_err(|error| error.to_string()),
                    None => Err("it is no longer here".to_owned()),
                };
                Done::FileRead(source, read)
            }
            Effect::EditFile(path) | Effect::Share(path) => done(
                crate::platform::system_open(&path),
                "could not open the file",
            ),
            Effect::RevealFile(path) => done(
                crate::platform::reveal(Path::new(&path)),
                "could not show the file",
            ),
            Effect::Restart { .. } => Done::Restart,
            Effect::Keep { name, bytes } => {
                let path = self.kept_path(&name);
                let wrote = match bytes {
                    Some(bytes) => keep(&path, &bytes),
                    None => match std::fs::remove_file(&path) {
                        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                        _ => Ok(()),
                    },
                };
                done(wrote, "could not keep what this client keeps between runs")
            }
            Effect::ReadKept { name } => {
                let bytes = std::fs::read(self.kept_path(&name)).ok();
                Done::Kept(name, bytes)
            }
            // The terminal shows no files of its own, listens to nobody,
            // signs nobody in and opens no previews: those are the apps'.
            Effect::ShowFile(_)
            | Effect::OpenProxy { .. }
            | Effect::CloseProxy { .. }
            | Effect::PageFile { .. }
            | Effect::KeepPreviewData { .. }
            | Effect::CopyOut { .. }
            | Effect::Listen
            | Effect::StopListening
            | Effect::SignIn { .. }
            | Effect::EndSession { .. }
            | Effect::DeleteAccount { .. } => Done::Nothing,
        }
    }

    fn copy(&self, text: &str) -> Done {
        if self.system_clipboard {
            crate::clipboard::write_text(text);
        }
        match crate::terminal::write_osc52(&mut std::io::stdout(), text) {
            Ok(Some(notice)) => Done::Notice(notice),
            Ok(None) => Done::Nothing,
            Err(error) => Done::Notice(format!("could not copy: {error}")),
        }
    }

    fn kept_path(&self, name: &str) -> PathBuf {
        // A name is the core's own, such as `term/layout`; nothing in it
        // climbs out of the folder.
        let parts = name
            .split('/')
            .filter(|part| !part.is_empty() && *part != "." && *part != "..");
        parts.fold(self.kept.clone(), |path, part| path.join(part))
    }

    /// What the clipboard holds, as Ctrl+V attaches it: a picture or a
    /// copied file, numbered for the core to have read when it wants it.
    /// Words are none of this.
    pub(crate) fn clipboard(&mut self) -> Clipboard {
        match crate::clipboard::read_clipboard() {
            crate::clipboard::ClipboardContent::Image { mime, bytes } => {
                let size = bytes.len() as u64;
                let source = self.hold(Attached::Bytes(bytes));
                Clipboard::File(Picked {
                    source,
                    name: "clipboard.png".to_owned(),
                    mime,
                    size,
                })
            }
            crate::clipboard::ClipboardContent::Path(path) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let size = std::fs::metadata(&path).map_or(0, |meta| meta.len());
                let mime = attachments::native_image_at(&path)
                    .unwrap_or_else(|| crate::clipboard::mime_of(&name))
                    .to_owned();
                let source = self.hold(Attached::Path(path));
                Clipboard::File(Picked {
                    source,
                    name,
                    mime,
                    size,
                })
            }
            crate::clipboard::ClipboardContent::Text(text) => Clipboard::Text(text),
            crate::clipboard::ClipboardContent::Empty => Clipboard::Nothing,
        }
    }

    fn hold(&mut self, attached: Attached) -> u64 {
        let source = self.next;
        self.next += 1;
        self.attached.insert(source, attached);
        source
    }
}

pub(crate) enum Clipboard {
    File(Picked),
    Text(String),
    Nothing,
}

fn done(result: std::io::Result<()>, what: &str) -> Done {
    match result {
        Ok(()) => Done::Nothing,
        Err(error) => Done::Notice(format!("{what}: {error}")),
    }
}

/// Replaces the whole file, so a reader finds the old bytes or the new and
/// never part of either.
fn keep(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let mut staged = tempfile::NamedTempFile::new_in(folder)?;
    std::io::Write::write_all(&mut staged, bytes)?;
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn open_url(url: &str) -> std::io::Result<()> {
    if !["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
    {
        return Err(std::io::Error::other("not a web link"));
    }
    // Links come from agent text. A well-formed link has no whitespace,
    // quotes or control characters, and those are what let an argument break
    // out of the opener's quoting, so such a link is refused outright.
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\'')
    {
        return Err(std::io::Error::other(
            "link contains spaces, quotes or control characters",
        ));
    }
    // A person's chosen browser, as other command-line tools honour it;
    // the system's handler otherwise.
    if let Some(browser) = std::env::var_os("BROWSER").filter(|browser| !browser.is_empty()) {
        return std::process::Command::new(browser)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ());
    }
    crate::platform::system_open(url)
}
