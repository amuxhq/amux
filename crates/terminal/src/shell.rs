//! The shell a terminal runs, started with amux's integration: small
//! scripts that mark each prompt and command (OSC 133) and report the
//! shell's folder (OSC 7). They are amux's own, written into the terminal's
//! directory at start; each reads the person's own startup files first, so
//! their shell is as they set it up.

use std::io;
use std::path::{Path, PathBuf};

use portable_pty::CommandBuilder;

const ZSH_ENV: &str = include_str!("../shell/zsh/zshenv");
const ZSH: &str = include_str!("../shell/zsh/amux.zsh");
const BASH: &str = include_str!("../shell/bash/amux.bash");
const FISH: &str = include_str!("../shell/fish/vendor_conf.d/amux.fish");
const POWERSHELL: &str = include_str!("../shell/powershell/amux.ps1");

/// Which shell, by what integration it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zsh,
    Bash,
    Fish,
    PowerShell,
    /// Windows' `cmd.exe`: started plainly, with no marks.
    Cmd,
    /// Any other: a login shell, with no marks.
    Other,
}

pub fn kind(program: &str) -> Kind {
    // Either separator: a Windows path names its shell with backslashes.
    let name = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(program)
        .to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    match name.trim_start_matches('-') {
        "zsh" => Kind::Zsh,
        "bash" => Kind::Bash,
        "fish" => Kind::Fish,
        "pwsh" | "powershell" => Kind::PowerShell,
        "cmd" => Kind::Cmd,
        _ => Kind::Other,
    }
}

/// The command that starts `program` in `cwd` as a login shell with amux's
/// integration, whose scripts go under `scripts`.
pub fn command(program: &str, cwd: &Path, scripts: &Path) -> io::Result<(CommandBuilder, Kind)> {
    let kind = kind(program);
    let mut cmd = CommandBuilder::new(program);
    cmd.cwd(cwd);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd.env("TERM_PROGRAM", "amux");
    cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    // What amux sets for the programs it starts and a shell should not
    // pass on.
    for name in ["AMUX_LOG", "AMUX_CONFIG"] {
        cmd.env_remove(name);
    }
    let has_locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    if let Some(locale) = os::paths::utf8_locale().filter(|_| !has_locale) {
        cmd.env("LANG", locale);
    }
    match kind {
        Kind::Zsh => {
            let dir = write(scripts, "zsh", &[(".zshenv", ZSH_ENV), ("amux.zsh", ZSH)])?;
            if let Some(zdotdir) = std::env::var_os("ZDOTDIR") {
                cmd.env("AMUX_ZSH_ZDOTDIR", zdotdir);
            }
            cmd.env("ZDOTDIR", dir);
            cmd.arg("-l");
        }
        Kind::Bash => {
            let dir = write(scripts, "bash", &[("amux.bash", BASH)])?;
            cmd.env("AMUX_BASH_LOGIN", "1");
            cmd.arg("--rcfile");
            cmd.arg(dir.join("amux.bash"));
            cmd.arg("-i");
        }
        Kind::Fish => {
            let dir = write(scripts, "fish/vendor_conf.d", &[("amux.fish", FISH)])?;
            let data = dir
                .parent()
                .and_then(Path::parent)
                .expect("written two levels down");
            let before = std::env::var_os("XDG_DATA_DIRS").unwrap_or_default();
            cmd.env("AMUX_FISH_XDG_DATA_DIRS", &before);
            let mut dirs = vec![data.to_path_buf()];
            if before.is_empty() {
                dirs.extend(["/usr/local/share", "/usr/share"].map(PathBuf::from));
            } else {
                dirs.extend(std::env::split_paths(&before));
            }
            cmd.env(
                "XDG_DATA_DIRS",
                std::env::join_paths(dirs).map_err(io::Error::other)?,
            );
            cmd.arg("-l");
        }
        Kind::PowerShell => {
            let dir = write(scripts, "powershell", &[("amux.ps1", POWERSHELL)])?;
            cmd.arg("-NoLogo");
            cmd.arg("-NoExit");
            cmd.arg("-Command");
            // Windows PowerShell runs no scripts until the person allows it.
            // The terminal is then without marks, which is no reason to open
            // it with an error. Any other error of the script still shows.
            cmd.arg(format!(
                "try {{ . '{}' }} catch [System.Management.Automation.PSSecurityException] {{}}",
                dir.join("amux.ps1")
                    .display()
                    .to_string()
                    .replace('\'', "''")
            ));
        }
        Kind::Cmd => {}
        Kind::Other => cmd.arg("-l"),
    }
    Ok((cmd, kind))
}

fn write(scripts: &Path, sub: &str, files: &[(&str, &str)]) -> io::Result<PathBuf> {
    let dir = scripts.join(sub);
    std::fs::create_dir_all(&dir)?;
    for (name, text) in files {
        std::fs::write(dir.join(name), text)?;
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_shells_by_their_program() {
        assert_eq!(kind("/bin/zsh"), Kind::Zsh);
        assert_eq!(kind("-zsh"), Kind::Zsh);
        assert_eq!(kind("/opt/homebrew/bin/fish"), Kind::Fish);
        assert_eq!(kind("bash"), Kind::Bash);
        assert_eq!(
            kind("C:\\Program Files\\PowerShell\\7\\pwsh.exe"),
            Kind::PowerShell
        );
        assert_eq!(kind("powershell.exe"), Kind::PowerShell);
        assert_eq!(kind("cmd.exe"), Kind::Cmd);
        assert_eq!(kind("/bin/dash"), Kind::Other);
    }
}
