// SPDX-License-Identifier: GPL-3.0-only
//! Test-only deterministic ZIP export from schema-restricted synthetic byte fixtures.
#![forbid(unsafe_code)]

use serylane_backup_metadata_preview::{preview_stored_layout, LayoutPreview, Rejection};
use std::io::{Cursor, Write};
use std::num::NonZeroU16;
use zip::{write::SimpleFileOptions, CompressionMethod, DateTime, ZipWriter};

pub const MAX_FIXTURE_PROFILES: usize = 256;
const MARKER: &[u8] = b"fixture-number: ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidFixtureBytes;

/// Accepts only canonical synthetic integer records, never arbitrary document bytes.
#[derive(Clone, Copy)]
pub struct FixtureBytes<'a>(&'a [u8]);

impl<'a> FixtureBytes<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, InvalidFixtureBytes> {
        let digits = bytes
            .strip_prefix(MARKER)
            .and_then(|tail| tail.strip_suffix(b"\n"))
            .ok_or(InvalidFixtureBytes)?;
        if !(1..=10).contains(&digits.len())
            || (digits.len() > 1 && digits[0] == b'0')
            || !digits.iter().all(u8::is_ascii_digit)
            || std::str::from_utf8(digits)
                .ok()
                .and_then(|value| value.parse::<u32>().ok())
                .is_none()
        {
            return Err(InvalidFixtureBytes);
        }
        Ok(Self(bytes))
    }

    pub const fn bytes(self) -> &'a [u8] {
        self.0
    }
}

/// Finite allow-list for the mixed application settings file; no WebDAV fields can enter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsFixture {
    Light,
    Dark,
    System,
}

impl SettingsFixture {
    pub fn parse(bytes: &[u8]) -> Result<Self, InvalidFixtureBytes> {
        match bytes {
            b"theme_mode: light\n" => Ok(Self::Light),
            b"theme_mode: dark\n" => Ok(Self::Dark),
            b"theme_mode: system\n" => Ok(Self::System),
            _ => Err(InvalidFixtureBytes),
        }
    }

    pub const fn bytes(self) -> &'static [u8] {
        match self {
            Self::Light => b"theme_mode: light\n",
            Self::Dark => b"theme_mode: dark\n",
            Self::System => b"theme_mode: system\n",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProfileId(pub NonZeroU16);

#[derive(Clone, Copy)]
pub struct ProfileFixture<'a> {
    pub id: ProfileId,
    pub body: FixtureBytes<'a>,
}

pub struct ExportFixture<'a> {
    pub config: FixtureBytes<'a>,
    pub settings: SettingsFixture,
    pub profile_index: FixtureBytes<'a>,
    pub profiles: &'a [ProfileFixture<'a>],
    pub dns: Option<FixtureBytes<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportError {
    ProfileLimit,
    DuplicateProfile,
    InvalidFixedTimestamp,
    ZipWriter,
    LayoutRejected(Rejection),
    LayoutMismatch,
}

/// Records the narrow source schema, not a sanitizer claim about arbitrary inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebDavDisposition {
    ExcludedByFixtureInputSchema,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportReceipt {
    pub layout: LayoutPreview,
    pub webdav: WebDavDisposition,
}

pub struct FixtureZip {
    bytes: Vec<u8>,
    receipt: ExportReceipt,
}

impl FixtureZip {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub const fn receipt(&self) -> ExportReceipt {
        self.receipt
    }
}

/// Owns the Vec writer. There is no path, stream, file-reading, or destination adapter.
pub fn export_fixture(input: ExportFixture<'_>) -> Result<FixtureZip, ExportError> {
    if input.profiles.len() > MAX_FIXTURE_PROFILES {
        return Err(ExportError::ProfileLimit);
    }
    let mut profiles = input.profiles.to_vec();
    profiles.sort_unstable_by_key(|profile| profile.id);
    if profiles.windows(2).any(|pair| pair[0].id == pair[1].id) {
        return Err(ExportError::DuplicateProfile);
    }

    let fixed = DateTime::from_date_and_time(2000, 1, 1, 0, 0, 0)
        .map_err(|_| ExportError::InvalidFixedTimestamp)?;
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(fixed);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.add_directory("profiles/", options.unix_permissions(0o700))
        .map_err(|_| ExportError::ZipWriter)?;
    let file_options = options.unix_permissions(0o600);
    let mut declared: u64 = 0;
    for profile in profiles {
        let name = format!("profiles/fixture-{:05}.yaml", profile.id.0);
        write_entry(&mut zip, &name, file_options, profile.body.bytes())?;
        declared += profile.body.bytes().len() as u64;
    }
    for (name, fixture) in [
        ("config.yaml", input.config.bytes()),
        ("verge.yaml", input.settings.bytes()),
        ("profiles.yaml", input.profile_index.bytes()),
    ] {
        write_entry(&mut zip, name, file_options, fixture)?;
        declared += fixture.len() as u64;
    }
    if let Some(dns) = input.dns {
        write_entry(&mut zip, "dns_config.yaml", file_options, dns.bytes())?;
        declared += dns.bytes().len() as u64;
    }

    let bytes = zip
        .finish()
        .map_err(|_| ExportError::ZipWriter)?
        .into_inner();
    let layout = preview_stored_layout(&bytes).map_err(ExportError::LayoutRejected)?;
    if layout.profile_file_count() != input.profiles.len()
        || layout.entry_count() != 4 + input.profiles.len() + usize::from(input.dns.is_some())
        || layout.dns_config_listed() != input.dns.is_some()
        || layout.declared_bytes() != declared
    {
        return Err(ExportError::LayoutMismatch);
    }
    Ok(FixtureZip {
        bytes,
        receipt: ExportReceipt {
            layout,
            webdav: WebDavDisposition::ExcludedByFixtureInputSchema,
        },
    })
}

fn write_entry(
    zip: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    options: SimpleFileOptions,
    bytes: &[u8],
) -> Result<(), ExportError> {
    zip.start_file(name, options)
        .map_err(|_| ExportError::ZipWriter)?;
    zip.write_all(bytes).map_err(|_| ExportError::ZipWriter)
}
