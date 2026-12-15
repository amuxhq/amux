//! Reports leaving a host: a person's report is written beside the dump
//! taken when their screen froze and sent, under the account the profile is
//! signed in to or under nobody's; one the service refuses is kept with the
//! reason and goes when it is sent again; a dump a check asks
//! for is sent on its own when the installation sends automatic reports,
//! and counted as a usage event either way. What is sent is what was
//! saved, byte for byte.

use analytics::{Event, Recording};
use net_harness::{AgentDecl, Net, NetOptions, Relay, Topology, until};
use node::reports::submit;
use prost::Message as _;
use provider_fakes::script::Step;
use support::*;
use wire::{BindProfileRequest, DumpFile, DumpRequest, SubmitReportRequest};

use crate::support;

const SCOPE: &str = "reports-test";

/// The manifest of the dump a report carried, unpacked from its archive.
fn carried_manifest(archive: &[u8]) -> serde_json::Value {
    let packed = zstd::stream::decode_all(archive).expect("a zstd archive");
    let part = wire::DumpPart::decode(packed.as_slice()).expect("a packed dump");
    let manifest = part
        .files
        .iter()
        .find(|file| file.name == "manifest.json")
        .expect("the dump's manifest");
    serde_json::from_slice(&manifest.contents).unwrap()
}

fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).expect("JSON")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_report_is_sent_signed_in_or_not_and_a_checks_dump_goes_on_its_own() {
    let recording = Recording::new();
    let net = Net::start_with(
        Topology::new()
            .relay(&["ada"])
            .host_decl(lan_host("desk", SCOPE))
            .agent(
                AgentDecl::new("worker", "desk")
                    .steps(vec![
                        Step::Text {
                            chunks: vec!["done".into()],
                        },
                        Step::TurnEnd,
                    ])
                    .prompt("start"),
            ),
        NetOptions {
            analytics: Some(node::Telemetry::Record(recording.clone())),
            auto_reports: true,
            ..NetOptions::default()
        },
    )
    .await
    .unwrap();
    let relay = net.relay().unwrap();
    let runtime = net.runtime("desk").unwrap();
    let worker = net.agent("worker").unwrap().clone();

    // Refused: the report is written and kept, and says why it stayed.
    relay.refuse_reports(Some("not today".to_owned()));
    let dump = runtime
        .dump(DumpRequest {
            reason: "report a problem".to_owned(),
            ..DumpRequest::default()
        })
        .await
        .unwrap();
    let files = vec![
        DumpFile {
            name: "report.json".to_owned(),
            contents: br#"{"note":"the row is wrong","parts":{"frame":"present","trace":{"absent":{"reason":"none"}}}}"#.to_vec(),
        },
        DumpFile {
            name: "frame.txt".to_owned(),
            contents: b"the frozen screen\n".to_vec(),
        },
    ];
    let kept = submit(
        &*runtime,
        SubmitReportRequest {
            dump_path: dump.to_string_lossy().into_owned(),
            files: files.clone(),
        },
    )
    .await
    .unwrap();
    assert!(kept.id.is_empty(), "{kept:?}");
    assert!(kept.not_sent.contains("not today"), "{kept:?}");
    let report = std::path::PathBuf::from(&kept.report_path);
    assert!(report.join("dump/manifest.json").is_file());
    assert!(report.join("frame.txt").is_file());
    relay.refuse_reports(None);

    // Signed out, it goes under nobody's account.
    let anonymous = submit(
        &*runtime,
        SubmitReportRequest {
            dump_path: kept.report_path.clone(),
            files: files.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(anonymous.id, "report-1", "{anonymous:?}");
    assert_eq!(relay.reports().last().unwrap().account, None);

    // Signed in, it goes under that one.
    door(&net, "desk")
        .await
        .bind_profile(BindProfileRequest {
            profile_id: Some(profile(&net, "desk")),
            cloud_url: relay.url().to_owned(),
            session_token: Relay::login("ada"),
            // The desk already runs the worker.
            adopt_non_pristine: true,
        })
        .await
        .expect("the profile binds to the account");
    let sent = submit(
        &*runtime,
        SubmitReportRequest {
            dump_path: kept.report_path.clone(),
            files,
        },
    )
    .await
    .unwrap();
    assert_eq!(sent.not_sent, "", "{sent:?}");
    assert_eq!(sent.id, "report-2");
    assert_eq!(sent.report_path, kept.report_path, "the same report");
    let received = relay.reports().pop().expect("the report");
    assert_eq!(received.account.as_deref(), Some("ada"));
    let names: Vec<&str> = received
        .files
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(names, ["report.json", "frame.txt", "dump.pb.zst"]);
    let header = json(received.file("report.json").unwrap());
    assert_eq!(header["kind"], "report");
    assert_eq!(header["schema_version"], node::REPORT_SCHEMA);
    assert_eq!(header["note"], "the row is wrong");
    assert_eq!(header["parts"]["dump"], "present");
    let manifest = carried_manifest(received.file("dump.pb.zst").unwrap());
    assert_eq!(manifest["trigger"], node::PERSON);
    // Sent is saved: the header and frame as the report directory keeps
    // them, and the dump packed from the directory it was saved as.
    for name in ["report.json", "frame.txt"] {
        assert_eq!(
            received.file(name).unwrap(),
            std::fs::read(report.join(name)).unwrap(),
            "{name}"
        );
    }
    assert_eq!(
        received.file("dump.pb.zst").unwrap(),
        node::archive(&report.join("dump")).unwrap(),
        "the dump sent is the dump saved"
    );

    // A check that broke: its dump goes on its own, and is counted.
    let saved = runtime
        .dump(DumpRequest {
            reason: "the client's transcript: a test".to_owned(),
            automatic: true,
            check: app_core::kit::TRANSCRIPT_CHECK.to_owned(),
            ..DumpRequest::default()
        })
        .await
        .unwrap();
    let automatic = until("the check's dump to arrive", || async {
        let reports = relay.reports();
        reports
            .get(3)
            .cloned()
            .ok_or_else(|| format!("{} reports", reports.len()))
    })
    .await
    .unwrap();
    let header = json(automatic.file("report.json").unwrap());
    assert_eq!(header["kind"], "automatic");
    assert_eq!(header["core"], "transcript");
    assert_eq!(header["check"], app_core::kit::TRANSCRIPT_CHECK);
    assert!(automatic.file("frame.png").is_none() && automatic.file("frame.txt").is_none());
    let manifest = carried_manifest(automatic.file("dump.pb.zst").unwrap());
    assert_eq!(manifest["trigger"], app_core::kit::TRANSCRIPT_CHECK);
    assert_eq!(
        automatic.file("dump.pb.zst").unwrap(),
        node::archive(&saved).unwrap(),
        "the dump sent is the dump saved"
    );
    // A person's report and a check's carry the same parts, whatever the
    // trigger: the core's record, the agent's, and our logs.
    let parts = |archive: &[u8]| -> Vec<String> {
        let packed = zstd::stream::decode_all(archive).unwrap();
        wire::DumpPart::decode(packed.as_slice())
            .unwrap()
            .files
            .into_iter()
            .map(|file| file.name)
            .collect()
    };
    assert_eq!(
        parts(automatic.file("dump.pb.zst").unwrap()),
        parts(received.file("dump.pb.zst").unwrap())
    );
    assert!(
        parts(automatic.file("dump.pb.zst").unwrap())
            .contains(&format!("agents/{}/record", worker.id)),
        "the agent's record"
    );
    let counted: Vec<_> = recording
        .events()
        .into_iter()
        .filter_map(|(_, event)| match event {
            Event::CheckFailed { check, .. } => Some(check.as_str().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(counted, [app_core::kit::TRANSCRIPT_CHECK]);

    drop(runtime);
    net.shutdown().await.unwrap();
}

/// What MetricKit hands the app for a crash.
fn diagnostic() -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "diagnosticMetaData": {
            "appVersion": "0.10.14", "appBuildVersion": "7", "signal": 5, "pid": 9087,
        },
        "callStackTree": { "callStacks": [{
            "threadAttributed": true,
            "callStackRootFrames": [{
                "binaryName": "Amux",
                "binaryUUID": "12F789B6-708B-31A2-AF10-7DE5B15CC797",
                "offsetIntoBinaryTextSegment": 4096,
            }],
        }]},
    }))
    .unwrap()
}

/// An app's crash is counted, and waits for its person's yes: nothing
/// leaves the device before it. Then it goes as two files that say where it
/// was, under nobody's account when nobody is signed in.
#[tokio::test(flavor = "multi_thread")]
async fn an_apps_crash_is_counted_and_sent_when_its_person_says_so() {
    let recording = Recording::new();
    let net = Net::start_with(
        Topology::new()
            .relay(&["ada"])
            .host_decl(lan_host("desk", SCOPE)),
        NetOptions {
            analytics: Some(node::Telemetry::Record(recording.clone())),
            ..NetOptions::default()
        },
    )
    .await
    .unwrap();
    let relay = net.relay().unwrap();
    let app = net.person("desk").await.unwrap();

    let kept = app.admin().report_crash(diagnostic()).await.unwrap();
    assert!(kept.ask, "{kept:?}");
    assert!(relay.reports().is_empty(), "nothing goes before the yes");
    assert_eq!(
        recording.named("app_crashed"),
        [Event::AppCrashed {
            client: analytics::Client::Ios,
            version: Some("0.10.14".parse().unwrap()),
        }]
    );

    let sent = app
        .admin()
        .send_crash(kept.report_path.clone())
        .await
        .unwrap();
    assert_eq!(sent.not_sent, "", "{sent:?}");
    let [received] = relay.reports().try_into().expect("one report");
    assert_eq!(received.account, None);
    let names: Vec<&str> = received
        .files
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(names, ["report.json", "crash.json"]);
    let header = json(received.file("report.json").unwrap());
    assert_eq!(header["kind"], "crash");
    assert_eq!(header["check"], "ios.crash");
    assert_eq!(header["build"], "0.10.14 (7)");
    assert_eq!(header["parts"], serde_json::json!({"crash": "present"}));
    let crash: node::Crash = serde_json::from_slice(received.file("crash.json").unwrap()).unwrap();
    assert_eq!(crash.reason.signal, Some(5));
    assert!(!crash.frames.is_empty());

    // Only a crash kept here is sent, whatever path is named.
    let refused = app.admin().send_crash("/etc".to_owned()).await;
    assert!(refused.is_err(), "{refused:?}");

    drop(app);
    net.shutdown().await.unwrap();
}

/// A panic `amux` left behind is taken up by the next daemon, and sent
/// without asking when the installation sends reports by itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_panic_is_sent_by_the_next_daemon_when_reports_are_automatic() {
    let mut net = Net::start_with(
        Topology::new()
            .relay(&["ada"])
            .host_decl(lan_host("desk", SCOPE)),
        NetOptions {
            auto_reports: true,
            ..NetOptions::default()
        },
    )
    .await
    .unwrap();
    let panics = net.host("desk").unwrap().data_dir.join(node::PANICS);

    net.stop_daemon("desk").await.unwrap();
    std::fs::create_dir_all(&panics).unwrap();
    let panicked = node::Panicked {
        version: "0.10.14".to_owned(),
        at_ms: 1_786_000_000_000,
        at: Some("crates/node/src/hosts.rs:12:5".to_owned()),
        message: Some("a host left twice".to_owned()),
        frames: vec![0x1000, 0x2000],
    };
    std::fs::write(
        panics.join("1.json"),
        serde_json::to_vec(&panicked).unwrap(),
    )
    .unwrap();
    net.restart_daemon("desk").await.unwrap();

    let relay = net.relay().unwrap();
    let received = until("the panic to arrive", || async {
        relay
            .reports()
            .first()
            .cloned()
            .ok_or_else(|| "no report".to_owned())
    })
    .await
    .unwrap();
    let header = json(received.file("report.json").unwrap());
    assert_eq!(header["check"], "amux.crash");
    assert_eq!(header["created_at_ms"], panicked.at_ms);
    let crash: node::Crash = serde_json::from_slice(received.file("crash.json").unwrap()).unwrap();
    assert_eq!(crash.reason.at, panicked.at);
    assert_eq!(crash.reason.message, panicked.message);
    assert_eq!(crash.frames.len(), 2);
    assert_eq!(std::fs::read_dir(&panics).unwrap().count(), 0, "taken once");

    net.shutdown().await.unwrap();
}
