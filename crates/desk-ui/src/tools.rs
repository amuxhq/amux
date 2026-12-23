//! The tools beside a chat.

use app_desk::DeskScreen;
use gui::el::{El, column, nothing, row};

use crate::Do;
use crate::theme::*;

pub fn strip(_: &DeskScreen) -> El<Do> {
    row([])
}

pub fn panel(_: &DeskScreen, width: f32, _: i64) -> El<Do> {
    column([]).width(width).fill(CONTENT)
}

pub fn over(_: &DeskScreen) -> El<Do> {
    nothing()
}
