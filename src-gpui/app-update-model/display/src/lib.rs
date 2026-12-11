//! Read-only GPUI-facing projection of synthetic Serylane application-updater metadata.
//! The existing updater owns every check, transport, verification, install and approval.
//! This adapter has no method for any of those operations.
//!
//! Status rows are incapable of starting a check, transfer or installation:
//!
//! ```compile_fail,E0599
//! use serylane_app_update_display_fixture::{StatusFeed, Target};
//! let mut fixture = StatusFeed::new(Target::MacArm64);
//! fixture.install();
//! ```
//!
//! The fixture input intentionally has no external content or locator:
//!
//! ```compile_fail,E0560
//! use serylane_app_update_display_fixture::InfoFixture;
//! let _ = InfoFixture {
//!     current_version: "0.7.54", latest_version: "v0.7.55",
//!     available: true, ahead: false, source: "hk", release_url: "redacted"
//! };
//! ```

use std::{fmt, sync::Arc};

const MAX_BYTES: u64 = 256 * 1024 * 1024;
pub const PREVIEW_LABEL: &str = "应用更新状态样例 · 不会检查、下载或安装";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    WindowsX64Nsis,
    WindowsArm64Nsis,
    WindowsX64Msi,
    WindowsArm64Msi,
    MacX64,
    MacArm64,
    LinuxX64,
    LinuxArm64,
}

impl Target {
    /// Exact application release manifest keys, not Core channels or host detection.
    pub fn from_fixture_key(key: &str) -> Result<Self, Invalid> {
        Ok(match key {
            "windows-x86_64" | "windows-x86_64-nsis" => Self::WindowsX64Nsis,
            "windows-aarch64" | "windows-aarch64-nsis" => Self::WindowsArm64Nsis,
            "windows-x86_64-msi" => Self::WindowsX64Msi,
            "windows-aarch64-msi" => Self::WindowsArm64Msi,
            "darwin-x86_64" => Self::MacX64,
            "darwin-aarch64" => Self::MacArm64,
            "linux-x86_64" => Self::LinuxX64,
            "linux-aarch64" => Self::LinuxArm64,
            _ => return Err(Invalid::Target),
        })
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::WindowsX64Nsis => "Windows x64 (NSIS)",
            Self::WindowsArm64Nsis => "Windows ARM64 (NSIS)",
            Self::WindowsX64Msi => "Windows x64 (MSI)",
            Self::WindowsArm64Msi => "Windows ARM64 (MSI)",
            Self::MacX64 => "macOS Intel",
            Self::MacArm64 => "macOS Apple Silicon",
            Self::LinuxX64 => "Linux x64 (AppImage)",
            Self::LinuxArm64 => "Linux ARM64 (AppImage)",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Github,
    Accelerator,
    GithubExistingProxy,
    DownloadCenter,
}

impl Source {
    fn parse(value: &str) -> Result<Self, Invalid> {
        Ok(match value {
            "github" => Self::Github,
            "github_accelerator" => Self::Accelerator,
            "github_proxy" => Self::GithubExistingProxy,
            "hk" => Self::DownloadCenter,
            _ => return Err(Invalid::Source),
        })
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Github => "GitHub 直连",
            Self::Accelerator => "GitHub 加速代理",
            Self::GithubExistingProxy => "GitHub（Serylane 代理）",
            Self::DownloadCenter => "下载中心",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct StableVersion(u64, u64, u64);

impl StableVersion {
    fn parse(raw: &str) -> Result<Self, Invalid> {
        // Three maximal u64 decimal integers plus two dots.
        if raw.len() > 62 {
            return Err(Invalid::Version);
        }
        let mut parts = raw.split('.');
        let mut number = || {
            let value = parts.next().ok_or(Invalid::Version)?;
            if value.is_empty()
                || (value.len() > 1 && value.starts_with('0'))
                || !value.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(Invalid::Version);
            }
            value.parse().map_err(|_| Invalid::Version)
        };
        let version = Self(number()?, number()?, number()?);
        if parts.next().is_some() {
            return Err(Invalid::Version);
        }
        Ok(version)
    }
}

impl fmt::Display for StableVersion {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Idle,
    Checking,
    Current,
    Ahead,
    Available,
    Downloading,
    Ready,
    Installing,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    None,
    Preflight,
    Stopping,
    Services,
    Replacing,
    Restarting,
    Verify,
    Verified,
    Download,
    Retrying,
    Recovering,
}

impl Phase {
    fn parse(value: &str) -> Result<Self, Invalid> {
        Ok(match value {
            "idle" => Self::Idle,
            "checking" => Self::Checking,
            "current" => Self::Current,
            "ahead" => Self::Ahead,
            "available" => Self::Available,
            "downloading" => Self::Downloading,
            "ready" => Self::Ready,
            "installing" => Self::Installing,
            "cancelled" => Self::Cancelled,
            "failed" => Self::Failed,
            _ => return Err(Invalid::Phase),
        })
    }
}

impl Stage {
    fn parse(value: &str) -> Result<Self, Invalid> {
        Ok(match value {
            "" => Self::None,
            "preflight" => Self::Preflight,
            "stopping" => Self::Stopping,
            "services" => Self::Services,
            "replacing" => Self::Replacing,
            "restarting" => Self::Restarting,
            "verify" => Self::Verify,
            "verified" => Self::Verified,
            "download" => Self::Download,
            "retrying" => Self::Retrying,
            "recovering" => Self::Recovering,
            _ => return Err(Invalid::Stage),
        })
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "—",
            Self::Preflight => "安装预检",
            Self::Stopping => "停止旧进程",
            Self::Services => "准备服务",
            Self::Replacing => "替换应用",
            Self::Restarting => "等待重启",
            Self::Verify => "完整性检查阶段",
            Self::Verified => "等待确认阶段",
            Self::Download => "下载文件",
            Self::Retrying => "等待重试",
            Self::Recovering => "重新确认同版本更新包",
        }
    }

    fn transfer(self) -> bool {
        matches!(
            self,
            Self::Download | Self::Verify | Self::Retrying | Self::Recovering
        )
    }

    fn installation(self) -> bool {
        matches!(
            self,
            Self::Preflight | Self::Stopping | Self::Services | Self::Replacing | Self::Restarting
        )
    }
}

/// Allowlisted subset of AppUpdateInfo. Deliberately excludes URLs, notes and channel error text.
#[derive(Clone, Copy, Debug)]
pub struct InfoFixture<'a> {
    pub current_version: &'a str,
    pub latest_version: &'a str,
    pub available: bool,
    pub ahead: bool,
    pub source: &'a str,
}

/// Allowlisted subset of AppUpdateStatus. No task IDs, messages, network paths or install receipt.
#[derive(Clone, Copy, Debug)]
pub struct StatusFixture<'a> {
    pub phase: &'a str,
    pub stage: &'a str,
    pub info: Option<InfoFixture<'a>>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub retry_install: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Invalid {
    Target,
    Version,
    Source,
    Phase,
    Stage,
    Availability,
    RequiredInfo,
    PhaseMetadata,
    Retry,
    TransferSize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Release {
    pub current: StableVersion,
    pub latest: StableVersion,
    pub source: Source,
}

impl Release {
    fn from_fixture(info: InfoFixture<'_>) -> Result<Self, Invalid> {
        let current = StableVersion::parse(info.current_version)?;
        let latest = StableVersion::parse(
            info.latest_version
                .strip_prefix('v')
                .ok_or(Invalid::Version)?,
        )?;
        if info.available != (latest > current) || info.ahead != (latest < current) {
            return Err(Invalid::Availability);
        }
        Ok(Self {
            current,
            latest,
            source: Source::parse(info.source)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureView {
    NotCompleted,
    Preflight,
    PreflightWithRetainedFixture,
    AfterPreflight,
}

/// An immutable render snapshot, never a download/check/install/action capability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Card {
    target: Target,
    phase: Phase,
    stage: Stage,
    release: Option<Release>,
    progress_percent: Option<u8>,
    failure: Option<FailureView>,
}

impl Card {
    fn blank(target: Target, phase: Phase) -> Self {
        Self {
            target,
            phase,
            stage: Stage::None,
            release: None,
            progress_percent: None,
            failure: None,
        }
    }

    pub fn from_fixture(target: Target, raw: StatusFixture<'_>) -> Result<Self, Invalid> {
        use Phase::*;
        let phase = Phase::parse(raw.phase)?;
        let stage = Stage::parse(raw.stage)?;
        let release = raw.info.map(Release::from_fixture).transpose()?;

        if matches!(
            phase,
            Current | Ahead | Available | Downloading | Ready | Installing | Cancelled
        ) && release.is_none()
        {
            return Err(Invalid::RequiredInfo);
        }
        let ordering_ok = release.is_none_or(|r| match phase {
            Idle => false,
            Current => r.latest == r.current,
            Ahead => r.latest < r.current,
            Available | Downloading | Ready | Installing | Cancelled => r.latest > r.current,
            Checking | Failed => true,
        });
        if !ordering_ok {
            return Err(Invalid::PhaseMetadata);
        }

        let stage_ok = match phase {
            Idle | Checking | Current | Ahead | Available => stage == Stage::None,
            Downloading | Cancelled => stage.transfer(),
            Ready => stage == Stage::Verified,
            Installing => stage.installation(),
            Failed => stage != Stage::Verified,
        };
        if !stage_ok {
            return Err(Invalid::PhaseMetadata);
        }
        if raw.retry_install
            && (phase != Failed
                || stage != Stage::Preflight
                || !release.is_some_and(|r| r.latest > r.current))
        {
            return Err(Invalid::Retry);
        }

        // Old counters may still be present outside download; never render them there.
        let progress_percent = if phase == Downloading {
            if raw.total_bytes > MAX_BYTES || raw.downloaded_bytes > MAX_BYTES {
                return Err(Invalid::TransferSize);
            }
            (raw.total_bytes > 0).then(|| {
                ((raw.downloaded_bytes.min(raw.total_bytes) * 100) / raw.total_bytes) as u8
            })
        } else {
            None
        };

        let failure = if phase == Failed {
            Some(match stage {
                Stage::Preflight if raw.retry_install => FailureView::PreflightWithRetainedFixture,
                Stage::Preflight => FailureView::Preflight,
                stage if stage.installation() => FailureView::AfterPreflight,
                _ => FailureView::NotCompleted,
            })
        } else {
            None
        };

        Ok(Self {
            target,
            phase,
            stage,
            failure,
            progress_percent,
            // The producer carries prior info while checking; it is not the result of this request.
            release: if phase == Checking { None } else { release },
        })
    }

    pub const fn preview_label(&self) -> &'static str {
        PREVIEW_LABEL
    }
    pub const fn target(&self) -> Target {
        self.target
    }
    pub const fn phase(&self) -> Phase {
        self.phase
    }
    pub const fn stage(&self) -> Stage {
        self.stage
    }
    pub const fn release(&self) -> Option<Release> {
        self.release
    }
    pub const fn progress_percent(&self) -> Option<u8> {
        self.progress_percent
    }
    pub const fn failure(&self) -> Option<FailureView> {
        self.failure
    }
    pub const fn heading(&self) -> &'static str {
        match self.phase {
            Phase::Idle => "尚未检查",
            Phase::Checking => "等待样例检查结果",
            Phase::Current => "样例：版本一致",
            Phase::Ahead => "样例：当前构建高于发行版",
            Phase::Available => "样例：发现较新版本",
            Phase::Downloading => "样例：下载状态",
            Phase::Ready => "样例：待确认（未实际验证）",
            Phase::Installing => "样例：安装阶段（未运行）",
            Phase::Cancelled => "样例：下载取消",
            Phase::Failed => match self.failure {
                Some(FailureView::Preflight | FailureView::PreflightWithRetainedFixture) => {
                    "样例：安装预检未通过"
                }
                Some(FailureView::AfterPreflight) => "样例：安装流程未完成",
                _ => "样例：更新未完成",
            },
        }
    }
    pub const fn detail(&self) -> &'static str {
        match self.failure {
            Some(FailureView::PreflightWithRetainedFixture) => {
                "样例标记仍保留更新包。此处不能重试安装。"
            }
            Some(FailureView::Preflight) => "预检未完成，样例未进入停止旧进程的阶段。",
            Some(FailureView::AfterPreflight) => "样例已超过预检阶段，不能据此推断回退或恢复结果。",
            Some(FailureView::NotCompleted) => "只显示状态，不显示来源返回的错误详情。",
            None => match self.phase {
                Phase::Current => "样例中的两个版本一致，无需更新。",
                Phase::Ahead => "保留较新的当前构建，不提示降级。",
                Phase::Ready => "这是状态样例，不代表包、摘要或签名已验证。",
                _ => "不执行任何更新操作。",
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct Observation(Arc<()>);

#[derive(Clone, Debug)]
pub struct Poll {
    observation: Observation,
    serial: u64,
}

enum Kind {
    Check,
    Download(Release),
}

struct Pending {
    id: Observation,
    kind: Kind,
    previous: Card,
    issued: u64,
    accepted: u64,
}

/// Request ordering for a metadata-only UI. Beginning an observation does not start an updater.
/// No backend identifiers, user files, or tasks are held here.
pub struct StatusFeed {
    card: Card,
    active: Option<Pending>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rejection {
    Stale,
    NotDownloading,
    NoNewRelease,
    UnexpectedReply,
    Invalid(Invalid),
}

pub enum CheckReply<'a> {
    NoChange,
    Snapshot(StatusFixture<'a>),
}

impl StatusFeed {
    pub fn new(target: Target) -> Self {
        Self {
            card: Card::blank(target, Phase::Idle),
            active: None,
        }
    }
    pub fn card(&self) -> Card {
        self.card
    }

    pub fn observe_check(&mut self) -> Observation {
        // Refresh can replace an observation but cannot keep another request's pending display on no-op.
        let previous = self.active.take().map_or(self.card, |old| old.previous);
        self.begin(
            Kind::Check,
            previous,
            Card::blank(self.card.target, Phase::Checking),
        )
    }

    pub fn observe_download(&mut self) -> Result<Observation, Rejection> {
        if self.active.is_some()
            || !matches!(
                self.card.phase,
                Phase::Available | Phase::Failed | Phase::Cancelled
            )
            || self.card.failure == Some(FailureView::PreflightWithRetainedFixture)
        {
            return Err(Rejection::NoNewRelease);
        }
        let r = self
            .card
            .release
            .filter(|r| r.latest > r.current)
            .ok_or(Rejection::NoNewRelease)?;
        let next = Card {
            phase: Phase::Downloading,
            stage: Stage::Download,
            progress_percent: None,
            failure: None,
            ..self.card
        };
        Ok(self.begin(Kind::Download(r), self.card, next))
    }

    fn begin(&mut self, kind: Kind, previous: Card, next: Card) -> Observation {
        let id = Observation(Arc::new(()));
        self.active = Some(Pending {
            id: id.clone(),
            kind,
            previous,
            issued: 0,
            accepted: 0,
        });
        self.card = next;
        id
    }

    fn active(&self, id: &Observation) -> Result<&Pending, Rejection> {
        self.active
            .as_ref()
            .filter(|p| Arc::ptr_eq(&p.id.0, &id.0))
            .ok_or(Rejection::Stale)
    }

    pub fn next_poll(&mut self, id: &Observation) -> Result<Poll, Rejection> {
        let p = self.active(id)?;
        if !matches!(p.kind, Kind::Download(_)) || self.card.phase != Phase::Downloading {
            return Err(Rejection::NotDownloading);
        }
        let serial = p.issued.checked_add(1).ok_or(Rejection::Stale)?;
        // The exact observation was just verified and no external action has happened.
        self.active.as_mut().expect("verified observation").issued = serial;
        Ok(Poll {
            observation: id.clone(),
            serial,
        })
    }

    pub fn accept_poll(&mut self, poll: &Poll, status: StatusFixture<'_>) -> Result<(), Rejection> {
        let p = self.active(&poll.observation)?;
        if poll.serial <= p.accepted {
            return Err(Rejection::Stale);
        }
        let Kind::Download(expected) = p.kind else {
            return Err(Rejection::NotDownloading);
        };
        if self.card.phase != Phase::Downloading {
            return Err(Rejection::NotDownloading);
        }
        let next = self.projected(status)?;
        if next.phase != Phase::Downloading || !Self::same_release(next.release, expected) {
            return Err(Rejection::UnexpectedReply);
        }
        self.active.as_mut().expect("verified observation").accepted = poll.serial;
        self.card = next;
        Ok(())
    }

    pub fn complete_check(
        &mut self,
        id: &Observation,
        response: CheckReply<'_>,
    ) -> Result<(), Rejection> {
        let p = self.active(id)?;
        if !matches!(p.kind, Kind::Check) {
            return Err(Rejection::UnexpectedReply);
        }
        let next = match response {
            CheckReply::NoChange => p.previous,
            CheckReply::Snapshot(status) => {
                let next = self.projected(status)?;
                if !matches!(
                    next.phase,
                    Phase::Current | Phase::Ahead | Phase::Available | Phase::Failed
                ) || next.stage != Stage::None
                    || (next.phase == Phase::Failed && next.release.is_some())
                {
                    return Err(Rejection::UnexpectedReply);
                }
                next
            }
        };
        self.finish(next);
        Ok(())
    }

    pub fn complete_download(
        &mut self,
        id: &Observation,
        status: StatusFixture<'_>,
    ) -> Result<(), Rejection> {
        let p = self.active(id)?;
        let Kind::Download(expected) = p.kind else {
            return Err(Rejection::UnexpectedReply);
        };
        let next = self.projected(status)?;
        if !matches!(next.phase, Phase::Ready | Phase::Cancelled | Phase::Failed)
            || !Self::same_release(next.release, expected)
            || (next.phase == Phase::Failed && !next.stage.transfer())
        {
            return Err(Rejection::UnexpectedReply);
        }
        self.finish(next);
        Ok(())
    }

    fn projected(&self, raw: StatusFixture<'_>) -> Result<Card, Rejection> {
        Card::from_fixture(self.card.target, raw).map_err(Rejection::Invalid)
    }

    fn same_release(candidate: Option<Release>, expected: Release) -> bool {
        // The backend verifies release identity across fallback sources; the view follows only
        // displayed versions and permits the reported actual source to change. No asset data.
        candidate.is_some_and(|r| r.current == expected.current && r.latest == expected.latest)
    }

    fn finish(&mut self, next: Card) {
        self.card = next;
        self.active = None;
    }
}
