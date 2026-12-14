//! What an app asks of a host and the agents on it.

use app_core::kit::calls::Carried;
use app_core::kit::{Address, CallId, Failure, Kind};
use app_test::TestApp;
use app_world::{Machine, Step, World, experiments};
use ui_state::AgentKey;
use wire::experimental::WorkspacesPreviewDeleteRequest;

use crate::probe::{Probe, ask, events, follow, host};

/// Two devices, and an app on one that asks things of the other.
struct Two {
    w: World,
    studio: Machine,
    pocket: Machine,
    app: TestApp<Probe>,
    fleet: CallId,
}

fn two() -> Two {
    let mut w = World::new(1);
    let (studio, pocket) = (w.machine("studio"), w.machine("pocket"));
    w.pair(studio, pocket);
    let mut app = w.attach::<Probe>(pocket);
    let here = Address::Profile(pocket.profile());
    let fleet = follow(&mut w, &mut app, here, wire::SubscribeInventoryRequest {});
    Two {
        w,
        studio,
        pocket,
        app,
        fleet,
    }
}

impl Two {
    /// The app on pocket asks studio.
    fn ask<R: Carried>(&mut self, request: R) -> Result<R::Answer, Failure> {
        let studio = Address::Host(self.pocket.profile(), self.studio.host_id());
        ask(&mut self.w, &mut self.app, studio, request)
    }

    /// Studio, as pocket's list of devices has it.
    fn entry(&self) -> wire::HostEntry {
        let said = events::<wire::SubscribeInventoryRequest>(&self.app, self.fleet);
        let mut entries = said.into_iter().filter_map(|said| match said.event?.of? {
            wire::inventory_event::Of::Host(entry) => Some(entry),
            _ => None,
        });
        let studio = self.studio.host_id();
        let entry = entries.rfind(|entry| entry.host_id() == studio);
        entry.expect("pocket knows studio")
    }

    /// What pocket holds of the agent.
    fn row(&self, agent: &AgentKey) -> wire::Agent {
        let row = self.pocket.store(|store| {
            let rows = store.agents().unwrap();
            rows.into_iter().find(|row| row.agent.agent == agent.agent)
        });
        node::to_wire(&row.expect("pocket knows of the agent"))
    }
}

pub(crate) fn refused(answer: Result<impl std::fmt::Debug, Failure>) -> wire::Error {
    match answer {
        Err(Failure::Refused(error)) => error,
        other => panic!("it was refused: {other:?}"),
    }
}

fn create(name: &str, prompt: Option<&str>) -> wire::CreateAgentRequest {
    wire::CreateAgentRequest {
        name: Some(name.to_owned()),
        folder: "~".to_owned(),
        provider: "claude".to_owned(),
        initial_prompt: prompt.map(first),
        ..wire::CreateAgentRequest::default()
    }
}

fn first(prompt: &str) -> wire::PromptSubmission {
    wire::PromptSubmission {
        input_id: prompt.as_bytes().to_vec(),
        prompt: Some(wire::PromptInput {
            text: prompt.to_owned(),
            attachments: Vec::new(),
        }),
        ..wire::PromptSubmission::default()
    }
}

#[test]
fn an_agent_started_from_another_device_runs_with_its_first_words() {
    let mut two = two();
    let made = two.ask(create("fix-login", Some("fix the login"))).unwrap();
    let made = made.agent.unwrap();
    assert_eq!(made.name, "fix-login");
    let agent = AgentKey {
        host: made.host_id,
        agent: made.agent_id,
    };
    assert_eq!(two.studio.agents(), std::slice::from_ref(&agent));
    assert_eq!(two.studio.prompts_of(&agent), ["fix the login"]);
    assert_eq!(two.row(&agent).folder, two.studio.home().to_str().unwrap());
}

#[test]
fn a_host_refuses_to_start_an_agent_where_there_is_no_folder() {
    let mut two = two();
    let nowhere = wire::CreateAgentRequest {
        folder: "~/nowhere".to_owned(),
        ..create("fix-login", None)
    };
    let error = refused(two.ask(nowhere));
    assert!(error.message.contains("nowhere"), "{error:?}");
    assert_eq!(two.studio.agents(), []);
}

#[test]
fn an_agent_takes_a_new_name_everywhere_and_refuses_a_bad_one() {
    let mut two = two();
    let agent = two.studio.agent("fix-login");
    let rename = |name: &str| wire::RenameAgentRequest {
        agent_id: agent.agent.clone(),
        name: name.to_owned(),
    };
    two.ask(rename("login")).unwrap();
    assert_eq!(two.studio.name_of(&agent), "login");
    assert_eq!(two.pocket.name_of(&agent), "login");

    refused(two.ask(rename("Not A Name")));
    assert_eq!(two.studio.name_of(&agent), "login");
}

#[test]
fn an_agent_whose_provider_exits_starts_again_with_what_is_said_to_it() {
    let mut two = two();
    let agent = two.studio.agent("fix-login");
    two.studio.agent_does(&agent, &[Step::Exit { code: 0 }]);
    two.w.settle();
    assert_eq!(two.row(&agent).lifecycle(), wire::Lifecycle::Exited);

    let resume = wire::ResumeAgentRequest {
        agent_id: agent.agent.clone(),
        initial_prompt: Some(first("go on")),
    };
    two.ask(resume.clone()).unwrap();
    let row = two.row(&agent);
    assert_eq!(
        (row.lifecycle(), row.incarnation),
        (wire::Lifecycle::Live, 2)
    );
    assert_eq!(two.studio.prompts_of(&agent), ["go on"]);

    refused(two.ask(resume));
}

#[test]
fn a_deleted_agent_is_gone_from_every_device_and_so_are_its_files() {
    let mut two = two();
    let agent = two.studio.agent("fix-login");
    let delete = wire::DeleteAgentRequest {
        agent_id: agent.agent.clone(),
        ..wire::DeleteAgentRequest::default()
    };
    two.ask(delete.clone()).unwrap();
    assert_eq!(two.studio.agents(), []);
    let held = two.pocket.store(|store| store.agents().unwrap().len());
    assert_eq!(held, 0);

    assert_eq!(refused(two.ask(delete)).code(), wire::ErrorCode::NotFound);
}

#[test]
fn closing_an_agent_stops_it_and_what_was_seen_is_kept() {
    let mut two = two();
    let agent = two.studio.agent("fix-login");
    two.studio.say(&agent, "hello");
    two.studio.agent_says(&agent, "done");
    two.w.settle();
    let unseen = |two: &Two| {
        two.studio
            .store(|store| store.agents().unwrap()[0].unseen_turn)
    };
    assert_eq!(unseen(&two), 1);
    let seen = wire::MarkSeenRequest {
        agent_id: agent.agent.clone(),
        turn: 1,
    };
    two.ask(seen).unwrap();
    assert_eq!(unseen(&two), 0);

    let mut close = wire::SetFilingRequest {
        agent_id: agent.agent.clone(),
        ..wire::SetFilingRequest::default()
    };
    close.set_filing(wire::Filing::Closed);
    two.ask(close).unwrap();
    two.w.settle();
    let row = two.row(&agent);
    assert_eq!(
        (row.filing(), row.lifecycle()),
        (wire::Filing::Closed, wire::Lifecycle::Exited)
    );
}

#[test]
fn a_file_given_to_an_agent_reads_back_on_the_other_device() {
    let mut two = two();
    let agent = two.studio.agent("fix-login");
    let put = wire::PutBlobRequest {
        agent_id: agent.agent.clone(),
        name: "notes.txt".to_owned(),
        mime: "text/plain".to_owned(),
        bytes: b"some notes".to_vec(),
    };
    let blob = two.ask(put).unwrap().blob.unwrap();
    let get = wire::GetBlobRequest {
        agent_id: agent.agent.clone(),
        hash: blob.hash,
    };
    let here = Address::Profile(two.pocket.profile());
    let read = ask(&mut two.w, &mut two.app, here, get).unwrap();
    assert_eq!(read.bytes, b"some notes");
}

#[test]
fn a_host_says_what_its_providers_offer() {
    let mut two = two();
    let provider = "claude".to_owned();
    let offered = two.ask(wire::GetCatalogueRequest { provider }).unwrap();
    let catalogue = <wire::Catalogue as prost::Message>::decode(&offered.bytes[..]).unwrap();
    assert_eq!(catalogue.models[0].value, "opus");
    let entry = two.entry();
    let claude = &entry.providers[0];
    assert_eq!(claude.catalogue.as_ref(), Some(&offered.hash));
    assert!(claude.installed && claude.capabilities.unwrap().resumable);

    let provider = "nobody".to_owned();
    refused(two.ask(wire::GetCatalogueRequest { provider }));
}

#[test]
fn a_folder_is_offered_once_pinned_or_used_and_until_it_is_taken_off() {
    let mut two = two();
    two.studio.write("notes/today.txt", "nothing yet");
    two.studio.write("app/main.rs", "fn main() {}");
    let offered = |two: &Two| -> Vec<(String, wire::FolderKind)> {
        let folders = two.entry().folders;
        let named = folders
            .iter()
            .map(|folder| (folder.name.clone(), folder.kind()));
        named.collect()
    };
    assert_eq!(offered(&two), []);

    two.studio.agent_in("fix-login", "~/app");
    let pin = wire::PinFolderRequest {
        path: "~/notes".to_owned(),
        pinned: true,
    };
    two.ask(pin).unwrap();
    let notes = ("notes".to_owned(), wire::FolderKind::Pinned);
    let app = ("app".to_owned(), wire::FolderKind::Recent);
    assert_eq!(offered(&two), [notes.clone(), app]);

    let path = two.studio.home().join("app").to_str().unwrap().to_owned();
    two.ask(wire::RemoveFolderRequest { path }).unwrap();
    assert_eq!(offered(&two), [notes]);

    let path = "~/app".to_owned();
    let listed = two.ask(wire::ListFolderRequest { path }).unwrap();
    assert_eq!(listed.entries[0].name, "main.rs");
}

#[test]
fn a_host_says_what_its_agents_used() {
    let mut two = two();
    let hour = 3_600_000;
    let start = app_test::START / hour * hour;
    let edges_ms = vec![start, start + hour];
    let used = two.ask(wire::GetActivityRequest { edges_ms }).unwrap();
    assert_eq!(used.rows, []);
    let edges_ms = vec![start];
    refused(two.ask(wire::GetActivityRequest { edges_ms }));
}

#[test]
fn only_a_host_that_removes_workspaces_says_what_a_delete_would_take() {
    let mut w = World::new(1);
    let plain = w.machine("plain");
    let studio = w.machine_running("studio", &[&experiments::WORKSPACES]);
    let mut previews = |on: Machine| {
        on.write("app/main.rs", "fn main() {}\n");
        on.repo("app");
        let agent = on.start_agent(wire::CreateAgentRequest {
            new_workspace: true,
            folder: "~/app".to_owned(),
            ..create("fix-login", None)
        });
        let folder = on.store(|store| store.agents().unwrap()[0].folder.clone());
        std::fs::write(std::path::Path::new(&folder).join("new.rs"), "new\n").unwrap();
        let mut app = w.attach::<Probe>(on);
        let preview = WorkspacesPreviewDeleteRequest {
            agent_id: agent.agent.clone(),
        };
        let previewed = ask(&mut w, &mut app, host(on, &agent), preview);
        (previewed, agent, folder)
    };
    let (none, ..) = previews(plain);
    assert_eq!(refused(none).code(), wire::ErrorCode::Unimplemented);

    let (warned, agent, folder) = previews(studio);
    let warned = warned.unwrap();
    assert!(warned.removes_workspace);
    assert_eq!(warned.uncommitted.unwrap().files, 1);
    studio.delete(&agent);
    w.settle();
    assert!(!std::path::Path::new(&folder).exists());
}

#[test]
fn a_rename_held_is_not_yet_so() {
    let mut two = two();
    let agent = two.studio.agent("fix-login");
    let held = two.w.hold_request(&two.app, Kind::RenameAgent, &agent);
    let to = host(two.pocket, &agent);
    let rename = wire::RenameAgentRequest {
        agent_id: agent.agent.clone(),
        name: "login".to_owned(),
    };
    crate::probe::sends(&mut two.app, to, rename);
    two.w.settle();
    assert_eq!(two.studio.name_of(&agent), "fix-login");
    two.w.release(held);
    two.w.settle();
    assert_eq!(two.pocket.name_of(&agent), "login");
}

#[test]
fn a_devices_files_are_named_searched_and_read_from_another() {
    let mut on = two();
    on.studio.write("code/src/login.rs", "fn login() {}\n");
    on.studio.write("code/empty", "");
    on.studio.repo("code");

    let names = on.ask(wire::ListRepositoryFilesRequest {
        path: "~/code/src".to_owned(),
    });
    assert_eq!(names.unwrap().files, ["empty", "src/login.rs"]);

    let at = Address::Host(on.pocket.profile(), on.studio.host_id());
    let search = wire::SearchTextRequest {
        path: "~/code".to_owned(),
        text: "login".to_owned(),
        match_case: false,
    };
    let call = follow(&mut on.w, &mut on.app, at.clone(), search);
    let found = events::<wire::SearchTextRequest>(&on.app, call);
    assert_eq!(found[0].matches[0].line, 1);

    let read = |on: &mut Two, path: &str| {
        let path = path.to_owned();
        let call = follow(
            &mut on.w,
            &mut on.app,
            at.clone(),
            wire::ReadFileRequest { path },
        );
        events::<wire::ReadFileRequest>(&on.app, call).len()
    };
    assert_eq!(
        read(&mut on, "~/code/src/login.rs"),
        2,
        "its head, its bytes"
    );
    assert_eq!(read(&mut on, "~/code/empty"), 1, "its head alone");
}

#[test]
fn an_agents_changes_are_reviewed_from_another_device() {
    let mut on = two();
    on.studio.write("code/notes.txt", "one\n");
    on.studio.repo("code");
    let agent = on.studio.agent_in("fix-login", "~/code");
    on.studio.write("code/notes.txt", "one\ntwo\n");
    let agent_id = agent.agent.clone();

    let changes = on.ask(wire::GetChangesRequest {
        agent_id: agent_id.clone(),
        ..Default::default()
    });
    assert_eq!(changes.unwrap().files[0].path, "notes.txt");

    let open = wire::OpenReviewRequest {
        agent_id: agent_id.clone(),
        ..Default::default()
    };
    let review = on.ask(open).unwrap().review.unwrap();
    let bodies = wire::GetReviewFilesRequest {
        agent_id: agent_id.clone(),
        snapshot: review.snapshot.clone(),
        from: review.base_commit.clone(),
        view: wire::ReviewView::All as i32,
        files: vec![wire::ReviewFileRequest {
            path: "notes.txt".to_owned(),
            context: Vec::new(),
        }],
        ..Default::default()
    };
    let at = host(on.pocket, &agent);
    let call = follow(&mut on.w, &mut on.app, at, bodies);
    let came = events::<wire::GetReviewFilesRequest>(&on.app, call);
    assert_eq!(came[0].files[0].hunks[0].lines.len(), 2);

    let comment = wire::ReviewPutComment {
        id: b"first".to_vec(),
        anchor: Some(wire::ReviewAnchor {
            commit: review.snapshot,
            path: "notes.txt".to_owned(),
            lines: Some(wire::ReviewLineRange { start: 2, end: 2 }),
        }),
        text: "spell it out".to_owned(),
    };
    let edit = wire::EditReviewRequest {
        agent_id,
        edits: vec![wire::ReviewEdit {
            of: Some(wire::review_edit::Of::Put(comment)),
        }],
    };
    let edited = on.ask(edit).unwrap().review.unwrap();
    assert_eq!(edited.comments[0].text, "spell it out");
    let row = |on: &Two| on.row(&agent).review.expect("its row has the review");
    assert_eq!(row(&on).drafts, 1);

    // What the agent does next is told on its row, once its turn ends.
    on.studio.write("code/notes.txt", "one\ntwo\nthree\n");
    on.studio.agent_says(&agent, "done");
    on.w.settle();
    assert!(row(&on).moved);
}
