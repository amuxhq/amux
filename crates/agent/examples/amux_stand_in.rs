//! What tests put at the install path: the subcommands the harness and the
//! daemon launch from it, as the amux binary answers them. Beside the file
//! that a made-up website leaves (`fake_website::Website::program`), its agents
//! find that website.

use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args();
    let started_as = args.next().unwrap_or_default();
    let args: Vec<String> = args.collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["internal", "agent", dir] => {
            let websites = match fake_website::Way::beside(Path::new(&started_as)) {
                Some(way) => agent::client(way.client()).into(),
                None => agent::Websites::default(),
            };
            std::process::exit(agent::main(PathBuf::from(dir), websites))
        }
        ["internal", "mcp", dir] => {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            runtime.block_on(agent::serve_tools(PathBuf::from(dir)))?;
            Ok(())
        }
        other => Err(format!("unknown subcommand {other:?}").into()),
    }
}
