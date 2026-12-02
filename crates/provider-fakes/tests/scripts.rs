//! The journey scripts are scripts the fakes can play.

use provider_fakes::{Script, Step, codex, sdk};

/// Most journey scripts are written for any provider; one a single
/// provider's own beats need (headless Claude's failed sign-in, say) need
/// only load for the providers it names.
const ONLY_FOR: &[(&str, &[&str])] = &[("turns-tour.json", &["headless Claude"])];

#[test]
fn every_journey_script_loads_and_every_fake_it_is_for_accepts_it() {
    let root = source_tree::crate_dir!().join("../../journeys/scripts");
    let mut seen = 0;
    for entry in std::fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let only = ONLY_FOR
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, providers)| *providers);
        let script = Script::load(&path).unwrap_or_else(|error| panic!("{error}"));
        for (provider, raises, plays) in [
            ("headless Claude", sdk::RAISES, sdk::PLAYS),
            ("Codex", codex::RAISES, codex::PLAYS),
        ] {
            let plays: &[&str] = match only {
                Some(providers) if providers.contains(&provider) => plays,
                Some(_) => continue,
                None => &[],
            };
            script
                .check(provider, raises, plays)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        }
        seen += 1;
    }
    assert!(seen >= 7, "found {seen} scripts under {}", root.display());
}

#[test]
fn a_pause_is_a_step() {
    let script: Script =
        serde_json::from_str(r#"{"steps": [{"pause": {"ms": 5}}, "turn_end"]}"#).unwrap();
    assert_eq!(script.steps, [Step::Pause { ms: 5 }, Step::TurnEnd]);
}
