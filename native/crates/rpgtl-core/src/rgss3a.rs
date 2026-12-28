use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};

use crate::config::ui_msg;
use crate::error::RpgtlError;

#[derive(Debug, Clone)]
pub struct RgssEntry {
    pub name_raw: Vec<u8>,
    pub name: String,
    pub offset: u64,
    pub len: u32,
    pub fk: u32,
}

#[derive(Debug, Clone)]
pub struct RgssHeader {
    pub head: [u8; 12],
    pub key: u32,
    pub entries: Vec<RgssEntry>,
}

#[derive(Debug, Clone)]
pub struct RgssRebuildReport {
    pub replaced: usize,
    pub missing: Vec<String>,
}

/// Symmetric XOR cipher used by RGSS3A (both decrypt and encrypt).
pub fn rgss_xor(buf: &mut [u8], mut k: u32) {
    let mut i = 0usize;
    while i + 4 <= buf.len() {
        let word = u32::from_le_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]);
        let out = (word ^ k).to_le_bytes();
        buf[i..i + 4].copy_from_slice(&out);
        k = k.wrapping_mul(7).wrapping_add(3);
        i += 4;
    }
    let mut shift = 0u32;
    while i < buf.len() {
        buf[i] ^= ((k >> shift) & 0xff) as u8;
        i += 1;
        shift += 8;
    }
}

fn read_u32_le<R: Read>(r: &mut R) -> Result<u32, RpgtlError> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)
        .map_err(|_| RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()))?;
    Ok(u32::from_le_bytes(b))
}

pub fn parse_rgss3a<R: Read + Seek>(r: &mut R) -> Result<RgssHeader, RpgtlError> {
    let file_len = r
        .seek(SeekFrom::End(0))
        .map_err(|_| RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()))?;
    if file_len < 16 {
        return Err(RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()));
    }
    r.seek(SeekFrom::Start(0))?;
    let mut head = [0u8; 12];
    r.read_exact(&mut head)
        .map_err(|_| RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()))?;
    if &head[..6] != b"RGSSAD" || head[7] != 3 {
        return Err(RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()));
    }
    let seed = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
    let key = seed.wrapping_mul(9).wrapping_add(3);

    let mut entries = Vec::new();
    loop {
        let off = read_u32_le(r)? ^ key;
        if off == 0 {
            break;
        }
        let len = read_u32_le(r)? ^ key;
        let fk = read_u32_le(r)? ^ key;
        let nl = (read_u32_le(r)? ^ key) as usize;
        if nl > 1024 {
            return Err(RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()));
        }
        let mut name_raw = vec![0u8; nl];
        r.read_exact(&mut name_raw)
            .map_err(|_| RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()))?;
        for (i, b) in name_raw.iter_mut().enumerate() {
            *b ^= ((key >> (8 * (i % 4))) & 0xff) as u8;
        }
        let end = (off as u64)
            .checked_add(len as u64)
            .ok_or_else(|| RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()))?;
        if end > file_len {
            return Err(RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()));
        }
        let name = String::from_utf8_lossy(&name_raw).replace('\\', "/");
        entries.push(RgssEntry {
            name_raw,
            name,
            offset: off as u64,
            len,
            fk,
        });
    }

    Ok(RgssHeader { head, key, entries })
}

pub fn read_rgss3a_entry<R: Read + Seek>(r: &mut R, e: &RgssEntry) -> Result<Vec<u8>, RpgtlError> {
    r.seek(SeekFrom::Start(e.offset))?;
    let mut buf = vec![0u8; e.len as usize];
    r.read_exact(&mut buf)
        .map_err(|_| RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()))?;
    rgss_xor(&mut buf, e.fk);
    Ok(buf)
}

fn copy_span<R: Read + Seek, W: Write>(
    src: &mut R,
    dst: &mut W,
    start: u64,
    mut remaining: u64,
    buf: &mut [u8],
) -> Result<(), RpgtlError> {
    src.seek(SeekFrom::Start(start))?;
    while remaining > 0 {
        let take = (remaining as usize).min(buf.len());
        src.read_exact(&mut buf[..take])
            .map_err(|_| RpgtlError::Rgss3a(ui_msg::RGSS_BAD.to_string()))?;
        dst.write_all(&buf[..take])?;
        remaining -= take as u64;
    }
    Ok(())
}

pub fn rebuild_rgss3a<R: Read + Seek, W: Write>(
    src: &mut R,
    dst: &mut W,
    replacements: &HashMap<String, Vec<u8>>,
) -> Result<RgssRebuildReport, RpgtlError> {
    let hdr = parse_rgss3a(src)?;
    let map: HashMap<String, &Vec<u8>> = replacements
        .iter()
        .map(|(k, v)| (k.replace('\\', "/").to_lowercase(), v))
        .collect();
    let mut used = HashSet::new();

    let tbl_len: usize = hdr
        .entries
        .iter()
        .map(|e| 16 + e.name_raw.len())
        .sum::<usize>()
        + 4;
    let mut tbl = vec![0u8; tbl_len];
    let mut pos = 0usize;
    let mut off = 12u64 + tbl_len as u64;

    let mut plan: Vec<(u64, u64, Option<(Vec<u8>, u32)>)> = Vec::with_capacity(hdr.entries.len());
    for e in &hdr.entries {
        let key_low = e.name.to_lowercase();
        let repl = map.get(&key_low).copied();
        if repl.is_some() {
            used.insert(key_low);
        }
        let len = repl.map(|v| v.len() as u32).unwrap_or(e.len);
        let off32 = u32::try_from(off)
            .map_err(|_| RpgtlError::Rgss3a("Ukuran arsip RGSS3A melebihi batas 4 GB".to_string()))?;
        tbl[pos..pos + 4].copy_from_slice(&(off32 ^ hdr.key).to_le_bytes());
        tbl[pos + 4..pos + 8].copy_from_slice(&(len ^ hdr.key).to_le_bytes());
        tbl[pos + 8..pos + 12].copy_from_slice(&(e.fk ^ hdr.key).to_le_bytes());
        tbl[pos + 12..pos + 16].copy_from_slice(&((e.name_raw.len() as u32) ^ hdr.key).to_le_bytes());
        for (i, &b) in e.name_raw.iter().enumerate() {
            tbl[pos + 16 + i] = b ^ ((hdr.key >> (8 * (i % 4))) & 0xff) as u8;
        }
        pos += 16 + e.name_raw.len();
        off = off
            .checked_add(len as u64)
            .ok_or_else(|| RpgtlError::Rgss3a("Ukuran arsip RGSS3A overflow".to_string()))?;
        plan.push((e.offset, e.len as u64, repl.map(|v| (v.clone(), e.fk))));
    }
    tbl[pos..pos + 4].copy_from_slice(&hdr.key.to_le_bytes());

    dst.write_all(&hdr.head)?;
    dst.write_all(&tbl)?;

    let mut copy_buf = vec![0u8; 1024 * 1024]; // Fixed 1 MiB streaming buffer
    let mut run: Option<(u64, u64)> = None;
    for (orig_off, orig_len, repl) in plan {
        if let Some((mut data, fk)) = repl {
            if let Some((s, l)) = run.take() {
                copy_span(src, dst, s, l, &mut copy_buf)?;
            }
            rgss_xor(&mut data, fk);
            dst.write_all(&data)?;
        } else if let Some((s, l)) = run.as_mut() {
            if *s + *l == orig_off {
                *l += orig_len;
            } else {
                let (ps, pl) = (*s, *l);
                run = Some((orig_off, orig_len));
                copy_span(src, dst, ps, pl, &mut copy_buf)?;
            }
        } else {
            run = Some((orig_off, orig_len));
        }
    }
    if let Some((s, l)) = run {
        copy_span(src, dst, s, l, &mut copy_buf)?;
    }
    dst.flush()?;

    let mut missing: Vec<String> = map
        .keys()
        .filter(|k| !used.contains(*k))
        .cloned()
        .collect();
    missing.sort();
    Ok(RgssRebuildReport {
        replaced: used.len(),
        missing,
    })
}
