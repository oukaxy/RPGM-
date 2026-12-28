use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, Write};
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::config::ui_msg;
use crate::error::RpgtlError;

#[derive(Debug, Clone)]
pub struct ZipEntryMeta {
    pub name: String,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(data);
    h.finalize()
}

pub fn sanitize_zip_path(raw: &str) -> Result<String, RpgtlError> {
    static BAD_PATH: OnceLock<Regex> = OnceLock::new();
    let bad = BAD_PATH
        .get_or_init(|| Regex::new(r"(^|[\\/])\.\.([\\/]|$)|^[\\/]|^[A-Za-z]:|\x00").unwrap());
    if raw.is_empty() || bad.is_match(raw) {
        return Err(RpgtlError::Zip(format!("Path ZIP tidak aman: {raw}")));
    }
    Ok(raw.replace('\\', "/"))
}

pub struct ZipStreamReader<R: Read + Seek> {
    archive: ZipArchive<R>,
    metas: Vec<ZipEntryMeta>,
}

impl<R: Read + Seek> ZipStreamReader<R> {
    pub fn open(reader: R) -> Result<Self, RpgtlError> {
        let mut archive = ZipArchive::new(reader).map_err(|_| RpgtlError::Zip(ui_msg::ZIP_BAD.to_string()))?;
        let mut metas = Vec::with_capacity(archive.len());
        for i in 0..archive.len() {
            let f = archive.by_index_raw(i).map_err(|e| RpgtlError::Zip(e.to_string()))?;
            if f.is_dir() {
                continue;
            }
            metas.push(ZipEntryMeta {
                name: f.name().to_string(),
                compressed_size: f.compressed_size(),
                uncompressed_size: f.size(),
            });
        }
        Ok(Self { archive, metas })
    }

    pub fn entries(&self) -> &[ZipEntryMeta] {
        &self.metas
    }

    pub fn read_entry_bytes(&mut self, name: &str) -> Result<Vec<u8>, RpgtlError> {
        let mut f = self
            .archive
            .by_name(name)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        let mut out = Vec::with_capacity(f.size().min(16 * 1024 * 1024) as usize);
        f.read_to_end(&mut out)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        Ok(out)
    }

    pub fn read_entry_bytes_limited(&mut self, name: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, RpgtlError> {
        let f = self
            .archive
            .by_name(name)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        if f.size() > max_bytes as u64 {
            return Ok(None);
        }
        let mut out = Vec::with_capacity(f.size().min(16 * 1024 * 1024) as usize);
        f.take(max_bytes as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        if out.len() > max_bytes {
            return Ok(None);
        }
        Ok(Some(out))
    }

    pub fn extract_entry_to_file(&mut self, name: &str, dest: &Path) -> Result<u64, RpgtlError> {
        let mut f = self
            .archive
            .by_name(name)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        let mut out = BufWriter::with_capacity(256 * 1024, File::create(dest)?);
        let n = io::copy(&mut f, &mut out).map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        out.flush()?;
        Ok(n)
    }
}

pub fn write_zip_to_file(
    path: &Path,
    entries: &[(String, Vec<u8>)],
    compress: bool,
) -> Result<(), RpgtlError> {
    let file = File::create(path)?;
    let mut writer = ZipWriter::new(BufWriter::with_capacity(256 * 1024, file));
    let method = if compress {
        CompressionMethod::Deflated
    } else {
        CompressionMethod::Stored
    };
    let opts = SimpleFileOptions::default().compression_method(method);
    for (name, data) in entries {
        let safe = sanitize_zip_path(name)?;
        writer
            .start_file(safe, opts)
            .map_err(|e| RpgtlError::Zip(e.to_string()))?;
        writer.write_all(data)?;
    }
    writer.finish().map_err(|e| RpgtlError::Zip(e.to_string()))?;
    Ok(())
}
