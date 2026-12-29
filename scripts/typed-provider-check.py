#!/usr/bin/env python3
"""Fail when an interpreter or the agent's provider handshake handles
provider JSON by hand.

The interpreters read and write Codex's and Claude's messages through the
`codex-protocol` and `claude-protocol` crates, and the agent process builds
its handshake from them. This check searches those sources for the ways of going around the
types: building JSON with `json!`, looking a field up by its name
(`.get("…")`, `["…"]`, `.pointer(…)`, `.remove("…")`, or a path of names
passed as `&["…", …]`), opening a value as an object or array, and parsing
bytes into a `serde_json::Value`.

Some JSON is not a provider message and stays a value on purpose: a tool's
input and result are whatever the tool wrote, a tool server's form schema and
content are whatever the server wrote and asks for, and Claude's settings file
and Codex's `--config` arguments are launch configuration. Each such place is
an exemption below, naming the function, the code it allows and why. An
exemption that no longer matches anything fails the check too, so the list
cannot outlive the code it describes. Test modules are not searched.
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]

# The sources held to the types: every file under a directory, or one file.
SOURCES = [
    "crates/interpret/src/acp",
    "crates/interpret/src/codex",
    "crates/interpret/src/claude",
    "crates/agent/src/acp.rs",
    "crates/agent/src/provider.rs",
]

# What going around the types looks like.
PATTERNS = [
    ("json! builds JSON by hand", re.compile(r"\bjson!")),
    ("a field looked up by name", re.compile(r"\.(get|get_mut|remove)\(\s*\"")),
    ("a field looked up by name", re.compile(r"[\w)\]]\[\s*\"")),
    ("a field looked up by path", re.compile(r"\.pointer(_mut)?\(")),
    ("a field looked up by path", re.compile(r"[(,]\s*&\[\s*\"")),
    ("a value opened as an object or array", re.compile(r"\.as_(object|array)(_mut)?\(")),
    ("a value opened as an object or array", re.compile(r"\bValue::(Object|Array)\b")),
    (
        "bytes parsed into an untyped value",
        re.compile(r"from_(slice|str|value|reader)::<\s*(serde_json::)?Value\s*>"),
    ),
    (
        "bytes parsed into an untyped value",
        re.compile(r":\s*(serde_json::)?Value\s*=\s*serde_json::from_"),
    ),
]

FN = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?(const\s+)?(async\s+)?(unsafe\s+)?fn\s+(\w+)")
TESTS = re.compile(r"^\s*#\[cfg\(test\)\]")


@dataclass(frozen=True)
class Exemption:
    path: str
    function: str
    code: str
    why: str


EXEMPTIONS = [
    Exemption(
        "crates/interpret/src/codex/title.rs",
        "output_schema",
        r"json!",
        "a JSON Schema amux writes for the title's own answer, which Codex passes to the model",
    ),
    Exemption(
        "crates/interpret/src/codex/title.rs",
        "hidden_config",
        r"\[\"config\"\]\[\"mcp_servers\"\]|\.as_object\(\)|Value::Object",
        "Codex's launch configuration: each MCP server is whatever the person configured, sent back whole",
    ),
    Exemption(
        "crates/interpret/src/claude/items.rs",
        "without_image_bytes",
        r".",
        "Read's result is a tool payload kept as written; only the base64 copy of an image it read is cut out",
    ),
    Exemption(
        "crates/interpret/src/claude/items.rs",
        "apply_to_tasks",
        r"from_str::<Value>\(&self\.input\)",
        "a task tool's input, kept as text on its call, read back for the task list",
    ),
    Exemption(
        "crates/interpret/src/claude/conversation.rs",
        "resumed_in_background",
        r".",
        "a SendMessage's result is a tool payload, read as Claude happened to write it",
    ),
    Exemption(
        "crates/interpret/src/claude/conversation.rs",
        "launched_in_background",
        r".",
        "an Agent, SendMessage or shell call's result is a tool payload, read as Claude happened to write it",
    ),
    Exemption(
        "crates/interpret/src/claude/answers.rs",
        "decide",
        r"from_str::<Value>\(input\)|Value::Object\(input\)",
        "AskUserQuestion's input is handed back to the tool with the answers added",
    ),
    Exemption(
        "crates/interpret/src/claude/mod.rs",
        "leave_plan",
        r"from_str::<Value>\(&meta\.input\)",
        "ExitPlanMode's input is handed back to the tool unchanged when the plan is approved",
    ),
    Exemption(
        "crates/interpret/src/claude/answers.rs",
        "decide",
        r"Value::Object\(serde_json::Map::new\(\)\)",
        "a tool server's form content is whatever its schema asks for",
    ),
    Exemption(
        "crates/interpret/src/codex/mod.rs",
        "codex_answer_response",
        r"Value::Object\(Default::default\(\)\)",
        "a tool server's form content is whatever its schema asks for",
    ),
    Exemption(
        "crates/interpret/src/acp/facts.rs",
        "agent_request",
        r"json_as_written\(payload, &\[\"params\", \"requestedSchema\"\]\)",
        "an elicitation's form schema is kept as the agent wrote it; a Value would sort its keys and so the form's fields",
    ),
    Exemption(
        "crates/interpret/src/acp/facts.rs",
        "cut",
        r"Value::(Array|Object)",
        "an ACP call's input is whatever the tool was given, kept as written; only its long strings are cut",
    ),
    Exemption(
        "crates/interpret/src/acp/mod.rs",
        "typed_facts",
        r":\s*Value\s*=\s*serde_json::from_slice\(&tool\.input_json\)",
        "an ACP call's input is whatever the tool was given, read for the command and amux tool it names",
    ),
    Exemption(
        "crates/interpret/src/acp/mod.rs",
        "sent_by",
        r":\s*Value\s*=\s*serde_json::from_slice\(&tool\.input_json\)",
        "an ACP call's input is whatever the tool was given, read for the amux tool it names and its arguments",
    ),
    Exemption(
        "crates/interpret/src/acp/mod.rs",
        "command_of",
        r".",
        "each ACP agent names an execute call's command field its own way, in input the tool was given",
    ),
    Exemption(
        "crates/interpret/src/acp/mod.rs",
        "amux_call",
        r".",
        "a tool that runs another by name holds that tool's arguments in input it was given, under its own field names",
    ),
    Exemption(
        "crates/interpret/src/codex/facts.rs",
        "elicitation",
        r"json_as_written\(payload, &\[\"params\", \"requestedSchema\"\]\)",
        "a tool server's form schema is kept as the server wrote it; a Value would sort its keys and so the form's fields",
    ),
    Exemption(
        "crates/interpret/src/claude/facts.rs",
        "control_request_in",
        r"json_as_written\(payload, &\[\"request\", \"requested_schema\"\]\)",
        "a tool server's form schema is kept as the server wrote it; a Value would sort its keys and so the form's fields",
    ),
    Exemption(
        "crates/interpret/src/codex/facts.rs",
        "no_content",
        r"Value::Object\(Default::default\(\)\)",
        "the empty form content an approval accepts with",
    ),
    Exemption(
        "crates/interpret/src/claude/recording.rs",
        "read",
        r"from_str::<serde_json::Value>\(written\)",
        "a recorded line becomes the fact's payload as written; it is decoded through the types beside it",
    ),
    Exemption(
        "crates/agent/src/provider.rs",
        "claude_launch",
        r"json!",
        "Claude's settings file is launch configuration, not a message",
    ),
    Exemption(
        "crates/interpret/src/codex/mod.rs",
        "launch_args",
        r"json!",
        "Codex reads `--config` values as TOML; json! quotes them",
    ),
    Exemption(
        "crates/agent/src/provider.rs",
        "codex_args",
        r"json!",
        "Codex reads `--config` values as TOML; json! quotes them",
    ),
]


def sources(root: Path) -> list[Path]:
    found = []
    for source in SOURCES:
        path = root / source
        if path.is_dir():
            found.extend(sorted(path.rglob("*.rs")))
        elif path.is_file():
            found.append(path)
        else:
            raise SystemExit(f"typed-provider-check: {source} does not exist")
    return found


def _scan_char_literal(text: str, start: int) -> int | None:
    n = len(text)
    if start + 2 >= n or text[start] != "'":
        return None
    nxt = text[start + 1]
    if nxt in ("\n", "'"):
        return None
    if nxt == "\\":
        j = start + 2
        if j >= n:
            return None
        esc = text[j]
        if esc == "u" and j + 1 < n and text[j + 1] == "{":
            close = text.find("}", j + 2)
            return close + 2 if close != -1 and close + 1 < n and text[close + 1] == "'" else None
        if esc == "x" and j + 3 < n and text[j + 3] == "'":
            return j + 4
        return j + 2 if j + 1 < n and text[j + 1] == "'" else None
    return start + 3 if text[start + 2] == "'" else None


def _strip_rust_noncode(text: str) -> str:
    """Replace Rust comments and string/char literals with spaces while
    preserving newlines, so brace/semicolon scanning ignores non-code text."""
    out = list(text)
    n = len(text)
    i = 0
    while i < n:
        ch = text[i]
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            while i < n and text[i] != "\n":
                out[i] = " "
                i += 1
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            depth = 1
            out[i] = out[i + 1] = " "
            i += 2
            while i < n and depth > 0:
                if text[i] == "/" and i + 1 < n and text[i + 1] == "*":
                    depth += 1
                    out[i] = out[i + 1] = " "
                    i += 2
                elif text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                    depth -= 1
                    out[i] = out[i + 1] = " "
                    i += 2
                else:
                    if text[i] != "\n":
                        out[i] = " "
                    i += 1
            continue
        if ch in ("r", "b", "c") and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            if ch == "b" and i + 1 < n and text[i + 1] == "'":
                end = _scan_char_literal(text, i + 1)
                if end is not None:
                    for p in range(i, end):
                        if out[p] != "\n":
                            out[p] = " "
                    i = end
                    continue
            j = i + 2 if ch in ("b", "c") and i + 1 < n and text[i + 1] == "r" else i + 1
            if (ch == "r" or j > i + 1) and j < n and text[j] in ("#", '"'):
                k = j
                while k < n and text[k] == "#":
                    k += 1
                if k < n and text[k] == '"':
                    end_seq = '"' + "#" * (k - j)
                    end = text.find(end_seq, k + 1)
                    stop = n if end == -1 else end + len(end_seq)
                    for p in range(i, stop):
                        if out[p] != "\n":
                            out[p] = " "
                    i = stop
                    continue
        if ch == "'":
            end = _scan_char_literal(text, i)
            if end is not None:
                for p in range(i, end):
                    if out[p] != "\n":
                        out[p] = " "
                i = end
                continue
        if ch == '"':
            out[i] = " "
            i += 1
            while i < n:
                if text[i] == "\\" and i + 1 < n:
                    if out[i] != "\n":
                        out[i] = " "
                    if out[i + 1] != "\n":
                        out[i + 1] = " "
                    i += 2
                    continue
                if text[i] == '"':
                    out[i] = " "
                    i += 1
                    break
                if out[i] != "\n":
                    out[i] = " "
                i += 1
            continue
        i += 1
    return "".join(out)


def _cfg_test_ranges(masked: str) -> list[tuple[int, int]]:
    """Return byte-offset `[start, end)` ranges of items gated by `#[cfg(test)]`."""
    ranges: list[tuple[int, int]] = []
    n = len(masked)
    for match in re.finditer(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]", masked):
        start = match.start()
        i = match.end()
        paren = 0
        bracket = 0
        brace = 0
        entered_brace = False
        while i < n:
            ch = masked[i]
            if ch == "#" and i + 1 < n and masked[i + 1] == "[" and paren == 0 and bracket == 0 and brace == 0:
                # Sibling attribute before the test item: advance past its balanced `[...]`.
                b = 1
                i += 2
                while i < n and b > 0:
                    if masked[i] == "[":
                        b += 1
                    elif masked[i] == "]":
                        b -= 1
                    i += 1
                continue
            if ch == "(":
                paren += 1
            elif ch == ")":
                paren = max(0, paren - 1)
            elif ch == "[":
                bracket += 1
            elif ch == "]":
                bracket = max(0, bracket - 1)
            elif ch == "{":
                brace += 1
                entered_brace = True
            elif ch == "}":
                if brace > 0:
                    brace -= 1
                    if entered_brace and brace == 0 and paren == 0 and bracket == 0:
                        i += 1
                        break
            elif ch == ";" and paren == 0 and bracket == 0 and brace == 0:
                i += 1
                break
            i += 1
        ranges.append((start, i))
    return ranges


def hits(path: Path, relative: str):
    """Every line that goes around the types, with its function.

    Skips only the exact byte ranges of items attached to `#[cfg(test)]`
    (handling same-line `#[cfg(test)] fn ... {}`, nested `[u8; 2]` types,
    and braces inside literals/comments) so production code after a mid-file
    test item is still checked.
    """
    raw = path.read_text()
    masked = _strip_rust_noncode(raw)
    test_ranges = _cfg_test_ranges(masked)

    def in_test(offset: int) -> bool:
        return any(start <= offset < end for start, end in test_ranges)

    function = ""
    offset = 0
    for number, line in enumerate(raw.splitlines(keepends=True), start=1):
        line_start = offset
        offset += len(line)
        if in_test(line_start):
            continue
        stripped = line.strip()
        if stripped.startswith("//"):
            continue
        if match := FN.match(line):
            function = match.group(6)
        for what, pattern in PATTERNS:
            if pattern.search(line):
                yield relative, number, function, what, stripped
                break


def check(root: Path = ROOT) -> int:
    used = set()
    failures = []
    for path in sources(root):
        relative = path.relative_to(root).as_posix()
        for hit in hits(path, relative):
            _, number, function, what, code = hit
            exemption = next(
                (
                    exemption
                    for exemption in EXEMPTIONS
                    if exemption.path == relative
                    and exemption.function == function
                    and re.search(exemption.code, code)
                ),
                None,
            )
            if exemption is None:
                failures.append(f"{relative}:{number} in {function or '(top level)'}: {what}\n    {code}")
            else:
                used.add(exemption)
    stale = [exemption for exemption in EXEMPTIONS if exemption not in used]
    for failure in failures:
        print(failure)
    for exemption in stale:
        print(
            f"stale exemption: {exemption.path} {exemption.function} /{exemption.code}/ matches nothing"
        )
    if failures or stale:
        print(
            f"typed-provider-check: {len(failures)} hand-handled provider JSON, {len(stale)} stale exemptions",
            file=sys.stderr,
        )
        return 1
    print(f"typed-provider-check: ok ({len(sources(root))} files, {len(EXEMPTIONS)} exemptions)")
    return 0


if __name__ == "__main__":
    sys.exit(check())
