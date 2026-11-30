//! What a chat benchmark measured, in the one form every client's
//! benchmark writes: samples per case and metric over its runs, their
//! medians, the JSON in `target/bench/<client>.json` and the table printed
//! beside it.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// One metric of one case, over every run.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Row {
    pub case: String,
    pub client: String,
    pub metric: String,
    /// The median of `samples`.
    pub value: f64,
    pub unit: String,
    pub samples: Vec<f64>,
    pub git_sha: String,
    pub date: String,
}

/// A benchmark's file: where and when it ran, and its rows.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub client: String,
    pub git_sha: String,
    pub date: String,
    pub machine: String,
    pub runs: usize,
    /// What a reader needs to know about the run that the rows do not say:
    /// a case left out, and why.
    pub notes: Vec<String>,
    pub results: Vec<Row>,
    /// The wire's curve of bytes to open against a chat's size, medians of
    /// the runs at each size.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<Point>,
}

/// One point of the curve the wire benchmark draws: a chat's size against
/// the bytes it takes to open it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Point {
    pub turns: usize,
    pub items: usize,
    pub chat_bytes: usize,
    /// Bytes a client of the chat's own host receives opening it.
    pub this_node: f64,
    /// Bytes the link to the chat's host carries for a copy opening it.
    pub copy_link: f64,
    /// Bytes a client of the copy receives opening it.
    pub copy_client: f64,
}

/// The samples taken so far, in the order the cases first reported them.
pub struct Recorder {
    client: String,
    order: Vec<(String, String)>,
    samples: BTreeMap<(String, String), (String, Vec<f64>)>,
    notes: Vec<String>,
    points: Vec<Point>,
}

impl Recorder {
    pub fn new(client: &str) -> Recorder {
        Recorder {
            client: client.to_owned(),
            order: Vec::new(),
            samples: BTreeMap::new(),
            notes: Vec::new(),
            points: Vec::new(),
        }
    }

    /// Adds one run's value of `metric` in `case`.
    pub fn add(&mut self, case: &str, metric: &str, value: f64, unit: &str) {
        let key = (case.to_owned(), metric.to_owned());
        if !self.samples.contains_key(&key) {
            self.order.push(key.clone());
        }
        self.samples
            .entry(key)
            .or_insert_with(|| (unit.to_owned(), Vec::new()))
            .1
            .push(value);
    }

    pub fn point(&mut self, point: Point) {
        self.points.push(point);
    }

    pub fn note(&mut self, note: impl Into<String>) {
        let note = note.into();
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }

    /// The report of `runs` runs on `machine` (its hardware model).
    pub fn report(&self, runs: usize, machine: &str) -> Report {
        let git_sha = git_sha();
        let date = jiff::Timestamp::now().to_string();
        let results = self
            .order
            .iter()
            .map(|key| {
                let (unit, samples) = &self.samples[key];
                Row {
                    case: key.0.clone(),
                    client: self.client.clone(),
                    metric: key.1.clone(),
                    value: median(samples),
                    unit: unit.clone(),
                    samples: samples.clone(),
                    git_sha: git_sha.clone(),
                    date: date.clone(),
                }
            })
            .collect();
        Report {
            client: self.client.clone(),
            git_sha,
            date,
            machine: machine.to_owned(),
            runs,
            notes: self.notes.clone(),
            results,
            curve: self.curve(),
        }
    }
}

impl Recorder {
    /// Each size's point, the median of its runs.
    fn curve(&self) -> Vec<Point> {
        let mut sizes: Vec<usize> = self.points.iter().map(|point| point.turns).collect();
        sizes.sort_unstable();
        sizes.dedup();
        sizes
            .into_iter()
            .map(|turns| {
                let at: Vec<&Point> = self.points.iter().filter(|p| p.turns == turns).collect();
                let of = |field: fn(&Point) -> f64| {
                    median(&at.iter().map(|point| field(point)).collect::<Vec<_>>())
                };
                Point {
                    turns,
                    items: at[0].items,
                    chat_bytes: at[0].chat_bytes,
                    this_node: of(|point| point.this_node),
                    copy_link: of(|point| point.copy_link),
                    copy_client: of(|point| point.copy_client),
                }
            })
            .collect()
    }
}

impl Report {
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text + "\n")
    }

    /// The rows as a table a person reads: the median, then the spread of
    /// the runs.
    pub fn table(&self) -> String {
        let mut lines = vec![format!(
            "{} benchmarks at {} on {}, {} run(s), medians",
            self.client,
            &self.git_sha[..self.git_sha.len().min(10)],
            self.machine,
            self.runs
        )];
        let rows: Vec<[String; 5]> = self
            .results
            .iter()
            .map(|row| {
                let (low, high) = spread(&row.samples);
                [
                    row.case.clone(),
                    row.metric.clone(),
                    number(row.value),
                    row.unit.clone(),
                    if row.samples.len() > 1 {
                        format!("{} – {}", number(low), number(high))
                    } else {
                        String::new()
                    },
                ]
            })
            .collect();
        let header = ["case", "metric", "median", "unit", "runs"].map(str::to_owned);
        let mut widths = header.clone().map(|cell| cell.chars().count());
        for row in &rows {
            for (at, cell) in row.iter().enumerate() {
                widths[at] = widths[at].max(cell.chars().count());
            }
        }
        let line = |cells: &[String; 5]| {
            let mut out = String::from("|");
            for (at, cell) in cells.iter().enumerate() {
                let pad = widths[at] - cell.chars().count();
                if at == 2 {
                    out.push_str(&format!(" {}{cell} |", " ".repeat(pad)));
                } else {
                    out.push_str(&format!(" {cell}{} |", " ".repeat(pad)));
                }
            }
            out
        };
        lines.push(line(&header));
        lines.push(format!(
            "|{}|",
            widths
                .iter()
                .map(|width| "-".repeat(width + 2))
                .collect::<Vec<_>>()
                .join("|")
        ));
        for row in &rows {
            lines.push(line(row));
        }
        if !self.curve.is_empty() {
            lines.push(String::new());
            lines.push(
                "bytes to open against the chat's size: turns, items, chat KB | this node KB | copy: link KB, client KB"
                    .to_owned(),
            );
            for point in &self.curve {
                lines.push(format!(
                    "  {:>3} turns {:>6} items {:>7} KB | {:>8.1} | {:>8.1} {:>8.1}",
                    point.turns,
                    point.items,
                    point.chat_bytes / 1_000,
                    point.this_node / 1_000.0,
                    point.copy_link / 1_000.0,
                    point.copy_client / 1_000.0
                ));
            }
        }
        for note in &self.notes {
            lines.push(format!("note: {note}"));
        }
        lines.join("\n")
    }
}

pub fn median(samples: &[f64]) -> f64 {
    if samples.is_empty() {
        return f64::NAN;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

fn spread(samples: &[f64]) -> (f64, f64) {
    let low = samples.iter().copied().fold(f64::INFINITY, f64::min);
    let high = samples.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (low, high)
}

fn number(value: f64) -> String {
    if value.is_nan() {
        "–".to_owned()
    } else if value.abs() >= 100.0 || value.fract() == 0.0 {
        format!("{value:.0}")
    } else if value.abs() >= 10.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    }
}

fn git_sha() -> String {
    std::env::var("AMUX_GIT_SHA")
        .ok()
        .filter(|sha| !sha.is_empty())
        .or_else(|| {
            std::process::Command::new("git")
                .args(["rev-parse", "HEAD"])
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        })
        .unwrap_or_else(|| "unknown".to_owned())
}
