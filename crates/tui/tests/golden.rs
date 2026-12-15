//! Component goldens: each piece of the chat drawn into the test backend,
//! as text and as a map of semantic style classes (see `Theme::classify`),
//! in the dark theme. The classes are theme-independent by construction;
//! `classify`'s own tests hold both palettes to that.
//!
//! Rewrite with `just goldens //crates/tui:integration` and review the
//! diff like code; CI refuses to rewrite.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::LazyLock;

use shot::goldens::Component;
use shot::seen::capture;
use tui::Theme;

/// Drawn once: the asks' worlds take a while to make.
static COMPONENTS: LazyLock<Vec<Component>> =
    LazyLock::new(|| shot::goldens::components(Theme::default()));

fn components(_: Theme) -> &'static [Component] {
    &COMPONENTS
}

#[test]
fn every_component_matches_its_golden() {
    let theme = Theme::default();
    for component in components(theme) {
        assert_golden(component.name, &capture(&component.buffer, theme));
    }
}

#[test]
fn every_golden_file_belongs_to_a_component() {
    let expected: BTreeSet<String> = components(Theme::default())
        .iter()
        .map(|component| format!("{}.txt", component.name))
        .collect();
    let on_disk: BTreeSet<String> = std::fs::read_dir(golden_dir())
        .expect("golden directory")
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".txt"))
        .collect();
    let stale: Vec<_> = on_disk.difference(&expected).collect();
    assert!(stale.is_empty(), "goldens no component draws: {stale:?}");
}

#[test]
fn a_component_name_is_used_once() {
    let names: Vec<_> = components(Theme::default())
        .iter()
        .map(|component| component.name)
        .collect();
    let unique: BTreeSet<_> = names.iter().collect();
    assert_eq!(unique.len(), names.len(), "{names:?}");
}

#[test]
fn every_row_kind_has_a_component() {
    // A new row kind must earn a drawing here; this list is the catalogue.
    let names: BTreeSet<_> = components(Theme::default())
        .iter()
        .map(|component| component.name)
        .collect();
    for kind in [
        "prompt",
        "prose",
        "thinking",
        "tool_call",
        "file_change",
        "command",
        "explore",
        "subagent",
        "background",
        "image",
        "slash_output",
        "ask",
        "turn_line",
        "compaction",
        "error",
        "model_switch",
        "boundary",
        "agent_message",
        "auto_review",
        "unrecognized",
    ] {
        assert!(names.contains(format!("row_{kind}").as_str()), "row_{kind}");
    }
}

fn golden_dir() -> PathBuf {
    source_tree::crate_dir!().join("tests/golden")
}

/// Compares `rendered` with the golden `name`, or rewrites it under
/// UPDATE_GOLDENS outside CI.
fn assert_golden(name: &str, rendered: &str) {
    let path = golden_dir().join(format!("{name}.txt"));
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        assert!(
            std::env::var_os("CI").is_none(),
            "UPDATE_GOLDENS is refused in CI: rewrite goldens locally and review them"
        );
        std::fs::create_dir_all(golden_dir()).expect("golden directory");
        std::fs::write(&path, rendered).expect("write golden");
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("missing golden {name}; run with UPDATE_GOLDENS=1 and review"));
    assert!(
        rendered == expected,
        "{name} differs from its golden; if intended, rerun with UPDATE_GOLDENS=1 and review.\n\
         rendered:\n{rendered}"
    );
}
