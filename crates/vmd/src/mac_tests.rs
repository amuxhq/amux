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
    // It outlives being told to leave, as a stuck one would.
    fs::write(
        &amux,
        "#!/bin/sh\ntrap '' TERM HUP\necho $$ > \"$3/pid\"\nwhile :; do sleep 0.05; done\n",
    )
    .unwrap();
    set_mode(&amux, 0o755).unwrap();
    let mac = Arc::new(mac(&amux));
    let shared = Shared {
        machines: dir.clone(),
        host: mac.clone(),
        fingerprint: String::new(),
    };
    let made = json!({
        "number": 0, "copy": null, "at_ms": 0, "links_to": null,
        "asked": { "cpus": 1, "memory_mib": 1024 },
        "size": { "cpus": 1, "memory_mib": 1024 },
    });
    fs::create_dir(dir.join("one")).unwrap();
    fs::write(dir.join("one/made.json"), made.to_string()).unwrap();
    let (machine, _) = Machine::open(&shared, "one").unwrap();
    assert!(!mac.is_alive(&machine));
    mac.spawn(&machine, First::Empty).unwrap();
    assert!(mac.is_alive(&machine));
    // Another service finds it so, too.
    let (again, _) = Machine::open(&shared, "one").unwrap();
    assert!(again.is_alive());
    mac.end(&again).unwrap();
    assert!(!mac.is_alive(&machine));
    clear(&dir).unwrap();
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
