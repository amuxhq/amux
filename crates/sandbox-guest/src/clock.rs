//! The time zone the machine's programs tell the time in.

use std::io;
use std::path::Path;

/// Has every program that starts on the machine whose disk is at `disk` be in
/// `zone`, an IANA name. An empty one changes nothing.
pub fn set_zone(disk: &Path, zone: &str) -> io::Result<()> {
    let is_plain = |part: &str| {
        let known = |c: char| c.is_ascii_alphanumeric() || "_+-".contains(c);
        !part.is_empty() && part.chars().all(known)
    };
    if !zone.split('/').all(is_plain) {
        return Ok(());
    }
    // A link, not a copy: a program that wants the zone's name reads where it
    // goes. Where the machine lacks the zone's file, most tell UTC, as before.
    let to = Path::new("/usr/share/zoneinfo").join(zone);
    let at = disk.join("etc/localtime");
    if std::fs::read_link(&at).is_ok_and(|held| held == to) {
        return Ok(());
    }
    let new = disk.join("etc/localtime.new");
    match std::fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => os::fs::create_symlink(&to, &new)?,
    }
    std::fs::rename(&new, &at)?;
    // Debian's programs read the name here.
    std::fs::write(disk.join("etc/timezone"), format!("{zone}\n"))
}

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod tests {
    use super::*;

    #[test]
    fn a_machine_is_in_the_zone_it_was_told_last() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("etc")).unwrap();
        let told = |zone: &str| {
            set_zone(dir.path(), zone).unwrap();
            let at = std::fs::read_link(dir.path().join("etc/localtime"));
            at.ok().map(|at| at.to_string_lossy().into_owned())
        };
        let oslo = Some("/usr/share/zoneinfo/Europe/Oslo".to_owned());
        assert_eq!(told(""), None);
        assert_eq!(told("Europe/Oslo"), oslo);
        assert_eq!(told(""), oslo);
        assert_eq!(told("../../root"), oslo);
        let there = "America/Argentina/Buenos_Aires";
        assert_eq!(told(there), Some(format!("/usr/share/zoneinfo/{there}")));
    }
}
