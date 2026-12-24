#!/usr/bin/env python3
"""Prove a final executable carries SQLite instead of loading it dynamically."""

from dataclasses import dataclass
from pathlib import Path
import shutil
import struct
import subprocess
import sys


@dataclass(frozen=True)
class LinkageReport:
    binary: Path
    dependencies_command: tuple[str, ...]
    dependencies: str
    symbol_command: tuple[str, ...] | None
    symbol_lines: tuple[str, ...]

    def render(self) -> str:
        dependency_command = " ".join(self.dependencies_command)
        if self.symbol_command is None:
            note = "bundled (no sqlite3.dll import)" if "PE" in self.dependencies_command else "bundled (no dynamic libsqlite3 import)"
            return (
                f"SQLite linkage: {self.binary}\n"
                f"$ {dependency_command}\n{self.dependencies.rstrip()}\n"
                f"sqlite3_open_v2: {note}\n"
                "dynamic libsqlite3: absent\n"
            )

        symbol_command = " ".join(self.symbol_command)
        symbols = "\n".join(self.symbol_lines)
        return (
            f"SQLite linkage: {self.binary}\n"
            f"$ {dependency_command}\n{self.dependencies.rstrip()}\n"
            f"$ {symbol_command} | grep sqlite3_open_v2\n{symbols}\n"
            "sqlite3_open_v2: defined\n"
            "dynamic libsqlite3: absent\n"
        )


def command_output(command: tuple[str, ...]) -> str:
    return subprocess.run(
        command, check=True, capture_output=True, text=True, timeout=120,
    ).stdout


def _unpack_from(fmt: str, data: bytes, offset: int, description: str) -> tuple[int, ...]:
    try:
        return struct.unpack_from(fmt, data, offset)
    except struct.error as error:
        raise RuntimeError(f"malformed PE file: missing {description}") from error


def _pe_imports(binary: Path) -> tuple[str, ...]:
    """Read DLL names from a PE import directory without platform tools."""
    data = binary.read_bytes()
    if data[:2] != b"MZ":
        raise RuntimeError(f"{binary} is not a PE executable")

    (pe_offset,) = _unpack_from("<I", data, 0x3C, "PE header offset")
    if data[pe_offset:pe_offset + 4] != b"PE\0\0":
        raise RuntimeError(f"{binary} has an invalid PE signature")

    coff_offset = pe_offset + 4
    _, section_count, _, _, _, optional_size, _ = _unpack_from(
        "<HHIIIHH", data, coff_offset, "COFF header"
    )
    optional_offset = coff_offset + 20
    (magic,) = _unpack_from("<H", data, optional_offset, "optional header")
    if magic == 0x10B:
        directory_count_offset = optional_offset + 92
        directory_offset = optional_offset + 96
    elif magic == 0x20B:
        directory_count_offset = optional_offset + 108
        directory_offset = optional_offset + 112
    else:
        raise RuntimeError(f"{binary} has an unsupported PE optional header")

    (directory_count,) = _unpack_from(
        "<I", data, directory_count_offset, "data-directory count"
    )
    if directory_count < 2:
        return ()
    import_rva, import_size = _unpack_from(
        "<II", data, directory_offset + 8, "import directory"
    )
    if import_rva == 0 or import_size == 0:
        return ()

    section_offset = optional_offset + optional_size
    sections = []
    for index in range(section_count):
        offset = section_offset + index * 40
        virtual_size, virtual_address, raw_size, raw_offset = _unpack_from(
            "<IIII", data, offset + 8, f"section {index}"
        )
        sections.append((virtual_address, max(virtual_size, raw_size), raw_offset, raw_size))

    def file_offset(rva: int, description: str) -> int:
        for virtual_address, span, raw_offset, raw_size in sections:
            if virtual_address <= rva < virtual_address + span:
                relative = rva - virtual_address
                if relative >= raw_size:
                    break
                return raw_offset + relative
        raise RuntimeError(f"malformed PE file: {description} is outside file sections")

    descriptor_offset = file_offset(import_rva, "import directory")
    descriptor_end = descriptor_offset + import_size
    imports = []
    while descriptor_offset + 20 <= len(data) and descriptor_offset < descriptor_end:
        descriptor = _unpack_from(
            "<IIIII", data, descriptor_offset, "import descriptor"
        )
        if descriptor == (0, 0, 0, 0, 0):
            break
        name_offset = file_offset(descriptor[3], "import name")
        name_end = data.find(b"\0", name_offset)
        if name_end == -1:
            raise RuntimeError("malformed PE file: unterminated import name")
        try:
            imports.append(data[name_offset:name_end].decode("ascii"))
        except UnicodeDecodeError as error:
            raise RuntimeError("malformed PE file: non-ASCII import name") from error
        descriptor_offset += 20
    return tuple(imports)


def _inspect_pe(binary: Path) -> LinkageReport:
    imports = _pe_imports(binary)
    sqlite_imports = [name for name in imports if name.lower() == "sqlite3.dll"]
    dependencies = "\n".join(imports) or "(no imported DLLs)"
    if sqlite_imports:
        raise RuntimeError(f"{binary} dynamically links sqlite3.dll:\n{dependencies}")
    return LinkageReport(
        binary,
        ("inspect", "PE", "import", "table", str(binary)),
        dependencies,
        None,
        (),
    )


def _elf_cstr(data: bytes, base: int, offset: int) -> str:
    start = base + offset
    end = data.find(b"\0", start)
    if end == -1:
        raise RuntimeError("malformed ELF file: unterminated string")
    return data[start:end].decode("utf-8", errors="replace")


def _inspect_elf(binary: Path) -> LinkageReport:
    """Inspect a 64-bit little-endian ELF executable without Linux binutils."""
    data = binary.read_bytes()
    if len(data) < 64 or data[:5] != b"\x7fELF\x02" or data[5] != 1:
        raise RuntimeError(f"{binary} is not a 64-bit little-endian ELF executable")

    (e_shoff,) = _unpack_from("<Q", data, 40, "ELF section header offset")
    e_shentsize, e_shnum, e_shstrndx = _unpack_from("<HHH", data, 58, "ELF section header table")
    if e_shoff == 0 or e_shnum == 0 or e_shstrndx >= e_shnum:
        raise RuntimeError(f"{binary} has no ELF section header table")

    sections: dict[str, tuple[int, int, int, int]] = {}
    raw_sections = []
    for index in range(e_shnum):
        offset = e_shoff + index * e_shentsize
        sh_name, sh_type, _, _, sh_offset, sh_size, sh_link, _, _, sh_entsize = _unpack_from(
            "<IIQQQQIIQQ", data, offset, f"ELF section {index}"
        )
        raw_sections.append((sh_name, sh_type, sh_offset, sh_size, sh_link, sh_entsize))

    shstr_offset = raw_sections[e_shstrndx][2]
    for sh_name, sh_type, sh_offset, sh_size, sh_link, sh_entsize in raw_sections:
        if sh_type == 8:  # SHT_NOBITS (e.g. stripped sections in a split .debug file)
            continue
        name = _elf_cstr(data, shstr_offset, sh_name)
        sections[name] = (sh_offset, sh_size, sh_link, sh_entsize)

    needed: list[str] = []
    if ".dynamic" in sections and ".dynstr" in sections:
        dyn_off, dyn_size, _, _ = sections[".dynamic"]
        dynstr_off = sections[".dynstr"][0]
        for off in range(dyn_off, dyn_off + dyn_size, 16):
            tag, value = _unpack_from("<qQ", data, off, "ELF dynamic entry")
            if tag == 0:
                break
            if tag == 1:  # DT_NEEDED
                needed.append(_elf_cstr(data, dynstr_off, value))

    dependencies = "\n".join(needed) or "(no DT_NEEDED entries)"
    if any("libsqlite3" in lib.lower() for lib in needed):
        raise RuntimeError(f"{binary} dynamically links libsqlite3:\n{dependencies}")

    def find_symbol(table: str, strtab: str) -> list[tuple[int, str]]:
        if table not in sections or strtab not in sections:
            return []
        t_off, t_size, _, entsize = sections[table]
        s_off = sections[strtab][0]
        step = entsize or 24
        found = []
        for off in range(t_off, t_off + t_size, step):
            st_name, _, _, st_shndx, st_value, _ = _unpack_from("<IBBHQQ", data, off, "ELF symbol")
            if _elf_cstr(data, s_off, st_name) == "sqlite3_open_v2":
                kind = "U" if st_shndx == 0 else "T"
                found.append((st_shndx, f"{st_value:016x} {kind} sqlite3_open_v2"))
        return found

    dynsym = find_symbol(".dynsym", ".dynstr")
    if any(shndx == 0 for shndx, _ in dynsym):
        raise RuntimeError(
            f"{binary} imports sqlite3_open_v2 instead of defining it:\n"
            + "\n".join(line for _, line in dynsym)
        )

    symtab = find_symbol(".symtab", ".strtab")
    if ".symtab" in sections:
        if not symtab:
            raise RuntimeError(f"{binary} does not expose a sqlite3_open_v2 symbol")
        if all(shndx == 0 for shndx, _ in symtab):
            raise RuntimeError(
                f"{binary} imports sqlite3_open_v2 instead of defining it:\n"
                + "\n".join(line for _, line in symtab)
            )
        return LinkageReport(
            binary,
            ("inspect", "ELF", "dynamic", "table", str(binary)),
            dependencies,
            ("inspect", "ELF", "symtab", str(binary)),
            tuple(line for _, line in symtab),
        )

    return LinkageReport(
        binary,
        ("inspect", "ELF", "dynamic", "table", str(binary)),
        dependencies,
        None,
        (),
    )


def inspect(binary: Path, symbols_in: Path | None = None) -> LinkageReport:
    """`symbols_in` is what holds a stripped Mach-O executable's symbols."""
    binary = binary.resolve()
    with binary.open("rb") as executable:
        magic = executable.read(4)
    if magic[:2] == b"MZ":
        return _inspect_pe(binary)
    if magic == b"\x7fELF" and binary.stat().st_size >= 64:
        return _inspect_elf(binary)

    if shutil.which("otool"):
        dependencies_command = ("otool", "-L", str(binary))
    elif shutil.which("ldd"):
        dependencies_command = ("ldd", str(binary))
    else:
        raise RuntimeError("neither otool nor ldd is available for linkage inspection")
    dependencies = command_output(dependencies_command)
    if "libsqlite3" in dependencies.lower():
        raise RuntimeError(f"{binary} dynamically links libsqlite3:\n{dependencies}")

    symbol_command = ("nm", "-g", str(symbols_in or binary))
    symbols = command_output(symbol_command)
    symbol_lines = tuple(
        line for line in symbols.splitlines()
        if line.split() and line.split()[-1].lstrip("_") == "sqlite3_open_v2"
    )
    if not symbol_lines:
        raise RuntimeError(f"{binary} does not expose a sqlite3_open_v2 symbol")
    undefined = [
        line for line in symbol_lines
        if len(line.split()) >= 2 and line.split()[-2].upper() == "U"
    ]
    if len(undefined) == len(symbol_lines):
        raise RuntimeError(
            f"{binary} imports sqlite3_open_v2 instead of defining it:\n"
            + "\n".join(symbol_lines)
        )
    return LinkageReport(
        binary, dependencies_command, dependencies, symbol_command, symbol_lines,
    )


def main() -> None:
    if len(sys.argv) not in (2, 3):
        raise SystemExit(f"usage: {sys.argv[0]} EXECUTABLE [SYMBOLS]")
    print(inspect(*map(Path, sys.argv[1:])).render(), end="", flush=True)


if __name__ == "__main__":
    main()
