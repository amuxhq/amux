//! Where a line of code sits: the module, type or function around it, which
//! a page names beside the file's path as its reader scrolls.

use serde::Serialize;

/// Where the lines from `line` on sit, until the next scope's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct CodeScope {
    pub line: u32,
    /// The definitions around them, outermost first: `impl Store`, `fn open`.
    /// Empty outside any.
    pub labels: Vec<String>,
}

/// The scopes of a file holding `definitions`, each its first and last line
/// and its label, in the order they start with a parent before what it
/// holds. Nothing for the lines before the first.
pub fn code_scopes<'a>(
    definitions: impl IntoIterator<Item = (u32, u32, &'a str)>,
) -> Vec<CodeScope> {
    let mut scopes = Vec::new();
    let mut around: Vec<(u32, &str)> = Vec::new();
    for (start, end, label) in definitions {
        leave(&mut scopes, &mut around, start);
        around.push((end, label));
        begin(&mut scopes, &around, start);
    }
    leave(&mut scopes, &mut around, u32::MAX);
    scopes
}

/// The labels around `line`, outermost first; none outside any definition.
pub fn scope_at(scopes: &[CodeScope], line: u32) -> &[String] {
    scopes[..scopes.partition_point(|scope| scope.line <= line)]
        .last()
        .map_or(&[], |scope| &scope.labels)
}

/// Ends every definition whose last line is before `line`.
fn leave(scopes: &mut Vec<CodeScope>, around: &mut Vec<(u32, &str)>, line: u32) {
    while let Some((end, _)) = around.pop_if(|(end, _)| *end < line) {
        begin(scopes, around, end + 1);
    }
}

fn begin(scopes: &mut Vec<CodeScope>, around: &[(u32, &str)], line: u32) {
    scopes.pop_if(|scope| scope.line == line);
    scopes.push(CodeScope {
        line,
        labels: around.iter().map(|(_, label)| label.to_string()).collect(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_sits_in_every_definition_around_it() {
        let scopes = code_scopes([
            (3, 20, "impl Store"),
            (3, 8, "fn open"),
            (10, 12, "fn close"),
            (21, 21, "const A"),
            (30, 40, "mod tests"),
        ]);
        let at = |line| scope_at(&scopes, line).join(" › ");
        assert_eq!(at(2), "");
        assert_eq!(at(3), "impl Store › fn open");
        assert_eq!(at(8), "impl Store › fn open");
        assert_eq!(at(9), "impl Store");
        assert_eq!(at(12), "impl Store › fn close");
        assert_eq!(at(13), "impl Store");
        assert_eq!(at(21), "const A");
        assert_eq!(at(22), "");
        assert_eq!(at(40), "mod tests");
        assert_eq!(at(41), "");
        assert!(scope_at(&[], 1).is_empty());
    }
}
