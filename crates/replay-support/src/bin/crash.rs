//! `crash WHAT [--keep DIR]`: prints a crash report as the version that
//! stopped, why, and the calls it was in by function and line. A
//! developer's tool, never shipped.

use std::path::PathBuf;
use std::process::ExitCode;

use replay_support::fetch::Bucket;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (named, keep) = match args.as_slice() {
        [named] => (
            named,
            source_tree::crate_dir!()
                .join("../../target/crash")
                .components()
                .collect(),
        ),
        [named, keep, dir] if keep == "--keep" => (named, PathBuf::from(dir)),
        _ => {
            eprintln!("usage: crash <report id | report prefix | report folder> [--keep DIR]");
            return ExitCode::from(2);
        }
    };
    match replay_support::crash::crash(named, &keep, Bucket::from_env) {
        Ok(drawn) => {
            print!("{drawn}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("crash: {error}");
            ExitCode::from(2)
        }
    }
}
