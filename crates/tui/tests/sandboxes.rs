//! Sandboxes as the terminal draws them: a key that never shows, the keys a
//! question takes, and the page's rows.

use app_core::kit::{Kind, Request};
use app_world::{Sandboxes, World, shown};
use crossterm::event::KeyCode;
use shot::seen::Seen;

fn boxed(change: impl FnOnce(&mut Sandboxes)) -> Seen {
    let mut w = World::new(1);
    w.at_account(ADA, |account| account.pays = true);
    let here = w.machine("studio");
    here.sign_in(ADA);
    here.sandboxes(change);
    Seen::start(w, here)
}

const ADA: &str = "ada@example.com";

/// What was asked of the daemon about sandboxes, of these.
fn asked<T>(seen: &Seen, of: impl Fn(&Request) -> Option<T>) -> Vec<T> {
    (seen.here).of_sandboxes(|at| at.asked.iter().filter_map(&of).collect())
}

#[test]
fn a_providers_key_is_pasted_and_sent_and_never_shows() {
    let mut seen = boxed(|at| {
        at.on = true;
        at.keys.insert("qwboat_secret".to_owned());
    });
    seen.press('w');
    seen.click_on("Fly Sprites");
    assert!(seen.shows("Connect Fly Sprites"), "{}", seen.text());
    // The letters of home and of the leader are the key's.
    seen.typed("qw");
    seen.paste("boat_secret");
    let text = seen.text();
    assert!(text.contains(&"•".repeat(13)), "{text}");
    assert!(!text.contains("secret") && !text.contains("qw"), "{text}");
    seen.code(KeyCode::Enter);
    assert!(
        !seen.shows("Connect Fly Sprites"),
        "it was taken: {}",
        seen.text()
    );
}

#[test]
fn deleting_a_machine_begins_on_the_way_out() {
    let mut seen = boxed(|at| {
        at.all_well();
        at.left_over();
    });
    seen.press('w');
    let deletes = |seen: &Seen| {
        asked(seen, |asked| {
            matches!(asked, Request::DeleteUnknownMachine(_)).then_some(())
        })
        .len()
    };
    for _ in 0..40 {
        if seen.shows("d delete") {
            break;
        }
        seen.code(KeyCode::Down);
    }
    seen.press('d');
    assert!(seen.shows("[Delete]"), "{}", seen.text());
    seen.code(KeyCode::Enter);
    assert!(!seen.shows("[Delete]"));
    assert_eq!(deletes(&seen), 0, "Enter left it as it was");
    seen.press('d');
    seen.code(KeyCode::Up);
    seen.code(KeyCode::Enter);
    assert_eq!(deletes(&seen), 1);
}

#[test]
fn after_the_settings_key_the_letters_say_what_they_change() {
    let mut seen = boxed(Sandboxes::all_well);
    seen.press('n');
    seen.ctrl('s');
    assert!(seen.shows("w runs in"), "{}", seen.text());
    seen.press('w');
    seen.click_on("boat");
    seen.ctrl('s');
    let text = seen.text();
    assert!(
        text.contains("d repository") && !text.contains("h device"),
        "{text}"
    );
}

/// The person has nothing else to tell it by: the agent's own state is still
/// that of its last turn.
#[test]
fn a_message_that_waits_for_its_sandbox_says_so_with_a_clock() {
    let mut w = World::new(1);
    let (here, sandbox) = (w.machine("studio"), w.machine("boat"));
    w.pair(here, sandbox);
    here.sandboxes(Sandboxes::all_well);
    here.has_as_a_sandbox(sandbox, false);
    let mut seen = Seen::start(w, here);
    sandbox.repo("shop");
    let agent = sandbox.agent_in("cart-totals", "~/shop");
    seen.w.settle();
    seen.open(&agent);
    let _held = (seen.w).hold_request(&seen.app, Kind::SendInput, &agent);
    seen.typed("Add a test.");
    seen.code(KeyCode::Enter);
    let asked = seen.now();
    here.sandboxes(|at| {
        let starts = |at: &mut wire::SandboxStatus, asked| at.starting_since_ms = Some(asked);
        at.said.sandboxes = vec![shown::starts(sandbox.host_id(), starts, asked)];
    });
    seen.w.advance(5_000);
    seen.draw();
    assert!(seen.shows("Working"), "{}", seen.text());
    seen.w.advance(9_000);
    seen.draw();
    assert!(seen.shows("Starting the sandbox · 14s"), "{}", seen.text());
    seen.w.advance(48_000);
    seen.draw();
    let text = seen.text();
    assert!(text.contains("Starting the sandbox · 1m 2s"), "{text}");
    assert!(text.contains("boat is taking longer than usual"), "{text}");
}

/// Down the page until these words are there: a row says what it takes once
/// it is walked to.
fn walk_to(seen: &mut Seen, words: &str) {
    for _ in 0..40 {
        if seen.shows(words) {
            return;
        }
        seen.code(KeyCode::Down);
    }
    panic!("{words:?} never came:\n{}", seen.text());
}

/// The files are looked for once the sheet is open, and the keys are on what
/// it is for as soon as there is something to share.
#[test]
fn files_are_shared_by_enter_though_the_sheet_opened_before_they_were_found() {
    let mut seen = boxed(Sandboxes::to_share);
    seen.press('w');
    let held = (seen.w).hold_request(&seen.app, Kind::FindFiles, seen.here);
    walk_to(&mut seen, "v view setup script");
    seen.press('a');
    assert!(seen.shows("Looking for them"), "{}", seen.text());
    seen.w.release(held);
    seen.w.settle();
    assert!(seen.shows(".dev.vars"), "{}", seen.text());
    let shared = |seen: &Seen| {
        asked(seen, |asked| match asked {
            Request::ShareFiles(share) => Some(share.paths.clone()),
            _ => None,
        })
    };
    // The buttons are side by side.
    seen.code(KeyCode::Right);
    seen.code(KeyCode::Left);
    assert_eq!(shared(&seen), Vec::<Vec<String>>::new());
    seen.code(KeyCode::Enter);
    assert_eq!(shared(&seen), [[".dev.vars"]]);
    assert!(
        seen.shows("Shared a file with every sandbox of shop"),
        "it says so: {}",
        seen.text()
    );
}

/// The size in use is where the keys come to the sizes, from either side.
#[test]
fn the_keys_come_to_the_sizes_on_the_one_in_use() {
    let mut seen = boxed(|at| {
        at.all_well();
        at.said.repositories[0].size = at.said.providers[0].sizes.get(1).cloned();
    });
    seen.press('w');
    let on_sizes = |seen: &mut Seen| {
        let text = seen.text();
        let mut lines = text.lines();
        lines.any(|line| line.contains('›') && line.contains("New ones get"))
    };
    for _ in 0..40 {
        if on_sizes(&mut seen) {
            break;
        }
        seen.code(KeyCode::Down);
    }
    assert!(on_sizes(&mut seen), "{}", seen.text());
    // From the second of three, one on is the third.
    seen.code(KeyCode::Right);
    seen.code(KeyCode::Enter);
    let set = asked(&seen, |asked| match asked {
        Request::SetRepositorySize(set) => set.size.as_ref().map(|size| size.memory_gb),
        _ => None,
    });
    assert_eq!(set, [32]);
}

/// A card on a screen of an ordinary size, with every answer and the reply in
/// sight. Esc goes back and answers nothing, and the whole script can be read
/// before it is accepted.
#[test]
fn a_proposed_setup_fits_is_read_whole_and_is_not_refused_by_esc() {
    let mut w = World::new(1);
    let (here, sandbox) = (w.machine("studio"), w.machine("boat"));
    w.pair(here, sandbox);
    here.sandboxes(Sandboxes::all_well);
    here.has_as_a_sandbox(sandbox, false);
    let mut seen = Seen::start(w, here);
    sandbox.repo("shop");
    let agent = sandbox.agent_in("cart-totals", "~/shop");
    seen.w.settle();
    let long = format!(
        "sudo apt-get install -y {} the-last-one",
        "a-package ".repeat(20)
    );
    here.sandboxes(|at| {
        let mut one = shown::one(sandbox.host_id());
        shown::proposes(&mut one, &agent.agent);
        let script = one.proposal.as_mut().and_then(|it| it.script.as_mut());
        script.unwrap().setup.push_str(&long);
        at.said.sandboxes = vec![one];
    });
    seen.resize(120, 40);
    seen.open(&agent);
    seen.w.advance(600);
    let text = seen.text();
    for words in ["1. ", "2. ", "3. "] {
        assert!(text.contains(words), "{words:?}:\n{text}");
    }
    seen.press('f');
    assert!(seen.shows("the-last-one"), "whole:\n{}", seen.text());
    seen.code(KeyCode::Esc);
    seen.code(KeyCode::Esc);
    let answers = asked(&seen, |asked| {
        matches!(asked, Request::AnswerSetUp(_)).then_some(())
    });
    assert_eq!(answers, [], "Esc answers nothing");
}

/// A sandbox takes a while to be there, and its chat is not empty meanwhile.
#[test]
fn a_new_sandboxs_chat_has_the_persons_message_and_what_is_happening() {
    let mut seen = boxed(Sandboxes::all_well);
    seen.press('n');
    seen.ctrl('s');
    seen.press('w');
    seen.click_on("boat");
    seen.typed("Fix the flaky cart spec");
    seen.code(KeyCode::Enter);
    let task = asked(&seen, |asked| match asked {
        Request::StartTask(task) => Some(task.sandbox_id.clone()),
        _ => None,
    });
    let [sandbox] = &task[..] else {
        panic!("one was asked for: {task:?}");
    };
    let since = seen.now();
    seen.here.sandboxes(|at| {
        let starts = |at: &mut wire::SandboxStatus, asked| at.starting_since_ms = Some(asked);
        at.said.sandboxes = vec![shown::starts(sandbox.clone(), starts, since)];
    });
    seen.w.advance(14_000);
    seen.draw();
    let text = seen.text();
    assert!(text.contains("Fix the flaky cart spec"), "{text}");
    assert!(text.contains("Starting the sandbox"), "{text}");
}

/// Escape goes back to where the person was, not to the top.
#[test]
fn a_page_come_back_to_is_on_the_row_it_was_left_on() {
    let mut seen = boxed(Sandboxes::in_use);
    seen.press('w');
    walk_to(&mut seen, "enter edit");
    let row = |seen: &mut Seen| {
        let text = seen.text();
        let row = text.lines().find(|line| line.contains('›'));
        row.expect("a row is walked to").to_owned()
    };
    let was = row(&mut seen);
    seen.code(KeyCode::Enter);
    assert!(seen.shows("PORT=3000"));
    seen.code(KeyCode::Esc);
    assert_eq!(row(&mut seen), was, "after what opened from it");
    seen.code(KeyCode::Esc);
    seen.press('w');
    assert_eq!(row(&mut seen), was, "after home");
}

/// The keys in a shared file are dots but on the line the person is on, and
/// what they write is what amux keeps.
#[test]
fn a_shared_file_is_changed_with_its_keys_as_dots() {
    let mut seen = boxed(Sandboxes::in_use);
    seen.press('w');
    walk_to(&mut seen, "enter edit");
    seen.code(KeyCode::Enter);
    let text = seen.text();
    assert!(text.contains("PORT=3000"), "{text}");
    for key in ["kfw83nx02", "sk_test_4eC", "re_8XyQ"] {
        assert!(!text.contains(key), "{key} shows:\n{text}");
    }
    // It opens after its last line.
    seen.code(KeyCode::Up);
    seen.code(KeyCode::Up);
    let text = seen.text();
    assert!(text.contains("RESEND_API_KEY=re_8XyQ"), "{text}");
    assert!(!text.contains("sk_test_4eC"), "{text}");
    seen.typed("# ");
    walk_to(&mut seen, "›  [Save]");
    seen.code(KeyCode::Enter);
    let saved = asked(&seen, |asked| match asked {
        Request::SaveSharedFile(saved) => Some(saved.contents.clone()),
        _ => None,
    });
    let changed = shown::ENV.replace("RESEND", "# RESEND");
    assert_eq!(saved, [changed.into_bytes()]);
}
