//! The Windows app's part of an amux release: one program for each kind of
//! PC, built with amux's own Windows binaries (`release.rs` cuts, tags and
//! deploys it with them).
//!
//! - `Amux-<version>-x64.exe` is what a person downloads, as `Amux.exe`: the
//!   app itself, which installs itself when it is opened and runs on every
//!   PC. It is also what an installed app on an x64 PC updates itself with.
//! - `Amux-<version>-arm64.exe` is what the app goes on to on an Arm PC, as
//!   its first update.
//!
//! An installed app finds both in the channel's manifest, beside amux under
//! `<target>/amux-desk`. Their symbols are packed beside them as `.pdb`.
//!
//! Neither carries amux: the app downloads its channel's amux on its first
//! start when the PC has none. Nor is either signed, so Windows warns whoever
//! opens the download.

use std::path::Path;

use crate::release::{Unstamped, buck2_json, copy_writable, digest_of, find_output, stamp_pe};

/// Whether releases have the app. While they don't, no release, nightly or
/// manifest names it, and only `xtask release build-windows-app` packs it.
const RELEASED: bool = false;
/// The program the manifest names the app by, which the app looks for
/// (`crates/installer/src/update.rs`).
const PROGRAM: &str = "amux-desk";
const APP_TARGET: &str = "//crates/desk-app:desk-app-bin";

pub struct Build {
    pub target: &'static str,
    platform: &'static str,
    /// As people know the kind of PC, for the file's name.
    pc: &'static str,
    /// Its name in `unstamped.txt`.
    pub unstamped: &'static str,
}

/// What a person downloads comes first.
const BUILDS: [Build; 2] = [
    Build {
        target: "x86_64-pc-windows-msvc",
        platform: "root//build/platforms:windows-shipping-release",
        pc: "x64",
        unstamped: "amux-desk-x64",
    },
    Build {
        target: "aarch64-pc-windows-msvc",
        platform: "root//build/platforms:windows-arm64-shipping-release",
        pc: "arm64",
        unstamped: "amux-desk-arm64",
    },
];

impl Build {
    pub fn program(&self, version: &str) -> String {
        format!("Amux-{version}-{}.exe", self.pc)
    }

    pub fn symbols(&self, version: &str) -> String {
        format!("Amux-{version}-{}.pdb", self.pc)
    }

    /// Its entry in the manifest.
    pub fn key(&self) -> String {
        release::beside_key(self.target, PROGRAM)
    }
}

/// The builds a release has, which are none until it has the app.
pub fn released() -> &'static [Build] {
    match RELEASED {
        true => &BUILDS,
        false => &[],
    }
}

/// Builds the app for every kind of PC and packs it into `out` with `version`
/// written into it. Answers the digests of the programs as Buck2 built them.
pub fn pack(
    root: &Path,
    out: &Path,
    version: &str,
) -> Result<Vec<Unstamped>, Box<dyn std::error::Error>> {
    let mut unstamped = Vec::new();
    for build in &BUILDS {
        let symbols = format!("{APP_TARGET}[pdb]");
        let outputs = buck2_json(root, build.platform, &[APP_TARGET, &symbols], &[])?;
        let program = out.join(build.program(version));
        copy_writable(find_output(&outputs, ":desk-app-bin")?, &program)?;
        copy_writable(
            find_output(&outputs, ":desk-app-bin[pdb]")?,
            &out.join(build.symbols(version)),
        )?;
        unstamped.push((build.unstamped, digest_of(&program)?));
        stamp_pe(&program, version)?;
    }
    Ok(unstamped)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An installed app looks for these very names: under others it would
    /// never hear of a newer one.
    #[test]
    fn the_manifest_names_the_app_as_an_installed_one_looks_for_it() {
        let names = BUILDS.each_ref().map(|it| (it.key(), it.program("1.2.3")));
        let names = names.each_ref().map(|(key, file)| (&**key, &**file));
        let x64 = ("x86_64-pc-windows-msvc/amux-desk", "Amux-1.2.3-x64.exe");
        let arm = ("aarch64-pc-windows-msvc/amux-desk", "Amux-1.2.3-arm64.exe");
        assert_eq!(names, [x64, arm]);
    }
}
