//! Which language a piece of code is in: from a fence's language word, or
//! from a file's path and first line. Only these tables decide it; nothing
//! guesses from the code itself, because a guess that is wrong colours a
//! block worse than drawing it plain.

/// A language the crate colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Language {
    Rust,
    Swift,
    TypeScript,
    Tsx,
    JavaScript,
    Python,
    Go,
    /// Bash, and the shells and transcripts close enough to read as it.
    Shell,
    Json,
    Yaml,
    Toml,
    C,
    Cpp,
    Java,
    Kotlin,
    Html,
    Css,
    Markdown,
    /// A unified diff: added and removed lines.
    Diff,
    // New code & schema languages
    Sql,
    Ruby,
    Protobuf,
    Zig,
    CSharp,
    Php,
    Lua,
    Elixir,
    Scala,
    GraphQL,
    Hcl,
    Nix,
    Makefile,
    // New data, config & markup languages
    Xml,
    Dockerfile,
    Ini,
}

impl Language {
    /// Every language, in a fixed order.
    pub const ALL: [Language; 35] = [
        Language::Rust,
        Language::Swift,
        Language::TypeScript,
        Language::Tsx,
        Language::JavaScript,
        Language::Python,
        Language::Go,
        Language::Shell,
        Language::Json,
        Language::Yaml,
        Language::Toml,
        Language::C,
        Language::Cpp,
        Language::Java,
        Language::Kotlin,
        Language::Html,
        Language::Css,
        Language::Markdown,
        Language::Diff,
        Language::Sql,
        Language::Ruby,
        Language::Protobuf,
        Language::Zig,
        Language::CSharp,
        Language::Php,
        Language::Lua,
        Language::Elixir,
        Language::Scala,
        Language::GraphQL,
        Language::Hcl,
        Language::Nix,
        Language::Makefile,
        Language::Xml,
        Language::Dockerfile,
        Language::Ini,
    ];

    /// The language's canonical lowercase name, one [`Language::from_fence`]
    /// reads back, so it can stand for the language wherever a word must.
    pub fn name(self) -> &'static str {
        match self {
            Language::Rust => "rust",
            Language::Swift => "swift",
            Language::TypeScript => "typescript",
            Language::Tsx => "tsx",
            Language::JavaScript => "javascript",
            Language::Python => "python",
            Language::Go => "go",
            Language::Shell => "bash",
            Language::Json => "json",
            Language::Yaml => "yaml",
            Language::Toml => "toml",
            Language::C => "c",
            Language::Cpp => "cpp",
            Language::Java => "java",
            Language::Kotlin => "kotlin",
            Language::Html => "html",
            Language::Css => "css",
            Language::Markdown => "markdown",
            Language::Diff => "diff",
            Language::Sql => "sql",
            Language::Ruby => "ruby",
            Language::Protobuf => "protobuf",
            Language::Zig => "zig",
            Language::CSharp => "csharp",
            Language::Php => "php",
            Language::Lua => "lua",
            Language::Elixir => "elixir",
            Language::Scala => "scala",
            Language::GraphQL => "graphql",
            Language::Hcl => "hcl",
            Language::Nix => "nix",
            Language::Makefile => "makefile",
            Language::Xml => "xml",
            Language::Dockerfile => "dockerfile",
            Language::Ini => "ini",
        }
    }

    /// The language a fence's info string names. Only its first word
    /// counts (`rust,ignore`, `python {.numberLines}`), in any case. The
    /// words are the languages' names, their usual file extensions and the
    /// other names agents write; anything else is drawn plain.
    pub fn from_fence(info: &str) -> Option<Language> {
        let word = info
            .trim_start()
            .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
            .next()?
            .trim_start_matches('.')
            .to_ascii_lowercase();
        Some(match word.as_str() {
            "rust" | "rs" => Language::Rust,
            "swift" => Language::Swift,
            "typescript" | "ts" | "mts" | "cts" => Language::TypeScript,
            "tsx" => Language::Tsx,
            "javascript" | "js" | "mjs" | "cjs" | "jsx" | "node" => Language::JavaScript,
            "python" | "py" | "python3" | "py3" | "pyi" => Language::Python,
            "go" | "golang" => Language::Go,
            // A console transcript is mostly commands; its output lines
            // read as words, which is how bash colours them anyway.
            "bash" | "sh" | "shell" | "zsh" | "ksh" | "dash" | "console" | "shellscript"
            | "shell-session" => Language::Shell,
            "json" | "jsonc" | "json5" | "jsonl" => Language::Json,
            "yaml" | "yml" => Language::Yaml,
            "toml" => Language::Toml,
            "c" | "h" => Language::C,
            "cpp" | "c++" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Language::Cpp,
            "java" => Language::Java,
            "kotlin" | "kt" | "kts" => Language::Kotlin,
            "html" | "htm" | "xhtml" => Language::Html,
            "css" | "scss" | "less" => Language::Css,
            "markdown" | "md" => Language::Markdown,
            "diff" | "patch" | "udiff" => Language::Diff,
            "sql" | "postgres" | "postgresql" | "pgsql" | "sqlite" | "mysql" | "plsql" => {
                Language::Sql
            }
            "ruby" | "rb" => Language::Ruby,
            "protobuf" | "proto" => Language::Protobuf,
            "zig" | "zon" => Language::Zig,
            "csharp" | "cs" | "c#" => Language::CSharp,
            "php" => Language::Php,
            "lua" => Language::Lua,
            "elixir" | "ex" | "exs" => Language::Elixir,
            "scala" | "sc" => Language::Scala,
            "graphql" | "gql" => Language::GraphQL,
            "hcl" | "terraform" | "tf" | "tfvars" => Language::Hcl,
            "nix" => Language::Nix,
            "makefile" | "make" | "mk" => Language::Makefile,
            "xml" | "svg" | "plist" | "xsl" | "xslt" | "xsd" => Language::Xml,
            "dockerfile" | "docker" => Language::Dockerfile,
            "ini" | "cfg" | "conf" | "dotenv" | "env" | "properties" => Language::Ini,
            _ => return None,
        })
    }

    /// The language of a file from its path alone: its name for the few
    /// files known by name, else its extension.
    pub fn from_path(path: &str) -> Option<Language> {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let by_name = match name {
            ".bashrc" | ".bash_profile" | ".bash_aliases" | ".bash_logout" | ".profile"
            | ".zshrc" | ".zshenv" | ".zprofile" | ".zlogin" | "PKGBUILD" => Some(Language::Shell),
            "Cargo.lock" => Some(Language::Toml),
            "Makefile" | "GNUmakefile" | "makefile" => Some(Language::Makefile),
            "Dockerfile" | "Containerfile" => Some(Language::Dockerfile),
            "Rakefile" | "Gemfile" => Some(Language::Ruby),
            ".env" | ".editorconfig" | ".gitconfig" => Some(Language::Ini),
            _ if name.starts_with("Dockerfile.") || name.starts_with("Containerfile.") => {
                Some(Language::Dockerfile)
            }
            _ if name.starts_with(".env.") => Some(Language::Ini),
            _ => None,
        };
        if by_name.is_some() {
            return by_name;
        }
        // A leading dot names a hidden file, not an extension.
        let (stem, extension) = name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        Some(match extension.to_ascii_lowercase().as_str() {
            "rs" => Language::Rust,
            "swift" => Language::Swift,
            "ts" | "mts" | "cts" => Language::TypeScript,
            "tsx" => Language::Tsx,
            "js" | "mjs" | "cjs" | "jsx" => Language::JavaScript,
            "py" | "pyi" | "pyw" => Language::Python,
            "go" => Language::Go,
            "sh" | "bash" | "zsh" | "ksh" => Language::Shell,
            "json" | "jsonc" | "json5" | "jsonl" => Language::Json,
            "yaml" | "yml" => Language::Yaml,
            "toml" => Language::Toml,
            "c" | "h" => Language::C,
            "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "h++" => Language::Cpp,
            "java" => Language::Java,
            "kt" | "kts" => Language::Kotlin,
            "html" | "htm" | "xhtml" => Language::Html,
            "css" | "scss" | "less" => Language::Css,
            "md" | "markdown" => Language::Markdown,
            "diff" | "patch" => Language::Diff,
            "sql" => Language::Sql,
            "rb" | "rake" | "gemspec" => Language::Ruby,
            "proto" => Language::Protobuf,
            "zig" | "zon" => Language::Zig,
            "cs" => Language::CSharp,
            "php" => Language::Php,
            "lua" => Language::Lua,
            "ex" | "exs" => Language::Elixir,
            "scala" | "sc" => Language::Scala,
            "graphql" | "gql" => Language::GraphQL,
            "hcl" | "tf" | "tfvars" => Language::Hcl,
            "nix" => Language::Nix,
            "mk" => Language::Makefile,
            "xml" | "svg" | "plist" | "xsl" | "xslt" | "xsd" | "csproj" | "vcxproj" => {
                Language::Xml
            }
            "dockerfile" => Language::Dockerfile,
            "ini" | "cfg" | "env" | "properties" => Language::Ini,
            _ => return None,
        })
    }

    /// The language a script's `#!` line runs it in: the interpreter's
    /// name, read through `env` and its options, without a version suffix
    /// (`python3.12` is Python).
    pub fn from_shebang(line: &str) -> Option<Language> {
        let rest = line.strip_prefix("#!")?;
        let mut words = rest.split_whitespace();
        let mut program = basename(words.next()?);
        if program == "env" {
            program = basename(words.find(|word| !word.starts_with('-') && !word.contains('='))?);
        }
        let program = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        Some(match program {
            "sh" | "bash" | "zsh" | "ksh" | "dash" | "ash" => Language::Shell,
            // `uv run --script` runs a Python file with its inline metadata.
            "python" | "pypy" | "uv" => Language::Python,
            "node" | "nodejs" => Language::JavaScript,
            "deno" | "bun" | "ts-node" | "tsx" => Language::TypeScript,
            "swift" => Language::Swift,
            "kotlin" => Language::Kotlin,
            "ruby" => Language::Ruby,
            "php" => Language::Php,
            "lua" | "luajit" => Language::Lua,
            "elixir" => Language::Elixir,
            _ => return None,
        })
    }

    /// The language of a file: its path first, then the `#!` line its
    /// content starts with, for the scripts that carry no extension.
    pub fn from_file(path: &str, content: &str) -> Option<Language> {
        Language::from_path(path).or_else(|| Language::from_shebang(content.lines().next()?))
    }
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::Language::{self, *};

    #[test]
    fn fence_words_pick_through_the_alias_table() {
        for (word, language) in [
            ("rust", Rust),
            ("rs", Rust),
            ("rust,ignore", Rust),
            ("Rust", Rust),
            (" rust", Rust),
            ("swift", Swift),
            ("ts", TypeScript),
            ("typescript", TypeScript),
            ("tsx", Tsx),
            ("js", JavaScript),
            ("mjs", JavaScript),
            ("cjs", JavaScript),
            ("jsx", JavaScript),
            ("py", Python),
            ("python3", Python),
            ("python {.numberLines}", Python),
            ("go", Go),
            ("golang", Go),
            ("bash", Shell),
            ("sh", Shell),
            ("zsh", Shell),
            ("console", Shell),
            ("shell", Shell),
            ("json", Json),
            ("jsonc", Json),
            ("yml", Yaml),
            ("yaml", Yaml),
            ("toml", Toml),
            ("c", C),
            ("h", C),
            ("cpp", Cpp),
            ("c++", Cpp),
            ("hpp", Cpp),
            ("java", Java),
            ("kotlin", Kotlin),
            ("kt", Kotlin),
            ("kts", Kotlin),
            ("html", Html),
            ("css", Css),
            ("md", Markdown),
            ("markdown", Markdown),
            ("diff", Diff),
            ("patch", Diff),
            ("sql", Sql),
            ("postgres", Sql),
            ("ruby", Ruby),
            ("rb", Ruby),
            ("proto", Protobuf),
            ("protobuf", Protobuf),
            ("zig", Zig),
            ("cs", CSharp),
            ("c#", CSharp),
            ("csharp", CSharp),
            ("php", Php),
            ("lua", Lua),
            ("elixir", Elixir),
            ("ex", Elixir),
            ("scala", Scala),
            ("graphql", GraphQL),
            ("gql", GraphQL),
            ("hcl", Hcl),
            ("terraform", Hcl),
            ("tf", Hcl),
            ("nix", Nix),
            ("makefile", Makefile),
            ("make", Makefile),
            ("xml", Xml),
            ("svg", Xml),
            ("dockerfile", Dockerfile),
            ("docker", Dockerfile),
            ("ini", Ini),
            ("dotenv", Ini),
        ] {
            assert_eq!(
                Language::from_fence(word),
                Some(language),
                "fence word {word:?}"
            );
        }
        for word in ["", "text", "plaintext", "mermaid", "csv", "log"] {
            assert_eq!(Language::from_fence(word), None, "fence word {word:?}");
        }
    }

    #[test]
    fn every_name_reads_back_as_its_language() {
        for language in Language::ALL {
            assert_eq!(Language::from_fence(language.name()), Some(language));
        }
    }

    #[test]
    fn paths_pick_by_extension_or_known_name() {
        for (path, language) in [
            ("crates/highlight/src/lib.rs", Rust),
            ("App/Sources/View.swift", Swift),
            ("web/index.ts", TypeScript),
            ("web/App.tsx", Tsx),
            ("web/main.mjs", JavaScript),
            ("tools/run.py", Python),
            ("cmd/main.go", Go),
            ("scripts/install.sh", Shell),
            ("package.json", Json),
            (".github/workflows/ci.yml", Yaml),
            ("Cargo.toml", Toml),
            ("Cargo.lock", Toml),
            ("src/parser.c", C),
            ("include/api.h", C),
            ("src/scanner.cc", Cpp),
            ("Main.java", Java),
            ("app/src/Main.kt", Kotlin),
            ("build.gradle.kts", Kotlin),
            ("docs/index.html", Html),
            ("site/style.css", Css),
            ("README.md", Markdown),
            ("fix.patch", Diff),
            ("SHOUTING.RS", Rust),
            ("windows\\path\\main.go", Go),
            ("home/.zshrc", Shell),
            ("query.sql", Sql),
            ("app/models/user.rb", Ruby),
            ("Rakefile", Ruby),
            ("proto/amux/v1/api.proto", Protobuf),
            ("src/main.zig", Zig),
            ("Program.cs", CSharp),
            ("index.php", Php),
            ("init.lua", Lua),
            ("lib/app.ex", Elixir),
            ("Main.scala", Scala),
            ("schema.graphql", GraphQL),
            ("infra/main.tf", Hcl),
            ("flake.nix", Nix),
            ("Makefile", Makefile),
            ("build/rules.mk", Makefile),
            ("icon.svg", Xml),
            ("Dockerfile", Dockerfile),
            ("Dockerfile.prod", Dockerfile),
            (".env", Ini),
            (".env.local", Ini),
            ("config.ini", Ini),
        ] {
            assert_eq!(Language::from_path(path), Some(language), "path {path:?}");
        }
        for path in ["LICENSE", ".gitignore", "notes.txt", "archive.tar.gz"] {
            assert_eq!(Language::from_path(path), None, "path {path:?}");
        }
    }

    #[test]
    fn shebangs_pick_the_interpreter() {
        for (line, language) in [
            ("#!/bin/sh", Shell),
            ("#!/bin/bash -e", Shell),
            ("#!/usr/bin/env bash", Shell),
            ("#!/usr/bin/env zsh", Shell),
            ("#!/usr/bin/env python3", Python),
            ("#!/usr/bin/python3.12", Python),
            ("#!/usr/bin/env -S uv run --script", Python),
            ("#!/usr/bin/env node", JavaScript),
            ("#!/usr/bin/env -S deno run --allow-read", TypeScript),
            ("#!/usr/bin/env -i PATH=/bin bash", Shell),
            ("#! /bin/sh", Shell),
            ("#!/usr/bin/env kotlin", Kotlin),
            ("#!/usr/bin/env ruby", Ruby),
            ("#!/usr/bin/env php", Php),
            ("#!/usr/bin/env lua", Lua),
            ("#!/usr/bin/env elixir", Elixir),
        ] {
            assert_eq!(
                Language::from_shebang(line),
                Some(language),
                "shebang {line:?}"
            );
        }
        for line in [
            "#!/usr/bin/env perl",
            "#!/usr/bin/env",
            "# a comment",
            "bash",
            "",
        ] {
            assert_eq!(Language::from_shebang(line), None, "shebang {line:?}");
        }
    }

    #[test]
    fn a_file_reads_its_extension_before_its_shebang() {
        assert_eq!(
            Language::from_file("bin/tool", "#!/usr/bin/env python3\nprint(1)\n"),
            Some(Python)
        );
        assert_eq!(
            Language::from_file("bin/tool.sh", "#!/usr/bin/env python3\n"),
            Some(Shell)
        );
        assert_eq!(Language::from_file("bin/tool", "print(1)\n"), None);
        assert_eq!(Language::from_file("bin/tool", ""), None);
    }
}
