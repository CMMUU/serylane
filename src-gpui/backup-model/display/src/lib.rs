// SPDX-License-Identifier: GPL-3.0-only
//! Closed GPUI backup preview model. The only archive ever generated is a fixed synthetic Vec.
#![forbid(unsafe_code)]

use serylane_backup_flow_fixture::{BackupFlow, Destination, FlowError};
use serylane_export_fixture_writer::{
    ExportFixture, FixtureBytes, ProfileFixture, ProfileId as AuthorId, SettingsFixture,
};
use serylane_restore_dryrun_model::{
    Comparison, DestinationDataset, Difference, FileSet, Marker, ProfileId, ProtectedDisposition,
    ProtectedWebDav, Rejection, Role as EvidenceRole, Slot,
};
use std::num::NonZeroU16;

pub const TITLE: &str = "备份预览 · 合成数据";
pub const BOUNDARY: &str = "只在内存生成示例，不读取文件、不上传，也不执行恢复。";

/// Closed in-memory target selections. No path, backup picker, or settings
/// reader is reachable from any selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetSample {
    #[default]
    Verified,
    ConflictingEvidence,
    ProtectionUnknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    SelectTarget(TargetSample),
    InspectExample,
    ShowReadOnlyDiff,
    ClearPreview,
}

pub const BUTTONS: [(&str, Edit); 6] = [
    ("目标：正常快照", Edit::SelectTarget(TargetSample::Verified)),
    (
        "目标：证据冲突",
        Edit::SelectTarget(TargetSample::ConflictingEvidence),
    ),
    (
        "目标：保护状态未知",
        Edit::SelectTarget(TargetSample::ProtectionUnknown),
    ),
    ("生成合成示例", Edit::InspectExample),
    ("查看只读差异", Edit::ShowReadOnlyDiff),
    ("清除预览", Edit::ClearPreview),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileCounts {
    pub files: usize,
    pub directory_entries: usize,
    pub profiles: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffTypes {
    pub add: usize,
    pub replace: usize,
    pub same_marker: usize,
    pub keep_destination: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelView {
    pub files: Option<FileCounts>,
    pub diff: Option<DiffTypes>,
    pub notice: &'static str,
}

impl PanelView {
    pub fn file_line(self) -> Option<String> {
        self.files.map(|files| {
            format!(
                "示例文件 {} 项 · 目录 {} 项 · 配置文件 {} 项",
                files.files, files.directory_entries, files.profiles,
            )
        })
    }

    pub fn diff_line(self) -> Option<String> {
        self.diff.map(|diff| {
            format!(
                "新增候选 {} · 替换候选 {} · 标记相同 {} · 保留目标独有 {}",
                diff.add, diff.replace, diff.same_marker, diff.keep_destination,
            )
        })
    }
}

// These are display aliases for exactly the slots in the closed owned
// fixtures. No ZIP member names, paths, IDs, field values or markers cross.
fn fixture_alias(slot: Slot) -> Option<&'static str> {
    Some(match slot {
        Slot::GlobalConfig => "全局配置样例",
        Slot::ProfileIndex => "配置索引样例",
        Slot::DnsConfig => "DNS 配置样例",
        Slot::Profile(id) => match id.0.get() {
            1 => "配置文件样例 01",
            2 => "配置文件样例 02",
            3 => "配置文件样例 03",
            _ => return None,
        },
    })
}

#[derive(Debug, Eq, PartialEq)]
struct FixtureDiff {
    counts: DiffTypes,
    rows: Vec<(&'static str, &'static str)>,
}

impl FixtureDiff {
    fn project(items: &[Difference]) -> Result<Self, FlowError> {
        if items.len() > 6 {
            return Err(FlowError::ManifestProjection);
        }
        let mut counts = DiffTypes::default();
        let mut rows = Vec::with_capacity(items.len());
        let mut previous = None;
        for item in items {
            // The planner produces a BTree-ordered unique file set. Do not
            // render a partial result if that contract or the allowlist breaks.
            if previous.is_some_and(|slot| slot >= item.slot) {
                return Err(FlowError::ManifestProjection);
            }
            let alias = fixture_alias(item.slot).ok_or(FlowError::ManifestProjection)?;
            let conclusion = match item.comparison {
                Comparison::AddCandidate => {
                    counts.add += 1;
                    "新增候选"
                }
                Comparison::ReplaceCandidate => {
                    counts.replace += 1;
                    "替换候选"
                }
                Comparison::SameMarkerOnly => {
                    counts.same_marker += 1;
                    "标记相同（不代表内容相同）"
                }
                Comparison::RetainDestinationOnly => {
                    counts.keep_destination += 1;
                    "保留目标独有项"
                }
            };
            rows.push((alias, conclusion));
            previous = Some(item.slot);
        }
        Ok(Self { counts, rows })
    }
}

/// Target protection is checked before issuing a difference intent. It is
/// not authority to restore or evidence that the full target review will pass.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TargetPreflight {
    KnownProtection,
    UnknownProtection,
    MissingSnapshot,
}

const UNKNOWN_PROTECTION_NOTICE: &str = "无法核对目标受保护状态；不支持本次差异预览，未修改目标。";

#[derive(Default)]
enum Stage {
    #[default]
    Empty,
    Inspected {
        flow: Box<BackupFlow>,
        files: FileCounts,
        target: TargetPreflight,
    },
    Reviewed {
        files: FileCounts,
        diff: FixtureDiff,
    },
    TargetConflict {
        files: FileCounts,
    },
    UnsupportedTarget {
        files: FileCounts,
    },
    Rejected,
}

#[derive(Default)]
pub struct BackupPreview {
    stage: Stage,
    target: TargetSample,
}

impl BackupPreview {
    pub fn view(&self) -> PanelView {
        match &self.stage {
            Stage::Empty => PanelView {
                files: None,
                diff: None,
                notice: "尚未生成示例。",
            },
            Stage::Inspected { files, target, .. } => PanelView {
                files: Some(*files),
                diff: None,
                notice: match target {
                    TargetPreflight::KnownProtection => {
                        "已检查合成归档结构；需另选「查看只读差异」。"
                    }
                    TargetPreflight::UnknownProtection => UNKNOWN_PROTECTION_NOTICE,
                    TargetPreflight::MissingSnapshot => {
                        "没有可核对的目标快照；未生成差异，也未修改目标。"
                    }
                },
            },
            Stage::Reviewed { files, diff } => PanelView {
                files: Some(*files),
                diff: Some(diff.counts),
                notice: "目标设置保留；没有执行恢复。",
            },
            Stage::TargetConflict { files } => PanelView {
                files: Some(*files),
                diff: None,
                notice: "目标快照证据冲突；未生成差异，也未修改目标。",
            },
            Stage::UnsupportedTarget { files } => PanelView {
                files: Some(*files),
                diff: None,
                notice: UNKNOWN_PROTECTION_NOTICE,
            },
            Stage::Rejected => PanelView {
                files: None,
                diff: None,
                notice: "示例未通过，只读差异未生成。",
            },
        }
    }

    /// Closed sample aliases and conclusions from an accepted read-only review.
    /// No entries before consent or for a rejected/cleared target. Neither
    /// value is a path, archive member name, data handle, or executable decision.
    pub fn file_diff_lines(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        let rows = match &self.stage {
            Stage::Reviewed { diff, .. } => diff.rows.as_slice(),
            _ => &[],
        };
        rows.iter().copied()
    }

    pub fn selected(&self, edit: Edit) -> bool {
        matches!(edit, Edit::SelectTarget(sample) if sample == self.target)
    }

    pub fn enabled(&self, edit: Edit) -> bool {
        match edit {
            Edit::SelectTarget(_) | Edit::InspectExample => true,
            Edit::ShowReadOnlyDiff => matches!(
                self.stage,
                Stage::Inspected {
                    target: TargetPreflight::KnownProtection,
                    ..
                }
            ),
            Edit::ClearPreview => !matches!(self.stage, Stage::Empty),
        }
    }

    /// The caller can only choose one of the static UI actions. No bytes or paths are accepted.
    pub fn edit(&mut self, edit: Edit) {
        if !self.enabled(edit) {
            return;
        }
        match edit {
            Edit::SelectTarget(sample) => {
                if sample == self.target {
                    return;
                }
                self.target = sample;
                // Old decisions never survive a target change. Keep an
                // already inspected source, or re-author that SAME closed
                // memory example if its previous flow was spent.
                match &mut self.stage {
                    Stage::Empty => {}
                    Stage::Inspected { target, .. } => *target = target_preflight(sample),
                    _ => self.stage = inspect_example(sample).unwrap_or(Stage::Rejected),
                }
            }
            Edit::InspectExample => {
                self.stage = inspect_example(self.target).unwrap_or(Stage::Rejected)
            }
            Edit::ShowReadOnlyDiff => {
                let Stage::Inspected {
                    mut flow,
                    files,
                    target: TargetPreflight::KnownProtection,
                } = std::mem::take(&mut self.stage)
                else {
                    return;
                };
                self.stage = match review_example(&mut flow, self.target) {
                    Ok(diff) => Stage::Reviewed { files, diff },
                    Err(
                        FlowError::Review(
                            Rejection::Foreign(EvidenceRole::Destination)
                            | Rejection::Stale(EvidenceRole::Destination),
                        )
                        | FlowError::WrongIntent
                        | FlowError::StaleIntent,
                    ) => Stage::TargetConflict { files },
                    Err(FlowError::Review(Rejection::UnknownDestinationWebDav)) => {
                        Stage::UnsupportedTarget { files }
                    }
                    Err(_) => Stage::Rejected,
                };
            }
            Edit::ClearPreview => self.stage = Stage::Empty,
        }
    }
}

fn example_profiles() -> Option<[ProfileFixture<'static>; 2]> {
    Some([
        ProfileFixture {
            id: AuthorId(NonZeroU16::new(1)?),
            body: FixtureBytes::parse(b"fixture-number: 201\n").ok()?,
        },
        ProfileFixture {
            id: AuthorId(NonZeroU16::new(3)?),
            body: FixtureBytes::parse(b"fixture-number: 203\n").ok()?,
        },
    ])
}

fn author<'a>(profiles: &'a [ProfileFixture<'static>]) -> Option<ExportFixture<'a>> {
    Some(ExportFixture {
        config: FixtureBytes::parse(b"fixture-number: 101\n").ok()?,
        settings: SettingsFixture::System,
        profile_index: FixtureBytes::parse(b"fixture-number: 103\n").ok()?,
        profiles,
        dns: Some(FixtureBytes::parse(b"fixture-number: 104\n").ok()?),
    })
}

fn inspect_example(target: TargetSample) -> Option<Stage> {
    let profiles = example_profiles()?;
    let flow = BackupFlow::export(author(&profiles)?).ok()?;
    let layout = flow.inspection().layout;
    // The pinned, closed writer always emits exactly one directory entry.
    let directory_entries = 1;
    let files = FileCounts {
        files: layout.entry_count().checked_sub(directory_entries)?,
        directory_entries,
        profiles: layout.profile_file_count(),
    };
    Some(Stage::Inspected {
        flow: Box::new(flow),
        files,
        target: target_preflight(target),
    })
}

fn owned_target(marker: Marker, protected_webdav: ProtectedWebDav) -> Option<DestinationDataset> {
    let files = FileSet::from_pairs([
        (Slot::GlobalConfig, marker),
        (Slot::ProfileIndex, Marker(103)),
        (Slot::DnsConfig, Marker(104)),
        (Slot::Profile(ProfileId(NonZeroU16::new(1)?)), Marker(201)),
        (Slot::Profile(ProfileId(NonZeroU16::new(2)?)), Marker(202)),
    ])
    .ok()?;
    Some(DestinationDataset {
        files,
        mixed_settings: None,
        protected_webdav,
    })
}

fn target_fixture(sample: TargetSample) -> Option<DestinationDataset> {
    let protected = match sample {
        TargetSample::Verified | TargetSample::ConflictingEvidence => ProtectedWebDav::KnownAbsent,
        TargetSample::ProtectionUnknown => ProtectedWebDav::Unknown,
    };
    owned_target(Marker(99), protected)
}

fn target_preflight(sample: TargetSample) -> TargetPreflight {
    match target_fixture(sample).map(|target| target.protected_webdav) {
        Some(ProtectedWebDav::KnownAbsent | ProtectedWebDav::KnownPresent(_)) => {
            TargetPreflight::KnownProtection
        }
        Some(ProtectedWebDav::Unknown) => TargetPreflight::UnknownProtection,
        None => TargetPreflight::MissingSnapshot,
    }
}

fn review_example(flow: &mut BackupFlow, sample: TargetSample) -> Result<FixtureDiff, FlowError> {
    let profiles = example_profiles().ok_or(FlowError::ManifestProjection)?;
    let initial = target_fixture(sample).ok_or(FlowError::ManifestProjection)?;
    let mut target = Destination::from_fixture(initial.clone());
    let bytes = flow.authored_bytes().to_vec();
    let source_seen = flow.observe_source(
        &bytes,
        &author(&profiles).ok_or(FlowError::ManifestProjection)?,
    )?;
    let target_seen = match sample {
        TargetSample::ConflictingEvidence => {
            // Fixed second snapshot, of a different owner. No change to
            // either target and no synthetic/fixture path reaches here.
            let foreign_initial = owned_target(Marker(98), ProtectedWebDav::KnownAbsent)
                .ok_or(FlowError::ManifestProjection)?;
            let mut foreign = Destination::from_fixture(foreign_initial.clone());
            let witness = foreign.observe()?;
            if foreign.revision() != 0 || foreign.state() != &foreign_initial {
                return Err(FlowError::ManifestProjection);
            }
            witness
        }
        TargetSample::Verified | TargetSample::ProtectionUnknown => target.observe()?,
    };
    // This is invoked only by explicit ShowReadOnlyDiff, never by selecting
    // a target. Even an unsuccessful plan leaves target data unchanged.
    let request = flow.request_preview_only(&target)?;
    let result = flow.start_review(&bytes, &source_seen, &target, &target_seen, request);
    if target.revision() != 0 || target.state() != &initial {
        return Err(FlowError::ManifestProjection);
    }
    result?;
    let view = flow.view(&bytes, &target)?;
    if view.protected != ProtectedDisposition::RetainEntireDestinationSettings {
        return Err(FlowError::ManifestProjection);
    }
    FixtureDiff::project(&view.items)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_review_lists_only_the_verified_file_set_in_fixed_order() {
        let expected = [
            ("全局配置样例", "替换候选"),
            ("配置索引样例", "标记相同（不代表内容相同）"),
            ("DNS 配置样例", "标记相同（不代表内容相同）"),
            ("配置文件样例 01", "标记相同（不代表内容相同）"),
            ("配置文件样例 02", "保留目标独有项"),
            ("配置文件样例 03", "新增候选"),
        ];
        for _ in 0..2 {
            let mut panel = BackupPreview::default();
            assert_eq!(panel.file_diff_lines().count(), 0);
            panel.edit(Edit::InspectExample);
            assert_eq!(panel.file_diff_lines().count(), 0);
            panel.edit(Edit::ShowReadOnlyDiff);
            assert_eq!(
                panel.view().diff,
                Some(DiffTypes {
                    add: 1,
                    replace: 1,
                    same_marker: 3,
                    keep_destination: 1
                }),
                "the existing bound flow accepted exact source and target evidence",
            );
            let rows = panel.file_diff_lines().collect::<Vec<_>>();
            assert_eq!(rows, expected);
            let visible = format!("{rows:?}");
            for denied in [
                "profiles/",
                "config.yaml",
                "verge.yaml",
                "fixture-number",
                "fixture-000",
                "WebDAV",
                "theme_mode",
                "PK",
                "99",
                "201",
                "203",
            ] {
                assert!(!visible.contains(denied), "display leaked {denied}");
            }
            panel.edit(Edit::ClearPreview);
            assert_eq!(panel.file_diff_lines().count(), 0);
        }
    }

    #[test]
    fn target_switch_rejection_and_regeneration_never_reuse_file_set_rows() {
        let mut panel = BackupPreview::default();
        panel.edit(Edit::InspectExample);
        panel.edit(Edit::ShowReadOnlyDiff);
        let accepted = panel.file_diff_lines().collect::<Vec<_>>();
        assert_eq!(accepted.len(), 6);
        panel.edit(Edit::SelectTarget(TargetSample::Verified));
        assert_eq!(panel.file_diff_lines().collect::<Vec<_>>(), accepted);

        for rejected in [
            TargetSample::ConflictingEvidence,
            TargetSample::ProtectionUnknown,
        ] {
            panel.edit(Edit::SelectTarget(rejected));
            assert_eq!(panel.file_diff_lines().count(), 0);
            panel.edit(Edit::ShowReadOnlyDiff);
            assert!(panel.view().diff.is_none());
            assert_eq!(panel.file_diff_lines().count(), 0);
        }

        panel.edit(Edit::SelectTarget(TargetSample::Verified));
        assert_eq!(panel.file_diff_lines().count(), 0);
        panel.edit(Edit::InspectExample);
        assert_eq!(panel.file_diff_lines().count(), 0);
        panel.edit(Edit::ShowReadOnlyDiff);
        assert_eq!(panel.file_diff_lines().collect::<Vec<_>>(), accepted);
        panel.edit(Edit::InspectExample);
        assert_eq!(panel.file_diff_lines().count(), 0);
    }

    #[test]
    fn unlisted_duplicate_and_unordered_slots_fail_without_any_partial_aliased_result() {
        let known = Difference {
            slot: Slot::GlobalConfig,
            comparison: Comparison::ReplaceCandidate,
        };
        let unknown = Difference {
            slot: Slot::Profile(ProfileId(NonZeroU16::new(4).unwrap())),
            comparison: Comparison::AddCandidate,
        };
        let index = Difference {
            slot: Slot::ProfileIndex,
            comparison: Comparison::SameMarkerOnly,
        };
        for bad in [[known, unknown], [known, known], [index, known]] {
            assert_eq!(
                FixtureDiff::project(&bad),
                Err(FlowError::ManifestProjection)
            );
        }
    }

    #[test]
    fn switching_protection_keeps_the_same_inspected_source_flow() {
        let mut panel = BackupPreview::default();
        panel.edit(Edit::InspectExample);
        let source = |view: &BackupPreview| match &view.stage {
            Stage::Inspected { flow, .. } => &**flow as *const BackupFlow,
            _ => panic!("a target blocker must not discard the source receipt"),
        };
        let original = source(&panel);
        panel.edit(Edit::SelectTarget(TargetSample::ProtectionUnknown));
        assert_eq!(source(&panel), original);
        assert!(!panel.enabled(Edit::ShowReadOnlyDiff));
        panel.edit(Edit::SelectTarget(TargetSample::Verified));
        assert_eq!(source(&panel), original);
        assert!(panel.enabled(Edit::ShowReadOnlyDiff));
        assert!(panel.view().diff.is_none());
    }

    #[test]
    fn protected_and_foreign_fixed_targets_are_actual_different_flow_failures() {
        for (sample, expected) in [
            (
                TargetSample::ConflictingEvidence,
                FlowError::Review(Rejection::Foreign(EvidenceRole::Destination)),
            ),
            (
                TargetSample::ProtectionUnknown,
                FlowError::Review(Rejection::UnknownDestinationWebDav),
            ),
        ] {
            let Some(Stage::Inspected { mut flow, .. }) = inspect_example(TargetSample::Verified)
            else {
                panic!("existing fixed archive inspection must pass");
            };
            let initial = flow.authored_bytes().to_vec();
            assert_eq!(review_example(&mut flow, sample), Err(expected));
            assert_eq!(flow.authored_bytes(), initial);
        }
    }
}
