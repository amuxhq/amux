use node::own_server::Places;
use settings::InstallationConfig;

pub fn places(config: &InstallationConfig) -> Option<Places> {
    // Nothing else can hold any.
    let is_linux = cfg!(target_os = "linux");
    is_linux
        .then(|| Places::here(config.channel_name()))
        .flatten()
}
