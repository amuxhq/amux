//! The installer against the built amux binary, in a home of its own: a
//! download is believed only once its manifest's signature and its own hash
//! check out, then set up and started; and an installation already
//! answering is left alone.
//!
//! Each case gives the installer a home of its own ([`Options::home`]),
//! which it installs under and gives the amux it starts, and points the
//! environment's homes there too, for whatever else the case starts;
//! nextest runs every case in a process of its own.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;

use installer::{Error, Options, Outcome, Step, fetch};
use release::{Manifest, Release};

struct Home {
    dir: tempfile::TempDir,
    config: PathBuf,
}

impl Home {
    /// A home whose installation has no supervisor, so starting it starts
    /// a daemon that the case stops, and no login item is written.
    fn new(releases_url: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: each case runs in its own process, before any thread
        // that reads the environment.
        unsafe {
            std::env::set_var("HOME", dir.path());
            // Windows' homes, so nothing a case starts reaches the person's.
            std::env::set_var("USERPROFILE", dir.path());
            std::env::set_var("APPDATA", dir.path().join("AppData"));
            std::env::set_var("LOCALAPPDATA", dir.path().join("Local"));
            std::env::set_var("AMUX_TEST_DISCOVERY_MODE", "disabled");
            std::env::remove_var("AMUX_CONFIG");
        }
        let config = dir.path().join("config.toml");
        std::fs::write(
            &config,
            format!(
                "root = {:?}\nsupervisor = false\nkeep_awake = false\ntelemetry = false\n\
                 releases_url = {releases_url:?}\n",
                dir.path().join("data").display().to_string(),
            ),
        )
        .unwrap();
        Self { dir, config }
    }

    fn options(&self) -> Options {
        Options {
            binary: None,
            config: Some(self.config.clone()),
            home: Some(self.dir.path().to_owned()),
        }
    }

    fn installed(&self) -> PathBuf {
        let installed = self.options().installed_binary().unwrap();
        assert!(installed.starts_with(self.dir.path().join(".amux").join("bin")));
        installed
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // No pipes: a stand-in may leave a process holding what it is given.
        let _ = std::process::Command::new(self.installed())
            .args(["--config"])
            .arg(&self.config)
            .args(["server", "stop"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

fn amux() -> PathBuf {
    provider_fakes::binaries::path("amux")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_is_installed_only_once_its_signature_and_hash_check_out() {
    let binary = std::fs::read(amux()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let honest = manifest(&base, "/amux", &binary, "9.9.9");
    let mut forged = honest.clone();
    forged.targets.get_mut(release::TARGET).unwrap().version = "9.9.10".into();
    serve(
        vec![
            (
                "/good/stable.json".into(),
                serde_json::to_vec(&honest).unwrap(),
            ),
            (
                "/forged/stable.json".into(),
                serde_json::to_vec(&forged).unwrap(),
            ),
            (
                "/swapped/stable.json".into(),
                serde_json::to_vec(&manifest(&base, "/other", &binary, "9.9.9")).unwrap(),
            ),
            ("/amux".into(), binary.clone()),
            ("/other".into(), b"#!/bin/sh\necho not amux\n".to_vec()),
        ],
        listener,
    );

    // A manifest whose words changed after signing is refused whole.
    let home = Home::new(&format!("{base}/forged"));
    let refused = installer::ensure(&home.options(), |_| {}).await;
    assert!(
        matches!(
            refused,
            Err(Error::Fetch(fetch::Error::Verify(
                release::VerifyError::Signature
            )))
        ),
        "{refused:?}"
    );
    assert!(!home.installed().exists());
    drop(home);

    // A build that is not the one the manifest hashed is not placed.
    let home = Home::new(&format!("{base}/swapped"));
    let refused = installer::ensure(&home.options(), |_| {}).await;
    assert!(
        matches!(
            refused,
            Err(Error::Fetch(fetch::Error::Verify(
                release::VerifyError::Size { .. }
            )))
        ),
        "{refused:?}"
    );
    assert!(!home.installed().exists());
    let leftovers: Vec<_> = std::fs::read_dir(home.dir.path().join(".amux/bin"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != ".install.lock")
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    drop(home);

    let home = Home::new(&format!("{base}/good"));
    let mut received = 0;
    let mut starting = false;
    let outcome = installer::ensure(&home.options(), |step| match step {
        Step::Downloading {
            received: now,
            total,
        } => {
            assert!(now <= total && !starting);
            received = now;
        }
        Step::Starting => starting = true,
    })
    .await
    .unwrap();
    assert_eq!(
        outcome,
        Outcome::Installed {
            version: "9.9.9".into(),
        }
    );
    assert_eq!(received, binary.len() as u64);
    assert!(starting);
    assert_eq!(std::fs::read(home.installed()).unwrap(), binary);
    let door = installer::front_door(Some(&home.config)).unwrap();
    assert!(door.ends_with("data/amux.sock"), "{}", door.display());
    assert!(installer::answering(&door).await);

    // Already answering: nothing is touched.
    let again = installer::ensure(&home.options(), |_| panic!("no steps"))
        .await
        .unwrap();
    assert_eq!(again, Outcome::Running);
}

/// Windows on Arm runs x64's builds: a channel with no other is installed
/// from, its launcher too, and one with a build for Arm gives that.
#[cfg(all(windows, target_arch = "aarch64"))] // Windows only by nature: Arm runs x64 builds there
#[tokio::test(flavor = "multi_thread")]
async fn windows_on_arm_takes_the_x64_build_where_there_is_no_other() {
    const X64: &str = "x86_64-pc-windows-msvc";
    let binary = std::fs::read(amux()).unwrap();
    let launcher = b"the login item's launcher".to_vec();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let x64 = |path: &str| {
        let mut signed = manifest(&base, path, &binary, "9.9.9");
        let build = signed.targets.remove(release::TARGET).unwrap();
        let beside = Release {
            url: format!("{base}/launcher"),
            sha256: release::sha256_of(&launcher),
            size: launcher.len() as u64,
            ..build.clone()
        };
        signed.targets.insert(X64.to_owned(), build);
        let key = release::beside_key(X64, release::LAUNCHER);
        signed.targets.insert(key, beside);
        signed.signature = release::sign(&release::TEST_SEED, &signed);
        signed
    };
    // The x64 one here is nowhere to be found.
    let mut both = x64("/gone");
    both.targets
        .extend(manifest(&base, "/amux", &binary, "9.9.9").targets);
    both.signature = release::sign(&release::TEST_SEED, &both);
    serve(
        vec![
            (
                "/x64/stable.json".into(),
                serde_json::to_vec(&x64("/amux")).unwrap(),
            ),
            (
                "/both/stable.json".into(),
                serde_json::to_vec(&both).unwrap(),
            ),
            ("/amux".into(), binary.clone()),
            ("/launcher".into(), launcher.clone()),
        ],
        listener,
    );
    for (feed, launches) in [("x64", true), ("both", false)] {
        let home = Home::new(&format!("{base}/{feed}"));
        let outcome = installer::ensure(&home.options(), |_| {}).await.unwrap();
        assert!(matches!(outcome, Outcome::Installed { .. }), "{outcome:?}");
        let beside = home
            .installed()
            .with_file_name(os::paths::exe_name(release::LAUNCHER));
        assert_eq!(beside.exists(), launches, "{feed}");
    }
}

/// A manifest that names a launcher beside this target's build, from the
/// same release (Windows' `<target>/amux-launch`), has it installed beside
/// amux, checked as amux is: one that isn't the entry's installs nothing,
/// amux included. Only Windows' manifests name one; the installer reads it
/// by this build's target, so the case runs on every OS.
#[tokio::test(flavor = "multi_thread")]
async fn a_launcher_the_manifest_names_is_installed_beside_amux_only_once_it_checks_out() {
    let binary = std::fs::read(amux()).unwrap();
    let launcher = b"the login item's launcher".to_vec();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let with_launcher = |path: &str| {
        let mut manifest = manifest(&base, "/amux", &binary, "9.9.9");
        manifest.targets.insert(
            release::beside_key(release::TARGET, release::LAUNCHER),
            Release {
                version: "9.9.9".into(),
                url: format!("{base}{path}"),
                sha256: release::sha256_of(&launcher),
                size: launcher.len() as u64,
            },
        );
        manifest.signature = release::sign(&release::TEST_SEED, &manifest);
        manifest
    };
    serve(
        vec![
            (
                "/good/stable.json".into(),
                serde_json::to_vec(&with_launcher("/launcher")).unwrap(),
            ),
            (
                "/swapped/stable.json".into(),
                serde_json::to_vec(&with_launcher("/other")).unwrap(),
            ),
            ("/amux".into(), binary.clone()),
            ("/launcher".into(), launcher.clone()),
            ("/other".into(), b"not the launcher at all".to_vec()),
        ],
        listener,
    );
    let beside = |home: &Home| {
        home.installed()
            .with_file_name(os::paths::exe_name(release::LAUNCHER))
    };

    let home = Home::new(&format!("{base}/swapped"));
    let refused = installer::ensure(&home.options(), |_| {}).await;
    assert!(
        matches!(
            refused,
            Err(Error::Fetch(fetch::Error::Verify(
                release::VerifyError::Size { .. }
            )))
        ),
        "{refused:?}"
    );
    assert!(!home.installed().exists() && !beside(&home).exists());
    let leftovers: Vec<_> = std::fs::read_dir(home.dir.path().join(".amux/bin"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != ".install.lock")
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    drop(home);

    let home = Home::new(&format!("{base}/good"));
    let (mut received, mut total) = (0, 0);
    let outcome = installer::ensure(&home.options(), |step| {
        if let Step::Downloading {
            received: now,
            total: of,
        } = step
        {
            assert!(now <= of && now >= received);
            (received, total) = (now, of);
        }
    })
    .await
    .unwrap();
    assert_eq!(
        outcome,
        Outcome::Installed {
            version: "9.9.9".into(),
        }
    );
    let both = (binary.len() + launcher.len()) as u64;
    assert_eq!((received, total), (both, both), "one download of both");
    assert_eq!(std::fs::read(home.installed()).unwrap(), binary);
    assert_eq!(std::fs::read(beside(&home)).unwrap(), launcher);
}

/// Starting amux ends when `amux server start` does, whatever that leaves
/// running on the streams it was given: here a stand-in that fails, leaving
/// a process holding them for 15 seconds. A desktop app's first start would
/// otherwise wait on pipes that end only when that process does.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_returns_when_the_command_does_whatever_it_leaves_running() {
    // This process's own standard streams are the test runner's pipes. On
    // Windows every process started from here inherits every inheritable
    // handle, whatever streams it is given, so the stand-in's leftover
    // would hold them too: an amux `main` clears them first, and so does
    // this client.
    os::process::harden_start();
    let home = Home::new("http://127.0.0.1:9");
    let installed = home.installed();
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    provider_fakes::dispatch::install(
        &provider_fakes::binaries::path(provider_fakes::dispatch::BINARY),
        &installed,
        &provider_fakes::dispatch::Plan::Leave {
            linger_secs: 15,
            stderr: "the stand-in could not start amux\n".into(),
            code: 1,
            pids: None,
            version: None,
        },
    )
    .unwrap();
    let started = std::time::Instant::now();
    let ensured = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        installer::ensure(&home.options(), |_| {}),
    )
    .await
    .expect("ensure returns while what the start left runs on");
    println!("ensure returned in {:?}: {ensured:?}", started.elapsed());
    match ensured {
        Err(Error::Command { output, .. }) => {
            assert_eq!(output, "the stand-in could not start amux");
        }
        other => panic!("{other:?}"),
    }
}

/// The Mac app's feed: a newer app is downloaded, checked and unpacked
/// beside the running one, a current one is left alone, and an app that is
/// not the one the manifest hashed is never staged.
#[cfg(target_os = "macos")] // macOS only by nature: the Mac app's own update feed
#[tokio::test(flavor = "multi_thread")]
async fn the_mac_app_stages_a_newer_version_only_once_it_checks_out() {
    use installer::update::{self, Staged};

    let work = tempfile::tempdir().unwrap();
    let contents = work.path().join("Amux.app/Contents");
    std::fs::create_dir_all(&contents).unwrap();
    std::fs::write(contents.join("Info.plist"), "<plist/>").unwrap();
    let zip = work.path().join("Amux.zip");
    let zipped = std::process::Command::new("ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(work.path().join("Amux.app"))
        .arg(&zip)
        .status()
        .unwrap();
    assert!(zipped.success());
    let zip = std::fs::read(zip).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = |path: &str| {
        let mut signed = manifest(&base, path, &zip, "0.0.2");
        let entry = signed.targets.remove(release::TARGET).unwrap();
        signed.targets.insert(update::TARGET.to_owned(), entry);
        signed.signature = release::sign(&release::TEST_SEED, &signed);
        serde_json::to_vec(&signed).unwrap()
    };
    serve(
        vec![
            ("/good/stable.json".into(), app("/Amux.zip")),
            ("/swapped/stable.json".into(), app("/other.zip")),
            ("/Amux.zip".into(), zip.clone()),
            ("/other.zip".into(), b"PK not the app".to_vec()),
        ],
        listener,
    );
    let options = |home: &Home, current: &str| update::Options {
        config: Some(home.config.clone()),
        current: current.into(),
        dir: home.dir.path().join("Updates"),
    };

    let home = Home::new(&format!("{base}/swapped"));
    let refused = update::check(&options(&home, "0.0.1")).await;
    assert!(
        matches!(refused, Err(Error::Fetch(fetch::Error::Verify(_)))),
        "{refused:?}"
    );
    let left: Vec<_> = std::fs::read_dir(home.dir.path().join("Updates"))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "{left:?}");
    drop(home);

    let home = Home::new(&format!("{base}/good"));
    let staged = update::check(&options(&home, "0.0.1")).await.unwrap();
    let app = home.dir.path().join("Updates/0.0.2/Amux.app");
    assert_eq!(
        staged,
        Some(Staged {
            version: "0.0.2".into(),
            app: app.clone(),
        })
    );
    assert!(app.join("Contents/Info.plist").is_file());
    assert!(!home.dir.path().join("Updates/0.0.2.zip").exists());
    // Asked again, the staged app is answered as it is.
    assert_eq!(
        update::check(&options(&home, "0.0.1")).await.unwrap(),
        staged
    );
    // A version staged from another feed is replaced, not taken for this one.
    let ready = home.dir.path().join("Updates/0.0.2/ready");
    std::fs::write(&ready, "staged from a test feed").unwrap();
    assert_eq!(
        update::check(&options(&home, "0.0.1")).await.unwrap(),
        staged
    );
    assert_eq!(
        std::fs::read_to_string(&ready).unwrap(),
        release::sha256_of(&zip)
    );
    // Once it runs, what was staged goes.
    assert_eq!(update::check(&options(&home, "0.0.2")).await.unwrap(), None);
    assert!(!home.dir.path().join("Updates/0.0.2").exists());
}

/// An app that waits gives way to a newer one only once that is whole, and
/// goes when the feed no longer names anything newer.
#[cfg(target_os = "macos")] // macOS only by nature: the Mac app's own update feed
#[tokio::test(flavor = "multi_thread")]
async fn the_mac_app_that_waits_gives_way_only_to_a_whole_newer_one() {
    use installer::update::{self, Staged};

    let work = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(work.path().join("Amux.app/Contents")).unwrap();
    let zip = work.path().join("Amux.zip");
    let zipped = std::process::Command::new("ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(work.path().join("Amux.app"))
        .arg(&zip)
        .status()
        .unwrap();
    assert!(zipped.success());
    let zip = std::fs::read(zip).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let feed = |path: &str, version: &str| {
        let mut signed = manifest(&base, path, &zip, version);
        let entry = signed.targets.remove(release::TARGET).unwrap();
        signed.targets.insert(update::TARGET.to_owned(), entry);
        signed.signature = release::sign(&release::TEST_SEED, &signed);
        serde_json::to_vec(&signed).unwrap()
    };
    serve(
        vec![
            ("/first/stable.json".into(), feed("/Amux.zip", "0.0.2")),
            ("/broken/stable.json".into(), feed("/gone.zip", "0.0.3")),
            ("/second/stable.json".into(), feed("/Amux.zip", "0.0.3")),
            ("/pulled/stable.json".into(), feed("/Amux.zip", "0.0.1")),
            ("/Amux.zip".into(), zip.clone()),
        ],
        listener,
    );

    let home = Home::new(&format!("{base}/first"));
    let updates = home.dir.path().join("Updates");
    let app = |version: &str| updates.join(version).join("Amux.app");
    let waits = |version: &str| {
        Some(Staged {
            version: version.into(),
            app: app(version),
        })
    };
    // Put in place whole: a check may read it at any moment.
    let names = |feed: &str| {
        let config = std::fs::read_to_string(&home.config).unwrap();
        let (rest, _) = config.split_once("releases_url").unwrap();
        let next = home.dir.path().join("next.toml");
        let url = format!("{base}/{feed}");
        std::fs::write(&next, format!("{rest}releases_url = {url:?}\n")).unwrap();
        std::fs::rename(&next, &home.config).unwrap();
    };
    let options = update::Options {
        config: Some(home.config.clone()),
        current: "0.0.1".into(),
        dir: updates.clone(),
    };
    let (say, mut said) = tokio::sync::mpsc::unbounded_channel();
    let every = std::time::Duration::from_millis(10);
    let following = tokio::spawn(async move {
        let say = |checked| _ = say.send(checked);
        update::follow(&options, every, say).await;
    });

    assert_eq!(said.recv().await.unwrap().unwrap(), waits("0.0.2"));
    names("broken");
    said.recv().await.unwrap().unwrap_err();
    assert!(app("0.0.2").exists());
    names("second");
    let newer = loop {
        // Checks of the broken feed may still have been under way.
        if let Ok(newer) = said.recv().await.unwrap() {
            break newer;
        }
    };
    assert_eq!(newer, waits("0.0.3"));
    assert!(app("0.0.3").exists());
    assert!(!app("0.0.2").exists());
    names("pulled");
    assert_eq!(said.recv().await.unwrap().unwrap(), None);
    assert!(!app("0.0.3").exists());
    following.abort();
}

/// The stable channel naming `path` on `base` for this target, signed with
/// the key debug builds trust.
fn manifest(base: &str, path: &str, binary: &[u8], version: &str) -> Manifest {
    let mut manifest = Manifest {
        channel: "stable".into(),
        rollout: None,
        targets: BTreeMap::from([(
            release::TARGET.to_owned(),
            Release {
                version: version.into(),
                url: format!("{base}{path}"),
                sha256: release::sha256_of(binary),
                size: binary.len() as u64,
            },
        )]),
        signature: Default::default(),
    };
    manifest.signature = release::sign(&release::TEST_SEED, &manifest);
    manifest
}

/// A loopback server answering each path with its body and anything else
/// with 404, for as long as the test process lives.
fn serve(routes: Vec<(String, Vec<u8>)>, listener: TcpListener) {
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buffer[..read]),
                }
            }
            let request = String::from_utf8_lossy(&request);
            let path = request.split_whitespace().nth(1).unwrap_or_default();
            let (status, body) = match routes.iter().find(|(route, _)| route == path) {
                Some((_, body)) => ("200 OK", body.as_slice()),
                None => ("404 Not Found", &b"not found"[..]),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
        }
    });
}
