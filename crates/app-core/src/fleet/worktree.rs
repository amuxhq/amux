//! What an agent's worktree got of the checkout it was made from, in words:
//! the ignored files copied into it, those that could not be, and those that
//! are no longer the same as it is deleted.

use wire::MadeWorktree;

/// The most files a sentence names.
const NAMED: usize = 3;

/// "Copied .env from your checkout".
pub fn copied(made: &MadeWorktree) -> Option<String> {
    let files = files(&made.copied, made.more_copied)?;
    Some(format!("Copied {files} from your checkout"))
}

/// The files the worktree went without: "Couldn’t copy .env from your
/// checkout: it’s a link", and with more than one a line for each.
pub fn not_copied(made: &MadeWorktree) -> Option<(String, Vec<String>)> {
    let paths: Vec<_> = made
        .not_copied
        .iter()
        .map(|file| file.path.clone())
        .collect();
    let files = files(&paths, made.more_not_copied)?;
    let said = format!("Couldn’t copy {files} from your checkout");
    if let [only] = &made.not_copied[..] {
        return Some((format!("{said}: {}", only.why), Vec::new()));
    }
    let lines = made.not_copied.iter();
    let lines = lines.map(|file| format!("{}: {}", file.path, file.why));
    Some((said, lines.collect()))
}

/// The changed copies that go as the worktree is deleted.
pub fn copies_go(changed: &[String]) -> Option<String> {
    let its = files(changed, 0)?;
    Some(match changed {
        [_] => {
            format!("Its {its} differs from the one in your checkout, and will be deleted with it.")
        }
        _ => {
            format!("Its {its} differ from the ones in your checkout, and will be deleted with it.")
        }
    })
}

/// ".env and web/.env", or the first few and how many `more` there are. None
/// for no files.
fn files(paths: &[String], more: u32) -> Option<String> {
    let (last, most) = paths.split_last()?;
    let unnamed = paths.len().saturating_sub(NAMED) + more as usize;
    Some(match most {
        _ if unnamed > 0 => {
            let named = &paths[..paths.len().min(NAMED)];
            format!("{} and {unnamed} more", named.join(", "))
        }
        [] => last.clone(),
        most => format!("{} and {last}", most.join(", ")),
    })
}

#[cfg(test)]
mod tests {
    use wire::NotCopied;

    use super::*;

    #[test]
    fn the_files_of_a_worktree_are_named_and_the_rest_counted() {
        let paths = |paths: &[&str]| {
            paths
                .iter()
                .map(|&path| path.to_owned())
                .collect::<Vec<_>>()
        };
        let said = |these: &[&str], more_copied| {
            copied(&MadeWorktree {
                copied: paths(these),
                more_copied,
                ..Default::default()
            })
        };
        assert_eq!(said(&[], 0), None);
        assert_eq!(
            said(&[".env"], 0).unwrap(),
            "Copied .env from your checkout"
        );
        assert_eq!(
            said(&[".env", "web/.env", "keys/"], 0).unwrap(),
            "Copied .env, web/.env and keys/ from your checkout"
        );
        assert_eq!(
            said(&["a", "b", "c", "d"], 6).unwrap(),
            "Copied a, b, c and 7 more from your checkout"
        );
        assert_eq!(
            copies_go(&paths(&[".env"])).unwrap(),
            "Its .env differs from the one in your checkout, and will be deleted with it."
        );
        assert_eq!(
            copies_go(&paths(&[".env", "web/.env"])).unwrap(),
            "Its .env and web/.env differ from the ones in your checkout, and will be deleted with it."
        );

        let without = |these: &[(&str, &str)]| {
            let these = these.iter().map(|&(path, why)| NotCopied {
                path: path.into(),
                why: why.into(),
            });
            not_copied(&MadeWorktree {
                not_copied: these.collect(),
                ..Default::default()
            })
            .unwrap()
        };
        let one = without(&[(".env", "it’s a link")]);
        assert_eq!(one.0, "Couldn’t copy .env from your checkout: it’s a link");
        assert!(one.1.is_empty());
        let two = without(&[(".env", "it’s a link"), ("keys/", "permission denied")]);
        assert_eq!(two.0, "Couldn’t copy .env and keys/ from your checkout");
        assert_eq!(two.1, [".env: it’s a link", "keys/: permission denied"]);
    }
}
