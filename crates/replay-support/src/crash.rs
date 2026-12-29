//! `crash`: reads a crash report, turning where one of amux's programs
//! stopped into functions and lines with the symbols its release published.
//!
//! The symbols come from the GitHub release of the crash's own version, and
//! a Mac or iPhone build's are checked against the build the crash names:
//! another build's would answer with lines that look right and are not.
//! `lldb`, which Xcode installs, reads all three formats.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::fetch::Bucket;

/// The crash, beside `report.json`.
pub const CRASH_JSON: &str = "crash.json";

#[derive(Debug, Deserialize)]
pub struct Crash {
    pub program: String,
    pub version: String,
    pub build: Option<String>,
    pub os: Option<String>,
    pub device: Option<String>,
    pub arch: Option<String>,
    #[serde(default)]
    pub reason: BTreeMap<String, serde_json::Value>,
    pub frames: Vec<Frame>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Frame {
    pub image: String,
    pub uuid: Option<String>,
    pub offset: u64,
}

/// Where a release keeps a program's symbols, and how to read them.
#[derive(Debug, PartialEq, Eq)]
pub struct Symbols {
    /// The releases that could hold them, likeliest first.
    pub tags: Vec<String>,
    /// The files to download from it.
    pub files: Vec<String>,
    /// The program's name in the crash's frames.
    pub image: &'static str,
    /// Where the program's file says it is loaded, which a frame's offset
    /// is from.
    pub base: u64,
}

/// Reads the report `named`, a folder here or a report in the bucket,
/// keeping it and the symbols under `keep`. Returns what to print.
pub fn crash(
    named: &str,
    keep: &Path,
    bucket: impl FnOnce() -> Result<Bucket, String>,
) -> Result<String, String> {
    let dir = if Path::new(named).is_dir() {
        PathBuf::from(named)
    } else {
        bucket()?.fetch(named, &made(&keep.join("reports"))?)?
    };
    let path = dir.join(CRASH_JSON);
    let bytes = std::fs::read(&path).map_err(|_| {
        format!("{named} has no {CRASH_JSON}: `just repro` reads every other report")
    })?;
    let crash: Crash =
        serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    let calls = calls(&crash);
    let lines = match resolve(&crash, &calls, &made(&keep.join("symbols"))?) {
        Ok(lines) => lines,
        // The frames and the reason still say something on their own.
        Err(why) => {
            eprintln!("crash: no symbols: {why}");
            BTreeMap::new()
        }
    };
    Ok(drawn(&crash, &calls, &lines))
}

/// The crash's calls, innermost first, each once and at the call itself.
///
/// The system repeats a frame for every function inlined at it, which the
/// symbols say better. It gives a caller by where it will return to, one
/// past the call, where the line can already be the next one; `amux` writes
/// its own frames at the call.
pub fn calls(crash: &Crash) -> Vec<Frame> {
    let mut frames = crash.frames.clone();
    frames.dedup();
    if crash.program != "amux" {
        for frame in frames.iter_mut().skip(1) {
            frame.offset = frame.offset.saturating_sub(1);
        }
    }
    frames
}

/// Where the symbols of the program that crashed are, or why there are none.
pub fn symbols(crash: &Crash) -> Result<Symbols, String> {
    let version = &crash.version;
    // A stable release that was a nightly has the nightly's programs, and
    // leaves their symbols on the nightly's release.
    let tags = vec![format!("nightly-v{version}"), format!("v{version}")];
    let named = |files: &[&str], image, base| Symbols {
        tags: tags.clone(),
        files: files.iter().map(|file| (*file).to_owned()).collect(),
        image,
        base,
    };
    const MACH_O: u64 = 0x1_0000_0000;
    const PE: u64 = 0x1_4000_0000;
    let os = crash.os.as_deref().unwrap_or_default();
    match crash.program.as_str() {
        "mac" => Ok(named(
            &[&format!("Amux-{version}.dSYM.zip")],
            "Amux",
            MACH_O,
        )),
        "ios" => {
            let build = crash.build.as_deref().ok_or("the crash names no build")?;
            Ok(Symbols {
                tags: vec![format!("ios-v{version}-b{build}")],
                ..named(&["Amux-ios.dSYM.zip"], "Amux", MACH_O)
            })
        }
        "amux" if os.starts_with("macos") => {
            Ok(named(&["amux-macos-arm64.dSYM.zip"], "amux", MACH_O))
        }
        "amux" if os.starts_with("linux") => {
            let file = match crash.arch.as_deref() {
                Some("aarch64") => "amux-linux-arm64.debug",
                _ => "amux-linux-x86_64.debug",
            };
            Ok(named(&[file], "amux", 0))
        }
        "amux" if os.starts_with("windows") => Ok(named(
            &["amux-windows-x86_64.exe", "amux-windows-x86_64.pdb"],
            "amux",
            PE,
        )),
        _ => Err(format!("{} on {os:?} publishes none", crash.program)),
    }
}

/// What each of the program's own calls is, by its offset.
fn resolve(
    crash: &Crash,
    calls: &[Frame],
    keep: &Path,
) -> Result<BTreeMap<u64, Vec<String>>, String> {
    let symbols = symbols(crash)?;
    let own: Vec<&Frame> = calls
        .iter()
        .filter(|frame| frame.image == symbols.image)
        .collect();
    let Some(first) = own.first() else {
        return Err(format!("no call is in {} itself", symbols.image));
    };
    let files = download(&symbols, keep)?;
    if let Some(uuid) = &first.uuid {
        let has = run(Command::new("dwarfdump").arg("--uuid").arg(&files[0]))?;
        if !has
            .to_ascii_uppercase()
            .contains(&uuid.to_ascii_uppercase())
        {
            return Err(format!(
                "the published symbols are of another build: the crash is of {uuid}, and they are {}",
                has.trim()
            ));
        }
    }
    let mut lldb = Command::new("xcrun");
    lldb.args(["lldb", "--no-lldbinit", "--batch"]);
    let mut say = |command: String| {
        lldb.args(["-o", &command]);
    };
    say(format!(
        "target create --no-dependents \"{}\"",
        files[0].display()
    ));
    if let Some(pdb) = files.get(1) {
        say(format!("target symbols add \"{}\"", pdb.display()));
    }
    for frame in &own {
        say(format!(
            "image lookup -a {:#x}",
            symbols.base + frame.offset
        ));
    }
    let said = run(&mut lldb)?;
    Ok(summaries(&said)
        .into_iter()
        .filter_map(|(address, lines)| Some((address.checked_sub(symbols.base)?, lines)))
        .collect())
}

/// The symbol files of the first release that has them, downloaded once.
fn download(symbols: &Symbols, keep: &Path) -> Result<Vec<PathBuf>, String> {
    let mut why = String::new();
    for tag in &symbols.tags {
        let dir = keep.join(tag);
        if symbols.files.iter().all(|file| dir.join(file).is_file()) {
            return unpacked(symbols, &dir);
        }
        let mut gh = Command::new("gh");
        gh.args(["release", "download", tag, "--clobber", "--dir"])
            .arg(made(&dir)?)
            // Whose releases: this repository's.
            .current_dir(source_tree::crate_dir!());
        for file in &symbols.files {
            gh.args(["--pattern", file]);
        }
        match run(&mut gh) {
            Ok(_) => return unpacked(symbols, &dir),
            Err(error) => why = error,
        }
    }
    Err(format!(
        "{} in no release {}: {why}",
        symbols.files.join(" and "),
        symbols.tags.join(" or ")
    ))
}

/// The files themselves, a dSYM's out of its archive.
fn unpacked(symbols: &Symbols, dir: &Path) -> Result<Vec<PathBuf>, String> {
    symbols
        .files
        .iter()
        .map(|file| {
            let path = dir.join(file);
            let Some(name) = file.strip_suffix(".zip") else {
                return Ok(path);
            };
            let into = dir.join(name);
            run(Command::new("unzip")
                .args(["-oq"])
                .arg(&path)
                .arg("-d")
                .arg(&into))?;
            program(&into, symbols.image)
                .ok_or_else(|| format!("{} holds no {}", path.display(), symbols.image))
        })
        .collect()
}

/// The file under `dir` with `image`'s symbols: the one a dSYM names for
/// it, and not an extension's beside it.
fn program(dir: &Path, image: &str) -> Option<PathBuf> {
    let mut found = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found = found.or_else(|| program(&path, image));
        } else if dir.ends_with("Resources/DWARF")
            && path.file_name().is_some_and(|name| {
                let name = name.to_string_lossy();
                name == image || (image == "amux" && name.starts_with("amux"))
            })
        {
            return Some(path);
        }
    }
    found
}

/// What lldb said of each address: the function there, and above it any
/// it was inlined into, each with its file and line.
pub fn summaries(said: &str) -> BTreeMap<u64, Vec<String>> {
    let mut found: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    let mut at = None;
    for line in said.lines() {
        if let Some(asked) = line.strip_prefix("(lldb) ") {
            at = asked
                .strip_prefix("image lookup -a 0x")
                .and_then(|address| u64::from_str_radix(address.trim(), 16).ok());
            continue;
        }
        let Some(at) = at else { continue };
        let line = line.trim_start();
        let line = line.strip_prefix("Summary: ").unwrap_or(line);
        // `image`function + 88 at file.swift:12:3`; the address line has no
        // backtick.
        if let Some((_, function)) = line.split_once('`') {
            found.entry(at).or_default().push(short(function));
        }
    }
    found
}

/// lldb's words for one function, without the function it was inlined into
/// (the next line says that) and with a long generic name cut short.
fn short(function: &str) -> String {
    const LONGEST: usize = 120;
    let function = function
        .split_once(" [inlined] ")
        .map_or(function, |(_, inlined)| inlined);
    let (name, place) = match function.rsplit_once(" at ") {
        Some((name, place)) => (name, format!(" at {place}")),
        None => (function, String::new()),
    };
    if name.chars().count() <= LONGEST {
        return format!("{name}{place}");
    }
    let name: String = name.chars().take(LONGEST).collect();
    format!("{name}…{place}")
}

/// The crash as it is printed.
pub fn drawn(crash: &Crash, calls: &[Frame], lines: &BTreeMap<u64, Vec<String>>) -> String {
    let build = crash.build.as_deref().map(|build| format!(" ({build})"));
    let about: Vec<&str> = [&crash.os, &crash.device, &crash.arch]
        .into_iter()
        .filter_map(Option::as_deref)
        .collect();
    let mut out = format!(
        "{} {}{}, {}\n",
        crash.program,
        crash.version,
        build.unwrap_or_default(),
        about.join(", ")
    );
    for (what, value) in &crash.reason {
        let value = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned);
        out.push_str(&format!("{}: {value}\n", what.replace('_', " ")));
    }
    out.push('\n');
    let own = symbols(crash).map(|symbols| symbols.image).unwrap_or("");
    for (n, frame) in calls.iter().enumerate() {
        match lines.get(&frame.offset).filter(|_| frame.image == own) {
            Some(functions) => {
                for (inlined, function) in functions.iter().enumerate() {
                    let number = if inlined == 0 {
                        n.to_string()
                    } else {
                        String::new()
                    };
                    out.push_str(&format!("{number:>3}  {function}\n"));
                }
            }
            None => out.push_str(&format!("{n:>3}  {} + {:#x}\n", frame.image, frame.offset)),
        }
    }
    out
}

fn made(dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    Ok(dir.to_owned())
}

fn run(command: &mut Command) -> Result<String, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let done = command
        .output()
        .map_err(|error| format!("{program} does not run: {error}"))?;
    if done.status.success() {
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    } else {
        Err(format!(
            "{program}: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        ))
    }
}
