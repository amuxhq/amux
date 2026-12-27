//! Whether a request is a GraphQL query, which only reads although it is sent
//! as a POST.

use apollo_parser::Parser;
use apollo_parser::cst::Definition;
use serde::Deserialize;

/// Far more than a query a person could judge on a card, and little enough
/// that reading one cannot run this process out of stack.
const DEEPEST: usize = 64;
const MOST_TOKENS: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operation {
    Queries,
    Changes,
}

/// What a body asks a GraphQL server for, or None where it is no GraphQL that
/// can be read whole.
pub(crate) fn operation(body: &str) -> Option<Operation> {
    let documents: Vec<Body> = match serde_json::from_str(body) {
        Ok(Bodies::One(one)) => vec![one],
        Ok(Bodies::Many(many)) => many,
        Err(_) => return None,
    };
    let mut all = None;
    for document in documents {
        match operation_of(&document.query)? {
            Operation::Changes => all = Some(Operation::Changes),
            Operation::Queries => all = all.or(Some(Operation::Queries)),
        }
    }
    all
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Bodies {
    One(Body),
    Many(Vec<Body>),
}

/// The members the GraphQL-over-HTTP specification gives a request. With any
/// other, or one twice, the server may read something else than is read here.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    query: String,
    #[serde(rename = "operationName")]
    _operation_name: Option<serde_json::Value>,
    #[serde(rename = "variables")]
    _variables: Option<serde_json::Value>,
    #[serde(rename = "extensions")]
    _extensions: Option<serde_json::Value>,
}

/// One mutation or subscription anywhere makes a document one that changes,
/// whichever operation it says is to run.
fn operation_of(document: &str) -> Option<Operation> {
    let read = Parser::new(document)
        .recursion_limit(DEEPEST)
        .token_limit(MOST_TOKENS)
        .parse();
    // It mends what it can't read, and gives a tree all the same.
    if read.errors().len() > 0 {
        return None;
    }
    let mut all = None;
    for definition in read.document().definitions() {
        match definition {
            Definition::OperationDefinition(operation) => {
                // `{ … }` alone is a query.
                let queries = operation
                    .operation_type()
                    .is_none_or(|kind| kind.query_token().is_some());
                if !queries {
                    return Some(Operation::Changes);
                }
                all = Some(Operation::Queries);
            }
            Definition::FragmentDefinition(_) => {}
            // A schema's, which no request has.
            _ => return None,
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(query: &str) -> String {
        serde_json::json!({ "query": query }).to_string()
    }

    #[test]
    fn a_query_reads_and_anything_else_may_change() {
        use Operation::{Changes, Queries};
        for (query, is) in [
            ("{ viewer { login } }", Some(Queries)),
            (
                "query One($a: [Int!]!) { a(a: $a) { ...F } } fragment F on A { b }",
                Some(Queries),
            ),
            ("query { a } query B { b }", Some(Queries)),
            ("mutation { a }", Some(Changes)),
            ("subscription { a }", Some(Changes)),
            ("query A { a } mutation B { b }", Some(Changes)),
            ("fragment F on A { b }", None),
            ("", None),
            ("# mutation", None),
            ("{ a", None),
            ("query { a } }", None),
            ("mutatio { a }", None),
            ("type A { b: Int }", None),
            ("query { a } type A { b: Int }", None),
            ("DELETE FROM a", None),
        ] {
            assert_eq!(operation(&body(query)), is, "{query}");
        }
    }

    #[test]
    fn a_body_is_read_only_where_a_server_reads_the_same() {
        let reads = r#"{"query":"{a}","operationName":"A","variables":{"b":1},"extensions":{}}"#;
        assert_eq!(operation(reads), Some(Operation::Queries));
        let changes = r#"[{"query":"{a}"},{"query":"mutation{a}"}]"#;
        assert_eq!(operation(changes), Some(Operation::Changes));
        let both = r#"[{"query":"{a}"},{"query":"{b}"}]"#;
        assert_eq!(operation(both), Some(Operation::Queries));
        for unread in [
            "",
            "[]",
            "{}",
            "{a}",
            r#"{"query":{"match_all":{}}}"#,
            r#"{"query":"{a}","query":"mutation{a}"}"#,
            r#"{"query":"{a}","mutation":"mutation{a}"}"#,
            r#"[{"query":"{a}"},{"query":"{a"}]"#,
            r#"[{"query":"{a}"},{"id":"saved"}]"#,
        ] {
            assert_eq!(operation(unread), None, "{unread}");
        }
    }

    #[test]
    fn a_document_too_deep_or_too_long_is_not_read() {
        let deep = |by: usize| format!("{}a{}", "{a".repeat(by), "}".repeat(by));
        assert_eq!(operation(&body(&deep(30))), Some(Operation::Queries));
        let types = |by: usize| {
            let (open, close) = ("[".repeat(by), "]".repeat(by));
            format!("query($a: {open}Int{close}) {{ a }}")
        };
        assert_eq!(operation(&body(&types(30))), Some(Operation::Queries));
        let values = |by: usize| format!("{{ a(b: {}{}) }}", "[".repeat(by), "]".repeat(by));
        assert_eq!(operation(&body(&values(30))), Some(Operation::Queries));
        let long = |by: usize| format!("{{ {} }}", "a ".repeat(by));
        assert_eq!(operation(&body(&long(1_000))), Some(Operation::Queries));
        for far in [
            deep(100_000),
            types(100_000),
            values(100_000),
            long(100_000),
        ] {
            assert_eq!(operation(&body(&far)), None);
        }
    }
}
