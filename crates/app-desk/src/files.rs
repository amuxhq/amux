//! What looking through files means for the window: an agent's open in
//! tabs beside its chat, a device's over the Devices part.

use std::collections::BTreeSet;

use app_core::files::{FilesNews, FilesOf};
use app_core::kit::Cx;
use app_core::{Body, Tool};

use crate::keys::Owed;
use crate::place::{Place, Rail};
use crate::tools::Shows;

/// A device's own files, looked through from the Devices part.
#[derive(Debug)]
pub(crate) struct DeviceFiles {
    pub of: FilesOf,
    /// The file open beside the folders.
    file: Option<u64>,
    /// The folders were brought up over it.
    pub over: bool,
}

impl DeviceFiles {
    pub fn tools(&self) -> BTreeSet<Tool> {
        let file = self.file.map(Tool::File);
        [Tool::Files].into_iter().chain(file).collect()
    }
}

impl Place {
    /// Looks through a device's files, over the rest of the Devices part.
    pub(crate) fn device_files(&mut self, of: FilesOf) {
        self.show(Rail::Devices);
        self.device = Some(DeviceFiles {
            of,
            file: None,
            over: false,
        });
    }

    pub(crate) fn device_over(&mut self, over: bool) {
        if let Some(device) = &mut self.device {
            device.over = over;
        }
    }

    /// The device files on screen: those of the profile in front, while the
    /// Devices part is.
    pub(crate) fn device_shown(&self) -> Option<&DeviceFiles> {
        let device = self.device.as_ref()?;
        let FilesOf::Device { profile, .. } = &device.of else {
            return None;
        };
        let front = self.front.as_ref() == Some(&profile.0);
        (front && self.main && self.rail == Rail::Devices).then_some(device)
    }

    pub(crate) fn heard_of_files(
        &mut self,
        body: &mut Body,
        of: FilesOf,
        news: FilesNews,
        cx: &mut Cx<'_>,
    ) {
        if let FilesNews::NewAgent { .. } = news {
            self.device = None;
            self.open_new_agent(body);
            self.owe(Owed::Words, cx);
            return;
        }
        if let FilesNews::Folder(path) = &news
            && let Some(files) = body.files(&of)
        {
            files.look_at(path);
        }
        let let_go = match &of {
            FilesOf::Agent(chat) => {
                let tools = self.tools_of(chat);
                match news {
                    FilesNews::Folder(_) => {
                        tools.show(Shows::Files);
                        tools.list_over = true;
                        None
                    }
                    FilesNews::File { id, aside } => tools.file(id, aside),
                    FilesNews::Closed(id) => {
                        tools.file_closed(id);
                        None
                    }
                    // Its page has a tab of its own once it is opened.
                    FilesNews::Page(_) => None,
                    // The review comes up at the change, and says so.
                    FilesNews::Change { .. }
                    | FilesNews::NewAgent { .. }
                    | FilesNews::Refer { .. } => None,
                }
            }
            FilesOf::Device { .. } => {
                let device = self.device.as_mut().filter(|device| device.of == of);
                let Some(device) = device else { return };
                match news {
                    // There is one file beside a device's folders.
                    FilesNews::File { id, .. } => {
                        device.over = false;
                        device.file.replace(id)
                    }
                    FilesNews::Folder(_) => {
                        device.over = true;
                        None
                    }
                    FilesNews::Closed(id) => {
                        device.file.take_if(|file| *file == id);
                        None
                    }
                    _ => None,
                }
            }
        };
        if let Some(file) = let_go
            && let Some(files) = body.files(&of)
        {
            files.close(file);
        }
    }
}
