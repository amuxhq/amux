#!/usr/bin/env python3
"""Check iOS string catalogues against copy rules and flag unreviewed SwiftUI UI copy.

Matches Android's UI-scoped approach (apps/android/tools/strings_lint.py):

- Validates `Localizable.xcstrings` (and `DebugCopy.xcstrings` when present):
  well-formed JSON with unique keys, English string units, non-empty comments,
  and mechanical punctuation rules from docs/IOS_COPY.md.
- Scans shipping iOS Swift sources (excluding `Amux/Debug/`, `AmuxTestSupport/`,
  `AmuxMacScreens/`, and generated files) for user-facing SwiftUI copy calls
  (`Text("...")`, `Label("...", ...)`, `Button("...", ...)`, `.navigationTitle("...")`,
  `.accessibilityLabel("...")`, etc.), checking both the literal and any fallback
  word literals inside string interpolations.
- Ignores pure symbol/interpolation templates with no words (`"%@"`, `"+%@"`, `"⋯"`).
- Non-copy exemptions in `apps/apple/Tools/noncopy.json` bind to `(file, literal)`
  rather than exact surrounding source lines, so reformatting Swift never breaks CI.
"""

from collections import Counter
from dataclasses import dataclass
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[3]
CATALOGUE = Path("apps/apple/Amux/Resources/Localizable.xcstrings")
DEBUG_CATALOGUE = Path(
    "apps/apple/Packages/AmuxTestSupport/Sources/AmuxTestSupport/Resources/DebugCopy.xcstrings")
EXEMPTIONS = Path("apps/apple/Tools/noncopy.json")

# UI constructors, view modifiers, and explicit localization calls whose
# copy argument is user-facing copy.
UI_CALL_END = re.compile(
    r"(?:"
    r"(?<![A-Za-z0-9_.])(?:Text|Label|Button|Toggle|Section|Picker|TextField|SecureField|"
    r"NavigationLink|ContentUnavailableView|"
    r"AmuxLabel|FieldRowView|AmuxMenuItem|UIAlertController|UIAlertAction)\s*\("
    r"|\.(?:navigationTitle|accessibilityLabel|accessibilityHint|accessibilityValue|"
    r"alert|confirmationDialog)\s*\("
    r")$"
)


def _in_ui_first_arg(source: str, start: int) -> bool:
    """Return True when the string literal at `start` sits inside a user-facing
    copy argument of a UI call or `String(localized:)` (including both arms of
    a ternary like `cond ? "A" : "B"`), without matching non-copy arguments
    such as `systemImage: "gear"` or `identifier: "chat.send"`."""
    window_start = max(0, start - 240)
    prefix = source[window_start:start]
    # Walk backwards to find the innermost unclosed `(` before `start`,
    # tracking whether we crossed a top-level `,` (meaning arg >= 2).
    depth = 0
    saw_comma = False
    open_pos = -1
    last_comma = -1
    i = len(prefix) - 1
    while i >= 0:
        ch = prefix[i]
        if ch == ")":
            depth += 1
        elif ch == "(":
            if depth == 0:
                open_pos = i
                break
            depth -= 1
        elif ch == "," and depth == 0:
            if not saw_comma:
                last_comma = i
            saw_comma = True
        i -= 1
    if open_pos < 0:
        return False
    after_open = prefix[open_pos + 1 :]
    if saw_comma:
        # Check named UIKit copy arguments after the first parameter, e.g.
        # `AmuxButton(identifier: "x", label: "Send")` or `UIAlertController(title: "A", message: "B")`.
        after_comma = prefix[last_comma + 1 :]
        named = re.match(r"^\s*([A-Za-z_][A-Za-z0-9_]*)\s*:", after_comma)
        if not named:
            return False
        arg_name = named.group(1)
        callee = prefix[: open_pos + 1]
        if arg_name == "label" and re.search(
            r"(?<![A-Za-z0-9_.])(?:AmuxButton|AmuxMenuButton)\s*\($", callee
        ):
            return True
        if arg_name == "message" and re.search(
            r"(?<![A-Za-z0-9_.])UIAlertController\s*\($", callee
        ):
            return True
        return False
    # Check if the `(` (plus optional `localized:`) matches UI_CALL.
    if re.match(r"^\s*localized\s*:", after_open):
        return bool(re.search(r"(?<![A-Za-z0-9_.])String\s*$", prefix[:open_pos]))
    # Reject named non-copy labels on the first arg (e.g. `Label(systemImage:)` or `Text(date, format:)`).
    label = re.match(r"^\s*([A-Za-z_][A-Za-z0-9_]*)\s*:", after_open)
    if label and label.group(1) not in ("verbatim", "title", "text"):
        return False
    return bool(UI_CALL_END.search(prefix[: open_pos + 1]))


@dataclass(frozen=True)
class Literal:
    line: int
    start: int
    source: str
    key: str
    in_ui: bool


def literals(source: str) -> list[Literal]:
    """Read Swift comments, ordinary/raw/multiline strings and interpolation.

    Marks each literal with `in_ui=True` when it (or an enclosing interpolated
    string) is the copy argument of a SwiftUI UI constructor or modifier.
    """
    found: list[Literal] = []

    def scan(i: int, interpolation: bool = False, parent_ui: bool = False) -> int:
        depth = 0
        while i < len(source):
            if source.startswith("//", i):
                end = source.find("\n", i)
                i = len(source) if end < 0 else end
                continue
            if source.startswith("/*", i):
                nesting = 1
                i += 2
                while nesting and i < len(source):
                    if source.startswith("/*", i):
                        nesting += 1
                        i += 2
                    elif source.startswith("*/", i):
                        nesting -= 1
                        i += 2
                    else:
                        i += 1
                if nesting:
                    raise ValueError("unterminated block comment")
                continue
            match = re.match(r'(#+)?("""|")', source[i:]) if source[i] in '#"' else None
            if match:
                start = i
                in_ui = parent_ui or _in_ui_first_arg(source, start)
                hashes, quote = match.groups()
                hashes = hashes or ""
                i += len(match[0])
                end = quote + hashes
                escape = "\\" + hashes
                parts: list[str] = []
                while i < len(source) and not source.startswith(end, i):
                    if source.startswith(escape + "(", i):
                        i = scan(i + len(escape) + 1, interpolation=True, parent_ui=in_ui)
                        parts.append("%@")
                    elif source.startswith(escape, i):
                        i += len(escape)
                        if i >= len(source):
                            raise ValueError("unterminated escape")
                        char = source[i]
                        if source.startswith("u{", i):
                            close = source.find("}", i + 2)
                            if close < 0:
                                raise ValueError("unterminated Unicode escape")
                            parts.append(chr(int(source[i + 2:close], 16)))
                            i = close + 1
                        elif char == "\n":
                            i += 1
                            while i < len(source) and source[i] in " \t":
                                i += 1
                        else:
                            escapes = {"n": "\n", "r": "\r", "t": "\t", "0": "\0",
                                       '"': '"', "'": "'", "\\": "\\"}
                            if char not in escapes:
                                raise ValueError(f"unsupported Swift escape: {char!r}")
                            parts.append(escapes[char])
                            i += 1
                    else:
                        parts.append(source[i])
                        i += 1
                if i >= len(source):
                    raise ValueError("unterminated string")
                i += len(end)
                key = "".join(parts)
                if quote == '"""':
                    closing_line = key.rfind("\n")
                    indent = key[closing_line + 1:]
                    if not key.startswith("\n") or indent.strip():
                        raise ValueError("malformed multiline string")
                    key = "\n".join(line.removeprefix(indent)
                                    for line in key[1:closing_line].split("\n"))
                found.append(Literal(source.count("\n", 0, start) + 1, start, source[start:i], key, in_ui))
                continue
            if interpolation:
                if source[i] == "(":
                    depth += 1
                elif source[i] == ")":
                    if depth == 0:
                        return i + 1
                    depth -= 1
            i += 1
        if interpolation:
            raise ValueError("unterminated interpolation")
        return i

    scan(0)
    return sorted(found, key=lambda item: (item.line, item.start))


def has_words(key: str) -> bool:
    """Whether `key` contains any alphabetic word outside `%@` format slots."""
    return any(ch.isalpha() for ch in key.replace("%@", ""))


# Generated Swift mirrors (wire keys/case names) and non-shipping/Mac-only trees.
EXCLUDED = (
    Path("apps/apple/Packages/AmuxPush/Sources/AmuxPush/Said.swift"),
    Path("apps/apple/Packages/AmuxMacScreens"),
    Path("apps/apple/Packages/AmuxTestSupport"),
)


def swift_sources(root: Path) -> list[Path]:
    roots = [
        root / "apps/apple/Amux/Sources",
        *sorted((root / "apps/apple/Packages").glob("*/Sources")),
    ]
    skipped = [root / path for path in EXCLUDED]
    return sorted(
        path
        for directory in roots
        if directory.is_dir()
        for path in directory.rglob("*.swift")
        if not any(place == path or place in path.parents for place in skipped)
    )


def read_json(path: Path):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f"{path}: duplicate key {key!r}")
            result[key] = value
        return result
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique)


def catalogue(root: Path, path: Path) -> dict:
    data = read_json(root / path)
    if data.get("sourceLanguage") != "en" or data.get("version") != "1.0":
        raise ValueError(f"{path}: expected an English string catalogue")
    entries = data["strings"]
    if not entries:
        raise ValueError(f"{path}: empty string catalogue")
    for key, entry in entries.items():
        unit = entry.get("localizations", {}).get("en", {}).get("stringUnit", {})
        if unit.get("value") != key or unit.get("state") != "translated":
            raise ValueError(f"{path}: missing or different English value for {key!r}")
        if not entry.get("comment", "").strip():
            raise ValueError(f"{path}: missing copy context for {key!r}")
        if any(mark in key for mark in ("—", ";", "...", "!", "'")):
            raise ValueError(f"{path}: copy punctuation violates IOS_COPY.md: {key!r}")
    return entries


def load_exemptions(root: Path) -> dict[tuple[str, str], int]:
    data = read_json(root / EXEMPTIONS)
    if data.get("version") != 2:
        raise ValueError("unsupported non-copy inventory version (expected 2)")
    exemptions: dict[tuple[str, str], int] = {}
    for path, entries in data["files"].items():
        if not path.endswith(".swift") or not (root / path).is_file():
            raise ValueError(f"non-copy inventory names a missing source: {path}")
        for entry in entries:
            if not entry.get("reason", "").strip():
                raise ValueError(f"{path}: non-copy exemption has no reason")
            if type(entry.get("count")) is not int or entry["count"] < 1:
                raise ValueError(f"{path}: non-copy count must be positive")
            identity = (path, entry["literal"])
            if identity in exemptions:
                raise ValueError(f"{path}: duplicate non-copy exemption for {entry['literal']}")
            exemptions[identity] = entry["count"]
    return exemptions


def check(root: Path = ROOT) -> tuple[list[str], str]:
    public = catalogue(root, CATALOGUE)
    debug_count = 0
    if (root / DEBUG_CATALOGUE).is_file():
        debug_count = len(catalogue(root, DEBUG_CATALOGUE))
    exemptions = load_exemptions(root)
    used: Counter[tuple[str, str]] = Counter()
    complaints: list[str] = []
    seen = 0
    sources = swift_sources(root)
    if not sources:
        raise ValueError("no shipping Swift sources found")
    for file in sources:
        path = file.relative_to(root).as_posix()
        for item in literals(file.read_text(encoding="utf-8")):
            if not item.in_ui or not has_words(item.key):
                continue
            seen += 1
            identity = (path, item.source)
            if identity in exemptions:
                used[identity] += 1
                continue
            if item.key not in public:
                complaints.append(f"{path}:{item.line}: uncatalogued UI copy literal {item.source}")
    for (path, literal), count in exemptions.items():
        if used[(path, literal)] != count:
            complaints.append(
                f"{path}: stale or reused non-copy exemption {literal}: "
                f"expected {count} uses, found {used[(path, literal)]}"
            )
    return (
        complaints,
        f"{len(sources)} shipping Swift sources, {seen} UI copy literals, "
        f"{len(public)} Localizable entries, {debug_count} DebugCopy entries, {len(exemptions)} exemption(s)",
    )


def main() -> int:
    try:
        complaints, summary = check()
        if complaints:
            print("\n".join(complaints), file=sys.stderr)
            return 1
        print(f"strings-lint: {summary}; all reviewed")
        return 0
    except (ValueError, KeyError, OSError, TypeError) as error:
        print(f"strings-lint: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
