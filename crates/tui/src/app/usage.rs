//! The Usage screen over home: what it asks of the devices while it is
//! open, and redeeming a reset.

use std::time::{Duration, Instant};

use crossterm::event::{KeyEvent, MouseEvent};
use tokio::task::AbortHandle;
use ui_view::{ActivityRange, ActivityView, ResetRedeemed};

use super::{App, AppEvent, now_ms};
use crate::usage_screen::{UsageEffect, UsageScreen};

/// How often what is left is read again with nothing else happening: a
/// window resets with the clock alone.
const READ_EVERY: Duration = Duration::from_secs(30);

/// An answer to what the open screen asked.
pub enum UsageEvent {
    Activity(ActivityView),
    Redeemed(Result<ResetRedeemed, String>),
}

/// The open screen and the question its activity is waiting on.
pub(super) struct UsagePage {
    pub(super) screen: UsageScreen,
    asking: Option<AbortHandle>,
}

impl Drop for UsagePage {
    fn drop(&mut self) {
        if let Some(asking) = self.asking.take() {
            asking.abort();
        }
    }
}

impl App {
    /// The Usage screen over home. Every device reads its limits again, and
    /// says what was used.
    pub(super) fn open_usage(&mut self) {
        if self.chat.is_some() {
            self.close_chat();
        }
        let local_host = self.config.local_host.clone();
        let screen = UsageScreen::new(self.fleet.usage(&local_host));
        let range = screen.range();
        self.usage = Some(UsagePage {
            screen,
            asking: None,
        });
        let fleet = self.fleet.clone();
        tokio::spawn(async move { fleet.refresh_limits(&local_host).await });
        self.ask_activity(range);
    }

    fn ask_activity(&mut self, range: ActivityRange) {
        let fleet = self.fleet.clone();
        let local_host = self.config.local_host.clone();
        let events = self.events.clone();
        let Some(page) = &mut self.usage else {
            return;
        };
        if let Some(asking) = page.asking.take() {
            asking.abort();
        }
        let asking = tokio::spawn(async move {
            let zone = jiff::tz::TimeZone::system();
            let activity = fleet.activity(&local_host, range, &zone).await;
            let _ = events.send(AppEvent::Usage(UsageEvent::Activity(activity)));
        });
        page.asking = Some(asking.abort_handle());
    }

    pub(super) fn usage_event(&mut self, event: UsageEvent) {
        let Some(page) = &mut self.usage else {
            return;
        };
        match event {
            UsageEvent::Activity(activity) => page.screen.answered(activity),
            UsageEvent::Redeemed(outcome) => page.screen.redeemed(outcome),
        }
    }

    /// The accounts as they stand for the next frame of the open screen, or
    /// of home. Activity that has moved on is asked for again.
    pub(super) fn read_usage(&mut self) {
        let usage = self.fleet.usage(&self.config.local_host);
        let Some(page) = &mut self.usage else {
            self.home.usage = usage;
            return;
        };
        if page.screen.read(usage) {
            let range = page.screen.range();
            self.ask_activity(range);
        }
    }

    /// When what is left is next read, while something shows it.
    pub(super) fn usage_next_tick(&self) -> Option<Instant> {
        let shown = self.usage.is_some() || (self.chat.is_none() && !self.desk_open());
        shown.then(|| Instant::now() + READ_EVERY)
    }

    pub(super) fn usage_key(&mut self, key: KeyEvent) {
        let fleet = self.fleet.state();
        let Some(page) = &mut self.usage else {
            return;
        };
        let effects = page.screen.key(key, &fleet);
        drop(fleet);
        self.usage_effects(effects);
    }

    pub(super) fn usage_mouse(&mut self, mouse: MouseEvent) {
        let fleet = self.fleet.state();
        let Some(page) = &mut self.usage else {
            return;
        };
        let effects = page.screen.mouse(mouse, &fleet);
        drop(fleet);
        self.usage_effects(effects);
    }

    fn usage_effects(&mut self, effects: Vec<UsageEffect>) {
        for effect in effects {
            match effect {
                UsageEffect::Close => self.usage = None,
                UsageEffect::Ask(range) => self.ask_activity(range),
                UsageEffect::OpenAgent(agent) => {
                    self.usage = None;
                    self.open(agent);
                }
                UsageEffect::Redeem { account, credit } => {
                    let fleet = self.fleet.clone();
                    let local_host = self.config.local_host.clone();
                    self.spawn(async move {
                        let outcome = fleet
                            .redeem_reset(&local_host, &account.0, &credit)
                            .await
                            .map_err(|error| error.to_string());
                        Some(AppEvent::Usage(UsageEvent::Redeemed(outcome)))
                    });
                }
            }
        }
    }

    pub(super) fn draw_usage(
        &mut self,
        paint: &mut ratatui::Frame<'_>,
        area: ratatui::layout::Rect,
        footer: Option<ratatui::text::Line<'static>>,
    ) {
        let theme = self.config.theme;
        let fleet = self.fleet.state();
        if let Some(page) = &mut self.usage {
            page.screen
                .draw(paint, area, &fleet, footer, now_ms(), theme);
        }
    }
}
