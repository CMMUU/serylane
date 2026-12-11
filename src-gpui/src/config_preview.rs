// SPDX-License-Identifier: GPL-3.0-only
//! Toolkit-neutral data for the proposed fixture-only GPUI panel.
//! The public calls accept a closed fixture case or its opaque review,
//! never user YAML, profiles, paths, policy or runtime callbacks.
#![forbid(unsafe_code)]

use serde_yaml::Mapping;
use serylane_config_preview::{
    preview_display, ChangeCounts, ChangeKind, CollectionState, Diagnostic, DisplayReport,
    Disposition, DnsMode,
    Layers, Preferences, ProblemStage, ProfileId, ReviewStatus, RevisionSnapshot, SettingsSnapshot,
    Shape, SharedGuiClaims, VersionedFixture, MAX_DIAGNOSTICS, MAX_VISIBLE_ROWS,
};
use std::num::NonZeroU64;

pub const STATUS_BANNER: &str = "Preview only: no active settings were changed.";
const MAX_FIXTURE_BYTES: usize = 8_192;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FixtureCase {
    Ready,
    Pending,
    InvalidTyped,
    InvalidYaml,
    NoChanges,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FixtureDecodeProblem {
    Original,
    SharedDns,
    GlobalMerge,
    ProfileMerge,
    Identity,
}

/// Owns the sealed display DTO only, not a document or executable plan.
/// There is deliberately no constructor from arbitrary caller input.
#[must_use]
pub struct FixtureReview(Result<DisplayReport, FixtureDecodeProblem>);

struct TextFixture {
    original: &'static str,
    shared_dns: Option<&'static str>,
    global_merge: Option<&'static str>,
    profile_merge: Option<&'static str>,
}

impl FixtureCase {
    fn chosen(self) -> TextFixture {
        match self {
            Self::Ready => TextFixture {
                original:"dns: {nameserver: [hidden-original]}\nhosts: {old.fixture.test: hidden-old-host}\nproxy-groups: []",
                shared_dns:Some("dns: {nameserver: [hidden-companion]}"),
                global_merge:Some("rules: [hidden-global-rule]\nprivate-root-label: hidden-root-value"),
                profile_merge:Some("HOSTS: null\nRULES: [hidden-profile-rule]\nPROXY-GROUPS: {hidden-bad-group: hidden-bad-shape}"),
            },
            Self::Pending => TextFixture {
                original:"dns: {nameserver-policy: {pending.fixture.test: ['192.0.2.1']}}",
                shared_dns:None,
                global_merge:Some("dns: null\nlooks-approved: true"),
                profile_merge:None,
            },
            Self::InvalidTyped => TextFixture {
                original:"dns: {}",
                shared_dns:None, global_merge:None,
                profile_merge:Some("private-label: 0.125"),
            },
            Self::InvalidYaml => TextFixture {
                original:"dns: [hidden-unclosed",
                shared_dns:None, global_merge:None, profile_merge:None,
            },
            Self::NoChanges => TextFixture {
                original:"dns: {nameserver: [hidden-unchanged]}",
                shared_dns:None, global_merge:None, profile_merge:None,
            },
        }
    }
}

/// Decode each embedded fixture input once through the same YAML type, then
/// invoke the sealed redacted preview. The caller cannot supply input bytes.
pub fn review_fixture(case: FixtureCase) -> FixtureReview {
    FixtureReview(fixture_review(case.chosen()))
}

fn fixture_review(input: TextFixture) -> Result<DisplayReport, FixtureDecodeProblem> {
    let source = decode(input.original, FixtureDecodeProblem::Original)?;
    let shared = decode_optional(input.shared_dns, FixtureDecodeProblem::SharedDns)?;
    let global = decode_optional(input.global_merge, FixtureDecodeProblem::GlobalMerge)?;
    let profile_merge = decode_optional(input.profile_merge, FixtureDecodeProblem::ProfileMerge)?;
    let profile = ProfileId::parse("embedded-config-preview-fixture")
        .map_err(|_| FixtureDecodeProblem::Identity)?;
    let settings = Preferences::new(true, Default::default());
    Ok(preview_display(
        RevisionSnapshot {
            profile: &profile,
            revision: NonZeroU64::MIN,
            original: &source,
        },
        SettingsSnapshot {
            generation: NonZeroU64::MIN,
            preferences: &settings,
        },
        Layers {
            shared_dns: shared.as_ref().map(|data| VersionedFixture {
                revision: NonZeroU64::MIN,
                data,
            }),
            global_merge: global.as_ref().map(|data| VersionedFixture {
                revision: NonZeroU64::MIN,
                data,
            }),
            profile_merge: profile_merge.as_ref().map(|data| VersionedFixture {
                revision: NonZeroU64::MIN,
                data,
            }),
        },
    ))
}

fn decode(
    text: &'static str,
    stage: FixtureDecodeProblem,
) -> Result<Mapping, FixtureDecodeProblem> {
    if text.len() > MAX_FIXTURE_BYTES {
        return Err(stage);
    }
    serde_yaml::from_str(text).map_err(|_| stage)
}

fn decode_optional(
    text: Option<&'static str>,
    stage: FixtureDecodeProblem,
) -> Result<Option<Mapping>, FixtureDecodeProblem> {
    text.map(|text| decode(text, stage)).transpose()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PanelStatus {
    DisplayOnly,
    Pending,
    Rejected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PanelRow {
    label: &'static str,
    kind: ChangeKind,
    before: &'static str,
    after: &'static str,
    collection: Option<[CollectionState; 2]>,
}
impl PanelRow {
    pub fn label(self) -> &'static str {
        self.label
    }
    pub fn change(self) -> &'static str {
        fixed_change(self.kind)
    }
    pub fn before(self) -> &'static str {
        self.before
    }
    pub fn after(self) -> &'static str {
        self.after
    }
    fn before_text(self) -> String {
        self.collection.map_or_else(|| self.before.to_owned(), |values| collection_text(values[0]))
    }
    fn after_text(self) -> String {
        self.collection.map_or_else(|| self.after.to_owned(), |values| collection_text(values[1]))
    }
}

fn collection_text(value: CollectionState) -> String {
    match value {
        CollectionState::NotDeclared => "未声明".into(),
        CollectionState::ValidEmpty => "合法空（0 项）".into(),
        CollectionState::HasItems(count) => format!("{count} 项"),
        CollectionState::WrongContainer => "格式错误（需为列表）".into(),
        CollectionState::TooManyToPreview => "条数超出预览上限".into(),
    }
}

/// View data only. Private fields prevent inserting raw strings or providing
/// paths, runtime actions, source inputs, or custom diagnostic text.
///
/// ```compile_fail
/// use serylane_gpui_config_preview_stage::config_preview::{page, review_fixture, FixtureCase};
/// let panel = page(&review_fixture(FixtureCase::Ready));
/// panel.activate();
/// ```
#[must_use]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PageView {
    status: PanelStatus,
    rows: Vec<PanelRow>,
    diagnostics: Vec<&'static str>,
    hidden_root: ChangeCounts,
    hidden_dns: ChangeCounts,
    omitted: usize,
    claims: Option<SharedGuiClaims>,
    dns_mode: Option<&'static str>,
}
impl PageView {
    pub fn status(&self) -> PanelStatus {
        self.status
    }
    pub fn disposition(&self) -> Disposition {
        Disposition::NoActiveStateChange
    }
    pub fn banner(&self) -> &'static str {
        STATUS_BANNER
    }
    pub fn rows(&self) -> &[PanelRow] {
        &self.rows
    }
    pub fn diagnostics(&self) -> &[&'static str] {
        &self.diagnostics
    }
    pub fn hidden_root(&self) -> ChangeCounts {
        self.hidden_root
    }
    pub fn hidden_dns(&self) -> ChangeCounts {
        self.hidden_dns
    }
    pub fn omitted_named_rows(&self) -> usize {
        self.omitted
    }
    pub fn claims(&self) -> Option<SharedGuiClaims> {
        self.claims
    }
    pub fn dns_mode(&self) -> Option<&'static str> {
        self.dns_mode
    }
}

/// A filter over the named rows already released by the redacted report.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ChangeFilter {
    #[default]
    All,
    Added,
    Removed,
    Replaced,
}

impl ChangeFilter {
    pub(crate) const ALL: [Self; 4] = [Self::All, Self::Added, Self::Removed, Self::Replaced];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Added => "新增",
            Self::Removed => "移除",
            Self::Replaced => "替换",
        }
    }

    fn includes(self, kind: ChangeKind) -> bool {
        matches!(
            (self, kind),
            (Self::All, _)
                | (Self::Added, ChangeKind::Added)
                | (Self::Removed, ChangeKind::Removed)
                | (Self::Replaced, ChangeKind::Replaced)
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FilterNotice {
    Showing { visible: usize, total: usize },
    NoMatchingNamedRows { total: usize },
    NoChanges,
    WithheldOnly,
    PendingReview,
    RejectedReport,
}

impl FilterNotice {
    fn text(self) -> String {
        match self {
            Self::Showing { visible, total } => {
                format!("显示 {visible} / {total} 条可见命名差异。")
            }
            Self::NoMatchingNamedRows { total } => {
                format!("此类没有命名差异（共 {total} 条可见命名差异）。")
            }
            Self::NoChanges => "此报告没有差异。".into(),
            Self::WithheldOnly => "没有可显示的命名项；报告仍含隐藏差异。".into(),
            Self::PendingReview => "来源待确认，暂不能筛选差异。".into(),
            Self::RejectedReport => "报告不可用，无法筛选差异。".into(),
        }
    }
}

impl PageView {
    fn filtered_rows(&self, filter: ChangeFilter) -> impl Iterator<Item = &PanelRow> {
        self.rows
            .iter()
            .filter(move |row| filter.includes(row.kind))
    }

    fn named_filter_status(&self, filter: ChangeFilter) -> String {
        let notice = self
            .filter_notice(self.filtered_rows(filter).count())
            .text();
        if self.status == PanelStatus::DisplayOnly {
            format!("筛选：{} · {notice}", filter.label())
        } else {
            notice
        }
    }

    fn whole_report_counts(&self) -> String {
        // These are report-wide aggregates. In particular, omitted rows have
        // no released per-kind counts; do not infer them from the active filter.
        format!(
            "整份报告（不随筛选变化）：隐藏根级差异 {} · 隐藏 DNS 差异 {} · 超出显示上限的命名差异 {}",
            self.hidden_root().total(),
            self.hidden_dns().total(),
            self.omitted_named_rows()
        )
    }

    fn has_unshown_changes(&self) -> bool {
        self.hidden_root.total() != 0 || self.hidden_dns.total() != 0 || self.omitted != 0
    }

    fn filter_notice(&self, visible: usize) -> FilterNotice {
        match self.status {
            PanelStatus::Pending => FilterNotice::PendingReview,
            PanelStatus::Rejected => FilterNotice::RejectedReport,
            PanelStatus::DisplayOnly => {
                let total = self.rows.len();
                if visible > 0 {
                    FilterNotice::Showing { visible, total }
                } else if total > 0 {
                    FilterNotice::NoMatchingNamedRows { total }
                } else if self.has_unshown_changes() {
                    FilterNotice::WithheldOnly
                } else {
                    FilterNotice::NoChanges
                }
            }
        }
    }
}

/// Toolkit-neutral projection. An approved GPUI wrapper should render these
/// columns and the banner, nothing from the underlying fixture or parser.
pub fn page(review: &FixtureReview) -> PageView {
    match review.0.as_ref() {
        Err(err) => PageView {
            status: PanelStatus::Rejected,
            rows: Vec::new(),
            diagnostics: vec![fixed_decode(*err)],
            hidden_root: ChangeCounts::default(),
            hidden_dns: ChangeCounts::default(),
            omitted: 0,
            claims: None,
            dns_mode: None,
        },
        Ok(report) => {
            debug_assert_eq!(report.disposition(), Disposition::NoActiveStateChange);
            PageView {
                status: match report.status() {
                    ReviewStatus::DisplayOnly => PanelStatus::DisplayOnly,
                    ReviewStatus::PendingReview => PanelStatus::Pending,
                    ReviewStatus::Rejected => PanelStatus::Rejected,
                },
                rows: report
                    .changes()
                    .iter()
                    .take(MAX_VISIBLE_ROWS)
                    .map(|row| PanelRow {
                        label: row.label.display_id(),
                        kind: row.kind,
                        before: fixed_shape(row.before),
                        after: fixed_shape(row.after),
                        collection: report.collection_states(row.label),
                    })
                    .collect(),
                diagnostics: report
                    .diagnostics()
                    .iter()
                    .take(MAX_DIAGNOSTICS)
                    .copied()
                    .map(fixed_diagnostic)
                    .collect(),
                hidden_root: report.hidden_root_counts(),
                hidden_dns: report.hidden_dns_counts(),
                omitted: report.omitted_named_rows(),
                claims: report.shared_claims(),
                dns_mode: report.dns_mode().map(fixed_dns_mode),
            }
        }
    }
}

fn fixed_shape(shape: Shape) -> &'static str {
    match shape {
        Shape::Missing => "preview.shape.missing",
        Shape::Null => "preview.shape.null",
        Shape::Boolean => "preview.shape.boolean",
        Shape::Number => "preview.shape.number",
        Shape::Text => "preview.shape.text",
        Shape::Sequence => "preview.shape.sequence",
        Shape::Mapping => "preview.shape.mapping",
        Shape::Unsupported => "preview.shape.unsupported",
    }
}

fn fixed_change(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "preview.change.added",
        ChangeKind::Removed => "preview.change.removed",
        ChangeKind::Replaced => "preview.change.replaced",
    }
}

fn fixed_diagnostic(reason: Diagnostic) -> &'static str {
    match reason {
        Diagnostic::MissingSourceReview => "preview.problem.source_review_pending",
        Diagnostic::StaleSourceReview => "preview.problem.source_review_stale",
        Diagnostic::SomeNamedRowsOmitted => "preview.problem.some_named_rows_hidden",
        Diagnostic::UnlistedFieldNamesHidden => "preview.problem.unlisted_names_hidden",
        Diagnostic::InvalidFixture(stage) => match stage {
            ProblemStage::OriginalRevision => "preview.problem.typed_original",
            ProblemStage::SharedGuiSettings => "preview.problem.typed_shared_dns",
            ProblemStage::GlobalMerge => "preview.problem.typed_global_merge",
            ProblemStage::ProfileMerge => "preview.problem.typed_profile_merge",
            ProblemStage::FinalReview => "preview.problem.typed_final_review",
            ProblemStage::Snapshot => "preview.problem.snapshot",
        },
    }
}

fn fixed_decode(reason: FixtureDecodeProblem) -> &'static str {
    match reason {
        FixtureDecodeProblem::Original => "preview.problem.fixture_original_decode",
        FixtureDecodeProblem::SharedDns => "preview.problem.fixture_shared_dns_decode",
        FixtureDecodeProblem::GlobalMerge => "preview.problem.fixture_global_merge_decode",
        FixtureDecodeProblem::ProfileMerge => "preview.problem.fixture_profile_merge_decode",
        FixtureDecodeProblem::Identity => "preview.problem.fixture_identity",
    }
}

fn fixed_dns_mode(mode: DnsMode) -> &'static str {
    match mode {
        DnsMode::DisabledByPreference => "preview.dns.mode.disabled",
        DnsMode::NoGuardedSource => "preview.dns.mode.no_guarded_source",
        DnsMode::MatchingInMemoryConfirmation => "preview.dns.mode.synthetic_match",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_preserves_the_sealed_display_dto_for_every_typed_fixture() {
        for case in [
            FixtureCase::Ready,
            FixtureCase::Pending,
            FixtureCase::InvalidTyped,
            FixtureCase::NoChanges,
        ] {
            let input = review_fixture(case);
            let dto = input.0.as_ref().unwrap();
            let shown = page(&input);
            assert_eq!(shown.disposition(), dto.disposition());
            assert_eq!(shown.claims(), dto.shared_claims());
            assert_eq!(shown.hidden_root(), dto.hidden_root_counts());
            assert_eq!(shown.hidden_dns(), dto.hidden_dns_counts());
            assert_eq!(shown.omitted_named_rows(), dto.omitted_named_rows());
            assert_eq!(shown.diagnostics().len(), dto.diagnostics().len());
            assert_eq!(
                shown
                    .rows()
                    .iter()
                    .map(|row| row.label())
                    .collect::<Vec<_>>(),
                dto.changes()
                    .iter()
                    .map(|row| row.label.display_id())
                    .collect::<Vec<_>>()
            );
        }
    }
}


fn report_scope_heading(view: &PageView) -> &'static str {
    match view.status() {
        PanelStatus::DisplayOnly if view.has_unshown_changes() => {
            "只读样例报告 · 有差异仅计数，不显示其字段名或内容。"
        }
        PanelStatus::DisplayOnly => "只读报告 · 只比较本次内置样例。",
        PanelStatus::Pending => "来源待确认 · 差异和统计尚不可用。",
        PanelStatus::Rejected => "差异报告不可用 · 不提供统计。",
    }
}

fn report_counts(view: &PageView) -> Option<String> {
    (view.status() == PanelStatus::DisplayOnly).then(|| view.whole_report_counts())
}

fn filter_status_element(
    palette: &crate::theme::Palette,
    view: &PageView,
    filter: ChangeFilter,
) -> gpui::Stateful<gpui::Div> {
    use gpui::{Role, div, prelude::*, rgb};

    let filter_status = view.named_filter_status(filter);
    div()
        .id("config-diff-filter-status")
        .role(Role::Status)
        .aria_label(format!("{} {filter_status}", report_scope_heading(view)))
        .text_sm()
        .text_color(rgb(palette.muted))
        .child(filter_status)
}

// Native render wrapper; only sealed PageView fields are accepted.
pub(crate) fn render_panel(
    palette: &crate::theme::Palette,
    view: &PageView,
    filter: ChangeFilter,
) -> gpui::Div {
    use gpui::{div, prelude::*, px, rgb};

    debug_assert_eq!(view.disposition(), Disposition::NoActiveStateChange);
    let header = report_scope_heading(view);
    let claims = view.claims().map_or_else(
        || String::from("preview.dns.claims.none"),
        |count| {
            format!(
                "preview.dns.claims: {} · hosts: {}",
                count.dns_children, count.hosts
            )
        },
    );
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(10.))
        .border_1()
        .border_color(rgb(palette.line))
        .bg(rgb(palette.panel))
        .child(div().text_color(rgb(palette.accent)).child(header))
        .child(
            div()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(view.banner()),
        )
        .child(
            filter_status_element(palette, view, filter),
        )
        .children(view.filtered_rows(filter).map(|row| {
            div().text_sm().child(format!(
                "{} · {} · {} → {}",
                row.label(),
                row.change(),
                row.before_text(),
                row.after_text()
            ))
        }))
        .children(view.diagnostics().iter().map(|&diagnostic| {
            div()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(diagnostic)
        }))
        .child(div().text_sm().text_color(rgb(palette.muted)).child(claims))
        .child(
            div()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(view.dns_mode().unwrap_or("preview.dns.mode.not_available")),
        )
        .children(report_counts(view).map(|counts| {
            div()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(counts)
        }))
}

#[cfg(test)]
#[path = "config_preview_tests.rs"]
mod consumer_tests;

#[cfg(test)]
mod filters {
    use super::*;

    #[test]
    fn report_scope_reachable_removed_filter_announces_the_suppressed_change() {
        use gpui::Element;

        let report = page(&review_fixture(FixtureCase::Ready));
        assert_eq!(report.hidden_root().added, 1);
        assert_eq!(report.filtered_rows(ChangeFilter::Removed).count(), 0);
        let scope = report_scope_heading(&report);
        assert_eq!(scope, "只读样例报告 · 有差异仅计数，不显示其字段名或内容。");
        let p = crate::theme::Theme::Light.colors();
        let status = filter_status_element(&p, &report, ChangeFilter::Removed);
        assert_eq!(status.a11y_role(), Some(gpui::Role::Status));
        let mut info = Default::default();
        status.write_a11y_info(&mut info);
        let label = info.label().expect("scope and selected filter are announced together");
        assert!(label.starts_with(scope) && label.contains("筛选：移除 · 此类没有命名差异"));
        assert!(!label.contains("此报告没有差异") && !label.contains("preview."));
        assert!(report_counts(&report).unwrap().contains("隐藏根级差异 1"));
        for forbidden in ["private-root-label", "hidden-root-value", "fixture.test"] {
            assert!(!label.contains(forbidden));
        }
    }

    #[test]
    fn report_scope_unavailable_has_no_counts_while_a_real_empty_report_keeps_zero() {
        let empty = page(&review_fixture(FixtureCase::NoChanges));
        assert_eq!(empty.status(), PanelStatus::DisplayOnly);
        assert!(report_counts(&empty).unwrap().contains("隐藏根级差异 0"));
        assert!(empty.named_filter_status(ChangeFilter::All).ends_with("此报告没有差异。"));

        for (case, expected) in [
            (FixtureCase::Pending, "来源待确认 · 差异和统计尚不可用。"),
            (FixtureCase::InvalidTyped, "差异报告不可用 · 不提供统计。"),
            (FixtureCase::InvalidYaml, "差异报告不可用 · 不提供统计。"),
        ] {
            let view = page(&review_fixture(case));
            assert_ne!(view.status(), PanelStatus::DisplayOnly);
            assert!(report_counts(&view).is_none(), "unavailable counters are not measured zero");
            assert_eq!(report_scope_heading(&view), expected);
            assert!(!view.named_filter_status(ChangeFilter::All).contains("此报告没有差异"));
        }
        assert_eq!(report_scope_heading(&empty), "只读报告 · 只比较本次内置样例。");
    }

    #[test]
    fn filters_existing_backend_rows_by_kind_without_reclassifying_missing_or_wrong_values() {
        let report = page(&review_fixture(FixtureCase::Ready));
        let before = report.clone();
        let all: Vec<_> = report.filtered_rows(ChangeFilter::All).copied().collect();
        assert_eq!(all, report.rows());

        let added: Vec<_> = report.filtered_rows(ChangeFilter::Added).copied().collect();
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].label(), "preview.rules");
        assert_eq!(added[0].before_text(), "未声明");
        assert_eq!(added[0].after_text(), "1 项");
        let replaced: Vec<_> = report
            .filtered_rows(ChangeFilter::Replaced)
            .copied()
            .collect();
        assert_eq!(replaced.len(), 3);
        assert!(replaced.iter().any(|row| {
            row.label() == "preview.proxy_groups"
                && row.before_text() == "合法空（0 项）"
                && row.after_text() == "格式错误（需为列表）"
        }));
        let removed = report.filtered_rows(ChangeFilter::Removed).count();
        assert_eq!(removed, 0);
        assert_eq!(
            report.filter_notice(removed),
            FilterNotice::NoMatchingNamedRows { total: 4 }
        );
        assert_eq!(
            report.filter_notice(added.len()),
            FilterNotice::Showing {
                visible: 1,
                total: 4
            }
        );
        assert_eq!(report.hidden_root().total(), 1);
        assert_eq!(report.disposition(), Disposition::NoActiveStateChange);
        assert_eq!(report, before);
    }

    #[test]
    fn actual_removed_filter_does_not_make_report_wide_hidden_addition_look_removed() {
        let report = page(&review_fixture(FixtureCase::Ready));
        assert_eq!(report.status(), PanelStatus::DisplayOnly);
        assert_eq!(report.rows().len(), 4);
        assert_eq!(report.filtered_rows(ChangeFilter::Removed).count(), 0);
        // The real embedded Merge fixture has one hidden root ADD, not a removal.
        assert_eq!(report.hidden_root().added, 1);
        assert_eq!(report.hidden_root().removed, 0);
        assert_eq!(
            report.whole_report_counts(),
            "整份报告（不随筛选变化）：隐藏根级差异 1 · 隐藏 DNS 差异 0 · 超出显示上限的命名差异 0"
        );
        assert_eq!(
            report.named_filter_status(ChangeFilter::Removed),
            "筛选：移除 · 此类没有命名差异（共 4 条可见命名差异）。"
        );
        assert_eq!(
            report.named_filter_status(ChangeFilter::Added),
            "筛选：新增 · 显示 1 / 4 条可见命名差异。"
        );
        assert_eq!(report.disposition(), Disposition::NoActiveStateChange);
    }

    #[test]
    fn actual_merge_replacement_removes_dns_child_and_the_filter_reports_exactly_that_row() {
        let original = "dns: {nameserver: [hidden-source], ipv6: true}";
        let report = page(&FixtureReview(fixture_review(TextFixture {
            original,
            shared_dns: None,
            global_merge: Some("dns: null"),
            profile_merge: Some("dns: {nameserver: [hidden-source]}"),
        })));
        assert_eq!(report.status(), PanelStatus::DisplayOnly);
        let removed: Vec<_> = report
            .filtered_rows(ChangeFilter::Removed)
            .copied()
            .collect();
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].label(), "preview.dns.ipv6");
        assert_eq!(removed[0].before(), "preview.shape.boolean");
        assert_eq!(removed[0].after(), "preview.shape.missing");
        assert_eq!(report.filtered_rows(ChangeFilter::Added).count(), 0);
        assert!(!format!("{report:?}").contains("hidden-source"));
    }

    #[test]
    fn withheld_only_genuine_empty_pending_and_rejected_have_distinct_status() {
        let hidden = page(&FixtureReview(fixture_review(TextFixture {
            original: "only-private-label: hidden-old",
            shared_dns: None,
            global_merge: None,
            profile_merge: Some("only-private-label: hidden-new"),
        })));
        let states = [
            (hidden, FilterNotice::WithheldOnly),
            (
                page(&review_fixture(FixtureCase::NoChanges)),
                FilterNotice::NoChanges,
            ),
            (
                page(&review_fixture(FixtureCase::Pending)),
                FilterNotice::PendingReview,
            ),
            (
                page(&review_fixture(FixtureCase::InvalidTyped)),
                FilterNotice::RejectedReport,
            ),
            (
                page(&review_fixture(FixtureCase::InvalidYaml)),
                FilterNotice::RejectedReport,
            ),
        ];
        for (report, expected) in states {
            for filter in ChangeFilter::ALL {
                let shown = report.filtered_rows(filter).count();
                assert_eq!(shown, 0);
                assert_eq!(report.filter_notice(shown), expected);
                if report.status() != PanelStatus::DisplayOnly {
                    assert_eq!(report.named_filter_status(filter), expected.text());
                }
                assert_eq!(report.banner(), STATUS_BANNER);
                assert_eq!(report.disposition(), Disposition::NoActiveStateChange);
            }
            assert!(!format!("{report:?}").contains("only-private-label"));
        }
    }
}
