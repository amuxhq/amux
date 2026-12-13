//! The name an attachment is saved under to be opened.

/// What files of each type end in, the first being what one without an
/// ending is given.
const ENDINGS: &[(&str, &[&str])] = &[
    ("image/png", &["png"]),
    ("image/jpeg", &["jpg", "jpeg"]),
    ("image/gif", &["gif"]),
    ("image/webp", &["webp"]),
    ("image/heic", &["heic", "heif"]),
    ("image/tiff", &["tiff", "tif"]),
    ("image/bmp", &["bmp"]),
    ("image/svg+xml", &["svg"]),
    ("video/mp4", &["mp4"]),
    ("video/x-m4v", &["m4v"]),
    ("video/quicktime", &["mov"]),
    ("video/webm", &["webm"]),
    ("video/x-matroska", &["mkv"]),
    ("application/pdf", &["pdf"]),
    ("application/json", &["json"]),
    ("text/html", &["html", "htm"]),
    ("text/csv", &["csv", "tsv"]),
    ("text/markdown", &["md", "markdown"]),
    ("text/x-diff", &["diff", "patch"]),
];

/// An attachment's name as a single safe file name: the last part of
/// whatever path it holds, without control characters or leading dots. A
/// system picks how to show a file by its ending, and whoever attached it
/// may have named it in words ("The new page"), so one whose ending says
/// nothing gets its type's.
#[uniffi::export]
pub fn saved_file_name(name: &str, mime: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let kept: String = last.chars().filter(|c| !c.is_control()).collect();
    let kept = match kept.trim_start_matches('.').trim() {
        "" => "attachment",
        kept => kept,
    };
    let ending = kept
        .rsplit_once('.')
        .map(|(_, ending)| ending.to_ascii_lowercase())
        .unwrap_or_default();
    if ENDINGS
        .iter()
        .any(|(_, endings)| endings.contains(&ending.as_str()))
    {
        return kept.to_owned();
    }
    let essence = mime.split(';').next().unwrap_or_default().trim();
    match ENDINGS
        .iter()
        .find(|(of, _)| essence.eq_ignore_ascii_case(of))
    {
        Some((_, endings)) => format!("{kept}.{}", endings[0]),
        None => kept.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::saved_file_name;

    #[test]
    fn a_name_cannot_leave_the_folder_or_hide() {
        for (name, saved) in [
            ("../../etc/passwd", "passwd"),
            ("..\\up\\shot.png", "shot.png"),
            (".hidden.png", "hidden.png"),
            ("../", "attachment"),
            ("a\u{7}b.png", "ab.png"),
        ] {
            assert_eq!(saved_file_name(name, ""), saved);
        }
    }

    #[test]
    fn a_name_without_its_types_ending_gets_it() {
        for (name, mime, saved) in [
            (
                "Two tabs, side by side",
                "image/png",
                "Two tabs, side by side.png",
            ),
            ("Version 1.2", "application/pdf", "Version 1.2.pdf"),
            ("run.command", "image/png", "run.command.png"),
            ("", "image/jpeg", "attachment.jpg"),
            ("shot.PNG", "image/png", "shot.PNG"),
            ("photo.jpeg", "image/jpeg", "photo.jpeg"),
            ("photo.heic", "image/jpeg", "photo.heic"),
            ("main.rs", "text/plain", "main.rs"),
            ("Makefile", "text/plain", "Makefile"),
            ("data", "application/octet-stream", "data"),
        ] {
            assert_eq!(saved_file_name(name, mime), saved);
        }
    }
}
