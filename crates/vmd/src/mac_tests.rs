use super::*;
use crate::machine::Shared;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vmd-mac-{name}-{}", std::process::id()));
    clear(&dir).unwrap();
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn mac(amux: &Path) -> Mac {
    Mac {
        parts: Parts {
            amux: amux.to_owned(),
            version: Version::new(0, 0, 0),
            inside: Inside::File(PathBuf::new()),
            image: String::new(),
        },
        kept: PathBuf::new(),
        is_over: Arc::default(),
        twice: Mutex::default(),
    }
}

/// A process is alive for as long as it holds the lock it was started with,
/// whoever started it, and ending it waits until it is gone.
#[test]
fn a_machines_process_is_known_by_its_lock() {
    let dir = folder("lock");
    let amux = dir.join("amux");
    // It outlives being told to leave, as a stuck one would, but not its
    // folder: a test that fails leaves nothing running.
    fs::write(
        &amux,
        "#!/bin/sh\ntrap '' TERM HUP\necho $$ > \"$3/pid\"\nwhile [ -e \"$3\" ]; do sleep 0.05; done\n",
    )
    .unwrap();
    set_mode(&amux, 0o755).unwrap();
    let mac = Arc::new(mac(&amux));
    let machines = dir.join("store/machines");
    let shared = Shared {
        machines: machines.clone(),
        host: mac.clone(),
        fingerprint: String::new(),
    };
    let made = json!({
        "number": 0, "copy": null, "at_ms": 0, "links_to": null,
        "asked": { "cpus": 1, "memory_mib": 1024 },
        "size": { "cpus": 1, "memory_mib": 1024 },
    });
    fs::create_dir_all(machines.join("one")).unwrap();
    fs::write(machines.join("one/made.json"), made.to_string()).unwrap();
    let (machine, _) = Machine::open(&shared, "one").unwrap();
    assert!(!mac.is_alive(&machine));
    mac.spawn(&machine, First::Empty).unwrap();
    assert!(mac.is_alive(&machine));
    // Another service finds it so, too.
    let (again, _) = Machine::open(&shared, "one").unwrap();
    assert!(again.is_alive());
    mac.end(&again).unwrap();
    assert!(!mac.is_alive(&machine));

    // An amux that stops for good leaves none, and all their files.
    mac.spawn(&machine, First::Empty).unwrap();
    fs::create_dir(machines.join("asleep")).unwrap();
    end_all(&dir).unwrap();
    assert!(!mac.is_alive(&machine) && machine.file("made.json").exists());
    clear(&dir).unwrap();
}

/// What says that they are on can't be read, and not that it isn't there.
#[tokio::test]
async fn sandboxes_that_cannot_be_told_to_be_on_are_not_deleted() {
    let root = folder("unread");
    let machine = root.join("store/machines/one");
    fs::create_dir_all(&machine).unwrap();
    let config = json!({
        "memory_mib": 1024, "disk_bytes": 1, "network": NETWORK, "image": "",
        "owner": 0, "account": "ada", "by_administrator": false, "channel": "",
    });
    fs::write(root.join("config.json"), config.to_string()).unwrap();
    let state = root.join(vm_core::STATE);
    // A link that leads to itself.
    let state = state.to_str().unwrap();
    command("ln", &["-s", state, state]).unwrap();
    held(&root, &mac(Path::new("")).parts).await.unwrap_err();
    assert!(machine.exists());
    clear(&root).unwrap();
}

/// An image that was made anew in the same folder is another one, and one
/// that is here is not copied again.
#[test]
fn an_image_is_taken_in_once() {
    let dir = folder("image");
    let (from, images) = (dir.join("from"), dir.join("images"));
    fs::create_dir_all(&from).unwrap();
    for name in ["disk", "kernel"] {
        fs::write(from.join(name), name).unwrap();
    }
    let first = take_in(&images, &from).unwrap();
    assert_eq!(fs::read(first.join("kernel")).unwrap(), b"kernel");
    fs::write(first.join("disk"), "kept").unwrap();
    assert_eq!(take_in(&images, &from).unwrap(), first);
    assert_eq!(fs::read(first.join("disk")).unwrap(), b"kept");
    fs::write(from.join("disk"), "a newer one").unwrap();
    let second = take_in(&images, &from).unwrap();
    assert_ne!(second, first);
    fs::remove_file(from.join("kernel")).unwrap();
    assert!(take_in(&images, &from).is_err());
    clear(&dir).unwrap();
}

/// Why there is no disk of amux and the agents is told from how the engine
/// ended and what it said.
#[cfg(target_os = "macos")] // macOS only by nature: it packs with the Mac's tar
#[test]
fn a_tools_disk_that_wasnt_made_says_how_it_ended() {
    let dir = folder("tools");
    let (image, from) = (dir.join("image"), dir.join("from"));
    fs::create_dir(&image).unwrap();
    fs::create_dir(&from).unwrap();
    for name in ["disk", "kernel"] {
        fs::write(image.join(name), name).unwrap();
    }
    let amux = dir.join("amux");
    fs::write(&amux, "#!/bin/sh\necho no such drive >&2\nexit 3\n").unwrap();
    set_mode(&amux, 0o755).unwrap();
    let made = mac(&amux).make_tools(&image, &from, &dir.join("a.disk"), 1);
    let said = made.unwrap_err().to_string();
    assert!(
        said.contains("exit status: 3") && said.contains("no such drive"),
        "{said}"
    );
    clear(&dir).unwrap();
}
