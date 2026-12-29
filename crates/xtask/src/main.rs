mod credentials;
mod mac;
mod platform_check;
mod release;
mod signing;
mod windows_app;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    match std::env::args().nth(1).as_deref() {
        Some("codegen") => codegen(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("codegen-forge") => codegen_re(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("platform-check") => {
            platform_check::main(&std::env::args().skip(2).collect::<Vec<_>>())
        }
        Some("release") => release::main(&std::env::args().skip(2).collect::<Vec<_>>()),
        _ => {
            eprintln!(
                "usage: xtask <codegen [--contract DIR] [--internal DIR] [--out DIR]|codegen-forge [--out DIR]|platform-check [--list] [--root DIR] [--tracked FILE]|release <key generate --file PATH|cut VERSION [--rehearse [--no-notarize]]|deploy VERSION [--channel C] [--rollout N] [--key-file PATH]|build-nova VERSION --out DIR|build-macos VERSION --out DIR|publish-nightly VERSION --commit SHA --from DIR...|pull-nightly --to FILE|pull-stable --to FOLDER>>"
            );
            std::process::exit(2);
        }
    }
}

/// Wire structs exported directly as UniFFI records across the phone bridge.
/// (`BlobRef` uses a custom UniFFI projection in `wire/src/uniffi_bridge.rs`.)
const UNIFFI_RECORDS: &[&str] = &[
    "amux.v1.AgentSettings",
    "amux.v1.Catalogue",
    "amux.v1.ChangeTotals",
    "amux.v1.OfferedCommand",
    "amux.v1.OfferedMode",
    "amux.v1.OfferedModel",
    "amux.v1.OfferedPermission",
    "amux.v1.OfferedSkill",
    "amux.v1.PageComment",
    "amux.v1.PageElement",
    "amux.v1.PageReview",
];

/// Wire prost enums exported directly as UniFFI enums across the phone bridge.
const UNIFFI_ENUMS: &[&str] = &[
    "amux.v1.BackgroundKind",
    "amux.v1.BoundaryKind",
    "amux.v1.EnvelopeKind",
    "amux.v1.Filing",
    "amux.v1.Kind",
    "amux.v1.Platform",
    "amux.v1.ReviewStatus",
    "amux.v1.RouteKind",
    "amux.v1.SendState",
    "amux.v1.SignInState",
];

/// Wire types a view value holds.
const VIEW_VALUES: &[&str] = &[
    "amux.v1.BackgroundKind",
    "amux.v1.BlobRef",
    "amux.v1.BoundaryKind",
    "amux.v1.Catalogue",
    "amux.v1.ChangeTotals",
    "amux.v1.Checkout",
    "amux.v1.Empty",
    "amux.v1.EnvelopeKind",
    "amux.v1.Filing",
    "amux.v1.Folder",
    "amux.v1.FolderKind",
    "amux.v1.Kind",
    "amux.v1.OfferedCommand",
    "amux.v1.OfferedSkill",
    "amux.v1.AgentSettings",
    "amux.v1.OfferedMode",
    "amux.v1.OfferedModel",
    "amux.v1.OfferedPermission",
    "amux.v1.PageComment",
    "amux.v1.PageElement",
    "amux.v1.PageReview",
    "amux.v1.Platform",
    "amux.v1.ReviewStatus",
    "amux.v1.RouteKind",
    "amux.v1.SendState",
    "amux.v1.SignInState",
];

/// The proto files of the public contract, relative to `proto/` at the
/// repository's root.
const PROTO_FILES: &[&str] = &[
    "amux/v1/error.proto",
    "amux/v1/link.proto",
    "amux/v1/usage.proto",
    "amux/v1/terminal.proto",
    "amux/v1/records.proto",
    "amux/v1/chat.proto",
    "amux/v1/inventory.proto",
    "amux/v1/dump.proto",
    "amux/v1/session.proto",
    "amux/v1/caller.proto",
    "amux/v1/inventory_service.proto",
    "amux/v1/session_service.proto",
    "amux/v1/draft_service.proto",
    "amux/v1/agent_service.proto",
    "amux/v1/host_service.proto",
    "amux/v1/review.proto",
    "amux/v1/review_service.proto",
    "amux/v1/file_service.proto",
    "amux/v1/terminal_service.proto",
    "amux/v1/terminal_process.proto",
    "amux/v1/tunnel_service.proto",
    "amux/v1/machine_service.proto",
    "amux/v1/sandbox.proto",
    "amux/v1/sandbox_control_service.proto",
    "amux/v1/sandbox_service.proto",
    "amux/v1/shared_values.proto",
    "amux/v1/secret_service.proto",
    "amux/v1/approval.proto",
    "amux/v1/approval_service.proto",
    "amux/v1/peer_service.proto",
    "amux/v1/installation_service.proto",
    "amux/v1/profile_admin_service.proto",
    "amux/v1/pairing_service.proto",
    "amux/v1/agent_process.proto",
    "amux/v1/claude.proto",
    "amux/v1/codex.proto",
    "amux/v1/acp.proto",
    "google/rpc/code.proto",
    "google/rpc/status.proto",
    "google/rpc/error_details.proto",
];

/// The proto files outside the contract's promises, relative to
/// `crates/wire/proto/`: what a client writes into a dump, read only by the
/// build that wrote it, and the shapes of experiments, which may change in
/// any release.
const INTERNAL_PROTO_FILES: &[&str] = &["amux/dump/session.proto"];

/// Regenerates the committed protobuf code under
/// `crates/wire/src/generated/` from `proto/` and `crates/wire/proto/`.
///
/// The output is committed rather than built in `OUT_DIR` so that the
/// generated Rust is an ordinary tracked input — visible to git, review,
/// rust-analyzer, and every build cache — and so building amux needs no
/// protoc. CI regenerates and fails if the committed output is stale.
///
/// `--contract`, `--internal` and `--out` name the two schema directories
/// and the output directory elsewhere, and AMUX_PROTOC a protoc beside its
/// release's `include/`: Buck2 generates into its own output this way
/// (`//crates/wire:protobuf`), with the protoc it fetched, since the
/// vendored crate's copy exists only where Cargo unpacked it.
fn codegen(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let xtask_dir = source_tree::crate_dir!();
    let crates = xtask_dir.parent().expect("xtask lives under crates/");
    let wire_dir = crates.join("wire");
    let mut contract_dir = crates
        .parent()
        .expect("crates/ lives in the repository")
        .join("proto");
    let mut internal_dir = wire_dir.join("proto");
    let mut out_dir = wire_dir.join("src/generated");
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .map(std::path::PathBuf::from)
            .ok_or(format!("{flag} needs a directory"))?;
        match flag.as_str() {
            "--contract" => contract_dir = value,
            "--internal" => internal_dir = value,
            "--out" => out_dir = value,
            _ => return Err(format!("codegen: unknown option {flag}").into()),
        }
    }
    std::fs::create_dir_all(&out_dir)?;

    let (protoc, include) = match std::env::var_os("AMUX_PROTOC") {
        Some(protoc) => {
            let protoc = std::path::PathBuf::from(protoc);
            let include = protoc
                .parent()
                .and_then(std::path::Path::parent)
                .ok_or("AMUX_PROTOC names a protoc under a release's bin/")?
                .join("include");
            (protoc, include)
        }
        None => (
            protoc_bin_vendored::protoc_bin_path()?,
            protoc_bin_vendored::include_path()?,
        ),
    };
    // SAFETY: set before any codegen work and never mutated again; xtask is a
    // short-lived single-threaded process. A pinned protoc (the vendored one, or
    // the same release Buck2 fetched) keeps the output independent of
    // whatever protoc the host has installed.
    unsafe {
        std::env::set_var("PROTOC", protoc);
    }

    // Type names let code that walks an encoded message by its descriptor,
    // such as the dump redactor, find the descriptor of a generated type.
    let mut config = tonic_prost_build::Config::new();
    config.enable_type_names();
    // A detail packed as Any names its type by URL, gRPC's richer error
    // model's way.
    config.type_name_domain(["."], "type.googleapis.com");
    // The wire values the chat views carry to the phone serialize, with
    // schemas behind the `schema` feature, so the Swift mirrors are generated
    // from these definitions without compiling schemars for every wire user.
    for path in VIEW_VALUES {
        config.type_attribute(path, "#[derive(serde::Serialize, serde::Deserialize)]");
    }
    // An interpreter's checkpoint keeps the line its agent's row says.
    for path in ["amux.v1.AgentStatus.line", "amux.v1.StepLine"] {
        config.type_attribute(path, "#[derive(serde::Serialize, serde::Deserialize)]");
    }
    for path in UNIFFI_RECORDS {
        config.type_attribute(path, "#[derive(uniffi::Record)]");
    }
    for path in UNIFFI_ENUMS {
        config.type_attribute(path, "#[derive(uniffi::Enum)]");
    }
    // A notice is rare and a status is moved through every step, so the
    // notice's room is taken only when there is one.
    config.boxed(".amux.v1.AgentStatus.notice");
    // The store's records hold a snapshot by value beside much smaller
    // items, and a client's session messages an inventory row beside
    // smaller events, so their status sits behind a pointer to keep each
    // message small.
    config.boxed(".amux.v1.Snapshot.status");
    config.boxed(".amux.v1.Agent.status");
    // Boxed on Snapshot to match Snapshot.status and keep Snapshot compact.
    config.boxed(".amux.v1.Snapshot.capabilities");
    // Few messages are what came of a request to the person, and every frame
    // and item is as large as the largest.
    config.boxed(".amux.v1.Envelope.body.outcome");
    config.boxed(".amux.v1.AgentMessage.outcome");
    // Every agent row carries its git facts, and the store's records hold
    // rows by value, so the checkout's room is taken only when there is one.
    config.boxed(".amux.v1.Git.checkout");
    // Secrets: wire prints each without its value.
    config.skip_debug([
        ".amux.v1.SharedValue",
        ".amux.v1.SharedSignIn",
        ".amux.v1.SharedSignIn.sign_in",
        ".amux.v1.SharedSignIn.Variables",
        ".amux.v1.SharedSandboxProvider",
        ".amux.v1.SharedFile",
        ".amux.v1.SharedSecret",
        ".amux.v1.SealedVault",
        ".amux.v1.CloudToken",
        ".amux.v1.GivenSecret",
        ".amux.v1.ConnectSandboxProviderRequest",
        ".amux.v1.SetFileRequest",
        ".amux.v1.SetUpSandboxServerRequest",
        ".amux.v1.SignInForSandboxesRequest",
        ".amux.v1.SignInProgramRequest",
    ]);
    // Maps that appear in core checkpoints/rings encode in key order, so a
    // message with one encodes to the same bytes every time.
    config.btree_map([
        ".amux.v1.Agent.experimental",
        ".amux.v1.AgentSpec.experimental",
        ".amux.v1.AgentSpec.provider_env",
        ".amux.v1.Attachment.experimental",
        ".amux.v1.CreateAgentRequest.experimental",
        ".amux.v1.DeleteAgentRequest.experimental",
        ".amux.v1.HostEntry.experimental",
        ".amux.v1.Prompt.experimental",
        ".amux.v1.PromptInput.experimental",
        ".amux.v1.RunCommand.env",
        ".amux.v1.PromptSubmission.experimental",
        ".amux.v1.QueuedInput.experimental",
        ".amux.v1.SharedSignIn.Variables.values",
        ".amux.v1.Snapshot.experimental",
    ]);
    // prost derives neither for a message with a map or with one that has one,
    // though a BTreeMap of strings and bytes is both; rows are compared and
    // hashed.
    for path in [
        "amux.v1.Agent",
        "amux.v1.AgentApprovals",
        "amux.v1.ApprovalRequest",
        "amux.v1.ApprovalRequest.wants",
        "amux.v1.RunCommand",
        "amux.v1.UseWebsite",
    ] {
        config.type_attribute(path, "#[derive(Eq, Hash)]");
    }
    config.type_attribute("amux.v1.PageReview", "#[derive(Eq)]");
    tonic_prost_build::configure()
        // Keep generated clients, but omit tonic's `connect(uri)`
        // constructors: every client is built on a channel its caller dials
        // through its own connector (a local socket or an amux channel).
        .build_transport(false)
        // The services need tonic and through it tokio; the messages need
        // neither, so the cores that only speak the messages leave the
        // services out.
        .client_mod_attribute(".", "#[cfg(feature = \"grpc\")]")
        .server_mod_attribute(".", "#[cfg(feature = \"grpc\")]")
        .file_descriptor_set_path(out_dir.join("amux.v1.bin"))
        .out_dir(&out_dir)
        .compile_with_config(
            config,
            &PROTO_FILES
                .iter()
                .map(|file| contract_dir.join(file))
                .chain(
                    INTERNAL_PROTO_FILES
                        .iter()
                        .map(|file| internal_dir.join(file)),
                )
                .collect::<Vec<_>>(),
            // The protoc release's own include directory holds the
            // well-known types the googleapis files import.
            &[contract_dir, internal_dir, include],
        )?;
    Ok(())
}

/// Regenerates the committed REAPI v2 protobuf bindings under
/// `crates/forge/src/proto/`.
fn codegen_re(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let xtask_dir = source_tree::crate_dir!();
    let crates = xtask_dir.parent().expect("xtask lives under crates/");
    let root = crates.parent().expect("crates/ lives in the repository");
    let contract_dir = root.join("proto");
    let re_proto_dir = crates.join("forge/proto");
    let mut out_dir = crates.join("forge/src/proto");
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .map(std::path::PathBuf::from)
            .ok_or(format!("{flag} needs a directory"))?;
        match flag.as_str() {
            "--out" => out_dir = value,
            _ => return Err(format!("codegen-forge: unknown option {flag}").into()),
        }
    }
    std::fs::create_dir_all(&out_dir)?;

    let (protoc, include) = match std::env::var_os("AMUX_PROTOC") {
        Some(protoc) => {
            let protoc = std::path::PathBuf::from(protoc);
            let include = protoc
                .parent()
                .and_then(std::path::Path::parent)
                .ok_or("AMUX_PROTOC names a protoc under a release's bin/")?
                .join("include");
            (protoc, include)
        }
        None => (
            protoc_bin_vendored::protoc_bin_path()?,
            protoc_bin_vendored::include_path()?,
        ),
    };
    // SAFETY: set before any codegen work and never mutated again; xtask is a
    // short-lived single-threaded process.
    unsafe {
        std::env::set_var("PROTOC", protoc);
    }

    let mut config = tonic_prost_build::Config::new();
    config.enable_type_names();
    config.type_name_domain(["."], "type.googleapis.com");
    let files = [
        re_proto_dir.join("build/bazel/semver/semver.proto"),
        re_proto_dir.join("google/longrunning/operations.proto"),
        re_proto_dir.join("google/bytestream/bytestream.proto"),
        re_proto_dir.join("build/bazel/remote/execution/v2/remote_execution.proto"),
        contract_dir.join("google/rpc/status.proto"),
    ];
    tonic_prost_build::configure()
        .build_transport(true)
        .out_dir(&out_dir)
        .compile_with_config(config, &files, &[re_proto_dir, contract_dir, include])?;
    Ok(())
}
