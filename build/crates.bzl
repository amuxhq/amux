# Generated from each crate's Cargo.toml by `just buckify`
# (build/checks/parity.py). Do not edit: change the manifest and run it
# again. `just parity`, in premerge, fails when this file is behind.
#
# For each crate: its version; `deps`, its [dependencies] on every
# platform; `when`, those under a `[target.'cfg(..)']` table, by the
# condition; `optional`, the optional ones each feature turns on; and
# `dev`, its [dev-dependencies]. build/rust.bzl's `cargo_deps` reads it.
CRATES = {
    "acp-protocol": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:serde",
            "//third-party/rust:serde_json"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/source-tree:source-tree"
        ]
    },
    "agent": {
        "version": "0.1.0",
        "deps": [
            "//crates/acp-protocol:acp-protocol",
            "//crates/agent-core:agent-core",
            "//crates/agent-dir:agent-dir",
            "//crates/attachments:attachments",
            "//crates/claude-protocol:claude-protocol",
            "//crates/codex-protocol:codex-protocol",
            "//crates/core-ring:core-ring",
            "//crates/git-facts:git-facts",
            "//crates/interpret:interpret",
            "//crates/journal:journal",
            "//crates/log-file:log-file",
            "//crates/os:os",
            "//crates/secret-core:secret-core",
            "//crates/sign-ins:sign-ins",
            "//crates/terminal:terminal",
            "//crates/tls:tls",
            "//crates/wire:wire",
            "//third-party/rust:anyhow",
            "//third-party/rust:base64",
            "//third-party/rust:hyper-util",
            "//third-party/rust:jiff",
            "//third-party/rust:portable-pty",
            "//third-party/rust:prost",
            "//third-party/rust:reqwest",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:sha2",
            "//third-party/rust:tempfile",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio",
            "//third-party/rust:tonic",
            "//third-party/rust:tower",
            "//third-party/rust:url",
            "//third-party/rust:uuid",
            "//third-party/rust:zeroize",
            "//third-party/rust:zstd"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/fake-website:fake-website",
            "//crates/interpret:interpret",
            "//crates/patience:patience",
            "//crates/provider-fakes:provider-fakes",
            "//crates/source-tree:source-tree",
            "//third-party/rust:futures-util",
            "//third-party/rust:tokio",
            "//third-party/rust:tonic-prost"
        ]
    },
    "agent-core": {
        "version": "0.1.0",
        "deps": [
            "//crates/core-ring:core-ring",
            "//crates/interpret:interpret",
            "//crates/wire:wire",
            "//third-party/rust:serde_json"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/interpret:interpret"
        ]
    },
    "agent-dir": {
        "version": "0.1.0",
        "deps": [
            "//crates/os:os",
            "//crates/wire:wire",
            "//third-party/rust:prost",
            "//third-party/rust:tokio",
            "//third-party/rust:tracing"
        ],
        "when": {
            "cfg(unix)": [
                "//third-party/rust:libc"
            ],
            "cfg(windows)": [
                "//third-party/rust:windows-sys"
            ]
        },
        "optional": {},
        "dev": [
            "//third-party/rust:tempfile"
        ]
    },
    "amux": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/agent:agent",
            "//crates/analytics:analytics",
            "//crates/app-core:app-core",
            "//crates/client:client",
            "//crates/git-facts:git-facts",
            "//crates/installer:installer",
            "//crates/log-file:log-file",
            "//crates/node:node",
            "//crates/os:os",
            "//crates/sandbox-guest:sandbox-guest",
            "//crates/secret-core:secret-core",
            "//crates/settings:settings",
            "//crates/terminal:terminal",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:anyhow",
            "//third-party/rust:base64",
            "//third-party/rust:clap",
            "//third-party/rust:futures-util",
            "//third-party/rust:jiff",
            "//third-party/rust:qrcode",
            "//third-party/rust:semver",
            "//third-party/rust:serde",
            "//third-party/rust:serde_ignored",
            "//third-party/rust:serde_json",
            "//third-party/rust:tokio",
            "//third-party/rust:tokio-util",
            "//third-party/rust:toml",
            "//third-party/rust:toml_edit",
            "//third-party/rust:tonic",
            "//third-party/rust:tracing",
            "//third-party/rust:tracing-subscriber",
            "//third-party/rust:uuid"
        ],
        "when": {
            "cfg(target_os = \"linux\")": [
                "//crates/vm-net:vm-net"
            ],
            "cfg(target_os = \"macos\")": [
                "//crates/mac-vm:mac-vm"
            ],
            "cfg(unix)": [
                "//crates/app-term:app-term",
                "//crates/tui:tui",
                "//crates/vm-core:vm-core",
                "//crates/vmd:vmd"
            ]
        },
        "optional": {},
        "dev": [
            "//crates/agent:agent",
            "//crates/exe-resource:exe-resource",
            "//crates/ghostty-vt:ghostty-vt",
            "//crates/journal:journal",
            "//crates/node:node",
            "//crates/os:os",
            "//crates/patience:patience",
            "//crates/provider-fakes:provider-fakes",
            "//crates/release:release",
            "//crates/source-tree:source-tree",
            "//crates/wire:wire",
            "//third-party/rust:aws-lc-rs",
            "//third-party/rust:bytes",
            "//third-party/rust:http-body-util",
            "//third-party/rust:hyper",
            "//third-party/rust:hyper-util",
            "//third-party/rust:libc",
            "//third-party/rust:portable-pty",
            "//third-party/rust:prost",
            "//third-party/rust:rcgen",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio",
            "//third-party/rust:tower",
            "//third-party/rust:uuid"
        ]
    },
    "analytics": {
        "version": "0.1.0",
        "deps": [
            "//crates/os:os",
            "//crates/tls:tls",
            "//third-party/rust:async-trait",
            "//third-party/rust:jiff",
            "//third-party/rust:reqwest",
            "//third-party/rust:semver",
            "//third-party/rust:serde_json",
            "//third-party/rust:tokio",
            "//third-party/rust:tracing",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/source-tree:source-tree",
            "//third-party/rust:tokio"
        ]
    },
    "app-bridge": {
        "version": "0.2.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/app-driver:app-driver",
            "//crates/app-embedded:app-embedded",
            "//crates/app-phone:app-phone",
            "//crates/app-values:app-values",
            "//crates/client:client",
            "//crates/node:node",
            "//crates/tls:tls",
            "//crates/ui-format:ui-format",
            "//crates/wire:wire",
            "//third-party/rust:aws-lc-rs",
            "//third-party/rust:base64",
            "//third-party/rust:futures-util",
            "//third-party/rust:jiff",
            "//third-party/rust:reqwest",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:tokio",
            "//third-party/rust:uniffi",
            "//third-party/rust:zeroize"
        ],
        "when": {
            "cfg(any(target_os = \"ios\", target_os = \"android\"))": [
                "//crates/gui:gui",
                "//crates/phone-ui:phone-ui"
            ],
            "cfg(target_os = \"android\")": [
                "//crates/gui-android:gui-android"
            ],
            "cfg(target_os = \"ios\")": [
                "//crates/guard-apple:guard-apple",
                "//crates/gui-ios:gui-ios",
                "//third-party/rust:dispatch2",
                "//third-party/rust:objc2",
                "//third-party/rust:objc2-foundation"
            ],
            "cfg(unix)": [
                "//third-party/rust:libc"
            ]
        },
        "optional": {},
        "dev": []
    },
    "app-core": {
        "version": "0.1.0",
        "deps": [
            "//crates/attachments:attachments",
            "//crates/highlight:highlight",
            "//crates/sandbox-core:sandbox-core",
            "//crates/ui-code:ui-code",
            "//crates/ui-format:ui-format",
            "//crates/ui-state:ui-state",
            "//crates/vm-core:vm-core",
            "//crates/wire:wire",
            "//third-party/rust:jiff",
            "//third-party/rust:prost",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:sha2",
            "//third-party/rust:uniffi"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/interpret:interpret",
            "//crates/source-tree:source-tree",
            "//third-party/rust:proptest"
        ]
    },
    "app-desk": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/app-test:app-test",
            "//crates/app-world:app-world",
            "//crates/ui-format:ui-format",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:prost",
            "//third-party/rust:serde_json"
        ]
    },
    "app-driver": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/client:client",
            "//crates/os:os",
            "//crates/wire:wire",
            "//third-party/rust:futures-util",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:tokio",
            "//third-party/rust:tokio-util",
            "//third-party/rust:tonic",
            "//third-party/rust:zeroize"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/app-desk:app-desk",
            "//crates/app-world:app-world",
            "//crates/net-harness:net-harness",
            "//crates/node:node",
            "//crates/patience:patience",
            "//crates/provider-fakes:provider-fakes",
            "//crates/settings:settings",
            "//crates/ui-format:ui-format",
            "//crates/ui-state:ui-state",
            "//third-party/rust:bytes",
            "//third-party/rust:http-body",
            "//third-party/rust:http-body-util",
            "//third-party/rust:prost",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio",
            "//third-party/rust:tower",
            "//third-party/rust:uuid"
        ]
    },
    "app-embedded": {
        "version": "0.2.0",
        "deps": [
            "//crates/analytics:analytics",
            "//crates/app-values:app-values",
            "//crates/client:client",
            "//crates/log-file:log-file",
            "//crates/node:node",
            "//crates/os:os",
            "//crates/settings:settings",
            "//crates/wire:wire",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio",
            "//third-party/rust:tonic",
            "//third-party/rust:tracing-subscriber",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/app-core:app-core",
            "//crates/app-driver:app-driver",
            "//crates/app-phone:app-phone",
            "//crates/net-harness:net-harness",
            "//crates/patience:patience",
            "//crates/provider-fakes:provider-fakes",
            "//crates/store:store",
            "//crates/ui-state:ui-state",
            "//third-party/rust:futures-util",
            "//third-party/rust:tempfile",
            "//third-party/rust:tracing"
        ]
    },
    "app-phone": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core",
            "//third-party/rust:uniffi"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/app-test:app-test",
            "//crates/app-world:app-world",
            "//crates/ui-format:ui-format",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:serde_json"
        ]
    },
    "app-term": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/app-test:app-test",
            "//crates/app-world:app-world",
            "//crates/ui-format:ui-format",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire"
        ]
    },
    "app-test": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "app-values": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/app-phone:app-phone",
            "//crates/wire:wire",
            "//third-party/rust:serde",
            "//third-party/rust:thiserror",
            "//third-party/rust:uniffi"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "app-world": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-core:agent-core",
            "//crates/agent:agent",
            "//crates/app-core:app-core",
            "//crates/app-driver:app-driver",
            "//crates/app-test:app-test",
            "//crates/daemon-core:daemon-core",
            "//crates/git-facts:git-facts",
            "//crates/interpret:interpret",
            "//crates/models:models",
            "//crates/node:node",
            "//crates/os:os",
            "//crates/settings:settings",
            "//crates/store:store",
            "//crates/terminal-core:terminal-core",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:futures-util",
            "//third-party/rust:prost",
            "//third-party/rust:serde_json",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/app-desk:app-desk",
            "//crates/app-phone:app-phone",
            "//crates/app-term:app-term",
            "//crates/ui-format:ui-format"
        ]
    },
    "attachments": {
        "version": "0.1.0",
        "deps": [
            "//crates/wire:wire"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:image"
        ]
    },
    "chat-bench": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/app-core:app-core",
            "//crates/app-desk:app-desk",
            "//crates/app-driver:app-driver",
            "//crates/app-term:app-term",
            "//crates/client:client",
            "//crates/net-harness:net-harness",
            "//crates/os:os",
            "//crates/test-chats:test-chats",
            "//crates/tui:tui",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:anyhow",
            "//third-party/rust:clap",
            "//third-party/rust:crossterm",
            "//third-party/rust:ratatui",
            "//third-party/rust:serde_json",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "claude-protocol": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:serde",
            "//third-party/rust:serde_json"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/source-tree:source-tree"
        ]
    },
    "client": {
        "version": "0.2.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/secret-lock:secret-lock",
            "//crates/wire:wire",
            "//third-party/rust:futures-util",
            "//third-party/rust:hyper-util",
            "//third-party/rust:prost",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio",
            "//third-party/rust:tokio-util",
            "//third-party/rust:tonic",
            "//third-party/rust:tower",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/installer:installer",
            "//crates/net-harness:net-harness",
            "//crates/patience:patience",
            "//crates/provider-fakes:provider-fakes",
            "//third-party/rust:tempfile"
        ]
    },
    "codex-protocol": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:serde",
            "//third-party/rust:serde_json"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/source-tree:source-tree"
        ]
    },
    "core-ring": {
        "version": "0.1.0",
        "deps": [
            "//crates/journal:journal",
            "//crates/os:os",
            "//crates/wire:wire",
            "//third-party/rust:postcard",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:tempfile"
        ]
    },
    "daemon-core": {
        "version": "0.1.0",
        "deps": [
            "//crates/attachments:attachments",
            "//crates/core-ring:core-ring",
            "//crates/journal:journal",
            "//crates/store:store",
            "//crates/wire:wire",
            "//crates/workspace-core:workspace-core",
            "//third-party/rust:aws-lc-rs",
            "//third-party/rust:postcard",
            "//third-party/rust:prost",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:tracing",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/journal:journal",
            "//crates/store:store",
            "//third-party/rust:tempfile"
        ]
    },
    "desk-app": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/app-desk:app-desk",
            "//crates/app-driver:app-driver",
            "//crates/client:client",
            "//crates/desk-ui:desk-ui",
            "//crates/gui:gui",
            "//crates/installer:installer",
            "//crates/os:os",
            "//crates/tls:tls",
            "//crates/wire:wire",
            "//third-party/rust:aws-lc-rs",
            "//third-party/rust:jiff",
            "//third-party/rust:png",
            "//third-party/rust:tokio"
        ],
        "when": {
            "cfg(target_os = \"macos\")": [
                "//crates/guard-apple:guard-apple",
                "//crates/gui-mac:gui-mac",
                "//third-party/rust:block2",
                "//third-party/rust:objc2",
                "//third-party/rust:objc2-app-kit",
                "//third-party/rust:objc2-foundation",
                "//third-party/rust:objc2-metric-kit",
                "//third-party/rust:objc2-user-notifications"
            ],
            "cfg(windows)": [
                "//crates/gui-windows:gui-windows",
                "//third-party/rust:serde_json",
                "//third-party/rust:windows"
            ]
        },
        "optional": {},
        "dev": []
    },
    "desk-stories": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/app-desk:app-desk",
            "//crates/app-test:app-test",
            "//crates/app-world:app-world",
            "//crates/os:os",
            "//crates/ui-format:ui-format",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:prost",
            "//third-party/rust:serde_json"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "desk-ui": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/app-desk:app-desk",
            "//crates/gui:gui",
            "//crates/ui-format:ui-format",
            "//crates/ui-parts:ui-parts",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:jiff",
            "//third-party/rust:qrcode"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/desk-stories:desk-stories",
            "//third-party/rust:serde_json"
        ]
    },
    "exe-resource": {
        "version": "0.1.0",
        "deps": [],
        "when": {},
        "optional": {},
        "dev": []
    },
    "fake-amux": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/node:node",
            "//crates/os:os",
            "//third-party/rust:tokio",
            "//third-party/rust:tracing-subscriber"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "fake-website": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:rcgen",
            "//third-party/rust:reqwest",
            "//third-party/rust:rustls",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio",
            "//third-party/rust:tokio-rustls"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "forge": {
        "version": "0.1.0",
        "deps": [
            "//crates/os:os",
            "//crates/tls:tls",
            "//third-party/rust:anyhow",
            "//third-party/rust:aws-lc-rs",
            "//third-party/rust:bytes",
            "//third-party/rust:clap",
            "//third-party/rust:futures-util",
            "//third-party/rust:jiff",
            "//third-party/rust:prost",
            "//third-party/rust:prost-types",
            "//third-party/rust:reqwest",
            "//third-party/rust:serde_json",
            "//third-party/rust:sha2",
            "//third-party/rust:tokio",
            "//third-party/rust:tonic",
            "//third-party/rust:tonic-prost",
            "//third-party/rust:tracing",
            "//third-party/rust:tracing-subscriber",
            "//third-party/rust:uuid",
            "//third-party/rust:zstd"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:http-body-util",
            "//third-party/rust:hyper",
            "//third-party/rust:hyper-util",
            "//third-party/rust:tempfile"
        ]
    },
    "ghostty-vt": {
        "version": "0.1.0",
        "deps": [],
        "when": {},
        "optional": {},
        "dev": []
    },
    "git-facts": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/os:os",
            "//crates/workspace-core:workspace-core",
            "//third-party/rust:sha2",
            "//third-party/rust:tempfile",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio",
            "//third-party/rust:tracing"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/os:os"
        ]
    },
    "guard-apple": {
        "version": "0.1.0",
        "deps": [],
        "when": {
            "cfg(target_vendor = \"apple\")": [
                "//crates/app-driver:app-driver",
                "//crates/wire:wire",
                "//third-party/rust:futures-util",
                "//third-party/rust:objc2",
                "//third-party/rust:objc2-core-foundation",
                "//third-party/rust:objc2-foundation",
                "//third-party/rust:objc2-local-authentication",
                "//third-party/rust:objc2-security",
                "//third-party/rust:tokio",
                "//third-party/rust:zeroize"
            ]
        },
        "optional": {},
        "dev": []
    },
    "gui": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:accesskit",
            "//third-party/rust:icu_segmenter",
            "//third-party/rust:parley",
            "//third-party/rust:rustc-hash",
            "//third-party/rust:swash"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "gui-android": {
        "version": "0.1.0",
        "deps": [
            "//crates/gui:gui"
        ],
        "when": {
            "cfg(target_os = \"android\")": [
                "//third-party/rust:accesskit_android",
                "//third-party/rust:jni",
                "//third-party/rust:libc",
                "//third-party/rust:memmap2"
            ]
        },
        "optional": {},
        "dev": []
    },
    "gui-apple": {
        "version": "0.1.0",
        "deps": [
            "//crates/gui:gui"
        ],
        "when": {
            "cfg(target_vendor = \"apple\")": [
                "//third-party/rust:block2",
                "//third-party/rust:memmap2",
                "//third-party/rust:objc2",
                "//third-party/rust:objc2-av-foundation",
                "//third-party/rust:objc2-core-foundation",
                "//third-party/rust:objc2-core-graphics",
                "//third-party/rust:objc2-core-media",
                "//third-party/rust:objc2-core-text",
                "//third-party/rust:objc2-foundation",
                "//third-party/rust:objc2-metal",
                "//third-party/rust:objc2-quartz-core",
                "//third-party/rust:rustc-hash"
            ]
        },
        "optional": {},
        "dev": []
    },
    "gui-ios": {
        "version": "0.1.0",
        "deps": [
            "//crates/gui:gui"
        ],
        "when": {
            "cfg(target_os = \"ios\")": [
                "//crates/gui-apple:gui-apple",
                "//third-party/rust:accesskit_ios",
                "//third-party/rust:block2",
                "//third-party/rust:objc2",
                "//third-party/rust:objc2-core-foundation",
                "//third-party/rust:objc2-foundation",
                "//third-party/rust:objc2-quartz-core",
                "//third-party/rust:objc2-ui-kit"
            ]
        },
        "optional": {},
        "dev": []
    },
    "gui-mac": {
        "version": "0.1.0",
        "deps": [
            "//crates/gui:gui"
        ],
        "when": {
            "cfg(target_os = \"macos\")": [
                "//crates/gui-apple:gui-apple",
                "//crates/page-proxy:page-proxy",
                "//third-party/rust:accesskit_macos",
                "//third-party/rust:block2",
                "//third-party/rust:dispatch2",
                "//third-party/rust:libc",
                "//third-party/rust:objc2",
                "//third-party/rust:objc2-app-kit",
                "//third-party/rust:objc2-core-foundation",
                "//third-party/rust:objc2-core-graphics",
                "//third-party/rust:objc2-foundation",
                "//third-party/rust:objc2-quartz-core",
                "//third-party/rust:objc2-web-kit"
            ]
        },
        "optional": {},
        "dev": []
    },
    "gui-windows": {
        "version": "0.1.0",
        "deps": [],
        "when": {
            "cfg(windows)": [
                "//crates/gui:gui",
                "//crates/page-proxy:page-proxy",
                "//third-party/rust:accesskit_windows",
                "//third-party/rust:webview2-com",
                "//third-party/rust:windows",
                "//third-party/rust:windows-core",
                "//third-party/rust:windows-numerics"
            ]
        },
        "optional": {},
        "dev": []
    },
    "highlight": {
        "version": "0.1.0",
        "deps": [],
        "when": {},
        "optional": {},
        "dev": []
    },
    "installer": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/os:os",
            "//crates/release:release",
            "//crates/settings:settings",
            "//crates/tls:tls",
            "//third-party/rust:reqwest",
            "//third-party/rust:semver",
            "//third-party/rust:serde_json",
            "//third-party/rust:sha2",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/provider-fakes:provider-fakes",
            "//crates/release:release",
            "//third-party/rust:serde_json",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio"
        ]
    },
    "interpret": {
        "version": "0.1.0",
        "deps": [
            "//crates/acp-protocol:acp-protocol",
            "//crates/attachments:attachments",
            "//crates/claude-protocol:claude-protocol",
            "//crates/codex-protocol:codex-protocol",
            "//crates/core-ring:core-ring",
            "//crates/preview:preview",
            "//crates/redaction:redaction",
            "//crates/secret-core:secret-core",
            "//crates/wire:wire",
            "//third-party/rust:base64",
            "//third-party/rust:jiff",
            "//third-party/rust:prost",
            "//third-party/rust:prost-types",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:sha2",
            "//third-party/rust:shell-words",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/interpret:interpret",
            "//crates/source-tree:source-tree",
            "//third-party/rust:toml"
        ]
    },
    "ios-tools": {
        "version": "0.1.0",
        "deps": [
            "//crates/source-tree:source-tree",
            "//third-party/rust:serde_json"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:tempfile"
        ]
    },
    "journal": {
        "version": "0.1.0",
        "deps": [
            "//crates/wire:wire",
            "//third-party/rust:prost"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/journal:journal",
            "//third-party/rust:tempfile"
        ]
    },
    "launch": {
        "version": "0.1.0",
        "deps": [
            "//crates/os:os"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "link-layer": {
        "version": "0.0.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/analytics:analytics",
            "//crates/core-ring:core-ring",
            "//crates/os:os",
            "//crates/path-core:path-core",
            "//crates/relay-core:relay-core",
            "//crates/socket-core:socket-core",
            "//crates/tls:tls",
            "//crates/wire:wire",
            "//third-party/rust:async-trait",
            "//third-party/rust:aws-lc-rs",
            "//third-party/rust:base64",
            "//third-party/rust:bytes",
            "//third-party/rust:futures-util",
            "//third-party/rust:hyper-util",
            "//third-party/rust:jiff",
            "//third-party/rust:prost",
            "//third-party/rust:quinn",
            "//third-party/rust:quinn-proto",
            "//third-party/rust:rcgen",
            "//third-party/rust:reqwest",
            "//third-party/rust:rustls",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:socket2",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio",
            "//third-party/rust:tokio-rustls",
            "//third-party/rust:tokio-util",
            "//third-party/rust:tonic",
            "//third-party/rust:tower",
            "//third-party/rust:tracing",
            "//third-party/rust:uuid",
            "//third-party/rust:webpki-roots",
            "//third-party/rust:zstd"
        ],
        "when": {
            "cfg(not(any(target_os = \"ios\", target_os = \"android\")))": [
                "//third-party/rust:if-addrs",
                "//third-party/rust:mdns-sd"
            ],
            "cfg(unix)": [
                "//third-party/rust:libc"
            ],
            "cfg(windows)": [
                "//third-party/rust:windows-sys"
            ]
        },
        "optional": {
            "testing": [
                "//third-party/rust:tracing-subscriber"
            ]
        },
        "dev": [
            "//crates/os:os",
            "//crates/provider-fakes:provider-fakes",
            "//crates/source-tree:source-tree",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio",
            "//third-party/rust:tracing-subscriber"
        ]
    },
    "log-file": {
        "version": "0.1.0",
        "deps": [
            "//crates/os:os"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:tempfile"
        ]
    },
    "look": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/app-desk:app-desk",
            "//crates/app-phone:app-phone",
            "//crates/app-test:app-test",
            "//crates/app-world:app-world",
            "//crates/desk-stories:desk-stories",
            "//crates/desk-ui:desk-ui",
            "//crates/gui:gui",
            "//crates/phone-stories:phone-stories",
            "//crates/phone-ui:phone-ui",
            "//crates/ui-parts:ui-parts",
            "//third-party/rust:clap",
            "//third-party/rust:jiff",
            "//third-party/rust:png"
        ],
        "when": {
            "cfg(target_os = \"macos\")": [
                "//crates/gui-mac:gui-mac"
            ]
        },
        "optional": {},
        "dev": []
    },
    "mac-vm": {
        "version": "0.1.0",
        "deps": [
            "//crates/vm-devices:vm-devices",
            "//third-party/rust:anyhow",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json"
        ],
        "when": {
            "cfg(unix)": [
                "//third-party/rust:libc",
                "//third-party/rust:socket2"
            ]
        },
        "optional": {},
        "dev": []
    },
    "models": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-core:agent-core",
            "//crates/daemon-core:daemon-core",
            "//crates/interpret:interpret",
            "//crates/journal:journal",
            "//crates/path-core:path-core",
            "//crates/provider-script:provider-script",
            "//crates/relay-core:relay-core",
            "//crates/release:release",
            "//crates/sandbox-core:sandbox-core",
            "//crates/shared-values:shared-values",
            "//crates/socket-core:socket-core",
            "//crates/store:store",
            "//crates/supervisor-core:supervisor-core",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//crates/workspace-core:workspace-core",
            "//third-party/rust:prost",
            "//third-party/rust:rusqlite",
            "//third-party/rust:serde_json",
            "//third-party/rust:stateright",
            "//third-party/rust:tempfile",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "net-harness": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/client:client",
            "//crates/daemon-core:daemon-core",
            "//crates/journal:journal",
            "//crates/node:node",
            "//crates/os:os",
            "//crates/patience:patience",
            "//crates/provider-fakes:provider-fakes",
            "//crates/release:release",
            "//crates/sandbox-fakes:sandbox-fakes",
            "//crates/settings:settings",
            "//crates/store:store",
            "//crates/test-chats:test-chats",
            "//crates/wire:wire",
            "//third-party/rust:bytes",
            "//third-party/rust:futures-util",
            "//third-party/rust:http-body-util",
            "//third-party/rust:hyper",
            "//third-party/rust:hyper-util",
            "//third-party/rust:jiff",
            "//third-party/rust:prost",
            "//third-party/rust:quinn",
            "//third-party/rust:rcgen",
            "//third-party/rust:rustls",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:tempfile",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio",
            "//third-party/rust:toml",
            "//third-party/rust:tonic",
            "//third-party/rust:tower",
            "//third-party/rust:tracing",
            "//third-party/rust:tracing-subscriber",
            "//third-party/rust:uuid",
            "//third-party/rust:zstd"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/analytics:analytics",
            "//crates/app-core:app-core",
            "//crates/app-desk:app-desk",
            "//crates/app-driver:app-driver",
            "//crates/app-phone:app-phone",
            "//crates/fake-website:fake-website",
            "//crates/interpret:interpret",
            "//crates/sandbox-core:sandbox-core",
            "//crates/sandbox-providers:sandbox-providers",
            "//crates/ui-format:ui-format",
            "//crates/ui-state:ui-state",
            "//crates/vm-core:vm-core",
            "//third-party/rust:async-trait",
            "//third-party/rust:zeroize"
        ]
    },
    "node": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/analytics:analytics",
            "//crates/attachments:attachments",
            "//crates/core-ring:core-ring",
            "//crates/daemon-core:daemon-core",
            "//crates/git-facts:git-facts",
            "//crates/highlight:highlight",
            "//crates/journal:journal",
            "//crates/link-layer:link-layer",
            "//crates/log-file:log-file",
            "//crates/os:os",
            "//crates/redaction:redaction",
            "//crates/release:release",
            "//crates/sandbox-core:sandbox-core",
            "//crates/sandbox-guest:sandbox-guest",
            "//crates/sandbox-providers:sandbox-providers",
            "//crates/secret-core:secret-core",
            "//crates/settings:settings",
            "//crates/shared-values:shared-values",
            "//crates/sign-ins:sign-ins",
            "//crates/store:store",
            "//crates/tls:tls",
            "//crates/vm-core:vm-core",
            "//crates/wire:wire",
            "//third-party/rust:async-trait",
            "//third-party/rust:aws-lc-rs",
            "//third-party/rust:base64",
            "//third-party/rust:bytes",
            "//third-party/rust:futures-util",
            "//third-party/rust:hpke",
            "//third-party/rust:http-body",
            "//third-party/rust:hyper-util",
            "//third-party/rust:jiff",
            "//third-party/rust:prost",
            "//third-party/rust:quinn",
            "//third-party/rust:rcgen",
            "//third-party/rust:reqwest",
            "//third-party/rust:rustls",
            "//third-party/rust:semver",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:sha2",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio",
            "//third-party/rust:tokio-rustls",
            "//third-party/rust:toml",
            "//third-party/rust:toml_edit",
            "//third-party/rust:tonic",
            "//third-party/rust:tonic-prost",
            "//third-party/rust:tower",
            "//third-party/rust:tracing",
            "//third-party/rust:uuid",
            "//third-party/rust:zstd"
        ],
        "when": {
            "cfg(not(any(target_os = \"ios\", target_os = \"android\")))": [
                "//crates/installer:installer",
                "//crates/supervisor-core:supervisor-core"
            ],
            "cfg(unix)": [
                "//third-party/rust:libc"
            ],
            "cfg(windows)": [
                "//third-party/rust:windows-sys"
            ]
        },
        "optional": {},
        "dev": [
            "//crates/app-core:app-core",
            "//crates/interpret:interpret",
            "//crates/journal:journal",
            "//crates/link-layer:link-layer",
            "//crates/node:node",
            "//crates/patience:patience",
            "//crates/provider-fakes:provider-fakes",
            "//crates/release:release",
            "//crates/replay-support:replay-support",
            "//crates/sandbox-fakes:sandbox-fakes",
            "//crates/source-tree:source-tree",
            "//crates/ui-format:ui-format",
            "//third-party/rust:prost-types",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio",
            "//third-party/rust:tracing-subscriber"
        ]
    },
    "os": {
        "version": "0.1.0",
        "deps": [],
        "when": {
            "cfg(unix)": [
                "//third-party/rust:libc"
            ],
            "cfg(windows)": [
                "//third-party/rust:windows-sys"
            ]
        },
        "optional": {
            "async": [
                "//third-party/rust:tokio"
            ]
        },
        "dev": [
            "//third-party/rust:portable-pty",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio"
        ]
    },
    "page-proxy": {
        "version": "0.1.0",
        "deps": [
            "//crates/gui:gui",
            "//third-party/rust:if-addrs"
        ],
        "when": {
            "cfg(windows)": [
                "//third-party/rust:windows-sys"
            ]
        },
        "optional": {},
        "dev": []
    },
    "path-core": {
        "version": "0.1.0",
        "deps": [
            "//crates/core-ring:core-ring",
            "//crates/wire:wire"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "patience": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:tokio"
        ]
    },
    "phone-stories": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/app-phone:app-phone",
            "//crates/app-test:app-test",
            "//crates/app-world:app-world",
            "//crates/ui-format:ui-format",
            "//crates/wire:wire",
            "//third-party/rust:serde_json",
            "//third-party/rust:uniffi"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "phone-ui": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/app-phone:app-phone",
            "//crates/gui:gui",
            "//crates/ui-format:ui-format",
            "//crates/ui-parts:ui-parts",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/phone-stories:phone-stories",
            "//third-party/rust:jiff"
        ]
    },
    "preview": {
        "version": "0.1.0",
        "deps": [
            "//crates/attachments:attachments",
            "//crates/wire:wire",
            "//third-party/rust:pulldown-cmark"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "provider-fakes": {
        "version": "0.1.0",
        "deps": [
            "//crates/acp-protocol:acp-protocol",
            "//crates/claude-protocol:claude-protocol",
            "//crates/codex-protocol:codex-protocol",
            "//crates/os:os",
            "//crates/provider-script:provider-script",
            "//third-party/rust:base64",
            "//third-party/rust:jiff",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:tempfile",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/source-tree:source-tree"
        ]
    },
    "provider-script": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "qualification": {
        "version": "0.1.0",
        "deps": [
            "//crates/link-layer:link-layer",
            "//crates/net-harness:net-harness",
            "//crates/node:node",
            "//crates/os:os",
            "//crates/provider-fakes:provider-fakes",
            "//crates/redaction:redaction",
            "//crates/source-tree:source-tree",
            "//crates/tls:tls",
            "//crates/wire:wire",
            "//third-party/rust:anyhow",
            "//third-party/rust:jiff",
            "//third-party/rust:quinn",
            "//third-party/rust:rcgen",
            "//third-party/rust:rustls",
            "//third-party/rust:semver",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:sha2",
            "//third-party/rust:thiserror",
            "//third-party/rust:tokio",
            "//third-party/rust:tokio-rustls",
            "//third-party/rust:tonic",
            "//third-party/rust:tracing-subscriber",
            "//third-party/rust:uuid"
        ],
        "when": {
            "cfg(unix)": [
                "//third-party/rust:libc"
            ]
        },
        "optional": {},
        "dev": [
            "//crates/agent-dir:agent-dir",
            "//crates/attachments:attachments",
            "//crates/client:client",
            "//crates/interpret:interpret",
            "//crates/os:os",
            "//crates/ui-state:ui-state",
            "//third-party/rust:futures-util",
            "//third-party/rust:hyper-util",
            "//third-party/rust:prost",
            "//third-party/rust:tempfile",
            "//third-party/rust:tower",
            "//third-party/rust:unicode-width"
        ]
    },
    "redaction": {
        "version": "0.1.0",
        "deps": [
            "//crates/wire:wire",
            "//third-party/rust:gethostname",
            "//third-party/rust:prost",
            "//third-party/rust:prost-types",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:unicode-width"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "relay-core": {
        "version": "0.1.0",
        "deps": [
            "//crates/core-ring:core-ring",
            "//crates/wire:wire",
            "//third-party/rust:serde"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "release": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:aws-lc-rs",
            "//third-party/rust:base64",
            "//third-party/rust:semver",
            "//third-party/rust:serde",
            "//third-party/rust:sha2",
            "//third-party/rust:thiserror",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "replay-support": {
        "version": "0.1.0",
        "deps": [
            "//crates/core-ring:core-ring",
            "//crates/daemon-core:daemon-core",
            "//crates/interpret:interpret",
            "//crates/journal:journal",
            "//crates/models:models",
            "//crates/provider-fakes:provider-fakes",
            "//crates/relay-core:relay-core",
            "//crates/source-tree:source-tree",
            "//crates/store:store",
            "//crates/supervisor-core:supervisor-core",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:jiff",
            "//third-party/rust:prost",
            "//third-party/rust:prost-types",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:tempfile",
            "//third-party/rust:thiserror",
            "//third-party/rust:zstd"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/interpret:interpret",
            "//crates/net-harness:net-harness",
            "//third-party/rust:postcard",
            "//third-party/rust:tokio",
            "//third-party/rust:uuid"
        ]
    },
    "sandbox-core": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:serde"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "sandbox-fakes": {
        "version": "0.1.0",
        "deps": [
            "//crates/sandbox-core:sandbox-core",
            "//crates/sandbox-providers:sandbox-providers",
            "//crates/tls:tls",
            "//crates/vm-core:vm-core",
            "//crates/wire:wire",
            "//third-party/rust:anyhow",
            "//third-party/rust:async-trait",
            "//third-party/rust:futures-util",
            "//third-party/rust:http-body-util",
            "//third-party/rust:hyper",
            "//third-party/rust:hyper-util",
            "//third-party/rust:semver",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio",
            "//third-party/rust:tonic",
            "//third-party/rust:tower"
        ],
        "when": {
            "cfg(unix)": [
                "//crates/vmd:vmd"
            ]
        },
        "optional": {},
        "dev": [
            "//crates/provider-fakes:provider-fakes",
            "//third-party/rust:base64",
            "//third-party/rust:jiff"
        ]
    },
    "sandbox-guest": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/git-facts:git-facts",
            "//crates/os:os",
            "//crates/sandbox-core:sandbox-core",
            "//crates/sign-ins:sign-ins",
            "//crates/wire:wire",
            "//crates/workspace-core:workspace-core",
            "//third-party/rust:prost",
            "//third-party/rust:serde_json",
            "//third-party/rust:sha2",
            "//third-party/rust:tokio",
            "//third-party/rust:tracing"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:tempfile"
        ]
    },
    "sandbox-providers": {
        "version": "0.1.0",
        "deps": [
            "//crates/sandbox-core:sandbox-core",
            "//crates/tls:tls",
            "//crates/wire:wire",
            "//third-party/rust:async-trait",
            "//third-party/rust:base64",
            "//third-party/rust:jiff",
            "//third-party/rust:reqwest",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:sha2",
            "//third-party/rust:tonic",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "secret-core": {
        "version": "0.1.0",
        "deps": [
            "//crates/wire:wire",
            "//third-party/rust:apollo-parser",
            "//third-party/rust:base64",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:thiserror",
            "//third-party/rust:url",
            "//third-party/rust:zeroize"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:proptest"
        ]
    },
    "secret-lock": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:hpke",
            "//third-party/rust:thiserror",
            "//third-party/rust:zeroize"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:proptest"
        ]
    },
    "settings": {
        "version": "0.1.0",
        "deps": [
            "//crates/os:os",
            "//crates/wire:wire",
            "//third-party/rust:serde",
            "//third-party/rust:serde_ignored",
            "//third-party/rust:thiserror",
            "//third-party/rust:toml",
            "//third-party/rust:toml_edit"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:tempfile"
        ]
    },
    "shared-values": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:rusqlite",
            "//third-party/rust:thiserror"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:tempfile"
        ]
    },
    "shot": {
        "version": "0.4.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/app-desk:app-desk",
            "//crates/app-term:app-term",
            "//crates/app-test:app-test",
            "//crates/app-world:app-world",
            "//crates/os:os",
            "//crates/provider-script:provider-script",
            "//crates/settings:settings",
            "//crates/source-tree:source-tree",
            "//crates/tui:tui",
            "//crates/ui-format:ui-format",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:clap",
            "//third-party/rust:crossterm",
            "//third-party/rust:fontdue",
            "//third-party/rust:jiff",
            "//third-party/rust:png",
            "//third-party/rust:prost",
            "//third-party/rust:ratatui",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:tempfile",
            "//third-party/rust:thiserror"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "sign-ins": {
        "version": "0.1.0",
        "deps": [
            "//crates/wire:wire",
            "//third-party/rust:base64",
            "//third-party/rust:jiff",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "simnet": {
        "version": "0.1.0",
        "deps": [
            "//crates/daemon-core:daemon-core",
            "//crates/interpret:interpret",
            "//crates/models:models",
            "//crates/net-harness:net-harness",
            "//crates/node:node",
            "//crates/provider-fakes:provider-fakes",
            "//crates/source-tree:source-tree",
            "//crates/store:store",
            "//crates/wire:wire",
            "//third-party/rust:futures-util",
            "//third-party/rust:prost",
            "//third-party/rust:tempfile",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:tokio",
            "//third-party/rust:tonic"
        ]
    },
    "socket-core": {
        "version": "0.1.0",
        "deps": [
            "//crates/path-core:path-core",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "source-tree": {
        "version": "0.1.0",
        "deps": [],
        "when": {},
        "optional": {},
        "dev": []
    },
    "store": {
        "version": "0.1.0",
        "deps": [
            "//crates/wire:wire",
            "//third-party/rust:prost",
            "//third-party/rust:rusqlite",
            "//third-party/rust:thiserror"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/source-tree:source-tree",
            "//crates/store:store",
            "//third-party/rust:tempfile"
        ]
    },
    "supervisor-core": {
        "version": "0.1.0",
        "deps": [
            "//crates/core-ring:core-ring",
            "//crates/release:release",
            "//third-party/rust:semver",
            "//third-party/rust:serde",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "terminal": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/os:os",
            "//crates/terminal-core:terminal-core",
            "//crates/wire:wire",
            "//third-party/rust:portable-pty",
            "//third-party/rust:prost",
            "//third-party/rust:tokio",
            "//third-party/rust:tracing",
            "//third-party/rust:tracing-subscriber"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:tempfile"
        ]
    },
    "terminal-core": {
        "version": "0.1.0",
        "deps": [
            "//crates/ghostty-vt:ghostty-vt",
            "//crates/wire:wire",
            "//third-party/rust:tracing"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "test-chats": {
        "version": "0.1.0",
        "deps": [
            "//crates/provider-script:provider-script",
            "//third-party/rust:jiff",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "testnet": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/net-harness:net-harness",
            "//crates/node:node",
            "//crates/os:os",
            "//crates/provider-fakes:provider-fakes",
            "//crates/source-tree:source-tree",
            "//crates/test-chats:test-chats",
            "//third-party/rust:anyhow",
            "//third-party/rust:base64",
            "//third-party/rust:clap",
            "//third-party/rust:jiff",
            "//third-party/rust:regex",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio",
            "//third-party/rust:tracing-subscriber",
            "//third-party/rust:unicode-width",
            "//third-party/rust:uuid"
        ],
        "when": {
            "cfg(unix)": [
                "//crates/shot:shot",
                "//crates/tui:tui"
            ]
        },
        "optional": {},
        "dev": []
    },
    "tls": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:reqwest",
            "//third-party/rust:rustls",
            "//third-party/rust:webpki-roots"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "tui": {
        "version": "0.5.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/app-driver:app-driver",
            "//crates/app-term:app-term",
            "//crates/attachments:attachments",
            "//crates/client:client",
            "//crates/os:os",
            "//crates/settings:settings",
            "//crates/ui-code:ui-code",
            "//crates/ui-format:ui-format",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:anyhow",
            "//third-party/rust:arboard",
            "//third-party/rust:aws-lc-rs",
            "//third-party/rust:base64",
            "//third-party/rust:crossterm",
            "//third-party/rust:futures-util",
            "//third-party/rust:image",
            "//third-party/rust:jiff",
            "//third-party/rust:png",
            "//third-party/rust:qrcode",
            "//third-party/rust:ratatui",
            "//third-party/rust:ratatui-image",
            "//third-party/rust:serde_json",
            "//third-party/rust:tempfile",
            "//third-party/rust:tokio",
            "//third-party/rust:unicode-segmentation",
            "//third-party/rust:unicode-width"
        ],
        "when": {
            "cfg(unix)": [
                "//third-party/rust:libc",
                "//third-party/rust:signal-hook"
            ]
        },
        "optional": {},
        "dev": [
            "//crates/app-core:app-core",
            "//crates/app-world:app-world",
            "//crates/shot:shot",
            "//crates/source-tree:source-tree",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:crossterm"
        ]
    },
    "ui-code": {
        "version": "0.1.0",
        "deps": [
            "//crates/highlight:highlight",
            "//crates/ui-format:ui-format"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "ui-format": {
        "version": "0.1.0",
        "deps": [
            "//crates/attachments:attachments",
            "//crates/preview:preview",
            "//crates/wire:wire",
            "//third-party/rust:pulldown-cmark",
            "//third-party/rust:serde",
            "//third-party/rust:uniffi"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:serde_json"
        ]
    },
    "ui-parts": {
        "version": "0.1.0",
        "deps": [
            "//crates/app-core:app-core",
            "//crates/gui:gui",
            "//crates/ui-code:ui-code",
            "//crates/ui-format:ui-format",
            "//crates/ui-state:ui-state",
            "//crates/wire:wire",
            "//third-party/rust:image",
            "//third-party/rust:jiff"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "ui-state": {
        "version": "0.5.0",
        "deps": [
            "//crates/wire:wire",
            "//third-party/rust:prost",
            "//third-party/rust:serde",
            "//third-party/rust:uniffi"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//third-party/rust:proptest",
            "//third-party/rust:serde_json"
        ]
    },
    "uniffi-bindgen": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:anyhow",
            "//third-party/rust:camino",
            "//third-party/rust:uniffi_bindgen"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "vm-core": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:serde"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "vm-devices": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:sha2"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "vm-net": {
        "version": "0.1.0",
        "deps": [
            "//crates/vm-devices:vm-devices",
            "//third-party/rust:anyhow",
            "//third-party/rust:tokio",
            "//third-party/rust:tracing"
        ],
        "when": {
            "cfg(unix)": [
                "//third-party/rust:libc",
                "//third-party/rust:socket2"
            ]
        },
        "optional": {},
        "dev": []
    },
    "vmd": {
        "version": "0.1.0",
        "deps": [
            "//crates/agent-dir:agent-dir",
            "//crates/installer:installer",
            "//crates/os:os",
            "//crates/release:release",
            "//crates/tls:tls",
            "//crates/vm-core:vm-core",
            "//crates/vm-devices:vm-devices",
            "//crates/wire:wire",
            "//third-party/rust:anyhow",
            "//third-party/rust:base64",
            "//third-party/rust:futures-util",
            "//third-party/rust:hyper-util",
            "//third-party/rust:reqwest",
            "//third-party/rust:semver",
            "//third-party/rust:serde",
            "//third-party/rust:serde_json",
            "//third-party/rust:sha2",
            "//third-party/rust:tokio",
            "//third-party/rust:tonic",
            "//third-party/rust:tower",
            "//third-party/rust:tracing",
            "//third-party/rust:tracing-subscriber",
            "//third-party/rust:zstd"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/release:release"
        ]
    },
    "wire": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:base64",
            "//third-party/rust:prost",
            "//third-party/rust:prost-types",
            "//third-party/rust:serde",
            "//third-party/rust:sha2",
            "//third-party/rust:tracing",
            "//third-party/rust:uniffi",
            "//third-party/rust:uuid"
        ],
        "when": {},
        "optional": {
            "default": [
                "//third-party/rust:tonic",
                "//third-party/rust:tonic-prost"
            ],
            "grpc": [
                "//third-party/rust:tonic",
                "//third-party/rust:tonic-prost"
            ]
        },
        "dev": []
    },
    "workspace-core": {
        "version": "0.1.0",
        "deps": [
            "//third-party/rust:glob",
            "//third-party/rust:serde"
        ],
        "when": {},
        "optional": {},
        "dev": []
    },
    "xtask": {
        "version": "0.1.0",
        "deps": [
            "//crates/exe-resource:exe-resource",
            "//crates/os:os",
            "//crates/release:release",
            "//crates/source-tree:source-tree",
            "//third-party/rust:base64",
            "//third-party/rust:proc-macro2",
            "//third-party/rust:protoc-bin-vendored",
            "//third-party/rust:semver",
            "//third-party/rust:serde_json",
            "//third-party/rust:syn",
            "//third-party/rust:tonic-prost-build"
        ],
        "when": {},
        "optional": {},
        "dev": [
            "//crates/os:os",
            "//third-party/rust:tempfile"
        ]
    }
}
