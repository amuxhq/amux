//! A small toolkit for windows drawn by us.
//!
//! [`paint`] and [`window`] are the boundary with a system: what a window is
//! given to draw, what it tells the toolkit and what the toolkit asks of it.
//! A window crate needs nothing else from here.
//!
//! A screen is written with [`el`], laid out by [`layout`] in points and kept
//! by [`ui`]; [`turns`] puts an app behind it.
//!
//! For whoever works on a screen, [`cpu`] draws a frame without a window,
//! [`seen`] says what is on it, [`steps`] does what a script says a person
//! does and [`film`] says what each frame changed.

mod access;
pub mod brush;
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
pub mod film;
pub mod geom;
mod heights;
pub mod keys;
pub mod layout;
pub mod list;
#[cfg(test)]
mod list_tests;
mod page;
pub mod paint;
pub mod pick;
#[cfg(test)]
mod pick_tests;
pub mod seen;
mod sideways;
pub mod sketch;
pub mod spot;
pub mod steps;
pub mod strip;
#[cfg(test)]
mod tests;
pub mod text;
mod told;
pub mod turns;
pub mod ui;
pub mod window;
