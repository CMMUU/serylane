// SPDX-License-Identifier: GPL-3.0-only
//! Display-only DTO for an isolated AppStorage readback. No paths, IDs,
//! endpoints, diagnostics strings, or data handles cross this boundary.
#![forbid(unsafe_code)]

use serylane_subscription_display_fixture::{
    Freshness, MAX_FIXTURE_ROWS, RefreshStatus, Versions,
    precise::{Evidence, Observations, PreciseStatus},
};
use std::fmt::Write;

#[path = "subscription_refresh_state.rs"]
pub(crate) mod state;

const MAGIC: &[u8; 4] = b"SRB1";
const HEADER: usize = 6;
const ROW_BYTES: usize = 8;

macro_rules! labels {
    ($kind:ident, $($key:ident = $num:literal => $label:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        #[repr(u8)]
        pub(crate) enum $kind { $($key = $num),+ }
        impl $kind {
            pub(crate) const fn label(self) -> &'static str {
                match self { $(Self::$key => $label),+ }
            }
            fn decode(value: u8) -> Result<Self, BadReadback> {
                match value { $($num => Ok(Self::$key),)+ _ => Err(BadReadback) }
            }
        }
    };
}
labels! { Configuration,
    Unrecorded = 0 => "尚无配置检查记录",
    Retained = 1 => "配置检查失败，保留旧版",
    SameSecondRevision = 2 => "配置检查失败，同秒有新修订",
    LaterRevision = 3 => "配置检查失败，随后有新修订",
    Failed = 4 => "配置检查失败",
    Unattributed = 5 => "上次检查未完成",
    Inconsistent = 6 => "配置时间无法确认",
    Confirmed = 7 => "配置检查成功",
    Unconfirmed = 8 => "已检查，未确认配置更新",
}
labels! { Quota,
    Unrecorded = 0 => "尚无用量记录",
    Confirmed = 1 => "用量已确认",
    Failed = 2 => "用量检查失败",
    Unconfirmed = 3 => "用量未确认",
    Inconsistent = 4 => "用量时间无法确认",
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ReadbackRow {
    active: bool,
    configuration: Configuration,
    quota: Quota,
    versions: Option<u32>,
}

impl ReadbackRow {
    // Call only with a read-only projection's exact observed dates, after
    // redaction. Compute the display categories before transporting anything.
    pub(crate) fn from_precise(
        active: bool,
        versions: Versions,
        observations: Option<Observations>,
        status: PreciseStatus,
    ) -> Self {
        let later = match (
            status.update_evidence,
            observations
                .and_then(|facts| facts.config)
                .and_then(|cfg| cfg.checked),
        ) {
            (Some(Evidence::StoredRevision(latest)), Some(check)) if latest > check => {
                Some(latest.seconds() == check.seconds())
            }
            _ => None,
        };
        let configuration = match (status.configuration, status.freshness, later) {
            (RefreshStatus::Failed, Freshness::RetainedAfterFailure, _) => Configuration::Retained,
            (RefreshStatus::Failed, _, Some(true)) => Configuration::SameSecondRevision,
            (RefreshStatus::Failed, _, Some(false)) => Configuration::LaterRevision,
            (RefreshStatus::Failed, _, None) => Configuration::Failed,
            (RefreshStatus::LegacyFailureUnattributed, _, _) => Configuration::Unattributed,
            (RefreshStatus::InconsistentTimestamps, _, _) => Configuration::Inconsistent,
            (RefreshStatus::Confirmed, _, _) => Configuration::Confirmed,
            (RefreshStatus::CheckedUnconfirmed, _, _) => Configuration::Unconfirmed,
            _ => Configuration::Unrecorded,
        };
        let quota = match status.quota {
            RefreshStatus::Confirmed => Quota::Confirmed,
            RefreshStatus::Failed => Quota::Failed,
            RefreshStatus::CheckedUnconfirmed => Quota::Unconfirmed,
            RefreshStatus::InconsistentTimestamps => Quota::Inconsistent,
            _ => Quota::Unrecorded,
        };
        Self {
            active,
            configuration,
            quota,
            versions: versions.count,
        }
    }

    pub(crate) fn active(self) -> bool {
        self.active
    }

    pub(crate) fn title(self, prefix: &str) -> String {
        format!("{prefix} · {}", self.configuration.label())
    }

    pub(crate) fn detail(self) -> String {
        let versions = match self.versions {
            Some(0) => String::from("暂无版本"),
            Some(number) => format!("{number} 个版本"),
            None => String::from("版本未记录"),
        };
        format!("{versions} · {}", self.quota.label())
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct BadReadback;

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Readback(Vec<ReadbackRow>);

impl Readback {
    pub(crate) fn new(rows: Vec<ReadbackRow>) -> Result<Self, BadReadback> {
        if rows.len() > MAX_FIXTURE_ROWS || rows.iter().filter(|row| row.active).count() > 1 {
            return Err(BadReadback);
        }
        Ok(Self(rows))
    }

    pub(crate) fn encode(&self) -> String {
        let mut data = Vec::with_capacity(HEADER + ROW_BYTES * self.0.len());
        data.extend_from_slice(MAGIC);
        data.extend_from_slice(&(self.0.len() as u16).to_be_bytes());
        for row in &self.0 {
            data.extend_from_slice(&[
                u8::from(row.active),
                row.configuration as u8,
                row.quota as u8,
                u8::from(row.versions.is_some()),
            ]);
            data.extend_from_slice(&row.versions.unwrap_or_default().to_be_bytes());
        }
        let mut out = String::with_capacity(data.len() * 2);
        for byte in data {
            write!(out, "{byte:02x}").expect("writing to String");
        }
        out
    }

    pub(crate) fn decode(source: &str) -> Result<Self, BadReadback> {
        let source = source.strip_suffix('\n').unwrap_or(source).as_bytes();
        if source.len() < HEADER * 2
            || source.len() > (HEADER + MAX_FIXTURE_ROWS * ROW_BYTES) * 2
            || source.len() % 2 != 0
        {
            return Err(BadReadback);
        }
        fn nibble(value: u8) -> Result<u8, BadReadback> {
            match value {
                b'0'..=b'9' => Ok(value - b'0'),
                b'a'..=b'f' => Ok(value - b'a' + 10),
                _ => Err(BadReadback),
            }
        }
        fn flag(value: u8) -> Result<bool, BadReadback> {
            match value {
                0 => Ok(false),
                1 => Ok(true),
                _ => Err(BadReadback),
            }
        }
        let bytes = source
            .chunks_exact(2)
            .map(|pair| Ok((nibble(pair[0])? << 4) | nibble(pair[1])?))
            .collect::<Result<Vec<_>, BadReadback>>()?;
        if &bytes[..4] != MAGIC {
            return Err(BadReadback);
        }
        let amount = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
        if amount > MAX_FIXTURE_ROWS || bytes.len() != HEADER + amount * ROW_BYTES {
            return Err(BadReadback);
        }
        let rows = bytes[HEADER..]
            .chunks_exact(ROW_BYTES)
            .map(|entry| {
                let value = u32::from_be_bytes(entry[4..8].try_into().expect("fixed record width"));
                let versions = match flag(entry[3])? {
                    true => Some(value),
                    false if value == 0 => None,
                    false => return Err(BadReadback),
                };
                Ok(ReadbackRow {
                    active: flag(entry[0])?,
                    configuration: Configuration::decode(entry[1])?,
                    quota: Quota::decode(entry[2])?,
                    versions,
                })
            })
            .collect::<Result<Vec<_>, BadReadback>>()?;
        Self::new(rows)
    }

    // This is the row model used by the actual GPUI page in both width modes.
    // Visual positions are new ordinals, never a token that selects a backend.
    pub(crate) fn rows(&self) -> impl Iterator<Item = (String, ReadbackRow)> + '_ {
        self.0
            .iter()
            .enumerate()
            .map(|(i, row)| (format!("隔离订阅 {}", i + 1), *row))
    }
}

#[cfg(test)]
mod codec_tests {
    use super::*;
    #[test]
    fn rejects_outside_closed_encoding_and_duplicate_current() {
        for bad in [
            "535242310001",
            "535242310000ff",
            "535242310001000b000100000001",
            "5352423100010000060000000000",
            "5352423100010000000000000001",
            "5352423100010200000100000001",
            "53524231000201000001000000010100000100000001",
            "535242320000",
            "535242310000\n\n",
            "https://opaque.invalid",
        ] {
            assert_eq!(Readback::decode(bad), Err(BadReadback), "{bad}");
        }
        assert!(
            Readback::decode(&"0".repeat((HEADER + MAX_FIXTURE_ROWS * ROW_BYTES) * 2 + 2)).is_err()
        );
        let empty = Readback::new(vec![]).unwrap();
        assert_eq!(Readback::decode(&empty.encode()), Ok(empty));
    }
}
