//! A small toolkit for windows drawn by us.
//!
//! [`paint`], [`window`] and [`web`] are the boundary with a system: what a
//! window is given to draw, what it tells the toolkit and what the toolkit asks
//! of it.
//! A window crate needs nothing else from here.
//!
//! A screen is written with [`el`], laid out by [`layout`] in points and kept
//! by [`ui`]; [`turns`] puts an app behind it. [`cpu`] draws a frame without
//! a window.

mod access;
pub mod brush;
pub mod caret;
pub mod code;
#[cfg(test)]
mod code_tests;
pub mod color;
pub mod cpu;
pub mod edit;
pub mod el;
pub mod field;
#[cfg(test)]
mod field_tests;
pub mod geom;
mod heights;
pub mod keys;
pub mod layout;
pub mod list;
#[cfg(test)]
mod list_tests;
pub mod paint;
mod paragraphs;
pub mod pick;
#[cfg(test)]
mod pick_tests;
pub mod seen;
mod sideways;
pub mod sketch;
pub mod strip;
#[cfg(test)]
mod tests;
pub mod text;
mod told;
pub mod turns;
pub mod ui;
pub mod web;
pub mod window;
