//! What a person's devices share: every device of theirs ends up with the
//! same list however they meet, nobody else's is given any of it, a lost
//! device is forgotten by all of them, and nothing that leaves a machine
//! or lies elsewhere on its disk holds a value from it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fake_website::{Website, ok};
use net_harness::{AgentDecl, Net, NetOptions, Topology, until};
use node::reports::submit;
use node::shared::devices::Sharing;
use provider_fakes::script::Step;
use support::*;
use wire::sync_shared_response::News;
use wire::{DumpFile, DumpRequest, SubmitReportRequest, SyncSharedRequest, UnpairRequest};

use crate::spec_key_requests::{KEY, allows, asks_saved, near, until_waiting};
use crate::spec_secrets::{App, Pretend};
use crate::support;

fn set(net: &Net, host: &str, name: &str, value: &str) {
    let runtime = net.runtime(host).unwrap();
    runtime
        .shared()
        .set(name, value.as_bytes().to_vec())
        .unwrap();
}

fn get(net: &Net, host: &str, name: &str) -> Option<String> {
    let runtime = net.runtime(host).unwrap();
    runtime.shared().read(|list| {
        list.get(name)
            .map(|value| String::from_utf8(value.to_vec()).unwrap())
    })
}

fn say_yours(net: &Net, host: &str, other: &str, yours: bool) {
    let runtime = net.runtime(host).unwrap();
    runtime.say_yours(host_id(net, other), yours).unwrap();
}

fn both_yours(net: &Net, one: &str, other: &str) {
    say_yours(net, one, other, true);
    say_yours(net, other, one, true);
}

async fn until_holds(net: &Net, host: &str, name: &str, value: Option<&str>) {
    until(&format!("{host} to hold {name} as {value:?}"), || async {
        let held = get(net, host, name);
        (held.as_deref() == value)
            .then_some(())
            .ok_or_else(|| format!("{held:?}"))
    })
    .await
    .unwrap();
}

/// Nothing crosses before the person said the two devices are theirs, and
/// then both have everything; a change or a deletion made while one was off
/// reaches it when it is back.
#[tokio::test(flavor = "multi_thread")]
async fn two_devices_agree_once_their_person_says_both_are_theirs() {
    let topology = Topology::new().host("mac").host("nova").link("mac", "nova");
    let mut net = Net::start(topology).await.unwrap();
    until_via(&net, "nova", "mac", node::harness::LiveRoute::Direct).await;
    let asked = net.runtime("mac").unwrap();
    assert_eq!(asked.sharing_with(host_id(&net, "nova")), Sharing::Ask);
    drop(asked);

    // Not said to be theirs, it hears nothing, however it asks.
    say_yours(&net, "nova", "mac", true);
    say_yours(&net, "mac", "nova", false);
    set(&net, "mac", "sign-in/claude", "token");
    set(&net, "nova", "file/shop//.env", "A=1");
    let mut client = edge(&net, "nova").peer(host_id(&net, "mac")).await.unwrap();
    let mut following = client
        .peer
        .sync_shared(SyncSharedRequest::default())
        .await
        .unwrap()
        .into_inner();
    set(&net, "mac", "sign-in/claude", "kept");
    say_yours(&net, "mac", "nova", true);
    let first = loop {
        let told = following.message().await.unwrap().unwrap().news;
        if let Some(News::Value(told)) = told
            && told.name == "sign-in/claude"
        {
            break told.value;
        }
    };
    assert_eq!(first.as_deref(), Some(&b"kept"[..]));
    drop(following);
    until_holds(&net, "nova", "sign-in/claude", Some("kept")).await;
    until_holds(&net, "mac", "file/shop//.env", Some("A=1")).await;
    set(&net, "nova", "sign-in/claude", "newer");
    until_holds(&net, "mac", "sign-in/claude", Some("newer")).await;

    net.stop_daemon("nova").await.unwrap();
    let mac = net.runtime("mac").unwrap();
    assert!(mac.shared().delete("file/shop//.env").unwrap());
    drop(mac);
    set(&net, "mac", "sign-in/github", "new");
    net.restart_daemon("nova").await.unwrap();
    until_holds(&net, "nova", "sign-in/github", Some("new")).await;
    until_holds(&net, "nova", "file/shop//.env", None).await;
    // One that restarted writes its own entry again, which has yet to cross.
    until("both to have the same list", || async {
        let [mac, nova] = ["mac", "nova"].map(|host| {
            let runtime = net.runtime(host).unwrap();
            runtime.shared().read(Clone::clone)
        });
        (mac == nova)
            .then_some(())
            .ok_or_else(|| format!("{mac:?} and {nova:?}"))
    })
    .await
    .unwrap();
    net.shutdown().await.unwrap();
}

/// A secret is replaced by writing another and then deleting it. A device that
/// was off, and is cut off again after any of what it is sent, has the new one
/// before it loses the old.
#[tokio::test(flavor = "multi_thread")]
async fn a_replaced_secret_is_never_missing_from_a_device_cut_off_midway() {
    // Its name is before the new one's, as its deletion would be if names
    // decided.
    const OLD: &str = "secret/1";
    const NEW: &str = "secret/2";
    let topology = Topology::new().host("mac").host("nova").link("mac", "nova");
    let mut net = Net::start(topology).await.unwrap();
    both_yours(&net, "mac", "nova");
    set(&net, "mac", OLD, "locked");
    until_holds(&net, "nova", OLD, Some("locked")).await;
    let nova = net.runtime("nova").unwrap();
    let held = nova.shared().read(|list| {
        let stamps = list.entries().map(|(name, entry)| wire::SharedStamp {
            name: name.to_owned(),
            stamp: Some(wire::Stamp {
                at_ms: entry.stamp.at_ms,
                host_id: entry.stamp.host.to_vec(),
            }),
        });
        stamps.collect()
    });
    drop(nova);
    net.stop_daemon("nova").await.unwrap();
    set(&net, "mac", NEW, "locked again");
    assert!(net.runtime("mac").unwrap().shared().delete(OLD).unwrap());
    net.restart_daemon("nova").await.unwrap();

    until_via(&net, "nova", "mac", node::harness::LiveRoute::Direct).await;
    let request = SyncSharedRequest { held };
    let mut client = edge(&net, "nova").peer(host_id(&net, "mac")).await.unwrap();
    let mut sent = client.peer.sync_shared(request).await.unwrap().into_inner();
    let (mut has, mut had) = ([true, false], vec![[true, false]]);
    for _ in 0..50 {
        let sent = sent.message().await.unwrap().unwrap().news;
        let Some(News::Value(sent)) = sent else {
            continue;
        };
        if let Some(at) = [OLD, NEW].iter().position(|name| *name == sent.name) {
            has[at] = sent.value.is_some();
            had.push(has);
        }
        if has == [false, true] {
            break;
        }
    }
    let expected = [[true, false], [true, true], [false, true]];
    assert_eq!(had, expected, "the old, then both, then the new");
    until_holds(&net, "nova", OLD, None).await;
    assert_eq!(get(&net, "nova", NEW).as_deref(), Some("locked again"));
    net.shutdown().await.unwrap();
}

/// The person removes a lost phone on a Mac that never paired with it. The
/// server that did forgets it, and the Mac says what it had. Found and
/// paired again, it stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_device_is_forgotten_by_all_and_what_it_had_is_said() {
    let topology = Topology::new()
        .host("mac")
        .host("nova")
        .host("phone")
        .link("mac", "nova")
        .link("nova", "phone");
    let mut net = Net::start(topology).await.unwrap();
    both_yours(&net, "nova", "phone");
    both_yours(&net, "mac", "nova");
    set(&net, "phone", "sign-in/claude", "token");
    until_holds(&net, "mac", "sign-in/claude", Some("token")).await;
    let phone = host_id(&net, "phone");
    let mac = net.runtime("mac").unwrap();
    let devices = || mac.shared().read(node::shared::devices::devices);
    until("the mac to know of the phone", || async {
        let known = devices();
        let named = |(id, device): &(uuid::Uuid, wire::SharedDevice)| {
            *id == phone && device.name == "phone" && !device.pubkey.is_empty()
        };
        known.iter().any(named).then_some(()).ok_or("not yet")
    })
    .await
    .unwrap();
    assert!(!edge(&net, "mac").is_trusted(phone));

    let removed = admin(&net, "mac")
        .await
        .unpair(UnpairRequest {
            host_id: phone.as_bytes().to_vec(),
            others_too: true,
        })
        .await
        .unwrap()
        .into_inner();
    assert_eq!(removed.peer.unwrap().name, "phone");
    let what = Some(wire::to_replace::What::SignIn("claude".into()));
    assert_eq!(removed.to_replace, [wire::ToReplace { what }]);
    let nova = edge(&net, "nova");
    let trusts = |wanted: bool| {
        let nova = &nova;
        async move {
            (nova.is_trusted(phone) == wanted)
                .then_some(())
                .ok_or(!wanted)
        }
    };
    until("nova to forget the phone", || trusts(false))
        .await
        .unwrap();
    assert!(devices().iter().all(|(id, _)| *id != phone));

    net.trust("nova", "phone").await.unwrap();
    both_yours(&net, "nova", "phone");
    set(&net, "nova", "sign-in/github", "after");
    until_holds(&net, "mac", "sign-in/github", Some("after")).await;
    assert!(nova.is_trusted(phone), "paired again, it is unpaired again");
    until("the phone to be one of the devices again", || async {
        let known = devices().iter().any(|(id, _)| *id == phone);
        known.then_some(()).ok_or("not yet")
    })
    .await
    .unwrap();
    drop((nova, mac));
    net.shutdown().await.unwrap();
}

pub(crate) fn files_under(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        match entry.file_type().unwrap() {
            kind if kind.is_dir() => files_under(&entry.path(), into),
            kind if kind.is_file() => into.push(entry.path()),
            _ => {}
        }
    }
}

/// Secrets that were set here, came from another device and were deleted
/// again are in the shared list's own file and nowhere else on either
/// machine: not in the core's recorded inputs, the store or an agent's
/// journal, which reports are made from, nor in a report of any kind. A key
/// saved for agents is not even in the list, though one uses it. None is in
/// what the daemons log or in what the phone is told.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_but_the_shared_list_holds_a_value_from_it() {
    const PLANTED: [&str; 4] = [
        "PLANTED-provider-key",
        "PLANTED-sign-in",
        "PLANTED-env-file",
        "PLANTED-deleted",
    ];
    let log = captured_log();
    let pushes = Arc::new(Pushes::default());
    let site = Website::new(|_| ok("", "All is well.")).await;
    let topology = Topology::new().host("mac").host("nova").link("mac", "nova");
    let options = NetOptions {
        push: Some(pushes.clone()),
        ..near(&site)
    };
    let mut net = Net::start_with(topology, options).await.unwrap();
    both_yours(&net, "mac", "nova");
    set(&net, "mac", "sandbox-provider/one", PLANTED[0]);
    set(&net, "nova", "sign-in/claude", PLANTED[1]);
    set(&net, "nova", "file/shop//.env", PLANTED[2]);
    set(&net, "mac", "sign-in/github", PLANTED[3]);
    until_holds(&net, "mac", "file/shop//.env", Some(PLANTED[2])).await;
    until_holds(&net, "nova", "sign-in/github", Some(PLANTED[3])).await;
    let nova = net.runtime("nova").unwrap();
    nova.shared().delete("sign-in/github").unwrap();
    drop(nova);
    until_holds(&net, "mac", "sign-in/github", None).await;

    let app = App::open(&net, "mac", &Pretend::new()).await;
    app.save("Example", KEY).await;
    let phone = net.runtime("nova").unwrap();
    phone.want_notifications(Some(vec![5; 32]));
    let mac = net.runtime("mac").unwrap();
    until("the mac to know whom to notify", || async {
        let hosts = mac.read_store(|store| store.trusted_hosts().unwrap());
        let hosts = hosts.await.unwrap();
        let known = hosts.iter().any(|host| host.push_key.is_some());
        known.then_some(()).ok_or("nobody wants them")
    })
    .await
    .unwrap();
    drop((phone, mac));
    let steps = vec![
        asks_saved("GET", &site.url("/graphs")),
        text("I asked for it."),
        Step::TurnEnd,
        text("All is well."),
        Step::TurnEnd,
    ];
    let lead = AgentDecl::new("lead", "mac")
        .prompt("Why is it slow?")
        .steps(steps);
    let lead = net.spawn(lead).await.unwrap();
    let lead = wire::AgentRef {
        host_id: lead.host_id,
        agent_id: lead.agent_id,
    };
    let asked = until_waiting(&net, "nova", &lead, 1).await;
    allows(&net, "nova", &lead, &asked).await;
    let mut chat = net.observe("nova", "lead", 50).await.unwrap();
    chat.observe_until(|events| says(events, "All is well."), net_harness::PATIENCE)
        .await
        .unwrap();
    drop(chat);
    assert!(site.asked().iter().all(|sent| sent.contains(KEY)));
    until("the phone to be told", || async {
        let told = pushes.0.lock().unwrap().len();
        (told > 0).then_some(()).ok_or("nothing yet")
    })
    .await
    .unwrap();

    let planted = |text: &str| text.contains("PLANTED") || text.contains(KEY);
    for host in ["mac", "nova"] {
        let runtime = net.runtime(host).unwrap();
        for (reason, check) in [("a person's", ""), ("a check's", "daemon.some-check")] {
            let dump = runtime
                .dump(DumpRequest {
                    reason: reason.to_owned(),
                    automatic: !check.is_empty(),
                    check: check.to_owned(),
                    ..DumpRequest::default()
                })
                .await
                .unwrap();
            let report = submit(
                &*runtime,
                SubmitReportRequest {
                    dump_path: dump.to_string_lossy().into_owned(),
                    files: vec![DumpFile {
                        name: "report.json".to_owned(),
                        contents: br#"{"note":"it broke"}"#.to_vec(),
                    }],
                },
            )
            .await
            .unwrap();
            assert!(Path::new(&report.report_path).is_dir(), "{report:?}");
        }
        drop(runtime);
        let person = net.person(host).await.unwrap();
        let crash = br#"{"diagnosticMetaData":{"appVersion":"0.10.14","appBuildVersion":"7","signal":5},"callStackTree":{"callStacks":[{"threadAttributed":true,"callStackRootFrames":[{"binaryName":"Amux","binaryUUID":"12F789B6-708B-31A2-AF10-7DE5B15CC797","offsetIntoBinaryTextSegment":4096}]}]}}"#;
        person.admin().report_crash(crash.to_vec()).await.unwrap();
    }

    let mut files = Vec::new();
    files_under(net.root(), &mut files);
    let mut holding = std::collections::BTreeSet::new();
    let (mut reports, mut lists, mut asks) = (0, 0, 0);
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        reports += usize::from(
            path.components()
                .any(|part| part.as_os_str() == node::REPORTS),
        );
        let bytes = std::fs::read(&path).unwrap();
        let bytes = zstd::stream::decode_all(bytes.as_slice()).unwrap_or(bytes);
        let text = String::from_utf8_lossy(&bytes);
        asks += usize::from(text.contains("/graphs"));
        if !planted(&text) {
            continue;
        }
        match name.starts_with(node::shared::SHARED) {
            true => lists += 1,
            false => drop(holding.insert(path)),
        }
    }
    assert!(holding.is_empty(), "{holding:#?}");
    assert!(
        reports > 20,
        "only {reports} files of reports were searched"
    );
    assert!(
        lists >= 2,
        "the search found the lists themselves {lists} times"
    );
    assert!(asks >= 2, "what the agent asked for is in {asks} files");
    assert!(!planted(&format!("{:?}", pushes.0.lock().unwrap())));
    let log = String::from_utf8_lossy(&log.lock().unwrap()).into_owned();
    assert!(log.lines().count() > 20, "only this was logged: {log}");
    let said: Vec<_> = log.lines().filter(|line| planted(line)).collect();
    assert!(said.is_empty(), "{said:#?}");
    drop(app);
    net.shutdown().await.unwrap();
}
