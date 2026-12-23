use super::*;

#[test]
fn a_version_is_four_numbers_as_windows_keeps_one() {
    assert_eq!(version_numbers("0.10.2"), [0, 10, 2, 0]);
    assert_eq!(version_numbers("1.2.3-rc.1"), [1, 2, 3, 0]);
    assert_eq!(version_numbers("4.5.6+build"), [4, 5, 6, 0]);
    assert_eq!(version_numbers("7"), [7, 0, 0, 0]);
}

/// The file opens with the empty entry every resource file does, then the
/// manifest (type 24) and the version (type 16), each id 1, each header
/// and its data on a four-byte boundary.
#[test]
fn the_resource_file_holds_the_manifest_and_the_version() {
    let program = program("amux").unwrap();
    let file = resource_file(program, "0.10.2");
    let mut entries = Vec::new();
    let mut at = 0;
    while at < file.len() {
        assert_eq!(at % 4, 0);
        let size = u32_at(&file, at).unwrap() as usize;
        let header = u32_at(&file, at + 4).unwrap() as usize;
        assert_eq!(header, 32);
        assert_eq!(u16_at(&file, at + 8), Some(0xffff));
        assert_eq!(u16_at(&file, at + 12), Some(0xffff));
        let kind = u16_at(&file, at + 10).unwrap();
        let name = u16_at(&file, at + 14).unwrap();
        entries.push((kind, name, file[at + header..at + header + size].to_vec()));
        at = (at + header + size).next_multiple_of(4);
    }
    assert_eq!(at, file.len());
    assert_eq!(
        entries
            .iter()
            .map(|(kind, name, _)| (*kind, *name))
            .collect::<Vec<_>>(),
        [(0, 0), (RT_MANIFEST, 1), (RT_VERSION, 1)]
    );
    assert!(entries[0].2.is_empty());
    assert_eq!(entries[1].2, MANIFEST.as_bytes());
    assert_eq!(entries[2].2, version_info(program, "0.10.2"));
}

/// A program with an icon lists each size of it, with 256 written as 0.
#[test]
fn an_icon_lists_its_sizes() {
    let group = sizes(program("desk-app").unwrap().icon);
    let sides: Vec<u8> = group[6..].chunks(14).map(|size| size[0]).collect();
    assert_eq!(sides, [16, 32, 48, 64, 128, 0]);
    let numbers: Vec<u8> = group[6..].chunks(14).map(|size| size[12]).collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5, 6]);
}

/// The manifest says each thing the programs rely on.
#[test]
fn the_manifest_asks_for_what_amux_relies_on() {
    for needed in [
        r#"level="asInvoker""#,
        "<longPathAware",
        ">true</longPathAware>",
        ">UTF-8</activeCodePage>",
        r#"<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>"#,
    ] {
        assert!(MANIFEST.contains(needed), "{needed}");
    }
}

/// The version information reads back as Windows reads it: the fixed
/// version's numbers, and the strings Explorer shows.
#[test]
fn the_version_information_reads_back() {
    let program = program("amux-launch").unwrap();
    let info = version_info(program, "1.2.3");
    assert_eq!(usize::from(u16_at(&info, 0).unwrap()), info.len());
    let root = Block::parse(&info).unwrap();
    assert_eq!(root.key, "VS_VERSION_INFO");
    assert_eq!(u32_at(&root.value, 0), Some(0xfeef_04bd));
    assert_eq!(u32_at(&root.value, 8), Some((1 << 16) | 2));
    assert_eq!(u32_at(&root.value, 12), Some(3 << 16));
    let keys: Vec<&str> = root
        .children
        .iter()
        .map(|child| child.key.as_str())
        .collect();
    assert_eq!(keys, ["StringFileInfo", "VarFileInfo"]);
    let table = &root.children[0].children[0];
    assert_eq!(table.key, "040904B0");
    let strings: Vec<(String, String)> = table
        .children
        .iter()
        .map(|string| (string.key.clone(), text(&string.value)))
        .collect();
    assert!(strings.contains(&("ProductVersion".into(), "1.2.3".into())));
    assert!(strings.contains(&("OriginalFilename".into(), "amux-launch.exe".into())));
    assert!(strings.contains(&("FileDescription".into(), "amux login launcher".into())));
    let translation = &root.children[1].children[0];
    assert_eq!(translation.key, "Translation");
    assert_eq!(translation.value, [0x09, 0x04, 0xb0, 0x04]);
}

#[test]
fn what_is_no_program_carries_nothing() {
    assert_eq!(embedded(b""), None);
    assert_eq!(embedded(b"\x7fELF\x02\x01\x01"), None);
    assert_eq!(embedded(b"MZ"), None);
}

/// Minimal valid PE32+ image holding RT_MANIFEST and RT_VERSION resources so
/// `embedded` and `restamp` can be verified without a Windows linker.
fn minimal_pe(program: Program, version: &str) -> Vec<u8> {
    let manifest = MANIFEST.as_bytes();
    let ver = version_info(program, version);
    let rsrc_rva: u32 = 0x1000;
    let rsrc_raw: usize = 0x200;

    // Build .rsrc section:
    //   0x000: root dir (2 id entries: RT_VERSION=16, RT_MANIFEST=24)
    //   0x020: ver name dir (1 id entry: 1)
    //   0x038: ver lang dir (1 id entry: 0x0409 -> data entry at 0x080)
    //   0x050: man name dir (1 id entry: 1)
    //   0x068: man lang dir (1 id entry: 0x0409 -> data entry at 0x090)
    //   0x080: ver data entry (16 bytes)
    //   0x090: man data entry (16 bytes)
    //   0x0a0: ver bytes, then manifest bytes
    let mut rsrc = vec![0u8; 0xa0];
    let put_dir = |buf: &mut [u8], at: usize, entries: &[(u32, u32)]| {
        buf[at + 14..at + 16].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        for (idx, &(id, target)) in entries.iter().enumerate() {
            let e = at + 16 + idx * 8;
            buf[e..e + 4].copy_from_slice(&id.to_le_bytes());
            buf[e + 4..e + 8].copy_from_slice(&target.to_le_bytes());
        }
    };
    let dir_bit = 0x8000_0000u32;
    put_dir(
        &mut rsrc,
        0x00,
        &[
            (u32::from(RT_VERSION), 0x20 | dir_bit),
            (u32::from(RT_MANIFEST), 0x50 | dir_bit),
        ],
    );
    put_dir(&mut rsrc, 0x20, &[(1, 0x38 | dir_bit)]);
    put_dir(&mut rsrc, 0x38, &[(u32::from(LANGUAGE), 0x80)]);
    put_dir(&mut rsrc, 0x50, &[(1, 0x68 | dir_bit)]);
    put_dir(&mut rsrc, 0x68, &[(u32::from(LANGUAGE), 0x90)]);

    let ver_off = rsrc.len() as u32;
    rsrc.extend_from_slice(&ver);
    while !rsrc.len().is_multiple_of(4) {
        rsrc.push(0);
    }
    let man_off = rsrc.len() as u32;
    rsrc.extend_from_slice(manifest);

    // Data entries (rva, size, codepage, reserved)
    rsrc[0x80..0x84].copy_from_slice(&(rsrc_rva + ver_off).to_le_bytes());
    rsrc[0x84..0x88].copy_from_slice(&(ver.len() as u32).to_le_bytes());
    rsrc[0x90..0x94].copy_from_slice(&(rsrc_rva + man_off).to_le_bytes());
    rsrc[0x94..0x98].copy_from_slice(&(manifest.len() as u32).to_le_bytes());

    let mut pe = vec![0u8; rsrc_raw + rsrc.len()];
    pe[0..2].copy_from_slice(b"MZ");
    pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    pe[0x80..0x84].copy_from_slice(b"PE\0\0");
    let coff = 0x84;
    pe[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes()); // 1 section
    let opt_size: u16 = 0xf0;
    pe[coff + 16..coff + 18].copy_from_slice(&opt_size.to_le_bytes());
    let opt = coff + 20;
    pe[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes()); // PE32+
    pe[opt + 64..opt + 68].copy_from_slice(&1u32.to_le_bytes()); // non-zero checksum sentinel
    // Data directory 2 (resources) at opt + 112 + 16
    pe[opt + 128..opt + 132].copy_from_slice(&rsrc_rva.to_le_bytes());
    pe[opt + 132..opt + 136].copy_from_slice(&(rsrc.len() as u32).to_le_bytes());
    let sec = opt + usize::from(opt_size);
    pe[sec..sec + 5].copy_from_slice(b".rsrc");
    pe[sec + 8..sec + 12].copy_from_slice(&(rsrc.len() as u32).to_le_bytes());
    pe[sec + 12..sec + 16].copy_from_slice(&rsrc_rva.to_le_bytes());
    pe[sec + 16..sec + 20].copy_from_slice(&(rsrc.len() as u32).to_le_bytes());
    pe[sec + 20..sec + 24].copy_from_slice(&(rsrc_raw as u32).to_le_bytes());
    pe[rsrc_raw..].copy_from_slice(&rsrc);
    pe
}

#[test]
fn restamp_updates_pe_version_info_in_place() {
    let mut pe = minimal_pe(program("amux").unwrap(), "0.1.0");
    let before = embedded(&pe).unwrap();
    assert_eq!(before.file_version, [0, 1, 0, 0]);
    assert_eq!(before.string("FileVersion"), Some("0.1.0"));
    assert_eq!(before.string("ProductVersion"), Some("0.1.0"));

    restamp(&mut pe, "0.10.5").unwrap();
    let after = embedded(&pe).unwrap();
    assert_eq!(after.file_version, [0, 10, 5, 0]);
    assert_eq!(after.string("FileVersion"), Some("0.10.5"));
    assert_eq!(after.string("ProductVersion"), Some("0.10.5"));
    assert_eq!(after.manifest, MANIFEST);
    assert_eq!(after.string("OriginalFilename"), Some("amux.exe"));

    // Verify PE checksum was recomputed cleanly.
    let checksum_offset = 0x84 + 20 + 64;
    assert_eq!(
        u32_at(&pe, checksum_offset),
        Some(pe_checksum(&pe, checksum_offset))
    );

    // Restamping again with a longer prerelease and then a shorter version works cleanly.
    restamp(&mut pe, "1.2.3-rc.12").unwrap();
    let rc = embedded(&pe).unwrap();
    assert_eq!(rc.file_version, [1, 2, 3, 0]);
    assert_eq!(rc.string("ProductVersion"), Some("1.2.3-rc.12"));

    restamp(&mut pe, "2.0.0").unwrap();
    let final_info = embedded(&pe).unwrap();
    assert_eq!(final_info.file_version, [2, 0, 0, 0]);
    assert_eq!(final_info.string("FileVersion"), Some("2.0.0"));
    assert_eq!(final_info.string("ProductVersion"), Some("2.0.0"));
}

#[test]
fn restamp_rejects_oversized_or_non_ascii_versions() {
    let mut pe = minimal_pe(program("amux").unwrap(), "0.1.0");
    assert!(restamp(&mut pe, "").is_err());
    assert!(restamp(&mut pe, &"1".repeat(MAX_VERSION_LEN + 1)).is_err());
    assert!(restamp(&mut pe, "1.0.0-β").is_err());
}
