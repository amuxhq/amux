//! What is said to a person wherever they are, or over what it is about, with
//! what they can do about it.

use crate::Offer;

/// A label, and what pressing it does.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Button {
    pub label: String,
    pub act: Offer,
}

/// Something said, with what can be done about it: drawn as given.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct Notice {
    pub title: String,
    pub detail: Option<String>,
    /// When what waits may go on, which is said once a client has written the
    /// time ([`Self::dated`]).
    pub starts_from_ms: Option<i64>,
    /// It mends itself: nobody has to do anything.
    pub waits: bool,
    /// It only asks, and nothing is wrong.
    pub asks: bool,
    /// The first is the one to draw loudest.
    pub buttons: Vec<Button>,
}

impl Notice {
    /// The same as it is drawn. `clock` writes a time as the person does.
    pub fn dated(&self, clock: impl FnOnce(i64) -> String) -> Self {
        let from = self.starts_from_ms;
        let from = from.map(|at| crate::sandboxes::words::starts_from(&clock(at)));
        Self {
            detail: from.or_else(|| self.detail.clone()),
            starts_from_ms: None,
            ..self.clone()
        }
    }
}
