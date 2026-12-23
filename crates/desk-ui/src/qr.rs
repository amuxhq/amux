//! A code for a phone's camera.

use gui::brush::Brush;
use gui::color::Shade;
use gui::el::{Came, El, Filling, Kept, slot};
use gui::geom::{Rect, rect};
use gui::layout::Shop;
use gui::window::{Input, Time};
use qrcode::{Color, EcLevel, QrCode};

use crate::Do;

/// Black whatever the window's colours are, so a camera reads it. The edges
/// of its squares are on whole pixels, which keeps them sharp.
#[track_caller]
pub fn qr(link: &str, side: f32) -> El<Do> {
    slot(("qr", link), Code(link.to_owned())).size(side, side)
}

struct Code(String);

/// The runs of dark squares across each row, in squares, and how many rows
/// there are.
struct Runs(Vec<[usize; 3]>, usize);

impl Filling<Do> for Code {
    type Kept = Runs;

    fn make(&self) -> Runs {
        // One that is too long for a code has nothing to show.
        let Ok(code) = QrCode::with_error_correction_level(&self.0, EcLevel::M) else {
            return Runs(Vec::new(), 1);
        };
        let across = code.width();
        let colors = code.to_colors();
        let mut runs: Vec<[usize; 3]> = Vec::new();
        for (at, _) in colors
            .iter()
            .enumerate()
            .filter(|(_, it)| **it == Color::Dark)
        {
            let (x, y) = (at % across, at / across);
            match runs.last_mut() {
                Some([row, from, wide]) if *row == y && *from + *wide == x => *wide += 1,
                _ => runs.push([y, x, 1]),
            }
        }
        Runs(runs, across)
    }

    fn update(&self, _: &mut Runs) {}
}

impl Kept<Do> for Runs {
    fn widths(&mut self, _: &mut Shop) -> (f32, f32) {
        (0.0, 0.0)
    }

    fn height(&mut self, _: &mut Shop, _: f32) -> f32 {
        0.0
    }

    fn paint(&mut self, _: &mut Shop, at: Rect, brush: &mut Brush) {
        let black = Shade::hex(0, 0);
        let square = at.width / self.1 as f32;
        for [row, from, wide] in &self.0 {
            let [x, y] = [from, row].map(|at| *at as f32 * square);
            let run = rect(at.x + x, at.y + y, *wide as f32 * square, square);
            brush.fill(run, [0.0; 4], black);
        }
    }

    fn input(&mut self, _: &Input, _: Rect, _: Time) -> Came<Do> {
        Came::default()
    }

    /// What it is for is said by what it stands in.
    fn said(&self) -> String {
        String::new()
    }

    fn takes_scroll(&self, _: gui::geom::Point) -> bool {
        false
    }
}
