//! The devices window: the paired devices, the ones ready to pair and the
//! ignored ones, as [`ui_view::devices`] lists them, and what there is to do
//! with the one under the highlight.

use std::collections::HashSet;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::text::{Line, Span};
use ui_state::FleetState;
use ui_view::{Device, DevicePlace, device_words};

use crate::text::{self, pad_to};
use crate::theme::Theme;

pub(crate) fn shell_target(target: &str) -> String {
    if target
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    {
        target.to_owned()
    } else {
        format!("'{}'", target.replace('\'', "'\\''"))
    }
}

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
    Ignore { host: Vec<u8>, ignored: bool },
    Unpair { host: Vec<u8> },
    Close,
}

/// The window while it is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    selected: Option<Row>,
    show_ignored: bool,
    /// Asking before the highlighted device is unpaired.
    unpairing: bool,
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
        if self.unpairing {
            match key.code {
                KeyCode::Enter => {
                    self.unpairing = false;
                    return picked.map(|device| DevicesAct::Unpair {
                        host: device.entry.host_id().to_vec(),
                    });
                }
                KeyCode::Esc => self.unpairing = false,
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
                self.selected = current;
                self.unpairing = true;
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
        if let (true, Some(device)) = (self.unpairing, picked) {
            rows.push(Line::from(Span::styled(
                format!(
                    "Unpair {}? It can no longer reach this device.",
                    name(device)
                ),
                theme.warning(),
            )));
            rows.push(crate::panel::legend(
                &[("enter", "unpair"), ("esc", "cancel")],
                theme,
            ));
            return rows;
        }
        match picked {
            Some(device) if device.place == DevicePlace::Ready => {
                rows.push(Line::from(vec![
                    Span::styled("Pair it with ", theme.faint()),
                    Span::styled(
                        format!("amux pair {}", shell_target(device.entry.name())),
                        theme.code(),
                    ),
                ]));
            }
            _ => rows.push(Line::from(vec![
                Span::styled("Pair another device with ", theme.faint()),
                Span::styled("amux pair", theme.code()),
            ])),
        }
        let act = match (&current, picked.map(|device| device.place)) {
            (Some(Row::Ignored), _) if self.show_ignored => Some(("enter", "hide")),
            (Some(Row::Ignored), _) => Some(("enter", "show")),
            (_, Some(DevicePlace::Ready)) => Some(("i", "ignore")),
            (_, Some(DevicePlace::Ignored)) => Some(("i", "restore")),
            (_, Some(DevicePlace::Paired)) => Some(("x", "unpair")),
            _ => None,
        };
        let keys: Vec<(&str, &str)> = act.into_iter().chain([("esc", "close")]).collect();
        rows.push(crate::panel::legend(&keys, theme));
        rows
    }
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
