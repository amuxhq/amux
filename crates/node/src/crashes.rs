//! Crashes: one of amux's programs stopped by the system, or by a panic,
//! kept as a report that says where it was and nothing it was working on.
//!
//! The Mac and iPhone apps hand over what MetricKit tells them of their own
//! last crash. Windows tells an app nothing of its own, so the app there
//! writes down what it can as it stops, and hands that over. `amux` writes its panics itself ([`Panicked`]), one file each
//! under the installation's `crashes/`, and the next daemon to start takes
//! them up. Either becomes `reports/crash-<unix ms>-<id>/` with two files:
//!
//! ```text
//! report.json     the header every report has: its build and its check,
//!                 `mac.crash`, `ios.crash`, `windows.crash` or `amux.crash`
//! crash.json      the crash (`Crash`)
//! ```
//!
//! A frame is an offset into a program's file, which the symbols published
//! with that release turn into a function and a line. What a crash says in
//! words can quote what somebody typed, so none of the system's is kept, and
//! of a panic only a message that is fixed text in our own source.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use wire::{DumpFile, ReportCrashResponse, SendCrashResponse};

use crate::reports::{
    self, NotSent, REPORT_JSON, REPORT_SCHEMA, Receipt, ReportError, Reports, private_file,
};
use crate::runtime::ProfileRuntime;

/// The crash itself, beside `report.json`.
pub const CRASH_JSON: &str = "crash.json";
/// How a crash report's directory is named, before its time and id.
pub const CRASH_DIR: &str = "crash-";
/// Where `amux` leaves its panics, under the installation's root.
pub const PANICS: &str = "crashes";

/// The most frames kept: a stack that recursed without end repeats itself.
const MOST_FRAMES: usize = 512;
/// The most of a diagnostic read; a real one is tens of kilobytes.
const LARGEST_DIAGNOSTIC: usize = 4 << 20;

/// Which of amux's programs stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Program {
    Mac,
    Ios,
    Windows,
    Amux,
}

impl Program {
    /// What its crashes are filed under.
    fn check(self) -> &'static str {
        match self {
            Self::Mac => "mac.crash",
            Self::Ios => "ios.crash",
            Self::Windows => "windows.crash",
            Self::Amux => "amux.crash",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crash {
    pub program: Program,
    /// The version that stopped, which the one reporting it may not be.
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    #[serde(default)]
    pub reason: Reason,
    /// The calls the thread that stopped was in, innermost first.
    pub frames: Vec<Frame>,
}

/// Why it stopped, in the system's numbers and fixed words.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reason {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exception_type: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exception_code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal: Option<i64>,
    /// Who stopped it and the code they gave, such as `SIGNAL 0x5`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub termination: Option<String>,
    /// An Objective-C exception's name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exception: Option<String>,
    /// A panic's place in the source, `file:line:column`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// A panic's message, when it is fixed text in the source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    /// The program or library the call was in.
    pub image: String,
    /// The image's own build, where the system said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    /// Where in the image's file the call was.
    pub offset: u64,
}

/// A panic as `amux` writes it while it stops.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Panicked {
    pub version: String,
    pub at_ms: i64,
    pub at: Option<String>,
    pub message: Option<String>,
    pub frames: Vec<u64>,
}

impl From<Panicked> for Crash {
    fn from(panicked: Panicked) -> Self {
        Self {
            program: Program::Amux,
            version: panicked.version,
            build: None,
            os: Some(
                [Some(std::env::consts::OS.to_owned()), os::system::version()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            device: None,
            arch: Some(std::env::consts::ARCH.to_owned()),
            reason: Reason {
                at: panicked.at,
                message: panicked.message,
                ..Reason::default()
            },
            frames: panicked
                .frames
                .into_iter()
                .take(MOST_FRAMES)
                .map(|offset| Frame {
                    image: "amux".to_owned(),
                    uuid: None,
                    offset,
                })
                .collect(),
        }
    }
}

impl Crash {
    /// What an app told of its last crash.
    fn told(program: Program, diagnostic: &[u8]) -> Result<Self, String> {
        if diagnostic.len() > LARGEST_DIAGNOSTIC {
            return Err("the diagnostic is too large".to_owned());
        }
        match program {
            Program::Windows => Self::from_windows(diagnostic),
            _ => Self::from_metrickit(program, diagnostic),
        }
    }

    /// The Windows app writes one as it is kept here, but for which program
    /// it was.
    fn from_windows(diagnostic: &[u8]) -> Result<Self, String> {
        let not = |error: serde_json::Error| format!("the diagnostic is no crash: {error}");
        let mut told: serde_json::Map<String, Value> =
            serde_json::from_slice(diagnostic).map_err(not)?;
        told.insert("program".to_owned(), json!(Program::Windows));
        let mut crash: Self = serde_json::from_value(told.into()).map_err(not)?;
        crash.frames.truncate(MOST_FRAMES);
        Ok(crash)
    }

    /// Reads one of MetricKit's crash diagnostics, as its
    /// `jsonRepresentation` writes it. Only what this names is taken, so
    /// nothing else a system version adds is ever sent: not the process id,
    /// the memory around the fault, or any message.
    pub fn from_metrickit(program: Program, diagnostic: &[u8]) -> Result<Self, String> {
        let diagnostic: Value = serde_json::from_slice(diagnostic)
            .map_err(|error| format!("the diagnostic is not JSON: {error}"))?;
        let about = &diagnostic["diagnosticMetaData"];
        let word = |key: &str| about[key].as_str().and_then(plain);
        let number = |key: &str| about[key].as_i64();
        let frames = stopped_thread(&diagnostic["callStackTree"]);
        if frames.is_empty() {
            return Err("the diagnostic has no stack".to_owned());
        }
        Ok(Self {
            program,
            version: word("appVersion").unwrap_or_default(),
            build: word("appBuildVersion"),
            os: word("osVersion"),
            device: word("deviceType"),
            arch: word("platformArchitecture"),
            reason: Reason {
                exception_type: number("exceptionType"),
                exception_code: number("exceptionCode"),
                signal: number("signal"),
                termination: about["terminationReason"].as_str().and_then(termination),
                exception: about["exceptionReason"]["exceptionName"]
                    .as_str()
                    .and_then(plain),
                at: None,
                message: None,
            },
            frames,
        })
    }
}

/// The thread that stopped, innermost call first. MetricKit nests each
/// call's caller in it.
fn stopped_thread(tree: &Value) -> Vec<Frame> {
    let stacks = tree["callStacks"].as_array().map_or(&[][..], Vec::as_slice);
    let stopped = stacks
        .iter()
        .find(|stack| stack["threadAttributed"] == true)
        .or(stacks.first());
    let mut next = stopped.and_then(|stack| stack["callStackRootFrames"].get(0));
    let mut frames = Vec::new();
    while let Some(frame) = next.filter(|_| frames.len() < MOST_FRAMES) {
        if let Some(offset) = frame["offsetIntoBinaryTextSegment"].as_u64() {
            frames.push(Frame {
                image: frame["binaryName"]
                    .as_str()
                    .and_then(|name| plain(name.rsplit('/').next().unwrap_or(name)))
                    .unwrap_or_else(|| "unknown".to_owned()),
                uuid: frame["binaryUUID"].as_str().and_then(plain),
                offset,
            });
        }
        next = frame["subFrames"].get(0);
    }
    frames
}

/// `text` when it is a short name, version or model and cannot be a
/// sentence or a path.
fn plain(text: &str) -> Option<String> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || " ._-+,()".contains(c);
    (!text.is_empty() && text.len() <= 96 && text.chars().all(allowed)).then(|| text.to_owned())
}

/// Who stopped the program and the code, out of either of the sentences the
/// system writes: `Namespace SIGNAL, Code 0x5`, or
/// `<RBSTerminateContext| domain:10 code:0x8BADF00D explanation:…>`, whose
/// explanation can say anything.
fn termination(text: &str) -> Option<String> {
    let after = |label: &str| {
        let rest = &text[text.find(label)? + label.len()..];
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(rest.len());
        (1..=32).contains(&end).then(|| &rest[..end])
    };
    let who = after("Namespace ").or_else(|| after("domain:"))?;
    let code = after("Code ").or_else(|| after("code:"))?;
    Some(format!("{who} {code}"))
}

impl Program {
    /// The app of a caller's, where it is one that is told of its crashes.
    pub fn of(surface: analytics::Client) -> Result<Self, ReportError> {
        match surface {
            analytics::Client::Mac => Ok(Self::Mac),
            analytics::Client::Ios => Ok(Self::Ios),
            analytics::Client::Windows => Ok(Self::Windows),
            _ => Err(ReportError::Invalid(
                "only the Mac, iPhone and Windows apps report a crash".to_owned(),
            )),
        }
    }
}

/// Takes what an app was told of its own crash and keeps it as a
/// report. The app asks its person, and [`send`] sends it on a yes, unless
/// it goes by itself or has nowhere to go.
pub fn report(
    host: &impl Reports,
    program: Program,
    diagnostic: &[u8],
) -> Result<(Crash, ReportCrashResponse), ReportError> {
    let crash = Crash::told(program, diagnostic).map_err(ReportError::Invalid)?;
    let dir = keep(host, &crash, host.now_ms())?;
    let answer = ReportCrashResponse {
        report_path: dir.to_string_lossy().into_owned(),
        ask: !host.sends_by_itself() && host.can_send(),
    };
    Ok((crash, answer))
}

/// Keeps a crash as a report, and says where.
fn keep(host: &impl Reports, crash: &Crash, created_at_ms: i64) -> Result<PathBuf, ReportError> {
    let build = match &crash.build {
        Some(build) => format!("{} ({build})", crash.version),
        None => crash.version.clone(),
    };
    let header = json!({
        "schema_version": REPORT_SCHEMA,
        "kind": "crash",
        "check": crash.program.check(),
        "build": build,
        "created_at_ms": created_at_ms,
        "parts": { "crash": "present" },
    });
    let dir = reports::new_dir(host, CRASH_DIR)?;
    let pretty = |value: &Value| serde_json::to_vec_pretty(value).expect("JSON writes");
    private_file(&dir.join(REPORT_JSON), &pretty(&header))?;
    private_file(
        &dir.join(CRASH_JSON),
        &pretty(&serde_json::to_value(crash).expect("a crash is JSON")),
    )?;
    if let Err(error) = crate::install::prune_reports(host.reports()) {
        tracing::warn!(%error, "pruning the reports");
    }
    Ok(dir)
}

/// Sends a crash [`report`] kept, its person having said yes.
pub async fn send(host: &impl Reports, named: &str) -> Result<SendCrashResponse, ReportError> {
    let dir = reports::kept(host, named)
        .filter(|dir| named_crash(dir))
        .ok_or_else(|| ReportError::Invalid(format!("{named} is not a crash kept here")))?;
    Ok(match upload(host, &dir).await {
        Ok(receipt) => SendCrashResponse {
            id: receipt.id,
            received_at_ms: receipt.received_at_ms,
            not_sent: String::new(),
        },
        Err(why) => SendCrashResponse {
            not_sent: why.to_string(),
            ..SendCrashResponse::default()
        },
    })
}

async fn upload(host: &impl Reports, dir: &Path) -> Result<Receipt, NotSent> {
    let read = |name: &str| {
        std::fs::read(dir.join(name)).map_err(|error| NotSent::Unreadable(error.to_string()))
    };
    let crash = DumpFile {
        name: CRASH_JSON.to_owned(),
        contents: read(CRASH_JSON)?,
    };
    host.upload(read(REPORT_JSON)?, vec![crash], None).await
}

impl ProfileRuntime {
    /// Counts an app's own crash and takes it as [`report`] does, sending it
    /// off the caller when the installation sends reports by itself.
    pub(crate) fn report_crash(
        self: &Arc<Self>,
        surface: analytics::Client,
        diagnostic: &[u8],
    ) -> Result<ReportCrashResponse, ReportError> {
        let (crash, answer) = report(&**self, Program::of(surface)?, diagnostic)?;
        self.analytics().record(analytics::Event::AppCrashed {
            client: surface,
            version: semver::Version::parse(&crash.version).ok(),
        });
        self.send_by_itself(Path::new(&answer.report_path));
        Ok(answer)
    }

    fn send_by_itself(self: &Arc<Self>, dir: &Path) {
        if !self.sends_by_itself() {
            return;
        }
        let (me, dir) = (self.clone(), dir.to_owned());
        tokio::spawn(async move {
            match upload(&*me, &dir).await {
                Ok(receipt) => {
                    tracing::info!(report = %dir.display(), id = %receipt.id, "sent the crash");
                }
                Err(error) => {
                    tracing::warn!(report = %dir.display(), %error, "the crash was not sent");
                }
            }
        });
    }

    /// Takes up the panics `amux` left under `root` since a daemon last
    /// started, the one that ended the last daemon among them. Nobody is
    /// asked about these: they are sent when the installation sends reports
    /// by itself, and otherwise only kept.
    pub(crate) fn take_panics(self: &Arc<Self>, root: &Path) {
        let Ok(entries) = std::fs::read_dir(root.join(PANICS)) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let panicked = std::fs::read(&path)
                .map_err(|error| error.to_string())
                .and_then(|bytes| {
                    serde_json::from_slice::<Panicked>(&bytes).map_err(|error| error.to_string())
                });
            let kept = panicked.and_then(|panicked| {
                let at_ms = panicked.at_ms;
                keep(&**self, &panicked.into(), at_ms).map_err(|error| error.to_string())
            });
            match kept {
                Ok(dir) => {
                    tracing::warn!(report = %dir.display(), "amux panicked before");
                    self.send_by_itself(&dir);
                }
                Err(error) => tracing::warn!(panic = %path.display(), %error, "not kept"),
            }
            if let Err(error) = std::fs::remove_file(&path) {
                tracing::warn!(panic = %path.display(), %error, "not removed");
            }
        }
    }
}

fn named_crash(dir: &Path) -> bool {
    dir.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with(CRASH_DIR))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL: &[u8] = include_bytes!("../testdata/metrickit-crash.json");

    #[test]
    fn a_real_diagnostic_becomes_where_it_stopped_and_why() {
        let crash = Crash::from_metrickit(Program::Mac, REAL).unwrap();
        assert_eq!(crash.version, "0.10.14");
        assert_eq!(crash.build.as_deref(), Some("7"));
        assert_eq!(crash.os.as_deref(), Some("macOS 27.2.1 (26B131)"));
        assert_eq!(crash.device.as_deref(), Some("Mac14,6"));
        assert_eq!(crash.reason.signal, Some(5));
        assert_eq!(crash.reason.termination.as_deref(), Some("SIGNAL 0x5"));
        assert!(crash.frames.len() > 3, "{:?}", crash.frames);
        assert!(crash.frames.iter().any(|frame| frame.image == "Probe"));
        assert!(crash.frames.iter().all(|frame| frame.uuid.is_some()));
    }

    /// As the Windows app writes one (crates/desk-app/src/windows.rs).
    #[test]
    fn what_the_windows_app_wrote_as_it_stopped_becomes_a_crash() {
        let told = json!({
            "version": "0.10.14",
            "os": "10.0.26300.1",
            "arch": "aarch64",
            "reason": { "exception_code": 0xC000_0005_u32 },
            "frames": [
                { "image": "d3d11.dll", "offset": 4096 },
                { "image": "desk-app.exe", "offset": 8192 },
            ],
        });
        let told = serde_json::to_vec(&told).unwrap();
        let crash = Crash::told(Program::Windows, &told).unwrap();
        assert_eq!(crash.program.check(), "windows.crash");
        assert_eq!(crash.reason.exception_code, Some(0xC000_0005));
        assert_eq!(crash.frames[1].image, "desk-app.exe");
        assert!(Crash::told(Program::Windows, b"[]").is_err());
    }

    /// Whatever a system version adds, and whatever its sentences quote,
    /// stays behind.
    #[test]
    fn no_words_of_the_systems_are_kept() {
        let mut diagnostic: Value = serde_json::from_slice(REAL).unwrap();
        let about = &mut diagnostic["diagnosticMetaData"];
        about["exceptionReason"] = json!({
            "exceptionName": "NSRangeException",
            "composedMessage": "SECRET beyond bounds",
        });
        about["virtualMemoryRegionInfo"] = json!("SECRET region");
        about["terminationReason"] = json!(
            "<RBSTerminateContext| domain:10 code:0x8BADF00D explanation:SECRET took too long>"
        );
        about["deviceType"] = json!("/Users/SECRET/thing");
        let crash = Crash::from_metrickit(
            Program::Ios,
            serde_json::to_vec(&diagnostic).unwrap().as_slice(),
        )
        .unwrap();
        assert_eq!(crash.reason.exception.as_deref(), Some("NSRangeException"));
        assert_eq!(crash.reason.termination.as_deref(), Some("10 0x8BADF00D"));
        assert_eq!(crash.device, None);
        let written = serde_json::to_string(&crash).unwrap();
        assert!(!written.contains("SECRET"), "{written}");
        assert!(!written.contains("9087"), "the process id: {written}");
    }
}
