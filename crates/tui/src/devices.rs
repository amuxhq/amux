//! The devices window: the paired devices, the ones ready to pair and the
//! ignored ones, as [`ui_view::devices`] lists them, and what there is to do
//! with the one under the highlight.

use std::collections::HashSet;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::text::{Line, Span};
use ui_state::FleetState;
use ui_view::{Device, DeviceLine, DevicePlace, Others, device_words};

use crate::pair::Offer;
use crate::text::{self, pad_to};
use crate::theme::Theme;

/// What the highlight is on.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    Device(Vec<u8>),
    /// "2 ignored", which shows and hides them.
    Ignored,
}

/// What the person did in the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DevicesAct {
    Ignore {
        host: Vec<u8>,
        ignored: bool,
    },
    Unpair {
        host: Vec<u8>,
        /// The others forget it too, and who they are, as it is said.
        will: Option<String>,
    },
    /// Ask this device to pair.
    Pair {
        host: Vec<u8>,
        name: String,
    },
    /// Show a code for a device that is not on the list.
    AddAnother,
    Close,
}

/// The window while it is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    selected: Option<Row>,
    show_ignored: bool,
    /// Asking before the highlighted device is unpaired, and whether the
    /// others are to forget it too.
    unpairing: Option<Offer>,
}

impl Devices {
    /// The highlight: where it was, else the first device there is
    /// something to do with, else the first.
    fn current(&self, devices: &[Device]) -> Option<Row> {
        let rows = self.rows(devices);
        self.selected
            .clone()
            .filter(|row| rows.contains(row))
            .or_else(|| {
                devices
                    .iter()
                    .find(|device| device.place == DevicePlace::Ready)
                    .map(|device| Row::Device(device.entry.host_id().to_vec()))
            })
            .or_else(|| rows.into_iter().next())
    }

    fn rows(&self, devices: &[Device]) -> Vec<Row> {
        let device = |device: &Device| Row::Device(device.entry.host_id().to_vec());
        let mut rows: Vec<Row> = devices
            .iter()
            .filter(|device| matches!(device.place, DevicePlace::Paired | DevicePlace::Ready))
            .map(device)
            .collect();
        let mut ignored = devices
            .iter()
            .filter(|device| device.place == DevicePlace::Ignored)
            .peekable();
        if ignored.peek().is_some() {
            rows.push(Row::Ignored);
            if self.show_ignored {
                rows.extend(ignored.map(device));
            }
        }
        rows
    }

    pub fn key(
        &mut self,
        fleet: &FleetState,
        local_host: &[u8],
        key: KeyEvent,
    ) -> Option<DevicesAct> {
        let devices = ui_view::devices(fleet, local_host, &HashSet::new());
        let current = self.current(&devices);
        let picked = match &current {
            Some(Row::Device(host)) => devices
                .iter()
                .find(|device| device.entry.host_id() == host.as_slice()),
            _ => None,
        };
        if let Some(offer) = &mut self.unpairing {
            match key.code {
                KeyCode::Enter => {
                    let will = offer.will();
                    self.unpairing = None;
                    return picked.map(|device| DevicesAct::Unpair {
                        host: device.entry.host_id().to_vec(),
                        will,
                    });
                }
                KeyCode::Char(' ') => offer.toggle(),
                KeyCode::Esc => self.unpairing = None,
                _ => {}
            }
            return None;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('h') => {
                return Some(DevicesAct::Close);
            }
            KeyCode::Up | KeyCode::Char('k') => self.step(&devices, current, -1),
            KeyCode::Down | KeyCode::Char('j') => self.step(&devices, current, 1),
            KeyCode::Enter if current == Some(Row::Ignored) => {
                self.selected = current;
                self.show_ignored = !self.show_ignored;
            }
            KeyCode::Enter if picked.is_some_and(can_pair) => {
                let device = picked?;
                self.selected = current.clone();
                return Some(DevicesAct::Pair {
                    host: device.entry.host_id().to_vec(),
                    name: name(device),
                });
            }
            KeyCode::Char('a') => return Some(DevicesAct::AddAnother),
            KeyCode::Char('i') => {
                let device = picked?;
                let ignored = match device.place {
                    DevicePlace::Ready => true,
                    DevicePlace::Ignored => false,
                    DevicePlace::ThisDevice | DevicePlace::Paired => return None,
                };
                return Some(DevicesAct::Ignore {
                    host: device.entry.host_id().to_vec(),
                    ignored,
                });
            }
            KeyCode::Char('x') if picked?.place == DevicePlace::Paired => {
                let others = ui_view::unpair_others(&devices, picked?.entry);
                self.selected = current;
                self.unpairing = Some(Offer::new(Others::Unpair, others));
            }
            _ => {}
        }
        None
    }

    fn step(&mut self, devices: &[Device], current: Option<Row>, by: isize) {
        let rows = self.rows(devices);
        let Some(last) = rows.len().checked_sub(1) else {
            return;
        };
        let at = current
            .and_then(|current| rows.iter().position(|row| *row == current))
            .unwrap_or(0);
        self.selected = Some(rows[at.saturating_add_signed(by).min(last)].clone());
    }

    /// The window's lines.
    pub fn draw(&self, fleet: &FleetState, local_host: &[u8], theme: Theme) -> Vec<Line<'static>> {
        let devices = ui_view::devices(fleet, local_host, &HashSet::new());
        let current = self.current(&devices);
        let column = devices
            .iter()
            .map(|device| text::str_width(&name(device)))
            .max()
            .unwrap_or(0)
            + 5;
        let row = |device: &Device| {
            let here = current == Some(Row::Device(device.entry.host_id().to_vec()));
            let mut line = Line::default();
            line.spans.push(Span::styled(
                if here { "› " } else { "  " },
                theme.attention(),
            ));
            let ink = if device.place == DevicePlace::Ignored {
                theme.faint()
            } else {
                theme.text()
            };
            line.spans.push(Span::styled(name(device), ink));
            if device.entry.fresh {
                line.spans.push(Span::styled(" •", theme.attention()));
            }
            pad_to(&mut line, column);
            line.spans
                .push(Span::styled(device_words(device), theme.muted()));
            line
        };
        let placed =
            |place: DevicePlace| devices.iter().filter(move |device| device.place == place);

        let mut rows = vec![Line::default()];
        rows.extend(placed(DevicePlace::ThisDevice).map(row));
        rows.extend(placed(DevicePlace::Paired).map(row));
        if placed(DevicePlace::Ready).next().is_some() {
            rows.push(Line::default());
            rows.push(Line::from(Span::styled("Ready to pair", theme.muted())));
            rows.extend(placed(DevicePlace::Ready).map(row));
        }
        let ignored = placed(DevicePlace::Ignored).count();
        if ignored > 0 {
            rows.push(Line::default());
            let mark = if current == Some(Row::Ignored) {
                "› "
            } else {
                "  "
            };
            rows.push(Line::from(vec![
                Span::styled(mark, theme.attention()),
                Span::styled(format!("{ignored} ignored"), theme.muted()),
            ]));
            if self.show_ignored {
                rows.extend(placed(DevicePlace::Ignored).map(row));
            }
        }
        rows.push(Line::default());

        let picked = match &current {
            Some(Row::Device(host)) => devices
                .iter()
                .find(|device| device.entry.host_id() == host.as_slice()),
            _ => None,
        };
        if let (Some(offer), Some(device)) = (&self.unpairing, picked) {
            rows.push(Line::from(Span::styled(
                format!(
                    "Unpair {}? It can no longer reach this device.",
                    name(device)
                ),
                theme.warning(),
            )));
            let mut keys = vec![("enter", "unpair"), ("esc", "cancel")];
            if !offer.is_empty() {
                rows.extend(offer.rows(56, theme));
                keys.insert(1, ("space", "toggle"));
            }
            rows.push(crate::panel::legend(&keys, theme));
            return rows;
        }
        let mut keys: Vec<(&str, &str)> = Vec::new();
        match (&current, picked) {
            (Some(Row::Ignored), _) if self.show_ignored => keys.push(("enter", "hide")),
            (Some(Row::Ignored), _) => keys.push(("enter", "show")),
            (_, Some(device)) => {
                if can_pair(device) {
                    keys.push(("enter", "pair"));
                }
                match device.place {
                    DevicePlace::Ready => keys.push(("i", "ignore")),
                    DevicePlace::Ignored => keys.push(("i", "restore")),
                    DevicePlace::Paired if can_pair(device) => keys.push(("x", "remove")),
                    DevicePlace::Paired => keys.push(("x", "unpair")),
                    DevicePlace::ThisDevice => {}
                }
            }
            _ => {}
        }
        keys.extend([("a", "add another"), ("esc", "close")]);
        rows.push(crate::panel::legend(&keys, theme));
        rows
    }
}

/// A device nobody paired yet, or one that unpaired this one: pressing
/// Enter asks it.
fn can_pair(device: &Device) -> bool {
    device.place == DevicePlace::Ready || device.line == DeviceLine::Unpaired
}

fn name(device: &Device) -> String {
    match device.entry.name() {
        "" => "unnamed device".to_owned(),
        name => name.to_owned(),
    }
}

/// How many devices the person has not looked at yet.
pub fn fresh(fleet: &FleetState) -> usize {
    fleet.hosts().filter(|entry| entry.fresh).count()
}
