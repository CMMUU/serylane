// SPDX-License-Identifier: GPL-3.0-only
//! Data-only preflight for the core choices of the pinned stable v2.5.10 app.

pub const APP_TAG: &str = "v2.5.10";
pub const APP_COMMIT: &str = "c83f7ad529c7c9cb3d2d54a0955ef8c1b22a411b";
pub const MAX_INVENTORY: usize = 64;
pub const MAX_DECLARED_BYTES: u64 = 1 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Alpha,
}

impl Channel {
    pub const fn preference(self) -> &'static str {
        match self {
            Self::Stable => "verge-mihomo",
            Self::Alpha => "verge-mihomo-alpha",
        }
    }

    pub fn from_preference(preference: Option<&str>) -> Result<Self, Rejection> {
        match preference {
            None | Some("verge-mihomo") => Ok(Self::Stable),
            Some("verge-mihomo-alpha") => Ok(Self::Alpha),
            _ => Err(Rejection::InvalidPreference),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    Linux,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Architecture {
    X86_64,
    Aarch64,
    Armv7,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Abi {
    Msvc,
    AppleDarwin,
    Gnu,
    GnuEabiHardFloat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    WindowsX64,
    WindowsArm64,
    MacIntel,
    MacArm64,
    LinuxX64,
    LinuxArm64,
    LinuxArmv7HardFloat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    WindowsAmd64V2,
    WindowsArm64,
    DarwinAmd64V2Go122,
    DarwinAmd64V1Go122,
    DarwinArm64Go122,
    LinuxAmd64V2,
    LinuxArm64,
    LinuxArmv7,
}

impl Variant {
    pub const fn family(self) -> &'static str {
        match self {
            Self::WindowsAmd64V2 => "mihomo-windows-amd64-v2",
            Self::WindowsArm64 => "mihomo-windows-arm64",
            Self::DarwinAmd64V2Go122 => "mihomo-darwin-amd64-v2-go122",
            Self::DarwinAmd64V1Go122 => "mihomo-darwin-amd64-v1-go122",
            Self::DarwinArm64Go122 => "mihomo-darwin-arm64-go122",
            Self::LinuxAmd64V2 => "mihomo-linux-amd64-v2",
            Self::LinuxArm64 => "mihomo-linux-arm64",
            Self::LinuxArmv7 => "mihomo-linux-armv7",
        }
    }
}

impl Target {
    pub const ALL: [Self; 7] = [
        Self::WindowsX64,
        Self::WindowsArm64,
        Self::MacIntel,
        Self::MacArm64,
        Self::LinuxX64,
        Self::LinuxArm64,
        Self::LinuxArmv7HardFloat,
    ];

    pub fn parse(triple: &str) -> Result<Self, Rejection> {
        Self::ALL
            .into_iter()
            .find(|target| target.triple() == triple)
            .ok_or(Rejection::UnsupportedTarget)
    }

    pub const fn triple(self) -> &'static str {
        match self {
            Self::WindowsX64 => "x86_64-pc-windows-msvc",
            Self::WindowsArm64 => "aarch64-pc-windows-msvc",
            Self::MacIntel => "x86_64-apple-darwin",
            Self::MacArm64 => "aarch64-apple-darwin",
            Self::LinuxX64 => "x86_64-unknown-linux-gnu",
            Self::LinuxArm64 => "aarch64-unknown-linux-gnu",
            Self::LinuxArmv7HardFloat => "armv7-unknown-linux-gnueabihf",
        }
    }

    pub const fn os(self) -> Os {
        match self {
            Self::WindowsX64 | Self::WindowsArm64 => Os::Windows,
            Self::MacIntel | Self::MacArm64 => Os::MacOs,
            Self::LinuxX64 | Self::LinuxArm64 | Self::LinuxArmv7HardFloat => Os::Linux,
        }
    }

    pub const fn architecture(self) -> Architecture {
        match self {
            Self::WindowsX64 | Self::MacIntel | Self::LinuxX64 => Architecture::X86_64,
            Self::WindowsArm64 | Self::MacArm64 | Self::LinuxArm64 => Architecture::Aarch64,
            Self::LinuxArmv7HardFloat => Architecture::Armv7,
        }
    }

    pub const fn abi(self) -> Abi {
        match self {
            Self::WindowsX64 | Self::WindowsArm64 => Abi::Msvc,
            Self::MacIntel | Self::MacArm64 => Abi::AppleDarwin,
            Self::LinuxX64 | Self::LinuxArm64 => Abi::Gnu,
            Self::LinuxArmv7HardFloat => Abi::GnuEabiHardFloat,
        }
    }

    pub const fn variant(self, channel: Channel) -> Variant {
        match (self, channel) {
            (Self::WindowsX64, _) => Variant::WindowsAmd64V2,
            (Self::WindowsArm64, _) => Variant::WindowsArm64,
            (Self::MacIntel, Channel::Stable) => Variant::DarwinAmd64V2Go122,
            (Self::MacIntel, Channel::Alpha) => Variant::DarwinAmd64V1Go122,
            (Self::MacArm64, _) => Variant::DarwinArm64Go122,
            (Self::LinuxX64, _) => Variant::LinuxAmd64V2,
            (Self::LinuxArm64, _) => Variant::LinuxArm64,
            (Self::LinuxArmv7HardFloat, _) => Variant::LinuxArmv7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub channel: Channel,
    pub target: Target,
}

impl Selection {
    pub fn parse(preference: Option<&str>, triple: &str) -> Result<Self, Rejection> {
        Ok(Self {
            channel: Channel::from_preference(preference)?,
            target: Target::parse(triple)?,
        })
    }

    pub const fn variant(self) -> Variant {
        self.target.variant(self.channel)
    }

    /// Build metadata basename only, not a local program or path.
    pub fn build_basename(self) -> String {
        let suffix = if self.target.os() == Os::Windows {
            ".exe"
        } else {
            ""
        };
        format!(
            "{}-{}{suffix}",
            self.channel.preference(),
            self.target.triple()
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Sha256([u8; 32]);

impl Sha256 {
    /// Parse a declared digest; this never hashes or validates artifact bytes.
    pub fn parse(token: &str) -> Result<Self, MetadataError> {
        fn digit(byte: u8) -> Option<u8> {
            match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                _ => None,
            }
        }
        let bytes = token.as_bytes();
        let err = MetadataError::InvalidDigest;
        if bytes.len() != 64 {
            return Err(err);
        }
        let mut out = [0; 32];
        for (pair, output) in bytes.chunks_exact(2).zip(&mut out) {
            *output = (digit(pair[0]).ok_or(err)? << 4) | digit(pair[1]).ok_or(err)?;
        }
        Ok(Self(out))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelField {
    AppTag,
    Family,
    BuildBasename,
    CoreVersion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetadataError {
    InvalidLabel(LabelField),
    InvalidByteCount,
    InvalidDigest,
}

fn label(raw: &str, field: LabelField) -> Result<String, MetadataError> {
    let bytes = raw.as_bytes();
    if !(1..=96).contains(&bytes.len())
        || !bytes[0].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(MetadataError::InvalidLabel(field));
    }
    Ok(raw.to_owned())
}

/// Inert caller-supplied values, not an upstream response or binary manifest parser.
/// The typed selection prevents an unshipped ABI from entering an inventory.
pub struct MetadataFields<'a> {
    pub selection: Selection,
    pub app_tag: &'a str,
    pub family: &'a str,
    pub build_basename: &'a str,
    pub core_version: &'a str,
    pub declared_bytes: u64,
    pub declared_sha256: &'a str,
}

#[derive(Clone)]
pub struct ArtifactMetadata {
    selection: Selection,
    app_tag: String,
    family: String,
    build_basename: String,
    core_version: String,
    declared_bytes: u64,
    declared_sha256: Sha256,
}

impl ArtifactMetadata {
    /// Validate shape only. A typed row has no claim of approval or authenticity.
    pub fn parse(fields: MetadataFields<'_>) -> Result<Self, MetadataError> {
        let app_tag = label(fields.app_tag, LabelField::AppTag)?;
        let family = label(fields.family, LabelField::Family)?;
        let build_basename = label(fields.build_basename, LabelField::BuildBasename)?;
        let core_version = label(fields.core_version, LabelField::CoreVersion)?;
        if !(1..=MAX_DECLARED_BYTES).contains(&fields.declared_bytes) {
            return Err(MetadataError::InvalidByteCount);
        }
        Ok(Self {
            selection: fields.selection,
            app_tag,
            family,
            build_basename,
            core_version,
            declared_bytes: fields.declared_bytes,
            declared_sha256: Sha256::parse(fields.declared_sha256)?,
        })
    }
}

/// Names the expected vs. observed roles. This wrapper does not authenticate its contents.
pub struct ExpectedInventory<'a>(pub &'a [ArtifactMetadata]);
pub struct ObservedInventory<'a>(pub &'a [ArtifactMetadata]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    InvalidPreference,
    UnsupportedTarget,
    InventoryTooLarge,
    ExpectedMissing,
    ExpectedAmbiguous,
    ObservedMissing,
    ObservedAmbiguous,
    PinMismatch,
    MetadataMismatch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataOnlyReceipt {
    selection: Selection,
    core_version: String,
}

impl MetadataOnlyReceipt {
    pub const fn comparison(&self) -> &'static str {
        "metadata-match-only"
    }

    pub const fn selection(&self) -> Selection {
        self.selection
    }

    pub fn core_version(&self) -> &str {
        &self.core_version
    }
}

fn unique(
    rows: &[ArtifactMetadata],
    selection: Selection,
    missing: Rejection,
    ambiguous: Rejection,
) -> Result<&ArtifactMetadata, Rejection> {
    if rows.len() > MAX_INVENTORY {
        return Err(Rejection::InventoryTooLarge);
    }
    let mut matched = rows.iter().filter(|row| row.selection == selection);
    let exact = matched.next().ok_or(missing)?;
    if matched.next().is_some() {
        return Err(ambiguous);
    }
    Ok(exact)
}

/// Match two separately supplied inventories. There is no channel or target fallback.
pub fn compare_metadata(
    selection: Selection,
    expected: ExpectedInventory<'_>,
    observed: ObservedInventory<'_>,
) -> Result<MetadataOnlyReceipt, Rejection> {
    let expected = unique(
        expected.0,
        selection,
        Rejection::ExpectedMissing,
        Rejection::ExpectedAmbiguous,
    )?;
    let observed = unique(
        observed.0,
        selection,
        Rejection::ObservedMissing,
        Rejection::ObservedAmbiguous,
    )?;
    let variant = selection.variant().family();
    let basename = selection.build_basename();
    if [expected, observed].into_iter().any(|row| {
        row.app_tag != APP_TAG || row.family != variant || row.build_basename != basename
    }) {
        return Err(Rejection::PinMismatch);
    }
    if expected.core_version != observed.core_version
        || expected.declared_bytes != observed.declared_bytes
        || expected.declared_sha256 != observed.declared_sha256
    {
        return Err(Rejection::MetadataMismatch);
    }
    Ok(MetadataOnlyReceipt {
        selection,
        core_version: expected.core_version.clone(),
    })
}
