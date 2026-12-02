//! What tests put at the install path: the subcommand the harness launches
//! from it, `internal mcp <dir>`, as the amux binary answers it.

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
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
