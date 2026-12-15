//! How a chat is drawn: its rows, its composer and the boxes around them,
//! from the views the core hands over.

pub mod composer;
pub mod feed;
pub mod rows;
pub mod selection;
pub mod tool;

pub(crate) mod draw;
pub(crate) mod words;

pub(crate) use composer::resets;
