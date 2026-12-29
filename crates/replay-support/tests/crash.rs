//! Reading a crash report: which release's symbols it needs, what lldb
//! answers and how it is printed.

use replay_support::crash::{Crash, calls, drawn, summaries, symbols};
use serde_json::json;

fn crash(program: &str, os: &str) -> Crash {
    serde_json::from_value(json!({
        "program": program, "version": "0.10.14", "build": "57", "os": os,
        "reason": { "signal": 5, "termination": "SIGNAL 0x5" },
        "frames": [
            { "image": "Amux", "uuid": "U", "offset": 0x1804 },
            { "image": "Amux", "uuid": "U", "offset": 0x1804 },
            { "image": "Amux", "uuid": "U", "offset": 0x1684 },
            { "image": "AppKit", "uuid": "K", "offset": 0x2c920 },
        ],
    }))
    .unwrap()
}

#[test]
fn each_program_names_its_own_releases_symbols() {
    let mac = symbols(&crash("mac", "macOS 27.2")).unwrap();
    assert_eq!(mac.tags, ["nightly-v0.10.14", "v0.10.14"]);
    assert_eq!(mac.files, ["Amux-0.10.14.dSYM.zip"]);
    let ios = symbols(&crash("ios", "iOS 27.2")).unwrap();
    assert_eq!(ios.tags, ["ios-v0.10.14-b57"]);
    let windows = symbols(&crash("amux", "windows 10.0.26100")).unwrap();
    assert_eq!(windows.files.len(), 2, "lldb needs the exe beside its pdb");
    let mut linux = crash("amux", "linux 6.8.0");
    assert_eq!(symbols(&linux).unwrap().files, ["amux-linux-x86_64.debug"]);
    linux.arch = Some("aarch64".to_owned());
    assert_eq!(symbols(&linux).unwrap().files, ["amux-linux-arm64.debug"]);
    assert!(symbols(&crash("amux", "freebsd 15")).is_err());
}

/// A frame repeated for what was inlined at it is one call, and a caller is
/// looked up at its call and not where it returns to.
#[test]
fn a_call_is_read_once_and_where_it_was_made() {
    let offsets = |program| -> Vec<u64> {
        calls(&crash(program, ""))
            .iter()
            .map(|frame| frame.offset)
            .collect()
    };
    assert_eq!(offsets("mac"), [0x1804, 0x1683, 0x2c91f]);
    assert_eq!(
        offsets("amux"),
        [0x1804, 0x1684, 0x2c920],
        "written at the call"
    );
}

#[test]
fn a_crash_is_printed_by_function_and_line() {
    let said = "\
(lldb) target create --no-dependents \"/x/Amux\"
Current executable set to '/x/Amux' (arm64).
(lldb) image lookup -a 0x100001804
      Address: Amux[0x0000000100001804] (Amux.__TEXT.__text + 1700)
      Summary: Amux`Table.place(Int) -> Double + 88 [inlined] Swift.Array.subscript.getter + 8 at Rows.swift:9:57
               Amux`Table.place(Int) -> Double + 80 at Rows.swift:9:52
(lldb) image lookup -a 0x100001683
      Address: Amux[0x0000000100001683] (Amux.__TEXT.__text + 1315)
      Summary: Amux`main + 179 at main.swift:17:20
";
    let crash = crash("mac", "macOS 27.2");
    let lines = summaries(said)
        .into_iter()
        .map(|(address, lines)| (address - 0x1_0000_0000, lines))
        .collect();
    assert_eq!(
        drawn(&crash, &calls(&crash), &lines),
        "\
mac 0.10.14 (57), macOS 27.2
signal: 5
termination: SIGNAL 0x5

  0  Swift.Array.subscript.getter + 8 at Rows.swift:9:57
     Table.place(Int) -> Double + 80 at Rows.swift:9:52
  1  main + 179 at main.swift:17:20
  2  AppKit + 0x2c91f
"
    );
}
