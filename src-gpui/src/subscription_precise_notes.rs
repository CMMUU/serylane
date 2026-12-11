// SPDX-License-Identifier: GPL-3.0-only
//! Closed, toolkit-neutral two-line view for subscription status fixtures.
//! No real data loader, display identity, raw error, credential, or action.
#![forbid(unsafe_code)]

use serylane_subscription_display_fixture::{
    Freshness, RefreshStatus, Versions,
    precise::{Evidence, Observations, PreciseStatus},
};

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Notes {
    pub(crate) headline: &'static str,
    pub(crate) detail: String,
}

pub(super) fn remote_notes(
    versions: Versions,
    observations: Option<Observations>,
    status: PreciseStatus,
) -> Notes {
    let later_revision = match (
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
    let headline = match (status.configuration, status.freshness, later_revision) {
        (RefreshStatus::Failed, Freshness::RetainedAfterFailure, _) => {
            "样例 · 配置检查失败，保留旧版"
        }
        (RefreshStatus::Failed, _, Some(true)) => "样例 · 配置检查失败，同秒有新修订",
        (RefreshStatus::Failed, _, Some(false)) => "样例 · 配置检查失败，随后有新修订",
        (RefreshStatus::Failed, _, None) => "样例 · 配置检查失败",
        (RefreshStatus::LegacyFailureUnattributed, _, _) => "样例 · 上次检查未完成",
        (RefreshStatus::InconsistentTimestamps, _, _) => "样例 · 配置时间无法确认",
        (RefreshStatus::Confirmed, _, _) => "样例 · 配置检查成功",
        (RefreshStatus::CheckedUnconfirmed, _, _) => "样例 · 已检查，未确认配置更新",
        _ => "样例 · 尚无配置检查记录",
    };
    let version = match versions.count {
        Some(0) => String::from("暂无版本"),
        Some(number) => format!("{number} 个版本"),
        None => String::from("版本未记录"),
    };
    let quota = match status.quota {
        RefreshStatus::Confirmed => "用量已确认",
        RefreshStatus::Failed => "用量检查失败",
        RefreshStatus::CheckedUnconfirmed => "用量未确认",
        RefreshStatus::InconsistentTimestamps => "用量时间无法确认",
        _ => "尚无用量记录",
    };
    Notes {
        headline,
        detail: format!("{version} · {quota}"),
    }
}

pub(super) fn local_notes() -> Notes {
    Notes {
        headline: "样例 · 本地配置，无远程更新",
        detail: "版本未记录".into(),
    }
}
