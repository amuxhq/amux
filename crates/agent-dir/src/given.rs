//! Variables given to every program started on a machine, read as each
//! starts.
//!
//! A sandbox is told new sign-ins while its daemon runs, and a program
//! started after that must have them. They are secrets, so they are in one
//! private file and never in an agent's spec, which is copied and reported.

use std::io;
use std::path::Path;

/// Names the file, in the environment of the daemon and so of all it starts.
pub const FILE_VARIABLE: &str = "AMUX_GIVEN_ENVIRONMENT";

/// What is given now; nothing where nothing is.
pub fn environment() -> Vec<(String, String)> {
    let Some(path) = std::env::var_os(FILE_VARIABLE) else {
        return Vec::new();
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => read(&text),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("amux: the given environment is not read: {error}");
            }
            Vec::new()
        }
    }
}

/// Replaces what is given: `NAME=value` pairs, each ended by a NUL, which
/// neither can hold.
pub fn write<'a>(
    path: &Path,
    variables: impl IntoIterator<Item = (&'a String, &'a String)>,
) -> io::Result<()> {
    let text: String = variables
        .into_iter()
        .map(|(name, value)| format!("{name}={value}\0"))
        .collect();
    os::fs::write_durably(path, text.as_bytes())
}

fn read(text: &str) -> Vec<(String, String)> {
    text.split_terminator('\0')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_given_reads_back_whatever_its_values_hold() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("given");
        let given = [
            ("A".to_owned(), "x=\"1\"\n2".to_owned()),
            ("B".into(), String::new()),
        ];
        write(&path, given.iter().map(|(name, value)| (name, value))).unwrap();
        assert_eq!(read(&std::fs::read_to_string(&path).unwrap()), given);
    }
}
