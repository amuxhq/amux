import importlib.util
from pathlib import Path
import struct
import tempfile
from unittest import mock
import unittest


ROOT = Path(__file__).resolve().parents[2]


def load():
    spec = importlib.util.spec_from_file_location(
        "sqlite_linkage", ROOT / "scripts" / "sqlite_linkage.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


linkage = load()


def pe_executable(*imports):
    data = bytearray(0x400)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, 0x80)
    data[0x80:0x84] = b"PE\0\0"
    struct.pack_into("<HHIIIHH", data, 0x84, 0x8664, 1, 0, 0, 0, 0xF0, 0)
    optional = 0x98
    struct.pack_into("<H", data, optional, 0x20B)
    struct.pack_into("<I", data, optional + 108, 16)
    struct.pack_into("<II", data, optional + 120, 0x1000, (len(imports) + 1) * 20)
    section = optional + 0xF0
    data[section:section + 8] = b".rdata\0\0"
    struct.pack_into("<IIII", data, section + 8, 0x200, 0x1000, 0x200, 0x200)
    name_rva = 0x1080
    for index, name in enumerate(imports):
        struct.pack_into("<IIIII", data, 0x200 + index * 20, 0, 0, 0, name_rva, 0)
        encoded = name.encode("ascii") + b"\0"
        name_offset = 0x200 + name_rva - 0x1000
        data[name_offset:name_offset + len(encoded)] = encoded
        name_rva += len(encoded)
    return data


class LinkageTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.binary = Path(self.temp.name) / "app"
        self.binary.write_bytes(b"\x7fELF")

    def test_accepts_a_defined_symbol_without_a_dynamic_sqlite_dependency(self):
        outputs = {
            "otool": "/tmp/app:\n\t/usr/lib/libSystem.B.dylib\n",
            "nm": "0000000100001234 T _sqlite3_open_v2\n",
        }
        with mock.patch.object(linkage.shutil, "which", side_effect=lambda name: f"/usr/bin/{name}"), \
                mock.patch.object(
                    linkage, "command_output", side_effect=lambda command: outputs[command[0]]
                ):
            report = linkage.inspect(self.binary)
        self.assertIn("sqlite3_open_v2: defined", report.render())
        self.assertIn("dynamic libsqlite3: absent", report.render())

    def test_refuses_a_dynamic_sqlite_dependency(self):
        with mock.patch.object(linkage.shutil, "which", return_value="/usr/bin/otool"), \
                mock.patch.object(
                    linkage,
                    "command_output",
                    return_value="/tmp/app:\n\t/usr/lib/libsqlite3.dylib\n",
                ):
            with self.assertRaisesRegex(RuntimeError, "dynamically links libsqlite3"):
                linkage.inspect(self.binary)

    def test_refuses_an_undefined_sqlite_symbol(self):
        outputs = {
            "otool": "/tmp/app:\n\t/usr/lib/libSystem.B.dylib\n",
            "nm": "                 U _sqlite3_open_v2\n",
        }
        with mock.patch.object(linkage.shutil, "which", side_effect=lambda name: f"/usr/bin/{name}"), \
                mock.patch.object(
                    linkage, "command_output", side_effect=lambda command: outputs[command[0]]
                ):
            with self.assertRaisesRegex(RuntimeError, "imports sqlite3_open_v2"):
                linkage.inspect(self.binary)

    def test_accepts_a_bundled_windows_executable_without_external_tools(self):
        with tempfile.TemporaryDirectory() as temp:
            binary = Path(temp) / "amux.exe"
            binary.write_bytes(pe_executable("KERNEL32.dll", "VCRUNTIME140.dll"))
            with mock.patch.object(
                linkage, "command_output", side_effect=AssertionError("external tool used")
            ):
                report = linkage.inspect(binary)
        self.assertIn("sqlite3_open_v2: bundled", report.render())
        self.assertIn("dynamic libsqlite3: absent", report.render())

    def test_refuses_a_windows_executable_importing_sqlite3(self):
        with tempfile.TemporaryDirectory() as temp:
            binary = Path(temp) / "amux.exe"
            binary.write_bytes(pe_executable("KERNEL32.dll", "sqlite3.dll"))
            with self.assertRaisesRegex(RuntimeError, "dynamically links sqlite3.dll"):
                linkage.inspect(binary)

    def _elf_executable(self, needed: tuple[str, ...], symbols: tuple[tuple[str, int], ...] = ()):
        shstr = b"\0.shstrtab\0.dynstr\0.dynamic\0"
        if symbols:
            shstr += b".strtab\0.symtab\0"
        dynstr = b"\0"
        needed_offsets = []
        for lib in needed:
            needed_offsets.append(len(dynstr))
            dynstr += lib.encode("ascii") + b"\0"
        dynamic = bytearray()
        for off in needed_offsets:
            dynamic += struct.pack("<qQ", 1, off)
        dynamic += struct.pack("<qQ", 0, 0)

        strtab = b"\0"
        symtab = bytearray(24)
        for name, shndx in symbols:
            off = len(strtab)
            strtab += name.encode("ascii") + b"\0"
            symtab += struct.pack("<IBBHQQ", off, 0x12, 0, shndx, 0x1000, 0)

        body = bytearray(64)
        sec_defs = []

        def add_sec(name: bytes, stype: int, payload: bytes, entsize: int = 0):
            while len(body) % 8:
                body.append(0)
            off = len(body)
            body.extend(payload)
            sec_defs.append((shstr.index(name + b"\0"), stype, off, len(payload), entsize))

        sec_defs.append((0, 0, 0, 0, 0))  # NULL section
        add_sec(b".shstrtab", 3, shstr)
        add_sec(b".dynstr", 3, dynstr)
        add_sec(b".dynamic", 6, bytes(dynamic), 16)
        if symbols:
            add_sec(b".strtab", 3, strtab)
            add_sec(b".symtab", 2, bytes(symtab), 24)

        while len(body) % 8:
            body.append(0)
        shoff = len(body)
        for sh_name, sh_type, sh_offset, sh_size, sh_entsize in sec_defs:
            body.extend(struct.pack("<IIQQQQIIQQ", sh_name, sh_type, 0, 0, sh_offset, sh_size, 0, 0, 8, sh_entsize))

        body[0:16] = b"\x7fELF\x02\x01\x01" + b"\0" * 9
        struct.pack_into("<Q", body, 40, shoff)
        struct.pack_into("<HHH", body, 58, 64, len(sec_defs), 1)
        return bytes(body)

    def test_accepts_a_bundled_elf_executable_without_external_tools(self):
        with tempfile.TemporaryDirectory() as temp:
            binary = Path(temp) / "amux"
            binary.write_bytes(self._elf_executable(("libc.so.6", "libm.so.6"), (("sqlite3_open_v2", 1),)))
            with mock.patch.object(
                linkage, "command_output", side_effect=AssertionError("external tool used")
            ):
                report = linkage.inspect(binary)
        self.assertIn("sqlite3_open_v2: defined", report.render())
        self.assertIn("dynamic libsqlite3: absent", report.render())

    def test_refuses_an_elf_executable_linking_libsqlite3(self):
        with tempfile.TemporaryDirectory() as temp:
            binary = Path(temp) / "amux"
            binary.write_bytes(self._elf_executable(("libc.so.6", "libsqlite3.so.0")))
            with self.assertRaisesRegex(RuntimeError, "dynamically links libsqlite3"):
                linkage.inspect(binary)

    def test_accepts_a_stripped_elf_executable_without_libsqlite3(self):
        with tempfile.TemporaryDirectory() as temp:
            binary = Path(temp) / "amux"
            binary.write_bytes(self._elf_executable(("libc.so.6", "libm.so.6")))
            with mock.patch.object(
                linkage, "command_output", side_effect=AssertionError("external tool used")
            ):
                report = linkage.inspect(binary)
        self.assertIn("dynamic libsqlite3: absent", report.render())


if __name__ == "__main__":
    unittest.main()
