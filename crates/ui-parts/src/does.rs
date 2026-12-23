use app_core::Act;

/// What a press gives back, in the terms of the app that draws it: nearly
/// always the very thing the core offered, and else one of the few things any
/// app can only do itself.
pub trait Does: From<Act> + Clone + PartialEq + 'static {
    /// Opens a page in the person's browser.
    fn open(url: String) -> Self;
    fn copy(words: String) -> Self;
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// What nobody presses does.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Nothing;

    impl From<Act> for Nothing {
        fn from(_: Act) -> Self {
            Self
        }
    }

    impl Does for Nothing {
        fn open(_: String) -> Self {
            Self
        }

        fn copy(_: String) -> Self {
            Self
        }
    }
}
