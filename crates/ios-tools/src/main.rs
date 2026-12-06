use ios_tools::{ios_verify, markdown_fixtures};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    match std::env::args().nth(1).as_deref() {
        Some("verify") => ios_verify::run(),
        Some("markdown-fixtures") => {
            markdown_fixtures::main(&std::env::args().skip(2).collect::<Vec<_>>())
        }
        _ => {
            eprintln!(
                "usage: ios-tools <verify [--gate|--captures|--shipping|--measured]|markdown-fixtures [--check]>"
            );
            std::process::exit(2);
        }
    }
}
