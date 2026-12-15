//! An `.html` file from a chat, opened as a page: the app answers each
//! request the page makes by reading the file it names on the agent's
//! device, so relative images, styles and scripts load beside it. No
//! tunnel is involved.
//!
//! The page's address carries the file's absolute path, so the web view
//! resolves a relative URL against the file's folder by itself. A
//! root-relative URL (`/assets/x.png`, as build output writes) resolves
//! against the device's root instead and is not found; the guide says so.

use ui_format::FileLink;

/// The address `path`, an absolute path on the agent's device, opens at
/// under `base`: the app's own scheme and host, `amux-page://file` on
/// Apple, a reserved `https` host on Android, with no trailing slash.
/// Windows paths become `/C:/Users/...`.
pub fn page_url(base: &str, path: &str) -> String {
    let forward = path.replace('\\', "/");
    let rooted = if forward.starts_with('/') {
        forward
    } else {
        format!("/{forward}")
    };
    let mut url = String::from(base.trim_end_matches('/'));
    for byte in rooted.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~:@!$&'()*+,;=".contains(&byte) {
            url.push(char::from(byte));
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

/// The absolute path on the agent's device a request's URL path names,
/// decoded: the inverse of [`page_url`]. None for a path that does not
/// decode to text.
pub fn page_path(url_path: &str) -> Option<String> {
    let bytes = url_path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && at + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    let path = String::from_utf8(decoded).ok()?;
    // `/C:/Users/...` is a Windows path.
    let windows = path.len() >= 3
        && path.as_bytes()[0] == b'/'
        && path.as_bytes()[1].is_ascii_alphabetic()
        && path.as_bytes()[2] == b':';
    Some(if windows {
        path[1..].replace('/', "\\")
    } else {
        path
    })
}

/// The type a page's file is served as, by its extension; bytes nobody
/// names are served as `application/octet-stream`.
pub fn page_mime(path: &str) -> String {
    let extension = path
        .rsplit(['/', '\\'])
        .next()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "txt" | "md" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
    .to_owned()
}

/// Whether a file link opens as a page rather than as source: an `.html`
/// or `.htm` file with no line named, as a line is a place in the source.
pub fn opens_as_page(link: &FileLink) -> bool {
    let lower = link.path.to_ascii_lowercase();
    link.line.is_none() && (lower.ends_with(".html") || lower.ends_with(".htm"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_survives_the_round_trip_through_its_address() {
        for path in [
            "/Users/ada/site/index.html",
            "/Users/ada/my site/ünïcode #1?.html",
            "C:\\Users\\ada\\site\\index.html",
        ] {
            let url = page_url("amux-page://file", path);
            assert!(
                !url.contains(' ') && !url.contains('#') && !url.contains('?'),
                "{url}"
            );
            let rest = url.strip_prefix("amux-page://file").unwrap();
            assert_eq!(page_path(rest).as_deref(), Some(path), "{url}");
        }
        assert_eq!(
            page_url("https://amux-page.invalid/", "/a/b.html"),
            "https://amux-page.invalid/a/b.html"
        );
        assert_eq!(page_path("/bad%zz"), None);
        assert_eq!(page_path("/cut%2"), Some("/cut%2".to_owned()));
    }

    #[test]
    fn a_file_is_served_as_its_extension_says() {
        assert_eq!(page_mime("/a/INDEX.HTML"), "text/html; charset=utf-8");
        assert_eq!(page_mime("/a/app.mjs"), "text/javascript; charset=utf-8");
        assert_eq!(page_mime("C:\\a\\logo.svg"), "image/svg+xml");
        assert_eq!(page_mime("/a/Makefile"), "application/octet-stream");
    }

    #[test]
    fn an_html_file_opens_as_a_page_unless_a_line_of_it_is_named() {
        let report = FileLink::whole("/a/report.HTM");
        assert!(opens_as_page(&report));
        assert!(!opens_as_page(&FileLink {
            line: Some(12),
            ..report
        }));
        assert!(!opens_as_page(&FileLink::whole("/a/report.html.txt")));
    }
}
