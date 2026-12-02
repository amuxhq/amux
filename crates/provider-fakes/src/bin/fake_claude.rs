//! The fake `claude`, headless with stream-json as amux runs it.

fn main() {
    std::process::exit(provider_fakes::claude::main());
}
