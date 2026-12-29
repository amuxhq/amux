use node::held_here::Paths;
use settings::InstallationConfig;

pub fn paths(config: &InstallationConfig) -> Option<Paths> {
    // Nothing else can hold any.
    let is_linux = cfg!(target_os = "linux");
    is_linux
        .then(|| Paths::here(config.channel_name()))
        .flatten()
}
