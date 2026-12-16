//! Reports leaving the machine: the usage event a broken check records, a
//! person's report written around a dump, and the one upload that sends
//! either to the profile's account service, or to amux.sh for a profile that
//! never had one.
//!
//! A report goes to `POST <account service>/api/reports` as
//! `multipart/form-data`, one section per file, each section named after
//! the file it carries:
//!
//! ```text
//! report.json     what the report is: an automatic one's check and reason,
//!                 or a person's note and marks, and each part declared
//!                 present or absent
//! frame.*         the frozen screen: frame.png from the phone, frame.txt
//!                 and frame.json from the terminal; none for an automatic
//!                 report
//! dump.pb.zst     the dump, packed as one wire.DumpPart and compressed
//! ```
//!
//! A person's report is written to `reports/report-<unix ms>-<id>/` with its
//! files and the dump under `dump/`, so what was sent stays readable here. A
//! crash is a report of two files ([`crate::crashes`]).

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use analytics::{CheckCore, Token as _};
use prost::Message;
use serde_json::{Value, json};
use uuid::Uuid;
use wire::{DumpFile, DumpRequest, SubmitReportRequest, SubmitReportResponse};

use crate::handle::Host;
use crate::runtime::ProfileRuntime;

/// The report header's schema this build writes. A header amux.sh's reader
/// of this version could not take raises it, and amux.sh goes on accepting
/// every version a released build sends: builds in the field keep sending
/// theirs.
pub const REPORT_SCHEMA: u32 = 1;
/// What a report's header is called, and its packed dump.
pub const REPORT_JSON: &str = "report.json";
pub const DUMP_ARCHIVE: &str = "dump.pb.zst";
/// Where a person's report keeps its dump.
pub const REPORT_DUMP: &str = "dump";
/// How a person's report directory is named, before its time and id.
const REPORT_DIR: &str = "report-";
/// The files a client may hand in beside `report.json`: its frozen frame.
pub const CLIENT_FILES: &[&str] = &["frame.png", "frame.txt", "frame.json"];
/// How hard the dump is compressed: redacted JSON and protobuf shrink by
/// thirty times at this level, and it costs a fraction of a second.
const ZSTD_LEVEL: i32 = 3;
/// One upload's limit: a bundle of a few megabytes on a slow uplink.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);
/// Tries after the first, each after a longer wait, for an answer worth
/// trying again.
const RETRIES: u32 = 2;
const BACKOFF: Duration = Duration::from_secs(5);

/// How an installation's reports leave it.
#[derive(Clone, Default)]
pub struct Reporting {
    /// Whether the reports amux makes by itself are sent, asked before each
    /// one so turning it off stops a running daemon at once.
    automatic: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// The account service that takes the reports of a profile bound to
    /// none. None in a development build and in tests, so neither ever
    /// sends to the real one.
    unbound: Option<String>,
}

impl Reporting {
    /// Nothing is sent but what a person sends from a profile bound to an
    /// account service: tests and test networks.
    pub fn off() -> Self {
        Self::default()
    }

    pub fn new(automatic: Arc<dyn Fn() -> bool + Send + Sync>, unbound: Option<String>) -> Self {
        Self {
            automatic: Some(automatic),
            unbound,
        }
    }

    pub(crate) fn automatic(&self) -> bool {
        self.automatic.as_ref().is_some_and(|on| on())
    }
}

/// A host that keeps reports, and what sends them on.
pub trait Reports: Host {
    /// Where they are kept, one directory each.
    fn reports(&self) -> &Path;

    /// Whether the reports amux makes by itself are sent.
    fn sends_by_itself(&self) -> bool;

    /// Whether a report has anywhere to go: not from a development build
    /// with no account.
    fn can_send(&self) -> bool;

    /// Sends one report: its header, its frame files and its dump packed
    /// and compressed, as whoever the profile is signed in as. Without
    /// anybody the account service files it under nobody.
    fn upload(
        &self,
        header: Vec<u8>,
        carried: Vec<DumpFile>,
        dump: Option<&Path>,
    ) -> impl Future<Output = Result<Receipt, NotSent>>;
}

/// Why a report was not sent.
#[derive(Debug, thiserror::Error)]
pub enum NotSent {
    /// Nobody signed in, on a build that does not send to amux.sh.
    #[error("a development build sends a report only to the account its profile is signed in to")]
    Nowhere,
    #[error("{0}")]
    Refused(String),
    #[error("the account service could not be reached: {0}")]
    Unreachable(String),
    #[error("the report could not be read: {0}")]
    Unreadable(String),
}

/// What the account service said it kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub id: String,
    pub received_at_ms: i64,
}

/// Why a person's report could not be written.
#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    #[error("{0}")]
    Invalid(String),
    #[error("writing the report: {0}")]
    Write(#[from] std::io::Error),
}

impl ReportError {
    pub fn to_wire(&self) -> wire::Error {
        let code = match self {
            Self::Invalid(_) => wire::ErrorCode::InvalidArgument,
            Self::Write(_) => wire::ErrorCode::Internal,
        };
        wire::Error {
            code: code as i32,
            message: self.to_string(),
            details: Vec::new(),
        }
    }
}

impl ProfileRuntime {
    /// Records `check_failed` on this profile.
    pub(crate) fn check_failed(&self, core: CheckCore, check: &str, held_back: u64) {
        self.analytics().check_failed(core, check, held_back);
    }

    /// Sends an automatic dump a check asked for, off the caller, when the
    /// installation sends them. A failure is logged; the bundle stays.
    pub(crate) fn send_automatic(self: &Arc<Self>, bundle: &Path, request: &DumpRequest) {
        if !self.reporting.automatic() {
            return;
        }
        let header = json!({
            "schema_version": REPORT_SCHEMA,
            "kind": "automatic",
            "build": crate::version(),
            "created_at_ms": self.clock_now(),
            "core": core_of_check(&request.check).as_str(),
            "check": request.check,
            "reason": redaction::redact_for_this_machine(&request.reason),
            "parts": {
                "frame": absent("an automatic report has no screen"),
                "trace": absent("an automatic report has no screen"),
                "dump": "present",
            },
        });
        let bundle = bundle.to_owned();
        let me = self.clone();
        tokio::spawn(async move {
            let header = serde_json::to_vec_pretty(&header).expect("JSON writes");
            match me.upload(header, Vec::new(), Some(&bundle)).await {
                Ok(receipt) => {
                    tracing::info!(bundle = %bundle.display(), id = %receipt.id, "sent the dump")
                }
                Err(error) => {
                    tracing::warn!(bundle = %bundle.display(), %error, "the dump was not sent")
                }
            }
        });
    }

    /// The account service a report of this profile's goes to.
    fn takes_reports(&self) -> Option<String> {
        self.edge()
            .and_then(|edge| edge.account_service())
            .or_else(|| self.reporting.unbound.clone())
    }
}

impl Reports for ProfileRuntime {
    fn reports(&self) -> &Path {
        &self.reports
    }

    fn sends_by_itself(&self) -> bool {
        self.reporting.automatic()
    }

    fn can_send(&self) -> bool {
        self.takes_reports().is_some()
    }

    /// Asked of the account service over the network, with the profile's
    /// account bearer while it is signed in.
    async fn upload(
        &self,
        header: Vec<u8>,
        carried: Vec<DumpFile>,
        dump: Option<&Path>,
    ) -> Result<Receipt, NotSent> {
        let edge = self.edge();
        let service = self.takes_reports().ok_or(NotSent::Nowhere)?;
        let archive = match dump {
            Some(dump) => {
                let dump = dump.to_owned();
                Some(
                    tokio::task::spawn_blocking(move || archive(&dump))
                        .await
                        .map_err(|error| NotSent::Unreadable(error.to_string()))?
                        .map_err(|error| NotSent::Unreadable(error.to_string()))?,
                )
            }
            None => None,
        };
        let mut sections = vec![(REPORT_JSON.to_owned(), header)];
        sections.extend(carried.into_iter().map(|file| (file.name, file.contents)));
        if let Some(archive) = archive {
            sections.push((DUMP_ARCHIVE.to_owned(), archive));
        }
        let (content_type, body) = multipart(&sections);
        let url = format!("{}/api/reports", service.trim_end_matches('/'));
        let client = tls::https()
            .timeout(UPLOAD_TIMEOUT)
            .build()
            .map_err(|error| NotSent::Unreachable(error.to_string()))?;
        let mut wait = BACKOFF;
        let mut tries = 0;
        loop {
            let mut request = client
                .post(&url)
                .header(reqwest::header::CONTENT_TYPE, &content_type)
                .body(body.clone());
            // Asked each time: a sign-in or a sign-out may come during the
            // backoff.
            if let Some(token) = edge.as_ref().and_then(|edge| edge.session_token()) {
                request = request.bearer_auth(token);
            }
            let answer = request.send().await;
            let again = match answer {
                Ok(response) if response.status().is_success() => {
                    let text = response.text().await.unwrap_or_default();
                    return Ok(receipt(&text));
                }
                Ok(response) => {
                    let status = response.status();
                    let text = response.text().await.unwrap_or_default();
                    // Not a 429: the service counts reports by the hour, so
                    // a try a few seconds later is refused too.
                    let retry =
                        status.is_server_error() || status == reqwest::StatusCode::REQUEST_TIMEOUT;
                    let why = NotSent::Refused(refusal(status, &text));
                    if !retry {
                        return Err(why);
                    }
                    why
                }
                Err(error) => NotSent::Unreachable(error.to_string()),
            };
            if tries == RETRIES {
                return Err(again);
            }
            tries += 1;
            tokio::time::sleep(wait).await;
            wait *= 2;
        }
    }
}

/// Writes a person's report around the dump taken when their screen
/// froze, and sends it. Called again with the report's own directory, it
/// rewrites the client's files and sends it again: a retry.
pub async fn submit(
    host: &impl Reports,
    request: SubmitReportRequest,
) -> Result<SubmitReportResponse, ReportError> {
    let SubmitReportRequest { dump_path, files } = request;
    let mut header = None;
    let mut carried = Vec::new();
    for file in files {
        if file.name == REPORT_JSON {
            header = Some(file.contents);
        } else if CLIENT_FILES.contains(&file.name.as_str()) {
            carried.push(file);
        } else {
            return Err(ReportError::Invalid(format!(
                "a report carries no file named {:?}",
                file.name
            )));
        }
    }
    let header = header.ok_or_else(|| ReportError::Invalid("no report.json".to_owned()))?;
    let mut header: Value = serde_json::from_slice(&header)
        .map_err(|error| ReportError::Invalid(format!("report.json: {error}")))?;
    if !header.is_object() {
        return Err(ReportError::Invalid(
            "report.json is not an object".to_owned(),
        ));
    }
    // Placed only once the request reads: from here the dump has moved,
    // and every answer names where to send it again from.
    let (dir, dump) = place(host, &dump_path)?;
    let report_path = dir.to_string_lossy().into_owned();
    // The dump is this host's to declare: the client only asked for it.
    header["schema_version"] = json!(REPORT_SCHEMA);
    header["kind"] = json!("report");
    // The client may know why there is none (its dump call failed).
    let declared = header["parts"]["dump"].get("absent").is_some();
    match &dump {
        Some(_) => header["parts"]["dump"] = json!("present"),
        None if declared => {}
        None => header["parts"]["dump"] = absent("the dump could not be taken"),
    }
    let header = serde_json::to_vec_pretty(&header).expect("JSON writes");
    let written = std::iter::once((REPORT_JSON, header.as_slice()))
        .chain(
            carried
                .iter()
                .map(|file| (file.name.as_str(), file.contents.as_slice())),
        )
        .try_for_each(|(name, contents)| private_file(&dir.join(name), contents));
    if let Err(error) = written {
        return Ok(SubmitReportResponse {
            report_path,
            not_sent: ReportError::from(error).to_string(),
            ..SubmitReportResponse::default()
        });
    }
    Ok(match host.upload(header, carried, dump.as_deref()).await {
        Ok(receipt) => SubmitReportResponse {
            report_path,
            id: receipt.id,
            received_at_ms: receipt.received_at_ms,
            not_sent: String::new(),
        },
        Err(why) => SubmitReportResponse {
            report_path,
            not_sent: why.to_string(),
            ..SubmitReportResponse::default()
        },
    })
}

/// The report's directory and its dump: a new `report-…` directory
/// with the dump moved under it, or the report directory named again
/// for a retry. Either must be under this installation's reports.
fn place(host: &impl Reports, named: &str) -> Result<(PathBuf, Option<PathBuf>), ReportError> {
    if !named.is_empty() {
        let Some(path) = kept(host, named) else {
            return Err(ReportError::Invalid(format!(
                "{named} is not a bundle in this installation's reports"
            )));
        };
        // A report directory, even one whose files a full disk kept
        // from being written.
        let is_report = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(REPORT_DIR));
        if is_report {
            let dump = path.join(REPORT_DUMP);
            return Ok((path, dump.is_dir().then_some(dump)));
        }
        let dir = new_dir(host, REPORT_DIR)?;
        let dump = dir.join(REPORT_DUMP);
        os::fs::rename_patiently(&path, &dump)?;
        return Ok((dir, Some(dump)));
    }
    Ok((new_dir(host, REPORT_DIR)?, None))
}

/// The directory a caller names under this installation's reports, as
/// the installation names it, whatever links the caller's spelling went
/// through.
pub(crate) fn kept(host: &impl Reports, named: &str) -> Option<PathBuf> {
    let reports = host.reports().canonicalize().ok()?;
    let path = Path::new(named).canonicalize().ok()?;
    let name = path.file_name()?;
    (path.parent() == Some(reports.as_path())).then(|| host.reports().join(name))
}

/// A new report's directory. Reports hold prompts, code and paths:
/// only this user reads them.
pub(crate) fn new_dir(host: &impl Reports, named: &str) -> std::io::Result<PathBuf> {
    let id = host.new_id().simple().to_string();
    let reports = host.reports();
    let dir = reports.join(format!("{named}{}-{}", host.now_ms(), &id[..8]));
    os::fs::create_private_dir(reports)?;
    os::fs::create_private_dir(&dir)?;
    Ok(dir)
}

/// Which core a check belongs to, by the core its id names first.
pub(crate) fn core_of_check(check: &str) -> CheckCore {
    match check.split('.').next() {
        Some("agent") => CheckCore::Agent,
        Some("transcript") => CheckCore::Transcript,
        Some("relay") => CheckCore::Relay,
        Some("path") => CheckCore::Path,
        _ => CheckCore::Daemon,
    }
}

/// Writes `bytes` readable by this user only, replacing what a retry left.
pub(crate) fn private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    os::fs::create_private(path, os::fs::Create::Truncate)?.write_all(bytes)
}

fn absent(reason: &str) -> Value {
    json!({ "absent": { "reason": reason } })
}

/// A bundle directory as one compressed `wire.DumpPart`.
pub fn archive(bundle: &Path) -> std::io::Result<Vec<u8>> {
    let packed = crate::dump::pack(bundle)?.encode_to_vec();
    zstd::bulk::compress(&packed, ZSTD_LEVEL)
}

/// The body of a `multipart/form-data` request, one section per file, each
/// named after the file it carries, and its content type.
fn multipart(sections: &[(String, Vec<u8>)]) -> (String, Vec<u8>) {
    let boundary = format!("amux.{}", Uuid::new_v4().simple());
    let mut body = Vec::new();
    for (name, bytes) in sections {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{name}\"\r\n")
                .as_bytes(),
        );
        body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", content_type(name)).as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("txt") => "text/plain; charset=utf-8",
        Some("jsonl") => "application/x-ndjson",
        _ => "application/octet-stream",
    }
}

/// The receipt in the account service's answer; one it did not spell is
/// still a report it kept.
fn receipt(text: &str) -> Receipt {
    let value: Value = serde_json::from_str(text).unwrap_or_default();
    let received_at_ms = value["received_at"]
        .as_str()
        .and_then(|at| at.parse::<jiff::Timestamp>().ok())
        .map_or(0, jiff::Timestamp::as_millisecond);
    Receipt {
        id: value["id"].as_str().unwrap_or_default().to_owned(),
        received_at_ms,
    }
}

/// A refusal in the service's own words where it gave any.
fn refusal(status: reqwest::StatusCode, text: &str) -> String {
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return "amux.sh has had too many reports; try again in an hour".to_owned();
    }
    let value: Value = serde_json::from_str(text).unwrap_or_default();
    let said = ["reason", "error_description", "error"]
        .iter()
        .find_map(|key| value[*key].as_str().map(str::to_owned));
    // The service's own words where it gave any: they are what a person
    // is shown.
    said.unwrap_or_else(|| status.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_unpacks_to_the_bundle_it_packed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("agents/a")).unwrap();
        std::fs::write(dir.path().join("manifest.json"), b"{}").unwrap();
        std::fs::write(dir.path().join("agents/a/row.pb"), b"row").unwrap();
        let archive = archive(dir.path()).unwrap();
        let packed = zstd::stream::decode_all(archive.as_slice()).unwrap();
        let part = wire::DumpPart::decode(packed.as_slice()).unwrap();
        let names: Vec<_> = part.files.iter().map(|file| file.name.as_str()).collect();
        assert_eq!(names, ["agents/a/row.pb", "manifest.json"]);
    }

    #[test]
    fn a_body_has_one_section_per_file_named_after_it() {
        let (content_type, body) = multipart(&[
            ("report.json".into(), b"{}".to_vec()),
            ("dump.pb.zst".into(), vec![1, 2]),
        ]);
        let boundary = content_type.split("boundary=").nth(1).unwrap();
        let text = String::from_utf8_lossy(&body);
        assert_eq!(text.matches(&format!("--{boundary}\r\n")).count(), 2);
        assert!(text.contains("name=\"report.json\"; filename=\"report.json\""));
        assert!(text.contains("Content-Type: application/octet-stream"));
        assert!(text.ends_with(&format!("--{boundary}--\r\n")));
    }

    #[test]
    fn a_receipt_reads_the_services_id_and_time() {
        let receipt = receipt(r#"{"id":"r1","received_at":"2026-10-27T10:00:00Z"}"#);
        assert_eq!(receipt.id, "r1");
        assert_eq!(receipt.received_at_ms, 1_793_095_200_000);
    }
}
