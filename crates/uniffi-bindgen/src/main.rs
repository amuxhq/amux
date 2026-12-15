//! Host-only CLI that generates Swift and Kotlin UniFFI bindings from a
//! compiled Rust library (staticlib or cdylib) using `build/uniffi.toml`.
//!
//! Usage:
//!   uniffi-bindgen swift --library <path> --config <uniffi.toml> --out <dir> [--crate <name>]
//!   uniffi-bindgen swift-modulemap --name <module> --headers <h1,h2,...> --out <file>
//!   uniffi-bindgen kotlin --library <path> --config <uniffi.toml> --out <dir> [--crate <name>] [--reexport-values <file>]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use camino::Utf8PathBuf;
use uniffi_bindgen::bindings::{
    GenerateOptions, SwiftBindingsOptions, TargetLanguage, generate, generate_swift_bindings,
};
use uniffi_bindgen::{BindgenLoader, BindgenPaths, GlobalConfig};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("swift") => run_swift(&args[1..]),
        Some("swift-modulemap") => run_swift_modulemap(&args[1..]),
        Some("kotlin") => run_kotlin(&args[1..]),
        _ => bail!(
            "usage: uniffi-bindgen <swift|swift-modulemap|kotlin> --library <path> --config <uniffi.toml> --out <dir>"
        ),
    }
}

fn flag(args: &[String], name: &str) -> Result<String> {
    opt_flag(args, name).with_context(|| format!("missing required flag {name}"))
}

fn opt_flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}

fn run_swift(args: &[String]) -> Result<()> {
    let library = Utf8PathBuf::from(flag(args, "--library")?);
    let config = Utf8PathBuf::from(flag(args, "--config")?);
    let out_dir = Utf8PathBuf::from(flag(args, "--out")?);
    let crate_filter = opt_flag(args, "--crate");

    fs::create_dir_all(&out_dir)?;
    if let Some(crate_filter) = crate_filter {
        generate(GenerateOptions {
            languages: vec![TargetLanguage::Swift],
            source: library,
            out_dir: out_dir.clone(),
            config_override: Some(config),
            format: false,
            crate_filter: Some(crate_filter),
            ..GenerateOptions::default()
        })?;
    } else {
        generate_swift_bindings(SwiftBindingsOptions {
            generate_swift_sources: true,
            generate_headers: true,
            generate_modulemap: false,
            source: library,
            out_dir: out_dir.clone(),
            config: Some(config),
            ..SwiftBindingsOptions::default()
        })?;
        // The generated files make three Swift modules, each above the one
        // before: AmuxValues, AmuxAppCore (what the apps' cores show and
        // take) and AmuxBridge. Some of AmuxAppCore's names are AmuxValues'
        // too, so the last, which calls with both, names what it uses of it.
        let values = "import AmuxValues\n";
        let bridge = format!(
            "{values}\
             import enum AmuxAppCore.DeskIntent\n\
             import enum AmuxAppCore.HostNews\n\
             import func AmuxAppCore.FfiConverterTypeDeskChanges_lift\n\
             import func AmuxAppCore.FfiConverterTypeDeskIntent_lower\n\
             import func AmuxAppCore.FfiConverterTypeHostNews_lower\n\
             import func AmuxAppCore.uniffiEnsureAppCoreInitialized\n\
             import func AmuxAppCore.uniffiEnsureAppDeskInitialized\n\
             import struct AmuxAppCore.DeskChanges\n\
             import enum AmuxAppCore.PhoneIntent\n\
             import func AmuxAppCore.FfiConverterTypePhoneChanges_lift\n\
             import func AmuxAppCore.FfiConverterTypePhoneConfig_lower\n\
             import func AmuxAppCore.FfiConverterTypePhoneIntent_lower\n\
             import func AmuxAppCore.uniffiEnsureAppPhoneInitialized\n\
             import struct AmuxAppCore.PhoneChanges\n\
             import struct AmuxAppCore.PhoneConfig\n"
        );
        for (file, imports) in [
            ("AmuxAppCore.swift", values),
            ("AmuxAppDesk.swift", values),
            ("AmuxAppPhone.swift", values),
            ("AmuxBridge.swift", &bridge),
        ] {
            let path = out_dir.join(file);
            let content = fs::read_to_string(&path)?;
            fs::write(&path, format!("{imports}{content}"))?;
        }
        // Emit a single Clang modulemap covering every header so Swift sees
        // one unified RustBuffer/RustCallStatus definition across them.
        let mut modulemap = String::from("module AmuxAppFFI {\n");
        for header in [
            "AmuxWireFFI.h",
            "AmuxUiStateFFI.h",
            "AmuxUiViewFFI.h",
            "AmuxAppValuesFFI.h",
            "AmuxAppCoreFFI.h",
            "AmuxAppDeskFFI.h",
            "AmuxAppPhoneFFI.h",
            "AmuxBridgeFFI.h",
        ] {
            if out_dir.join(header).exists() {
                modulemap.push_str(&format!("    header \"{header}\"\n"));
            }
        }
        modulemap.push_str("    export *\n}\n");
        fs::write(out_dir.join("module.modulemap"), modulemap)?;
    }
    quicken_swift_reading(&out_dir)
}

/// Reads numbers and bytes straight from the buffer. UniFFI 0.33 copies each
/// through `Data.copyBytes`, generic code of Foundation's that looks its types
/// up again on every call: a large review page is half a million numbers, and
/// took most of its opening to read.
fn quicken_swift_reading(out_dir: &Utf8PathBuf) -> Result<()> {
    const SLOW: [(&str, &str); 2] = [
        (
            "    if T.self == UInt8.self {
        let value = reader.data[reader.offset]
        reader.offset += 1
        return value as! T
    }
    var value: T = 0
    let _ = withUnsafeMutableBytes(of: &value, { reader.data.copyBytes(to: $0, from: range)})
    reader.offset = range.upperBound
    return value.bigEndian
",
            "    let value = reader.data.withUnsafeBytes {
        $0.loadUnaligned(fromByteOffset: range.lowerBound, as: T.self)
    }
    reader.offset = range.upperBound
    return value.bigEndian
",
        ),
        (
            "    var value = [UInt8](repeating: 0, count: count)
    value.withUnsafeMutableBufferPointer({ buffer in
        reader.data.copyBytes(to: buffer, from: range)
    })
    reader.offset = range.upperBound
    return value
",
            "    let value = reader.data.withUnsafeBytes { [UInt8]($0[range]) }
    reader.offset = range.upperBound
    return value
",
        ),
    ];
    for entry in out_dir.read_dir_utf8()? {
        let path = entry?.into_path();
        if path.extension() != Some("swift") {
            continue;
        }
        let mut source = fs::read_to_string(&path)?;
        for (slow, quick) in SLOW {
            if !source.contains(slow) {
                bail!("{path} no longer reads a buffer as UniFFI 0.33 does");
            }
            source = source.replace(slow, quick);
        }
        fs::write(&path, source)?;
    }
    Ok(())
}

fn run_swift_modulemap(args: &[String]) -> Result<()> {
    let name = flag(args, "--name")?;
    let headers = flag(args, "--headers")?;
    let out = PathBuf::from(flag(args, "--out")?);

    let mut content = format!("module {name} {{\n");
    for header in headers.split(',').filter(|h| !h.is_empty()) {
        content.push_str(&format!("    header \"{header}\"\n"));
    }
    content.push_str("    export *\n}\n");
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&out, content)?;
    Ok(())
}

fn run_kotlin(args: &[String]) -> Result<()> {
    let library = Utf8PathBuf::from(flag(args, "--library")?);
    let config = Utf8PathBuf::from(flag(args, "--config")?);
    let out_dir = Utf8PathBuf::from(flag(args, "--out")?);
    let crate_filter = opt_flag(args, "--crate");
    let reexport_values = opt_flag(args, "--reexport-values");

    fs::create_dir_all(&out_dir)?;
    generate(GenerateOptions {
        languages: vec![TargetLanguage::Kotlin],
        source: library.clone(),
        out_dir: out_dir.clone(),
        config_override: Some(config.clone()),
        format: false,
        crate_filter,
        ..GenerateOptions::default()
    })?;

    patch_kotlin_shadowing(&out_dir)?;

    if let Some(reexport_path) = reexport_values {
        write_kotlin_values_reexports(&config, &library, &PathBuf::from(reexport_path))?;
    }
    Ok(())
}

/// Fixes two Kotlin name-shadowing edge cases in UniFFI 0.33 generated sealed
/// classes where a nested variant shares a name with `kotlin.collections.List`
/// (`ProseBlock.List`) or its enclosing sealed class (`Installed.Installed`).
fn patch_kotlin_shadowing(out_dir: &Utf8PathBuf) -> Result<()> {
    let ui_view = out_dir.join("sh/amux/uiview/amux_ui_view.kt");
    if ui_view.exists() {
        let src = fs::read_to_string(&ui_view)?;
        if let Some(start) = src.find("sealed class ProseBlock {")
            && let Some(rel_end) = src[start..]
                .find("\n/**\n * @suppress\n */\npublic object FfiConverterTypeProseBlock")
        {
            let end = start + rel_end;
            let patched_block = src[start..end].replace("List<", "kotlin.collections.List<");
            let mut out = String::with_capacity(src.len() + 256);
            out.push_str(&src[..start]);
            out.push_str(&patched_block);
            out.push_str(&src[end..]);
            fs::write(&ui_view, out)?;
        }
    }
    let app_values = out_dir.join("sh/amux/appvalues/amux_values.kt");
    if app_values.exists() {
        let src = fs::read_to_string(&app_values)?;
        if let Some(start) = src.find("sealed class Installed {")
            && let Some(rel_end) = src[start..]
                .find("\n/**\n * @suppress\n */\npublic object FfiConverterTypeInstalled")
        {
            let end = start + rel_end;
            let patched_block =
                src[start..end].replace(": Installed()", ": sh.amux.appvalues.Installed()");
            let mut out = String::with_capacity(src.len() + 128);
            out.push_str(&src[..start]);
            out.push_str(&patched_block);
            out.push_str(&src[end..]);
            fs::write(&app_values, out)?;
        }
    }
    Ok(())
}

fn write_kotlin_values_reexports(
    config_path: &Utf8PathBuf,
    library: &Utf8PathBuf,
    out: &PathBuf,
) -> Result<()> {
    let mut paths = BindgenPaths::default();
    let (global_config, crate_roots_layer) = GlobalConfig::from_file(config_path)?;
    if let Some(layer) = crate_roots_layer {
        paths.add_layer(layer);
    }
    let loader = BindgenLoader::new(paths, global_config);
    let metadata = loader.load_metadata(library)?;
    let cis = loader.load_cis(library, metadata)?;

    let value_packages: BTreeMap<&str, &str> = BTreeMap::from([
        ("wire", "sh.amux.wire"),
        ("ui_state", "sh.amux.uistate"),
        ("ui_view", "sh.amux.uiview"),
        ("app_values", "sh.amux.appvalues"),
    ]);

    let mut aliases: BTreeMap<String, String> = BTreeMap::new();
    for ci in &cis {
        let Some(&pkg) = value_packages.get(ci.crate_name()) else {
            continue;
        };
        for ty in ci.iter_local_types() {
            let Some(name) = ty.name() else {
                continue;
            };
            // Skip internal custom-type projection structs and types defined in
            // sh.amux.values / sh.amux.push directly.
            if matches!(
                name,
                "BlobRefView"
                    | "AgentKeyView"
                    | "ChoiceView"
                    | "MarkdownView"
                    | "SaidData"
                    | "WantsData"
                    | "Said"
            ) {
                continue;
            }
            let kotlin_name = if ci.is_name_used_as_error(name) {
                format!("{}Exception", name.strip_suffix("Error").unwrap_or(name))
            } else {
                name.to_owned()
            };
            aliases.insert(kotlin_name.clone(), format!("{pkg}.{kotlin_name}"));
        }
    }

    let mut content = String::from(
        "// @generated by uniffi-bindgen; re-exports all UniFFI value types into sh.amux.values.\n\
         package sh.amux.values\n\n",
    );
    for (name, target) in aliases {
        content.push_str(&format!("typealias {name} = {target}\n"));
    }
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, content)?;
    Ok(())
}
