//! A small toolkit for windows drawn by us.
//!
//! [`paint`] and [`window`] are the boundary with a system: what a window is
//! given to draw, what it tells the toolkit and what the toolkit asks of it.
//! A window crate needs nothing else from here.

pub mod color;
pub mod geom;
pub mod paint;
pub mod text;
pub mod window;
