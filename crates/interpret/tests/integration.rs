//! Every integration suite of the `interpret` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod acp;
mod checks;
mod claude;
mod codex;
mod coverage;
mod from_person;
mod key_requests;
mod record;
mod repeated_input;
mod turns;
mod waking_message;

/// A step that draws a chat's history tells nobody of it: no turn report,
/// which a parent, the analytics and the trial offer go by; no notice, which
/// the person's devices are notified of; no tokens or time counted as spent;
/// and nothing asked of the person.
#[track_caller]
fn nobodys_news(step: &wire::Step) {
    assert_eq!(step.report, None);
    if let Some(snapshot) = &step.snapshot {
        assert_eq!(snapshot.status().notice, None);
        let phase = snapshot.status.as_ref().unwrap().phase;
        assert_ne!(phase, wire::Phase::NeedsYou as i32);
    }
    if let Some(usage) = &step.usage {
        assert_eq!((&usage.spent[..], usage.work_ms), (&[][..], 0));
    }
}

/// The words a person sent, among `items`.
fn the_persons(items: &[wire::Item]) -> Vec<&str> {
    let mine = items.iter().filter(|item| item.from_person);
    mine.map(|item| item.text.as_str()).collect()
}
