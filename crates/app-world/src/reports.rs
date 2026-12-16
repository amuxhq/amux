//! The reports a device keeps, and the account service that takes them.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use node::handle::Host as _;
use node::reports::{NotSent, REPORT_JSON, Receipt, Reports};
use wire::DumpFile;

use crate::here::Here;

/// What the account service does with a report. It stands in for the real
/// one, which is asked over the network.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Service {
    #[default]
    Takes,
    /// Says no, in these words.
    Refuses(String),
    /// Cannot be reached.
    Away,
    /// There is none: a build that sends to nobody.
    Nowhere,
}

/// A report the account service took.
#[derive(Clone, Debug, PartialEq)]
pub struct SentReport {
    /// The profile's device it came from.
    pub from: Vec<u8>,
    /// Its files but the records, by name.
    pub files: BTreeMap<String, Vec<u8>>,
    /// Whether the device's records came with it.
    pub records: bool,
}

impl SentReport {
    /// What it says of itself.
    pub fn header(&self) -> String {
        let header = self.files[REPORT_JSON].clone();
        String::from_utf8(header).expect("a report's header is text")
    }
}

impl Here {
    /// Writes what a device's records come to here: why they were asked
    /// for, and how many chats an app sent its own records of.
    pub(crate) fn dump(&self, request: &wire::DumpRequest) -> wire::DumpResponse {
        let id = self.new_id().simple().to_string();
        let name = format!("dump-{}-{}", self.now_ms(), &id[..8]);
        let folder = self.reports().join(name);
        fs::create_dir_all(&folder).expect("a folder for the records");
        let chats = request.sessions.len();
        let about = format!("{}\n{chats} chats\n", request.reason);
        fs::write(folder.join("about.txt"), about).expect("the records are written");
        wire::DumpResponse {
            report_path: folder.to_string_lossy().into_owned(),
        }
    }
}

impl Reports for Here {
    fn reports(&self) -> &Path {
        &self.shell.reports
    }

    fn sends_by_itself(&self) -> bool {
        self.shell.settings.current().auto_reports
    }

    fn can_send(&self) -> bool {
        self.look(|inside| inside.service != Service::Nowhere)
    }

    async fn upload(
        &self,
        header: Vec<u8>,
        carried: Vec<DumpFile>,
        dump: Option<&Path>,
    ) -> Result<Receipt, NotSent> {
        let carried = carried.into_iter().map(|file| (file.name, file.contents));
        let report = SentReport {
            from: self.shell.id.0.to_vec(),
            files: carried.chain([(REPORT_JSON.to_owned(), header)]).collect(),
            records: dump.is_some(),
        };
        self.look(|inside| match &inside.service {
            Service::Takes => {
                inside.sent_reports.push(report);
                Ok(Receipt {
                    id: format!("report-{}", inside.sent_reports.len()),
                    received_at_ms: inside.now(),
                })
            }
            Service::Refuses(why) => Err(NotSent::Refused(why.clone())),
            Service::Away => Err(NotSent::Unreachable("no route".to_owned())),
            Service::Nowhere => Err(NotSent::Nowhere),
        })
    }
}
