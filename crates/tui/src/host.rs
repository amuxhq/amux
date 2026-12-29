//! What only the terminal's own machine can do for the core: the
//! clipboard, the browser, the files the core keeps between runs, and the
//! files the person attaches.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use app_core::Act;
use app_core::kit::{Effect, FileBytes};
use app_core::message::Picked;
use app_core::reports::{Area, FrameSize, Frozen, Picture, ReportsAct};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::theme::Theme;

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

#[derive(Clone)]
enum Attached {
    Bytes(Vec<u8>),
    Path(PathBuf),
    /// The screen frozen for a report, as text or as its cells.
    Frame {
        frame: Buffer,
        theme: Theme,
        cells: bool,
    },
}

/// Reads an attached file whole.
pub type Read = Box<dyn FnOnce() -> Result<FileBytes, String> + Send>;

/// What became of an effect the core asked for.
pub enum Done {
    Nothing,
    /// Read for the core, to hand back on its own turn.
    Kept(String, Option<Vec<u8>>),
    /// A file to read, by the number the core knows it by. It may be large,
    /// so it is read away from the thread the person waits for.
    Read(u64, Read),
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

    pub fn effect(&mut self, effect: Effect) -> Done {
        match effect {
            Effect::OpenUrl(url) => match open_url(&url) {
                Ok(()) => Done::Nothing,
                Err(error) => Done::Notice(format!("could not open the link: {error}")),
            },
            Effect::Copy(text) => self.copy(&text),
            Effect::ReadFile { source } => self.read(source, Vec::new()),
            Effect::ReadPicture { source, hidden } => self.read(source, hidden),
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
            // A chat's file opens from bytes only the core holds, so the
            // client opens it. The terminal listens to nobody, signs nobody
            // in, opens no previews, sells nothing and is notified of
            // nothing: those are the apps'. Its core never asks it to quit.
            Effect::ShowFile(_)
            | Effect::Quit
            | Effect::Browse(_)
            | Effect::ReadClipboard { .. }
            | Effect::OpenSettings(_)
            | Effect::ShareText(_)
            | Effect::AskToNotify
            | Effect::ReadPushToken
            | Effect::NotificationKey { .. }
            | Effect::ForgetNotificationKey { .. }
            | Effect::StorePlans
            | Effect::Buy { .. }
            | Effect::RestorePurchases
            | Effect::FinishPurchase { .. }
            | Effect::Sharing { .. }
            | Effect::WantNotifications { .. }
            | Effect::RegisterDevice { .. }
            | Effect::RemoveDevice { .. }
            | Effect::RecordPurchase { .. }
            | Effect::RefreshEntitlement { .. }
            | Effect::OpenProxy { .. }
            | Effect::CloseProxy { .. }
            | Effect::GuardSecrets { .. }
            | Effect::SayWhatOpens { .. }
            | Effect::LetIn { .. }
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

    /// Holds the screen frozen for a report as the two files the report
    /// carries, and says what begins it. They stay until amux ends, as the
    /// report may be sent again.
    pub fn freeze(&mut self, frame: Buffer, theme: Theme, build: &str) -> Act {
        let size = FrameSize::Cells {
            width: u32::from(frame.area.width),
            height: u32::from(frame.area.height),
        };
        let mut picture = |name: &str, cells: bool| {
            let frame = frame.clone();
            let source = self.hold(Attached::Frame {
                frame,
                theme,
                cells,
            });
            Picture {
                name: name.to_owned(),
                source,
            }
        };
        let pictures = vec![picture("frame.txt", false), picture("frame.json", true)];
        Act::Reports(ReportsAct::Begin(Frozen {
            size,
            pictures,
            detail: None,
            build: build.to_owned(),
            git_sha: String::new(),
        }))
    }

    /// Reads what was attached under this number, a frozen screen with the
    /// areas hidden in it blanked.
    fn read(&mut self, source: u64, hidden: Vec<Area>) -> Done {
        let attached = match self.attached.get(&source) {
            // It stays: the report may be sent again.
            Some(frame @ Attached::Frame { .. }) => Some(frame.clone()),
            _ => self.attached.remove(&source),
        };
        Done::Read(
            source,
            Box::new(move || match attached {
                Some(Attached::Bytes(bytes)) => Ok(FileBytes::of(bytes)),
                Some(Attached::Path(path)) => std::fs::read(&path)
                    .map(FileBytes::of)
                    .map_err(|error| error.to_string()),
                Some(Attached::Frame {
                    frame,
                    theme,
                    cells,
                }) => Ok(frame_file(&frame, theme, cells, &hidden)),
                None => Err("it is no longer here".to_owned()),
            }),
        )
    }

    fn hold(&mut self, attached: Attached) -> u64 {
        let source = self.next;
        self.next += 1;
        self.attached.insert(source, attached);
        source
    }
}

/// A frozen screen's file, with the areas hidden in it blanked.
fn frame_file(frame: &Buffer, theme: Theme, cells: bool, hidden: &[Area]) -> FileBytes {
    let whole = |at: f64| at.max(0.0).round() as u16;
    let hidden: Vec<Rect> = hidden
        .iter()
        .map(|area| {
            Rect::new(
                whole(area.x),
                whole(area.y),
                whole(area.width),
                whole(area.height),
            )
        })
        .collect();
    let frame = crate::report::blanked(frame, &hidden);
    FileBytes::of(match cells {
        true => serde_json::to_vec(&crate::report::frame_cells(&frame, theme)).unwrap_or_default(),
        false => crate::report::frame_text(&frame).into_bytes(),
    })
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

#[cfg(test)]
mod tests {
    use super::open_url;

    #[test]
    fn links_that_could_escape_the_openers_quoting_are_refused() {
        for url in [
            "https://example.com/a b",
            "https://example.com/\"&calc",
            "https://example.com/'x'",
            "https://example.com/\u{1b}]52;c;x\u{7}",
            "https://example.com/\tx",
            "file:///etc/passwd",
        ] {
            assert!(open_url(url).is_err(), "{url:?} was opened");
        }
    }
}
