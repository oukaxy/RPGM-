use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::config::ui_msg;
use crate::error::RpgtlError;

#[derive(Debug, Clone)]
pub struct ZipEntryMeta {
    pub name: String,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub archive_index: usize,
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(data);
    h.finalize()
}

pub fn sanitize_zip_path(raw: &str) -> Result<String, RpgtlError> {
    if raw.is_empty() || raw.as_bytes().contains(&0) {
        return Err(RpgtlError::Zip(format!("Path ZIP tidak aman: {raw}")));
    }
    let bytes = raw.as_bytes();
    if bytes[0] == b'/' || bytes[0] == b'\\' {
        return Err(RpgtlError::Zip(format!("Path ZIP tidak aman: {raw}")));
    }
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(RpgtlError::Zip(format!("Path ZIP tidak aman: {raw}")));
    }
    if raw.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(RpgtlError::Zip(format!("Path ZIP tidak aman: {raw}")));
    }
    if raw.contains('\\') {
        Ok(raw.replace('\\', "/"))
    } else {
        Ok(raw.to_string())
    }
}

pub struct ZipStreamReader<R: Read + Seek> {
    archive: ZipArchive<BufReader<R>>,
    metas: Vec<ZipEntryMeta>,
}

impl<R: Read + Seek> ZipStreamReader<R> {
    pub fn open(reader: R) -> Result<Self, RpgtlError> {
        let buffered = BufReader::with_capacity(64 * 1024, reader);
        let mut archive = ZipArchive::new(buffered)
            .map_err(|_| RpgtlError::Zip(ui_msg::ZIP_BAD.to_string()))?;
        let mut metas = Vec::with_capacity(archive.len());
        for i in 0..archive.len() {
            let f = archive
                .by_index_raw(i)
                .map_err(|e| RpgtlError::Zip(e.to_string()))?;
            if f.is_dir() {
                continue;
            }
            metas.push(ZipEntryMeta {
                name: f.name().to_string(),
                compressed_size: f.compressed_size(),
                uncompressed_size: f.size(),
                archive_index: i,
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

    pub fn read_entry_bytes_limited(
        &mut self,
        name: &str,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, RpgtlError> {
        let f = self
            .archive
            .by_name(name)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        read_zip_file_limited(f, name, max_bytes)
    }

    pub fn read_entry_bytes_limited_by_index(
        &mut self,
        archive_index: usize,
        name: &str,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, RpgtlError> {
        let f = self
            .archive
            .by_index(archive_index)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        read_zip_file_limited(f, name, max_bytes)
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

    pub fn extract_entry_to_file_by_index(
        &mut self,
        archive_index: usize,
        name: &str,
        dest: &Path,
    ) -> Result<u64, RpgtlError> {
        let mut f = self
            .archive
            .by_index(archive_index)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        let mut out = BufWriter::with_capacity(256 * 1024, File::create(dest)?);
        let n = io::copy(&mut f, &mut out).map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        out.flush()?;
        Ok(n)
    }

    pub fn read_entry_limited_to_writer<W: Write>(
        &mut self,
        name: &str,
        max_bytes: u64,
        out: &mut W,
    ) -> Result<Option<u64>, RpgtlError> {
        let f = self
            .archive
            .by_name(name)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        if f.size() > max_bytes {
            return Ok(None);
        }
        let n = io::copy(&mut f.take(max_bytes + 1), out)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        if n > max_bytes {
            return Ok(None);
        }
        Ok(Some(n))
    }

    pub fn open_entry_limited<'a>(
        &'a mut self,
        name: &str,
        max_bytes: u64,
    ) -> Result<Option<io::Take<zip::read::ZipFile<'a, BufReader<R>>>>, RpgtlError> {
        let f = self
            .archive
            .by_name(name)
            .map_err(|e| RpgtlError::Zip(format!("{name}: {e}")))?;
        if f.size() > max_bytes {
            return Ok(None);
        }
        Ok(Some(f.take(max_bytes + 1)))
    }
}

fn read_zip_file_limited<R: Read>(
    f: zip::read::ZipFile<'_, R>,
    name: &str,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, RpgtlError> {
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

pub fn zip_file_options(compress: bool) -> SimpleFileOptions {
    if compress {
        // Level 1 is drastically faster on mobile ARM64 while still compressing JSON/rvdata2 well.
        SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(1))
    } else {
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
    }
}

pub fn create_zip_writer(path: &Path) -> Result<ZipWriter<BufWriter<File>>, RpgtlError> {
    let file = File::create(path)?;
    Ok(ZipWriter::new(BufWriter::with_capacity(256 * 1024, file)))
}

pub fn write_zip_to_file_refs<'a, I>(
    path: &Path,
    entries: I,
    compress: bool,
) -> Result<(), RpgtlError>
where
    I: IntoIterator<Item = (&'a str, &'a [u8])>,
{
    let mut writer = create_zip_writer(path)?;
    let opts = zip_file_options(compress);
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

pub fn write_zip_to_file(
    path: &Path,
    entries: &[(String, Vec<u8>)],
    compress: bool,
) -> Result<(), RpgtlError> {
    write_zip_to_file_refs(
        path,
        entries.iter().map(|(n, d)| (n.as_str(), d.as_slice())),
        compress,
    )
}
