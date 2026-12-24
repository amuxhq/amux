use ios_tools::ios_verify;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    match std::env::args().nth(1).as_deref() {
        Some("verify") => ios_verify::run(),
        _ => {
            eprintln!("usage: ios-tools verify [--gate|--captures|--shipping|--measured]");
            std::process::exit(2);
        }
    }
}
