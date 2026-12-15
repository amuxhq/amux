//! The rules a page's web view needs answered at once, inside the web
//! view's own callbacks, so the app asks them as plain calls rather than
//! through a step of the core.

/// Whether a page's web view may go to `url` by itself, asked before each
/// navigation of the whole page; one it may not make is cancelled and told
/// to the core as `PreviewsAct::Went`.
#[uniffi::export]
pub fn page_may_go(url: String) -> bool {
    crate::previews::page_may_go(&url)
}

/// The address an `.html` file at `path`, absolute on the agent's device,
/// opens at under `base` (the app's own scheme and host).
#[uniffi::export]
pub fn page_url(base: String, path: String) -> String {
    ui_view::page_url(&base, &path)
}

/// The absolute path a page's request names, from its URL's path.
#[uniffi::export]
pub fn page_path(url_path: String) -> Option<String> {
    ui_view::page_path(&url_path)
}
