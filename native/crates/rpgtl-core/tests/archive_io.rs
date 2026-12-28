use std::collections::HashMap;
use std::io::{Cursor, Seek, SeekFrom, Write};

use base64::Engine;
use rpgtl_core::rgss3a::{parse_rgss3a, read_rgss3a_entry, rebuild_rgss3a, rgss_xor};
use rpgtl_core::zip_io::{crc32, sanitize_zip_path, write_zip_to_file, ZipStreamReader};
use serde_json::Value;

fn b64_dec(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(s).unwrap()
}

fn load_rgss_fixture() -> Value {
    let path = format!("{}/tests/fixtures/rgss3a.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn rgss3a_matches_golden_fixture_and_rebuilds_byte_for_byte() {
    let fx = load_rgss_fixture();
    let orig = b64_dec(fx["origB64"].as_str().unwrap());
    let exp_sys = b64_dec(fx["expectedSystemB64"].as_str().unwrap());
    let exp_act = b64_dec(fx["expectedActorsB64"].as_str().unwrap());
    let repl_sys = b64_dec(fx["replacementSystemB64"].as_str().unwrap());
    let exp_rebuilt = b64_dec(fx["expectedRebuiltB64"].as_str().unwrap());

    let mut cur = Cursor::new(&orig);
    let hdr = parse_rgss3a(&mut cur).unwrap();
    assert_eq!(hdr.entries.len(), 3);

    let sys_ent = hdr.entries.iter().find(|e| e.name == "Data/System.rvdata2").unwrap();
    let act_ent = hdr.entries.iter().find(|e| e.name == "Data/Actors.rvdata2").unwrap();
    assert_eq!(read_rgss3a_entry(&mut cur, sys_ent).unwrap(), exp_sys);
    assert_eq!(read_rgss3a_entry(&mut cur, act_ent).unwrap(), exp_act);

    let mut repl = HashMap::new();
    repl.insert("Data/System.rvdata2".to_string(), repl_sys);
    let mut dst = Vec::new();
    let rep = rebuild_rgss3a(&mut cur, &mut dst, &repl).unwrap();
    assert_eq!(rep.replaced, 1);
    assert!(rep.missing.is_empty());
    assert_eq!(dst, exp_rebuilt);
}

#[test]
fn zip_roundtrip_and_streaming_extract_and_crc() {
    let dir = tempfile::tempdir().unwrap();
    let zpath = dir.path().join("sample.zip");
    let data1 = b"Hello RPG Maker!".repeat(100);
    let data2 = "日本語テスト".as_bytes().to_vec();
    assert_eq!(crc32(b"123456789"), 0xcbf43926);

    write_zip_to_file(
        &zpath,
        &[
            ("data/Map001.json".to_string(), data1.clone()),
            ("data/System.json".to_string(), data2.clone()),
        ],
        true,
    )
    .unwrap();

    let mut zr = ZipStreamReader::open(std::fs::File::open(&zpath).unwrap()).unwrap();
    assert_eq!(zr.entries().len(), 2);
    assert_eq!(zr.read_entry_bytes("data/Map001.json").unwrap(), data1);
    let out_file = dir.path().join("extracted.json");
    zr.extract_entry_to_file("data/System.json", &out_file).unwrap();
    assert_eq!(std::fs::read(&out_file).unwrap(), data2);
}

#[test]
fn corrupt_archives_and_zip_slip_return_typed_errors() {
    assert!(sanitize_zip_path("../../evil.txt").is_err());
    assert!(sanitize_zip_path("/etc/passwd").is_err());
    assert!(sanitize_zip_path("C:\\windows\\win.ini").is_err());
    assert!(sanitize_zip_path("data/a\0b.json").is_err());
    assert_eq!(sanitize_zip_path("www/data/Map001.json").unwrap(), "www/data/Map001.json");

    // Bad RGSS3A header
    assert!(parse_rgss3a(&mut Cursor::new(b"NOTRGSS\x03\0\0\0\0")).is_err());
    // Truncated RGSS3A
    assert!(parse_rgss3a(&mut Cursor::new(b"RGSSAD\0\x03\x01\x02")).is_err());
    // Out-of-bounds offset in RGSS3A table
    let seed: u32 = 123;
    let key = seed.wrapping_mul(9).wrapping_add(3);
    let mut bad = Vec::new();
    bad.extend_from_slice(b"RGSSAD\0\x03");
    bad.extend_from_slice(&seed.to_le_bytes());
    bad.extend_from_slice(&(9999u32 ^ key).to_le_bytes());
    bad.extend_from_slice(&(50u32 ^ key).to_le_bytes());
    bad.extend_from_slice(&(0u32 ^ key).to_le_bytes());
    bad.extend_from_slice(&(1u32 ^ key).to_le_bytes());
    bad.push(b'a' ^ (key as u8));
    bad.extend_from_slice(&key.to_le_bytes());
    assert!(parse_rgss3a(&mut Cursor::new(bad)).is_err());

    // Truncated ZIP
    assert!(ZipStreamReader::open(Cursor::new(b"PK\x03\x04truncated")).is_err());
}

#[test]
fn large_60mb_rgss3a_streams_rebuild_preserving_untouched_assets() {
    let dir = tempfile::tempdir().unwrap();
    let src_path = dir.path().join("Game.rgss3a");
    let dst_path = dir.path().join("Game_patched.rgss3a");

    let seed: u32 = 0xdeadbeef;
    let key = seed.wrapping_mul(9).wrapping_add(3);
    let chunk_size = 6 * 1024 * 1024; // 6 MiB * 10 = 60 MiB
    let sys_orig = b"ORIGINAL_SYSTEM".to_vec();
    let sys_new = b"TRANSLATED_SYSTEM_DATA".to_vec();

    let mut entries: Vec<(String, u32, usize)> = vec![("Data\\System.rvdata2".into(), 0x1111, sys_orig.len())];
    for i in 0..10u32 {
        entries.push((format!("Audio\\bgm_{i}.ogg"), 0x2200 + i, chunk_size));
    }

    let tbl_len = entries.iter().map(|(n, _, _)| 16 + n.len()).sum::<usize>() + 4;
    let mut f = std::fs::File::create(&src_path).unwrap();
    f.write_all(b"RGSSAD\0\x03").unwrap();
    f.write_all(&seed.to_le_bytes()).unwrap();
    let mut off = (12 + tbl_len) as u32;
    for (name, fk, len) in &entries {
        f.write_all(&(off ^ key).to_le_bytes()).unwrap();
        f.write_all(&((*len as u32) ^ key).to_le_bytes()).unwrap();
        f.write_all(&(fk ^ key).to_le_bytes()).unwrap();
        f.write_all(&((name.len() as u32) ^ key).to_le_bytes()).unwrap();
        let nb: Vec<u8> = name
            .bytes()
            .enumerate()
            .map(|(i, b)| b ^ ((key >> (8 * (i % 4))) & 0xff) as u8)
            .collect();
        f.write_all(&nb).unwrap();
        off += *len as u32;
    }
    f.write_all(&key.to_le_bytes()).unwrap();

    let mut sys_enc = sys_orig.clone();
    rgss_xor(&mut sys_enc, 0x1111);
    f.write_all(&sys_enc).unwrap();

    // Write 10 * 6 MiB dummy chunks (fast pattern)
    let mut expected_bgm0_head = vec![0u8; 64];
    for i in 0..10u32 {
        let block = vec![(i as u8) ^ 0x5a; 1024 * 1024];
        for m in 0..6 {
            if i == 0 && m == 0 {
                expected_bgm0_head.copy_from_slice(&block[..64]);
            }
            f.write_all(&block).unwrap();
        }
    }
    drop(f);

    let mut src = std::fs::File::open(&src_path).unwrap();
    let mut dst = std::fs::File::create(&dst_path).unwrap();
    let mut repl = HashMap::new();
    repl.insert("Data/System.rvdata2".to_string(), sys_new.clone());
    let rep = rebuild_rgss3a(&mut src, &mut dst, &repl).unwrap();
    assert_eq!(rep.replaced, 1);
    assert!(rep.missing.is_empty());
    drop(dst);

    let mut check = std::fs::File::open(&dst_path).unwrap();
    let hdr = parse_rgss3a(&mut check).unwrap();
    assert_eq!(hdr.entries.len(), 11);
    let sys_ent = hdr.entries.iter().find(|e| e.name == "Data/System.rvdata2").unwrap();
    assert_eq!(read_rgss3a_entry(&mut check, sys_ent).unwrap(), sys_new);

    let bgm0 = hdr.entries.iter().find(|e| e.name == "Audio/bgm_0.ogg").unwrap();
    check.seek(SeekFrom::Start(bgm0.offset)).unwrap();
    let mut head_buf = vec![0u8; 64];
    std::io::Read::read_exact(&mut check, &mut head_buf).unwrap();
    assert_eq!(head_buf, expected_bgm0_head);
}
