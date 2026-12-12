//! Fixed synthetic scenarios for the optional application-update card.
//! Clicks choose sample metadata only. No action derives from a sample state.

use serylane_app_update_display_fixture::{
    Card, InfoFixture, Invalid, Stage, StatusFixture, Target,
};

pub(crate) const TITLE: &str = "应用更新 · 只读样例";
pub(crate) const BOUNDARY: &str = serylane_app_update_display_fixture::PREVIEW_LABEL;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Scenario {
    #[default]
    Available,
    Pending,
    Error,
    Current,
    Ahead,
}

impl Scenario {
    pub(crate) const ALL: [Self; 5] = [
        Self::Available,
        Self::Pending,
        Self::Error,
        Self::Current,
        Self::Ahead,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Available => "有新版样例",
            Self::Pending => "处理中样例",
            Self::Error => "失败样例",
            Self::Current => "版本一致样例",
            Self::Ahead => "当前构建较新样例",
        }
    }

    /// Move between the read-only status samples without requiring a mouse.
    /// The preview deliberately has no live update action; keyboard input only
    /// changes which synthetic row is displayed.
    pub(crate) fn keyboard_index(key: &str, current: usize) -> Option<usize> {
        let last = Self::ALL.len().saturating_sub(1);
        match key {
            "left" | "up" if current > 0 => Some(current - 1),
            "right" | "down" if current < last => Some(current + 1),
            _ => None,
        }
    }

    fn metadata(self) -> StatusFixture<'static> {
        let candidate = InfoFixture {
            current_version: "0.7.54",
            latest_version: "v0.7.55",
            available: true,
            ahead: false,
            source: "github",
        };
        let (phase, stage, info) = match self {
            Self::Available => ("available", "", candidate),
            Self::Pending => (
                "downloading",
                "download",
                InfoFixture {
                    source: "github_accelerator",
                    ..candidate
                },
            ),
            Self::Error => (
                "failed",
                "verify",
                InfoFixture {
                    source: "hk",
                    ..candidate
                },
            ),
            Self::Current => (
                "current",
                "",
                InfoFixture {
                    latest_version: "v0.7.54",
                    available: false,
                    source: "hk",
                    ..candidate
                },
            ),
            Self::Ahead => (
                "ahead",
                "",
                InfoFixture {
                    current_version: "0.7.55",
                    latest_version: "v0.7.54",
                    available: false,
                    ahead: true,
                    source: "hk",
                },
            ),
        };
        StatusFixture {
            phase,
            stage,
            info: Some(info),
            // Failure deliberately retains stale counters; the adapter must hide them.
            downloaded_bytes: if matches!(self, Self::Pending | Self::Error) {
                42
            } else {
                0
            },
            total_bytes: if matches!(self, Self::Pending | Self::Error) {
                100
            } else {
                0
            },
            retry_install: false,
        }
    }

    pub(crate) fn presentation(self) -> Result<Presentation, Invalid> {
        // Fixed fixture input, never a native platform probe or artifact identity check.
        let card =
            Card::from_fixture(Target::from_fixture_key("darwin-aarch64")?, self.metadata())?;
        let release = card.release();
        Ok(Presentation {
            heading: card.heading(),
            detail: card.detail(),
            target: card.target().label(),
            source: release.map(|release| release.source.label()),
            versions: release.map(|release| {
                format!(
                    "已安装样例 {} · 正式发行样例 v{}",
                    release.current, release.latest
                )
            }),
            stage: (card.stage() != Stage::None).then(|| card.stage().label()),
            progress: card.progress_percent(),
        })
    }
}

pub(crate) struct Presentation {
    pub(crate) heading: &'static str,
    pub(crate) detail: &'static str,
    pub(crate) target: &'static str,
    pub(crate) source: Option<&'static str>,
    pub(crate) versions: Option<String>,
    pub(crate) stage: Option<&'static str>,
    pub(crate) progress: Option<u8>,
}

#[cfg(test)]
mod tests {
    use super::{BOUNDARY, Scenario, TITLE};

    #[test]
    fn existing_no_downgrade_validation_is_reachable_from_the_settings_card() {
        use super::{Card, InfoFixture, Invalid, StatusFixture, Target};
        use serylane_app_update_display_fixture::Phase;

        let target = Target::from_fixture_key("darwin-aarch64").unwrap();
        let card = Card::from_fixture(
            target,
            StatusFixture {
                phase: "ahead",
                stage: "",
                info: Some(InfoFixture {
                    current_version: "0.7.55",
                    latest_version: "v0.7.54",
                    available: false,
                    ahead: true,
                    source: "hk",
                }),
                downloaded_bytes: 42,
                total_bytes: 100,
                retry_install: false,
            },
        )
        .unwrap();
        assert_eq!(card.phase(), Phase::Ahead);
        assert!(card.detail().contains("不提示降级"));
        assert!(card.progress_percent().is_none());

        let existing_choice = Scenario::ALL
            .into_iter()
            .find(|choice| choice.label() == "当前构建较新样例")
            .expect("the validated no-downgrade state is not reachable from Settings");
        let view = existing_choice.presentation().unwrap();
        assert_eq!(view.heading, card.heading());
        assert_eq!(view.detail, card.detail());
        assert_eq!(
            view.versions.as_deref(),
            Some("已安装样例 0.7.55 · 正式发行样例 v0.7.54"),
        );
        assert_eq!((view.stage, view.progress), (None, None));

        let ahead = existing_choice.metadata();
        let offered_lower = StatusFixture {
            phase: "available",
            info: Some(InfoFixture {
                available: true,
                ahead: false,
                ..ahead.info.unwrap()
            }),
            ..ahead
        };
        assert_eq!(
            Card::from_fixture(target, offered_lower),
            Err(Invalid::Availability),
            "an older stable release cannot be labeled available",
        );
        assert_eq!(
            Card::from_fixture(
                target,
                StatusFixture {
                    phase: "available",
                    ..ahead
                }
            ),
            Err(Invalid::PhaseMetadata),
        );
    }

    #[test]
    fn five_controls_select_valid_read_only_status_rows() {
        assert_eq!(Scenario::default(), Scenario::Available);
        assert!(TITLE.contains("只读样例"));
        assert!(BOUNDARY.contains("不会检查、下载或安装"));
        let expected = [
            (
                Scenario::Available,
                "有新版样例",
                "样例：发现较新版本",
                "GitHub 直连",
                "已安装样例 0.7.54 · 正式发行样例 v0.7.55",
                None,
                None,
            ),
            (
                Scenario::Pending,
                "处理中样例",
                "样例：下载状态",
                "GitHub 加速代理",
                "已安装样例 0.7.54 · 正式发行样例 v0.7.55",
                Some("下载文件"),
                Some(42),
            ),
            (
                Scenario::Error,
                "失败样例",
                "样例：更新未完成",
                "下载中心",
                "已安装样例 0.7.54 · 正式发行样例 v0.7.55",
                Some("完整性检查阶段"),
                None,
            ),
            (
                Scenario::Current,
                "版本一致样例",
                "样例：版本一致",
                "下载中心",
                "已安装样例 0.7.54 · 正式发行样例 v0.7.54",
                None,
                None,
            ),
            (
                Scenario::Ahead,
                "当前构建较新样例",
                "样例：当前构建高于发行版",
                "下载中心",
                "已安装样例 0.7.55 · 正式发行样例 v0.7.54",
                None,
                None,
            ),
        ];
        for (index, (id, label, heading, source, versions, stage, progress)) in
            expected.into_iter().enumerate()
        {
            assert_eq!(Scenario::ALL[index], id);
            assert_eq!(id.label(), label);
            let row = id.presentation().unwrap();
            assert_eq!(
                (row.heading, row.source, row.versions.as_deref()),
                (heading, Some(source), Some(versions))
            );
            assert_eq!((row.stage, row.progress), (stage, progress));
            assert_eq!(row.target, "macOS Apple Silicon");
            assert!(!row.detail.contains("通过"));
        }
    }

    #[test]
    fn keyboard_navigation_stays_inside_status_samples() {
        assert_eq!(Scenario::keyboard_index("right", 0), Some(1));
        assert_eq!(Scenario::keyboard_index("down", 3), Some(4));
        assert_eq!(Scenario::keyboard_index("left", 4), Some(3));
        assert_eq!(Scenario::keyboard_index("up", 0), None);
        assert_eq!(Scenario::keyboard_index("right", 4), None);
        assert_eq!(Scenario::keyboard_index("enter", 2), None);
    }

    #[test]
    fn changing_sample_cannot_carry_progress_or_approval_to_another() {
        let mut sample = Scenario::default();
        for next in [
            Scenario::Pending,
            Scenario::Ahead,
            Scenario::Error,
            Scenario::Current,
            Scenario::Ahead,
            Scenario::Pending,
            Scenario::Available,
        ] {
            let previous = sample;
            sample = next;
            assert_ne!(sample, previous);
            let row = sample.presentation().unwrap();
            assert_eq!(row.progress.is_some(), sample == Scenario::Pending);
            assert!(!row.heading.contains("已验证"));
            if sample == Scenario::Error {
                assert!(row.detail.contains("不显示来源返回的错误详情"));
            }
            if sample == Scenario::Current {
                assert!(row.detail.contains("无需更新"));
            }
            if sample == Scenario::Ahead {
                assert!(row.detail.contains("不提示降级"));
                assert!(row.stage.is_none());
                assert!(row.progress.is_none());
            }
        }
    }
}
