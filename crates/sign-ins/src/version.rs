//! Whether a newer version of a program is out than the one installed.

/// The version in what `--version` printed: `2.1.312` of
/// `2.1.312 (Claude Code)`, `0.143.0` of `codex-cli 0.143.0`.
pub fn number(printed: &str) -> Option<&str> {
    let words = printed.split_whitespace();
    let mut words = words.map(|word| word.strip_prefix('v').unwrap_or(word));
    words.find(|word| word.contains('.') && word.starts_with(|c: char| c.is_ascii_digit()))
}

/// `newest`, where it is later than the `installed` one. What cannot be read
/// is no later.
pub fn newer<'a>(installed: &str, newest: &'a str) -> Option<&'a str> {
    let newest = number(newest)?;
    let installed = parts(number(installed)?)?;
    (parts(newest)? > installed).then_some(newest)
}

/// The numbers of a version, and that it is out: a preview comes before.
fn parts(version: &str) -> Option<(Vec<u64>, bool)> {
    let version = version.split('+').next()?;
    let (numbers, preview) = match version.split_once('-') {
        Some((numbers, _)) => (numbers, true),
        None => (version, false),
    };
    let numbers: Result<_, _> = numbers.split('.').map(str::parse).collect();
    Some((numbers.ok()?, !preview))
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn a_later_version_is_told_from_the_same_and_an_earlier_one() {
        for (installed, newest, said) in [
            ("codex-cli 0.143.0", "0.144.1", Some("0.144.1")),
            ("2.1.312 (Claude Code)", "2.1.312", None),
            ("2.1.312 (Claude Code)", "2.1.99", None),
            ("gh version 2.45.0 (2024-03-04)", "2.108.0", Some("2.108.0")),
            ("grok 1.0.122-beta.1", "v1.0.122", Some("1.0.122")),
            ("", "1.2.3", None),
            ("1.2.3", "soon", None),
        ] {
            assert_eq!(newer(installed, newest), said, "{installed} → {newest}");
        }
    }
}
