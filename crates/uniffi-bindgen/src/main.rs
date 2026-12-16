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
            source: library.clone(),
            out_dir: out_dir.clone(),
            config_override: Some(config.clone()),
            format: false,
            crate_filter: Some(crate_filter),
            ..GenerateOptions::default()
        })?;
    } else {
        generate_swift_bindings(SwiftBindingsOptions {
            generate_swift_sources: true,
            generate_headers: true,
            generate_modulemap: false,
            source: library.clone(),
            out_dir: out_dir.clone(),
            config: Some(config.clone()),
            ..SwiftBindingsOptions::default()
        })?;
        // The generated files make three Swift modules, each above the one
        // before: AmuxAppCore (wire, ui-state, ui-format, app-core, app-desk,
        // app-phone), AmuxValues (legacy app-values records plus typealias
        // re-exports of non-colliding AmuxAppCore types), and AmuxBridge.
        // AmuxBridge imports AmuxAppCore whole and imports only the specific
        // AmuxValues declarations it uses, so AmuxValues's typealias re-exports
        // never collide with AmuxAppCore's nominal types in `[T]()` expressions.
        let values_path = out_dir.join("AmuxAppValues.swift");
        let values_src = fs::read_to_string(&values_path)?;
        fs::write(&values_path, format!("import AmuxAppCore\n{values_src}"))?;

        let bridge_path = out_dir.join("AmuxBridge.swift");
        let bridge_src = fs::read_to_string(&bridge_path)?;
        let bridge_imports = swift_selective_imports(&values_src, &bridge_src, "AmuxValues");
        fs::write(
            &bridge_path,
            format!("import AmuxAppCore\n{bridge_imports}{bridge_src}"),
        )?;
        // Emit a single Clang modulemap covering every header so Swift sees
        // one unified RustBuffer/RustCallStatus definition across them.
        let mut modulemap = String::from("module AmuxAppFFI {\n");
        for header in [
            "AmuxWireFFI.h",
            "AmuxUiStateFFI.h",
            "AmuxUiFormatFFI.h",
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
    quicken_swift_reading(&out_dir)?;
    if opt_flag(args, "--crate").is_none() {
        write_swift_values_reexports(&config, &library, &out_dir.join("ValuesReexports.swift"))?;
    }
    Ok(())
}

/// Re-exports every non-colliding type from `AmuxAppCore` (`wire`, `ui_state`,
/// `ui_format`, `app_core`) through `AmuxValues` via `public typealias` so
/// Swift files importing `AmuxValues` keep working while legacy `app-values`
/// records remain unambiguous until Checkpoint 7 removes them.
fn write_swift_values_reexports(
    config_path: &Utf8PathBuf,
    library: &Utf8PathBuf,
    out: &Utf8PathBuf,
) -> Result<()> {
    let mut paths = BindgenPaths::default();
    let (global_config, crate_roots_layer) = GlobalConfig::from_file(config_path)?;
    if let Some(layer) = crate_roots_layer {
        paths.add_layer(layer);
    }
    let loader = BindgenLoader::new(paths, global_config);
    let metadata = loader.load_metadata(library)?;
    let cis = loader.load_cis(library, metadata)?;

    let mut local_values: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for ci in &cis {
        if ci.crate_name() == "app_values" {
            for ty in ci.iter_local_types() {
                if let Some(name) = ty.name() {
                    local_values.insert(name.to_owned());
                }
            }
        }
    }

    let mut aliases: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for ci in &cis {
        if !matches!(
            ci.crate_name(),
            "wire" | "ui_state" | "ui_format" | "app_core"
        ) {
            continue;
        }
        for ty in ci.iter_local_types() {
            let Some(name) = ty.name() else {
                continue;
            };
            if matches!(
                name,
                "BlobRefView"
                    | "AgentKeyView"
                    | "ChoiceView"
                    | "MarkdownView"
                    | "SaidData"
                    | "WantsData"
                    | "Said"
                    | "ByteKey"
                    | "Appearance"
                    | "LiveWork"
                    | "Section"
                    | "Urgent"
                    | "UsagePage"
            ) || local_values.contains(name)
            {
                continue;
            }
            aliases.insert(name.to_owned());
        }
    }

    let mut content = String::from(
        "// @generated by uniffi-bindgen; re-exports non-colliding AmuxAppCore types into AmuxValues.\n\
         import AmuxAppCore\n\n",
    );
    for name in aliases {
        content.push_str(&format!("public typealias {name} = AmuxAppCore.{name}\n"));
    }
    fs::write(out, content)?;
    Ok(())
}

/// Emits `import <kind> <module>.<name>` lines for every top-level public
/// declaration in `provider_src` whose identifier appears in `consumer_src`.
fn swift_selective_imports(provider_src: &str, consumer_src: &str, module: &str) -> String {
    let mut decls: std::collections::BTreeSet<(String, String)> = std::collections::BTreeSet::new();
    for line in provider_src.lines() {
        let stripped = line.strip_prefix("@Sendable ").unwrap_or(line);
        for (prefix, kind) in [
            ("public struct ", "struct"),
            ("public enum ", "enum"),
            ("public class ", "class"),
            ("public protocol ", "protocol"),
            ("public typealias ", "typealias"),
            ("public func ", "func"),
        ] {
            if let Some(rest) = stripped.strip_prefix(prefix) {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() && consumer_src.contains(&name) {
                    decls.insert((kind.to_owned(), name));
                }
            }
        }
    }
    let mut out = String::new();
    for (kind, name) in decls {
        out.push_str(&format!("import {kind} {module}.{name}\n"));
    }
    out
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
    let ui_format = out_dir.join("sh/amux/uiformat/amux_ui_format.kt");
    if ui_format.exists() {
        let src = fs::read_to_string(&ui_format)?;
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
            fs::write(&ui_format, out)?;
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
        ("ui_format", "sh.amux.uiformat"),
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
