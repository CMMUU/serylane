// SPDX-License-Identifier: GPL-3.0-only
//! Metadata-only preview of a narrow Clash Verge Rev v2.5.10 export ZIP shape.
//! Members, local headers, CRCs, settings and backup provenance are NOT verified.
#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use zip::read::{ArchiveOffset, Config, ZipArchive};

const MIB: usize = 1024 * 1024;
const FOOTER_LEN: usize = 22;
const CENTRAL_HEADER_LEN: usize = 46;
const MIN_LOCAL_HEADER_LEN: u64 = 30;
const PROFILE_PREFIX: &str = "profiles/";
const MAX_NAME: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    pub max_archive_bytes: usize,
    pub max_directory_bytes: usize,
    pub max_entries: usize,
    pub max_member_bytes: u64,
    pub max_declared_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 16 * MIB,
            max_directory_bytes: MIB,
            max_entries: 4_096,
            max_member_bytes: 8 * MIB as u64,
            max_declared_bytes: 16 * MIB as u64,
        }
    }
}

impl Limits {
    // Consumers can make validation stricter, not disable the hard caps.
    fn bounded(self) -> Self {
        let cap = Self::default();
        Self {
            max_archive_bytes: self.max_archive_bytes.min(cap.max_archive_bytes),
            max_directory_bytes: self.max_directory_bytes.min(cap.max_directory_bytes),
            max_entries: self.max_entries.min(cap.max_entries),
            max_member_bytes: self.max_member_bytes.min(cap.max_member_bytes),
            max_declared_bytes: self.max_declared_bytes.min(cap.max_declared_bytes),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rejection {
    ArchiveBounds,
    DirectoryBounds,
    CountBounds,
    SizeBounds,
    InvalidMetadata,
    UnsupportedEnvelope,
    UnsupportedMember,
    UnsupportedName,
    OutsideLayout,
    AmbiguousNames,
    MissingCoreFiles,
    MissingProfilesDirectory,
}

impl fmt::Display for Rejection {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "Backup metadata preview rejected: {self:?}")
    }
}

impl std::error::Error for Rejection {}

/// Receipt of the central-directory layout only, NOT permission to restore.
/// Counts and bytes are declared by untrusted ZIP metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub struct LayoutPreview {
    entry_count: usize,
    profile_file_count: usize,
    dns_config_listed: bool,
    declared_bytes: u64,
}

impl LayoutPreview {
    pub fn entry_count(self) -> usize {
        self.entry_count
    }
    pub fn profile_file_count(self) -> usize {
        self.profile_file_count
    }
    pub fn dns_config_listed(self) -> bool {
        self.dns_config_listed
    }
    pub fn declared_bytes(self) -> u64 {
        self.declared_bytes
    }
}

/// Accepts in-memory bytes only. No path, stream, member or extraction API.
pub fn preview_stored_layout(archive: &[u8]) -> Result<LayoutPreview, Rejection> {
    preview_stored_layout_with_limits(archive, Limits::default())
}

pub fn preview_stored_layout_with_limits(
    archive: &[u8],
    limits: Limits,
) -> Result<LayoutPreview, Rejection> {
    let limits = limits.bounded();
    let envelope = bounded_envelope(archive, limits)?;
    summarize(envelope, limits)
}

struct DirectoryEnvelope<'a> {
    offset: usize,
    entries: usize,
    metadata: &'a [u8],
}

fn bounded_envelope(bytes: &[u8], limits: Limits) -> Result<DirectoryEnvelope<'_>, Rejection> {
    if bytes.len() > limits.max_archive_bytes {
        return Err(Rejection::ArchiveBounds);
    }
    let footer_offset = bytes
        .len()
        .checked_sub(FOOTER_LEN)
        .ok_or(Rejection::InvalidMetadata)?;
    let footer = &bytes[footer_offset..];
    // Exactly one small single-disk directory, with no trailing comment.
    if footer.get(..4) != Some(b"PK\x05\x06") {
        return Err(Rejection::UnsupportedEnvelope);
    }
    if le16(footer, 4)? != 0 || le16(footer, 6)? != 0 || le16(footer, 20)? != 0 {
        return Err(Rejection::UnsupportedEnvelope);
    }
    let entries = usize::from(le16(footer, 10)?);
    if entries != usize::from(le16(footer, 8)?) {
        return Err(Rejection::UnsupportedEnvelope);
    }
    if entries == 0 || entries > limits.max_entries {
        return Err(Rejection::CountBounds);
    }
    let directory_len = le32(footer, 12)? as usize;
    let offset = le32(footer, 16)? as usize;
    if directory_len > limits.max_directory_bytes {
        return Err(Rejection::DirectoryBounds);
    }
    if directory_len < entries * CENTRAL_HEADER_LEN
        || offset.checked_add(directory_len) != Some(footer_offset)
        || offset == 0
    {
        return Err(Rejection::InvalidMetadata);
    }

    // Only from the declared central boundary onward is accessible below.
    let metadata = &bytes[offset..];
    validate_complete_central_framing(&metadata[..directory_len], entries)?;
    Ok(DirectoryEnvelope {
        offset,
        entries,
        metadata,
    })
}

fn validate_complete_central_framing(mut fields: &[u8], entries: usize) -> Result<(), Rejection> {
    for _ in 0..entries {
        let header = fields
            .get(..CENTRAL_HEADER_LEN)
            .ok_or(Rejection::InvalidMetadata)?;
        if header.get(..4) != Some(b"PK\x01\x02") {
            return Err(Rejection::InvalidMetadata);
        }
        let name_len = usize::from(le16(header, 28)?);
        if name_len == 0 || name_len > MAX_NAME {
            return Err(Rejection::UnsupportedName);
        }
        // This narrow exporter subset uses no extra records or comments, and
        // rejects any second interpretation of the member name.
        if le16(header, 30)? != 0 || le16(header, 32)? != 0 || le16(header, 34)? != 0 {
            return Err(Rejection::UnsupportedEnvelope);
        }
        fields = fields
            .get(CENTRAL_HEADER_LEN + name_len..)
            .ok_or(Rejection::InvalidMetadata)?;
    }
    if fields.is_empty() {
        Ok(())
    } else {
        Err(Rejection::InvalidMetadata)
    }
}

fn le16(bytes: &[u8], offset: usize) -> Result<u16, Rejection> {
    let bytes = bytes
        .get(offset..offset + 2)
        .ok_or(Rejection::InvalidMetadata)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn le32(bytes: &[u8], offset: usize) -> Result<u32, Rejection> {
    let bytes = bytes
        .get(offset..offset + 4)
        .ok_or(Rejection::InvalidMetadata)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

// The ZIP reader may search backwards through a virtual file. It is not
// handed any byte preceding the central directory, even if it reads there.
struct MetadataView<'a> {
    first_available: usize,
    metadata: &'a [u8],
    position: usize,
}

impl MetadataView<'_> {
    fn len(&self) -> usize {
        self.first_available + self.metadata.len()
    }
}

impl Read for MetadataView<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let read = out.len().min(self.len().saturating_sub(self.position));
        if read == 0 {
            return Ok(0);
        }
        let masked = read.min(self.first_available.saturating_sub(self.position));
        out[..masked].fill(0);
        if masked < read {
            let from = self.position + masked - self.first_available;
            out[masked..read].copy_from_slice(&self.metadata[from..from + read - masked]);
        }
        self.position += read;
        Ok(read)
    }
}

impl Seek for MetadataView<'_> {
    fn seek(&mut self, seek: SeekFrom) -> io::Result<u64> {
        let offset = match seek {
            SeekFrom::Start(value) => i128::from(value),
            SeekFrom::End(delta) => self.len() as i128 + i128::from(delta),
            SeekFrom::Current(delta) => self.position as i128 + i128::from(delta),
        };
        let position = usize::try_from(offset).map_err(|_| io::ErrorKind::InvalidInput)?;
        if position > self.len() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.position = position;
        Ok(position as u64)
    }
}

fn summarize(envelope: DirectoryEnvelope<'_>, limits: Limits) -> Result<LayoutPreview, Rejection> {
    let central_offset = envelope.offset as u64;
    let masked = MetadataView {
        first_available: envelope.offset,
        metadata: envelope.metadata,
        position: 0,
    };
    let config = Config {
        archive_offset: ArchiveOffset::Known(0),
    };
    let zip = ZipArchive::with_config(config, masked).map_err(|_| Rejection::InvalidMetadata)?;
    if zip.has_duplicate_names() {
        return Err(Rejection::AmbiguousNames);
    }
    if zip.len() != envelope.entries
        || zip.central_directory_start() != central_offset
        || zip.offset() != 0
        || !zip.comment().is_empty()
        || zip.raw_zip64_extensible_data_sector().is_some()
    {
        return Err(Rejection::InvalidMetadata);
    }

    let mut profile_dir = false;
    let mut required_files = 0u8;
    let mut profile_file_count = 0;
    let mut dns_config_listed = false;
    let mut declared_bytes = 0u64;
    let mut minimum_extents = Vec::with_capacity(zip.len());
    let mut seen_names = BTreeSet::new();

    for index in 0..zip.len() {
        // Central metadata only: not by_index, by_index_raw or a member reader.
        let entry = zip
            .by_index_data(index)
            .map_err(|_| Rejection::InvalidMetadata)?;
        let name = std::str::from_utf8(entry.name_raw()).map_err(|_| Rejection::UnsupportedName)?;
        if !name.is_ascii()
            || entry
                .name()
                .map_err(|_| Rejection::UnsupportedName)?
                .as_ref()
                != name
        {
            return Err(Rejection::UnsupportedName);
        }
        if !seen_names.insert(name.to_ascii_lowercase()) {
            return Err(Rejection::AmbiguousNames);
        }

        let is_dir = name.ends_with('/');
        let kind = entry.unix_mode().unwrap_or_default() & 0o170000;
        let expected_kind = if is_dir { 0o040000 } else { 0o100000 };
        if entry.is_dir() != is_dir
            || entry.is_symlink()
            || (kind != 0 && kind != expected_kind)
            || (entry.external_attributes() & 0x10 != 0 && !is_dir)
            || entry.encrypted()
            || entry.flags().as_u16() & !0x0800 != 0
            || entry.compression() != zip::CompressionMethod::Stored
            || !entry.comment().is_empty()
        {
            return Err(Rejection::UnsupportedMember);
        }

        let size = entry.size();
        if size != entry.compressed_size()
            || size > limits.max_member_bytes
            || (is_dir && size != 0)
        {
            return Err(Rejection::SizeBounds);
        }
        declared_bytes = declared_bytes
            .checked_add(size)
            .ok_or(Rejection::SizeBounds)?;
        if declared_bytes > limits.max_declared_bytes {
            return Err(Rejection::SizeBounds);
        }
        let start = entry.header_start();
        let end = start
            .checked_add(MIN_LOCAL_HEADER_LEN + name.len() as u64)
            .and_then(|min| min.checked_add(size))
            .ok_or(Rejection::InvalidMetadata)?;
        if end > central_offset {
            return Err(Rejection::InvalidMetadata);
        }
        minimum_extents.push((start, end));

        match name {
            "profiles/" => profile_dir = true,
            "config.yaml" => required_files |= 1,
            "verge.yaml" => required_files |= 2,
            "profiles.yaml" => required_files |= 4,
            "dns_config.yaml" => dns_config_listed = true,
            _ => match name.strip_prefix(PROFILE_PREFIX) {
                Some(child) if !is_dir && portable_child(child) => profile_file_count += 1,
                Some(child) if !child.contains('/') => return Err(Rejection::UnsupportedName),
                _ => return Err(Rejection::OutsideLayout),
            },
        }
    }

    minimum_extents.sort_unstable();
    let mut next = 0;
    for (start, end) in minimum_extents {
        if start != next {
            return Err(Rejection::UnsupportedEnvelope);
        }
        next = end;
    }
    if next != central_offset {
        return Err(Rejection::UnsupportedEnvelope);
    }

    if required_files != 7 {
        return Err(Rejection::MissingCoreFiles);
    }
    if !profile_dir {
        return Err(Rejection::MissingProfilesDirectory);
    }
    Ok(LayoutPreview {
        entry_count: envelope.entries,
        profile_file_count,
        dns_config_listed,
        declared_bytes,
    })
}

fn portable_child(child: &str) -> bool {
    if child.is_empty()
        || child.starts_with('.')
        || child.ends_with('.')
        || !child
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
    {
        return false;
    }
    let base = child
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    !(matches!(base.as_str(), "con" | "prn" | "aux" | "nul")
        || (base.len() == 4
            && (base.starts_with("com") || base.starts_with("lpt"))
            && matches!(base.as_bytes()[3], b'1'..=b'9')))
}

#[cfg(test)]
mod metadata_view_tests {
    use super::*;

    #[test]
    fn zip_reader_has_only_a_masked_body_and_the_explicit_metadata_slice() {
        let directory = *b"metadata";
        let mut view = MetadataView {
            first_available: 5,
            metadata: &directory,
            position: 0,
        };
        let mut result = [255; 13];
        view.read_exact(&mut result).unwrap();
        assert_eq!(&result[..5], &[0; 5]);
        assert_eq!(&result[5..], &directory);
        assert_eq!(view.read(&mut result).unwrap(), 0);

        view.seek(SeekFrom::Start(3)).unwrap();
        view.read_exact(&mut result[..4]).unwrap();
        assert_eq!(&result[..4], b"\0\0me");
        assert!(view.seek(SeekFrom::End(1)).is_err());
    }
}
