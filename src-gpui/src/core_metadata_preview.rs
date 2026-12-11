//! Fixed synthetic Core metadata examples. The panel never changes a Core preference.

use serylane_core_metadata_preflight::{
    APP_TAG, ArtifactMetadata, Channel, ExpectedInventory, MetadataError, MetadataFields,
    ObservedInventory, Rejection, Selection, Target, compare_metadata,
};

pub(crate) const TITLE: &str = "核心渠道 · 元数据样例";
pub(crate) const BOUNDARY: &str =
    "只比较固定样例，不联网、不下载、不切换或启用核心，不验证二进制或签名。";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Choice {
    Stable,
    Alpha,
    ArchitectureMismatch,
    VersionConflict,
    Cancel,
}

impl Choice {
    pub(crate) const ALL: [Self; 5] = [
        Self::Stable,
        Self::Alpha,
        Self::ArchitectureMismatch,
        Self::VersionConflict,
        Self::Cancel,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Stable => "Stable 样例",
            Self::Alpha => "Alpha 样例",
            Self::ArchitectureMismatch => "架构不符样例",
            Self::VersionConflict => "版本声明冲突样例",
            Self::Cancel => "取消预览",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum View {
    #[default]
    Idle,
    Matched(Selection),
    WrongArchitecture {
        expected: Selection,
        observed: Target,
    },
    VersionConflict(Selection),
    Invalid,
    Cancelled,
}

#[derive(Default)]
pub(crate) struct CorePreview {
    active: Option<Choice>,
    result: View,
}

impl CorePreview {
    pub(crate) fn edit(&mut self, choice: Choice) {
        self.active = Some(choice);
        self.result = match choice {
            Choice::Stable => comparison(INTEL_STABLE, INTEL_STABLE),
            Choice::Alpha => comparison(INTEL_ALPHA, INTEL_ALPHA),
            Choice::ArchitectureMismatch => comparison(INTEL_ALPHA, ARM_ALPHA),
            Choice::VersionConflict => comparison(INTEL_STABLE, INTEL_STABLE_VERSION_CONFLICT),
            Choice::Cancel => {
                self.active = None;
                View::Cancelled
            }
        };
    }

    pub(crate) fn selected(&self, choice: Choice) -> bool {
        self.active == Some(choice)
    }
    pub(crate) fn view(&self) -> View {
        self.result
    }
}

impl View {
    pub(crate) const fn headline(self) -> &'static str {
        match self {
            View::Idle => "尚未比较样例",
            View::Matched(_) => "样例元数据一致（未核验核心）",
            View::WrongArchitecture { .. } => "拒绝样例：目标架构不符",
            View::VersionConflict(_) => "拒绝样例：核心版本声明不同",
            View::Invalid => "拒绝样例：元数据不符合固定规则",
            View::Cancelled => "已取消元数据预览",
        }
    }

    pub(crate) const fn detail(self) -> &'static str {
        match self {
            View::Idle => "请选择要查看的样例；与 Serylane 应用更新无关。",
            View::Matched(_) => "只核对两份样例的声明，不代表核心、版本或文件可信。",
            View::WrongArchitecture { .. } => "样例没有匹配的目标架构；不回退到其他架构或渠道。",
            View::VersionConflict(_) => {
                "同一渠道与目标的两份样例声明不同；不能据此判断升级、降级或当前核心版本。"
            }
            View::Invalid => "没有可展示的匹配项。",
            View::Cancelled => "已清除样例结果；没有改动任何核心设置。",
        }
    }

    pub(crate) fn target_line(self) -> Option<String> {
        match self {
            View::Matched(selection) | View::VersionConflict(selection) => {
                Some(format!("样例目标：{}", selection.target.triple()))
            }
            View::WrongArchitecture { expected, observed } => Some(format!(
                "样例目标：{} · 样例候选：{}",
                expected.target.triple(),
                observed.triple()
            )),
            _ => None,
        }
    }

    pub(crate) const fn family(self) -> Option<&'static str> {
        match self {
            View::Matched(selection) => Some(selection.variant().family()),
            _ => None,
        }
    }
}

pub(crate) fn scope_line() -> String {
    format!("规则对照：Clash Verge Rev {APP_TAG}（不是当前核心版本）")
}

#[derive(Clone, Copy)]
struct FixtureRow {
    selection: Selection,
    family: &'static str,
    basename: &'static str,
    core_version: &'static str,
}

const INTEL_STABLE: FixtureRow = FixtureRow {
    selection: Selection {
        channel: Channel::Stable,
        target: Target::MacIntel,
    },
    family: "mihomo-darwin-amd64-v2-go122",
    basename: "verge-mihomo-x86_64-apple-darwin",
    core_version: "fixture-core-label",
};
const INTEL_ALPHA: FixtureRow = FixtureRow {
    selection: Selection {
        channel: Channel::Alpha,
        target: Target::MacIntel,
    },
    family: "mihomo-darwin-amd64-v1-go122",
    basename: "verge-mihomo-alpha-x86_64-apple-darwin",
    core_version: "fixture-core-label",
};
const ARM_ALPHA: FixtureRow = FixtureRow {
    selection: Selection {
        channel: Channel::Alpha,
        target: Target::MacArm64,
    },
    family: "mihomo-darwin-arm64-go122",
    basename: "verge-mihomo-alpha-aarch64-apple-darwin",
    core_version: "fixture-core-label",
};

const INTEL_STABLE_VERSION_CONFLICT: FixtureRow = FixtureRow {
    core_version: "differing-fixture-label",
    ..INTEL_STABLE
};

impl FixtureRow {
    fn parse(self) -> Result<ArtifactMetadata, MetadataError> {
        ArtifactMetadata::parse(MetadataFields {
            selection: self.selection,
            app_tag: APP_TAG,
            family: self.family,
            build_basename: self.basename,
            core_version: self.core_version, // Never part of the view.
            declared_bytes: 4096,
            declared_sha256: "0000000000000000000000000000000000000000000000000000000000000000",
        })
    }
}

fn comparison(left: FixtureRow, right: FixtureRow) -> View {
    let (Ok(expected), Ok(observed)) = (left.parse(), right.parse()) else {
        return View::Invalid;
    };
    match compare_metadata(
        left.selection,
        ExpectedInventory(&[expected]),
        ObservedInventory(&[observed]),
    ) {
        Ok(receipt) => View::Matched(receipt.selection()),
        Err(Rejection::ObservedMissing)
            if left.selection.channel == right.selection.channel
                && left.selection.target.architecture()
                    != right.selection.target.architecture() =>
        {
            View::WrongArchitecture {
                expected: left.selection,
                observed: right.selection.target,
            }
        }
        // A genuine comparison rejected the same selected channel and target.
        // Never render either declared version or treat the difference as an update.
        Err(Rejection::MetadataMismatch) if left.core_version != right.core_version => {
            View::VersionConflict(left.selection)
        }
        Err(_) => View::Invalid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_contains_no_install_permission_or_target() {
        let demo = CorePreview::default();
        assert_eq!(demo.view(), View::Idle);
        assert!(TITLE.contains("样例"));
        assert_eq!(
            Choice::ALL.map(Choice::label),
            [
                "Stable 样例",
                "Alpha 样例",
                "架构不符样例",
                "版本声明冲突样例",
                "取消预览",
            ]
        );
        assert!(BOUNDARY.contains("不联网、不下载、不切换或启用核心"));
        assert!(scope_line().contains("不是当前核心版本"));
        assert!(!Choice::ALL.into_iter().any(|choice| demo.selected(choice)));
        assert_eq!(demo.view().target_line(), None);
        assert_eq!(demo.view().family(), None);
    }

    #[test]
    fn matched_native_read_model_keeps_intel_channel_variants_distinct() {
        let mut demo = CorePreview::default();
        for (choice, channel, family) in [
            (
                Choice::Stable,
                Channel::Stable,
                "mihomo-darwin-amd64-v2-go122",
            ),
            (
                Choice::Alpha,
                Channel::Alpha,
                "mihomo-darwin-amd64-v1-go122",
            ),
        ] {
            demo.edit(choice);
            let row = demo.view();
            assert!(demo.selected(choice));
            assert_eq!(
                row,
                View::Matched(Selection {
                    channel,
                    target: Target::MacIntel
                })
            );
            assert_eq!(
                row.target_line().as_deref(),
                Some("样例目标：x86_64-apple-darwin")
            );
            assert_eq!(row.family(), Some(family));
            assert!(row.headline().contains("未核验核心"));
            assert!(!row.detail().contains("fixture-core-label"));
        }
    }

    #[test]
    fn actual_comparator_rejects_arm_candidate_for_intel_without_fallback() {
        let mut demo = CorePreview::default();
        demo.edit(Choice::Stable);
        assert!(demo.view().family().is_some());
        demo.edit(Choice::ArchitectureMismatch);
        let row = demo.view();
        assert_eq!(
            row,
            View::WrongArchitecture {
                expected: INTEL_ALPHA.selection,
                observed: Target::MacArm64
            }
        );
        assert_eq!(
            row.target_line().as_deref(),
            Some("样例目标：x86_64-apple-darwin · 样例候选：aarch64-apple-darwin")
        );
        assert_eq!(row.family(), None);
        assert!(row.detail().contains("不回退"));
        assert_eq!(comparison(INTEL_STABLE, INTEL_ALPHA), View::Invalid);
        assert_eq!(
            comparison(
                INTEL_ALPHA,
                FixtureRow {
                    family: INTEL_STABLE.family,
                    ..INTEL_ALPHA
                }
            ),
            View::Invalid
        );
    }

    #[test]
    fn exact_pin_version_conflict_has_specific_rejection_without_a_version_claim() {
        let expected = INTEL_STABLE.parse().unwrap();
        let observed = INTEL_STABLE_VERSION_CONFLICT.parse().unwrap();
        assert_eq!(
            compare_metadata(
                INTEL_STABLE.selection,
                ExpectedInventory(&[expected]),
                ObservedInventory(&[observed]),
            )
            .unwrap_err(),
            Rejection::MetadataMismatch,
        );
        let mut demo = CorePreview::default();
        demo.edit(Choice::Alpha);
        assert!(demo.view().family().is_some());
        demo.edit(Choice::VersionConflict);
        assert!(demo.selected(Choice::VersionConflict));
        assert!(!demo.selected(Choice::Alpha));
        let row = demo.view();
        assert_eq!(row, View::VersionConflict(INTEL_STABLE.selection));
        assert_eq!(row.headline(), "拒绝样例：核心版本声明不同");
        assert!(
            row.detail()
                .contains("不能据此判断升级、降级或当前核心版本")
        );
        assert_eq!(
            row.target_line().as_deref(),
            Some("样例目标：x86_64-apple-darwin")
        );
        assert_eq!(row.family(), None);
        for row_text in [row.headline(), row.detail()] {
            assert!(!row_text.contains(INTEL_STABLE.core_version));
            assert!(!row_text.contains(INTEL_STABLE_VERSION_CONFLICT.core_version));
        }
    }

    #[test]
    fn cancel_clears_chosen_result_and_no_prior_result_leaks_into_next_choice() {
        let mut demo = CorePreview::default();
        for choice in [
            Choice::Stable,
            Choice::Alpha,
            Choice::ArchitectureMismatch,
            Choice::VersionConflict,
        ] {
            demo.edit(choice);
            assert!(demo.view().target_line().is_some());
            demo.edit(Choice::Cancel);
            assert_eq!(demo.view(), View::Cancelled);
            assert_eq!(demo.view().target_line(), None);
            assert_eq!(demo.view().family(), None);
            assert!(!Choice::ALL.into_iter().any(|item| demo.selected(item)));
        }
        demo.edit(Choice::Stable);
        assert_eq!(demo.view().family(), Some(INTEL_STABLE.family));
    }
}
