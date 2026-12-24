//! What is left of a limit as a meter, and what was used as bars by the day
//! or the hour, stacked by provider.

use app_core::usage::ActivityPage;
use app_core::{ActivityBar, LimitStanding, LimitView, ProviderPart};
use gui::color::Shade;
use gui::el::{El, by_hand, column};
use gui::geom::rect;
use gui::text::{Type, span};
use gui::window::accesskit::Role;

use crate::said::Now;
use crate::usage as said;

/// How an app draws a meter.
#[derive(Clone, Copy, Debug)]
pub struct Meter {
    /// What is left of a window that is fine, nearly out, and used up.
    pub fine: Shade,
    pub nearly_out: Shade,
    pub blocked: Shade,
    /// Under them, and the mark of an even pace across them.
    pub track: Shade,
    pub mark: Shade,
    pub tall: f32,
}

/// What is left, filled from the left, with a mark where an even pace would
/// be.
#[track_caller]
pub fn meter<A>(limit: &LimitView, look: &Meter) -> El<A> {
    let tint = match limit.standing {
        LimitStanding::Fine => look.fine,
        LimitStanding::NearlyOut => look.nearly_out,
        LimitStanding::Blocked => look.blocked,
    };
    let track = match limit.standing {
        LimitStanding::Blocked => tint.alpha(89, 89),
        _ => look.track,
    };
    let left = f32::from(limit.left_percent) / 100.0;
    let even = limit
        .pace
        .map(|pace| f32::from(pace.even_left_percent) / 100.0);
    let tall = look.tall;
    let bar = |shade| column([]).round(tall / 2.0).fill(shade);
    let mut kids = vec![bar(track), bar(tint)];
    if even.is_some() {
        kids.push(column([]).round(1.0).fill(look.mark));
    }
    by_hand(kids, move |room| {
        let width = room.width;
        room.put(0, rect(0.0, 3.0, width, tall));
        if left > 0.0 {
            room.put(1, rect(0.0, 3.0, (width * left).max(tall).min(width), tall));
        }
        if let Some(even) = even {
            let x = (width * even - 1.0).clamp(0.0, (width - 2.0).max(0.0));
            room.put(2, rect(x, 0.0, 2.0, tall + 6.0));
        }
        tall + 6.0
    })
}

/// How an app draws the plot.
#[derive(Clone, Copy, Debug)]
pub struct Plot {
    /// How tall the bars' room is, the room under it for when they were, and
    /// beside it for how much.
    pub tall: f32,
    pub under: f32,
    pub axis: f32,
    /// The line at nothing, and those above it.
    pub base: Shade,
    pub line: Shade,
    pub set: Type,
    pub ink: Shade,
}

pub fn swatch_colour(part: &ProviderPart) -> Shade {
    Shade::hex(part.colour, part.colour)
}

/// The bars with their lines and labels. `shown` makes of each bar's column
/// what the app does with it: what a pointer or a finger finds there.
#[track_caller]
pub fn plot<A>(
    activity: &ActivityPage,
    now: &Now,
    look: &Plot,
    shown: impl Fn(&ActivityBar, El<A>) -> El<A>,
) -> El<A> {
    let total = |parts: &[ProviderPart]| parts.iter().map(|it| it.used.tokens).sum::<u64>();
    let tallest = activity.bars.iter().map(|bar| total(&bar.parts)).max();
    let tallest = tallest.unwrap_or(0) as f64;
    let step = said::step(tallest);
    let steps = match tallest > 0.0 {
        true => (tallest / step - 1e-9).ceil() as usize,
        false => 0,
    };
    let top = step * steps.max(1) as f64;
    let Plot {
        tall,
        under,
        axis,
        base,
        line,
        set,
        ink,
    } = *look;

    let count = activity.bars.len();
    let mut kids = Vec::new();
    // The lines across, then the bars over them, then what is written beside
    // and under.
    for at in 0..=steps {
        kids.push(column([]).fill(if at == 0 { base } else { line }));
    }
    let shares: Vec<f32> = (0..=steps)
        .map(|at| (step * at as f64 / top) as f32)
        .collect();
    for bar in &activity.bars {
        let parts: Vec<(Shade, f32)> = bar
            .parts
            .iter()
            .filter(|part| part.used.tokens > 0)
            .map(|part| (swatch_colour(part), (part.used.tokens as f64 / top) as f32))
            .collect();
        let spoken = spoken(bar, activity, now);
        let column = stack(parts, tall).name(spoken).role(Role::Image);
        kids.push(shown(bar, column));
    }
    for at in 0..=steps {
        let label = said::short(step * at as f64);
        kids.push(gui::el::words(span(label, set.even_digits(), ink)).lines(1));
    }
    let mut labelled = Vec::new();
    for (at, bar) in activity.bars.iter().enumerate() {
        if let Some(label) = said::bar_label(bar, activity.range, at, count, now) {
            labelled.push(at);
            kids.push(gui::el::words(span(label, set, ink)).lines(1));
        }
    }
    by_hand(kids, move |room| {
        let width = (room.width - axis - 8.0).max(0.0);
        let slot = width / count.max(1) as f32;
        let mut kid = 0;
        for share in &shares {
            let y = (tall - tall * share - 1.0).max(0.0);
            room.put(kid, rect(0.0, y, width, 1.0));
            kid += 1;
        }
        for bar in 0..count {
            room.put(kid, rect(slot * bar as f32, 0.0, slot, tall));
            kid += 1;
        }
        for share in &shares {
            let (wide, high) = (room.natural(kid), room.height_at(kid, axis));
            let y = tall - tall * share - high / 2.0;
            room.put(kid, rect(width + 8.0, y, wide.min(axis), high));
            kid += 1;
        }
        let mut taken = 0.0_f32;
        for bar in &labelled {
            let (wide, high) = (room.natural(kid), room.height_at(kid, room.width));
            // Under its bar, but not past either end of the plot. One that
            // would run into the one before it is left out, as large text
            // makes them.
            let x = slot * (*bar as f32 + 0.5) - wide / 2.0;
            let x = x.min(width - wide).max(0.0);
            if x >= taken {
                room.put(kid, rect(x, tall + 6.0, wide, high));
                taken = x + wide + 4.0;
            }
            kid += 1;
        }
        tall + under
    })
}

/// A bar read out: when, and how much in all and of each provider.
fn spoken(bar: &ActivityBar, activity: &ActivityPage, now: &Now) -> String {
    let tokens: u64 = bar.parts.iter().map(|it| it.used.tokens).sum();
    let title = said::bar_title(bar, activity.range, now);
    let mut spoken = format!("{title}: {} tokens", said::tokens(tokens));
    if bar.parts.len() > 1 {
        let parts = bar.parts.iter();
        let parts =
            parts.map(|it| format!("{} {}", it.provider_name, said::tokens(it.used.tokens)));
        spoken = format!("{spoken}. {}", parts.collect::<Vec<_>>().join(", "));
    }
    spoken
}

/// One bar: each provider's part on the last, the topmost with round
/// corners.
fn stack<A>(parts: Vec<(Shade, f32)>, plot: f32) -> El<A> {
    let count = parts.len();
    let kids: Vec<_> = parts
        .iter()
        .enumerate()
        .map(|(at, (shade, _))| {
            let bar = column([]).fill(*shade);
            match at + 1 == count {
                true => bar.rounds([3.0, 3.0, 0.0, 0.0]),
                false => bar,
            }
        })
        .collect();
    by_hand(kids, move |room| {
        let wide = (room.width * 0.62).clamp(3.0, 28.0);
        let x = (room.width - wide) / 2.0;
        let mut bottom = plot;
        for (at, (_, share)) in parts.iter().enumerate() {
            let apart = if at + 1 == count { 0.0 } else { 2.0 };
            let tall = (plot * share - apart).max(1.5);
            room.put(at, rect(x, bottom - tall, wide, tall));
            bottom -= tall + 2.0;
        }
        plot
    })
}
