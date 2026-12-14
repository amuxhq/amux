//! What a panic leaves for the next daemon to find: where it was, as the
//! version and offsets into this program, in the installation's `crashes/`
//! (`node::Panicked`). A release is stripped and stops at the panic, so
//! without this the only trace of it is a line on a standard error nobody
//! keeps.

use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The installation's root, once the process knows it.
static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// The most panics kept waiting for a daemon to take them up: one that
/// panics at every start would otherwise fill the disk.
const MOST: usize = 10;

/// Writes every panic from here on, once [`installation`] or [`directory`]
/// has said where, and then prints it as before.
pub fn record() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(root) = ROOT.get() {
            // Nothing more to do about a panic that cannot be kept.
            let _ = keep(root, info);
        }
        print(info);
    }));
}

/// This process serves or reads the installation at `root`.
pub fn installation(root: &Path) {
    let _ = ROOT.set(root.to_owned());
}

/// This process works in `dir`, an agent's or a terminal's own directory
/// somewhere under an installation's profiles.
pub fn directory(dir: &Path) {
    if let Some(root) = root_above(dir) {
        installation(root);
    }
}

fn root_above(dir: &Path) -> Option<&Path> {
    dir.ancestors()
        .find(|above| above.file_name().is_some_and(|name| name == node::PROFILES))
        .and_then(Path::parent)
}

fn keep(root: &Path, info: &PanicHookInfo<'_>) -> std::io::Result<()> {
    use std::io::Write as _;
    let dir = root.join(node::PANICS);
    os::fs::create_private_dir(&dir)?;
    if std::fs::read_dir(&dir)?.count() >= MOST {
        return Ok(());
    }
    let at_ms = jiff::Timestamp::now().as_millisecond();
    let panicked = node::Panicked {
        version: node::version().to_owned(),
        at_ms,
        at: info.location().map(place),
        message: fixed_message(info),
        frames: os::stack::calls(),
    };
    let path = dir.join(format!("{at_ms}-{}.json", std::process::id()));
    os::fs::create_private(&path, os::fs::Create::Truncate)?
        .write_all(&serde_json::to_vec(&panicked)?)
}

/// The panic's message when it is text in the source. One put together as
/// it panicked can hold anything, an error naming a file or a piece of
/// what somebody typed, so it is left out.
fn fixed_message(info: &PanicHookInfo<'_>) -> Option<String> {
    info.payload()
        .downcast_ref::<&'static str>()
        .map(|text| (*text).to_owned())
}

/// Where in the source, with no path of the machine that built it.
fn place(location: &std::panic::Location<'_>) -> String {
    let file = location.file();
    let file = if Path::new(file).is_absolute() {
        file.rsplit(['/', '\\']).next().unwrap_or(file)
    } else {
        file
    };
    format!("{file}:{}:{}", location.line(), location.column())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agents_directory_names_its_installation() {
        assert_eq!(
            root_above(Path::new("/root/amux/profiles/p1/agents/a1")),
            Some(Path::new("/root/amux"))
        );
        assert_eq!(root_above(Path::new("/somewhere/else")), None);
    }

    /// Text in the source is kept; what was put together as it panicked is
    /// not, only where.
    #[test]
    fn a_panic_is_kept_with_its_place_and_only_fixed_words() {
        let root = tempfile::tempdir().unwrap();
        installation(root.path());
        record();
        let dir = root.path().join(node::PANICS);
        let after = |panic: fn()| {
            std::panic::catch_unwind(panic).unwrap_err();
            let path = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
            let bytes = std::fs::read(path.path()).unwrap();
            std::fs::remove_file(path.path()).unwrap();
            serde_json::from_slice::<node::Panicked>(&bytes).unwrap()
        };

        let fixed = after(|| panic!("a host left twice"));
        assert_eq!(fixed.message.as_deref(), Some("a host left twice"));
        assert_eq!(fixed.version, node::version());
        let at = fixed.at.unwrap();
        assert!(at.contains("panics.rs:"), "{at}");

        let made = after(|| {
            let typed = std::hint::black_box("SECRET").to_owned();
            panic!("no such file: {typed}")
        });
        assert_eq!(made.message, None);
        assert!(!made.frames.is_empty());
    }
}
