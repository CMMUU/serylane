// SPDX-License-Identifier: GPL-3.0-only
//! Display-only synthetic Merge/DNS change summaries.
//! No maps, field values, profile IDs, file paths or approval tokens are returned.
#![forbid(unsafe_code)]

use serde_yaml::{Mapping, Value};
use crate::adapter;

pub use adapter::{
    DnsMode, Layers, Preferences, ProfileId, RevisionSnapshot, SettingsSnapshot, VersionedFixture,
};

pub const MAX_VISIBLE_ROWS: usize = 12;
pub const MAX_DIAGNOSTICS: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Disposition {
    NoActiveStateChange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewStatus {
    DisplayOnly,
    PendingReview,
    Rejected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProblemStage {
    OriginalRevision,
    SharedGuiSettings,
    GlobalMerge,
    ProfileMerge,
    FinalReview,
    Snapshot,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Diagnostic {
    MissingSourceReview,
    StaleSourceReview,
    InvalidFixture(ProblemStage),
    SomeNamedRowsOmitted,
    UnlistedFieldNamesHidden,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Shape {
    Missing,
    Null,
    Boolean,
    Number,
    Text,
    Sequence,
    Mapping,
    Unsupported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChangeKind {
    Added,
    Removed,
    Replaced,
}

/// Fixed application labels only, never a caller-controlled YAML key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Label {
    DnsSection,
    DnsEnable,
    DnsNameserver,
    DnsNameserverPolicy,
    DnsProxyNameserver,
    DnsProxyNameserverPolicy,
    DnsDefaultNameserver,
    DnsFallback,
    DnsDirectNameserver,
    DnsRespectRules,
    DnsEnhancedMode,
    DnsFakeIpRange,
    DnsFakeIpFilter,
    DnsIpv6,
    DnsUseHosts,
    DnsUseSystemHosts,
    Hosts,
    Rules,
    RuleProviders,
    Proxies,
    ProxyGroups,
    ProxyProviders,
}

impl Label {
    /// Stable localizable display identifier, not a document path or value.
    pub const fn display_id(self) -> &'static str {
        match self {
            Self::DnsSection => "preview.dns",
            Self::DnsEnable => "preview.dns.enable",
            Self::DnsNameserver => "preview.dns.nameserver",
            Self::DnsNameserverPolicy => "preview.dns.nameserver_policy",
            Self::DnsProxyNameserver => "preview.dns.proxy_nameserver",
            Self::DnsProxyNameserverPolicy => "preview.dns.proxy_nameserver_policy",
            Self::DnsDefaultNameserver => "preview.dns.default_nameserver",
            Self::DnsFallback => "preview.dns.fallback",
            Self::DnsDirectNameserver => "preview.dns.direct_nameserver",
            Self::DnsRespectRules => "preview.dns.respect_rules",
            Self::DnsEnhancedMode => "preview.dns.enhanced_mode",
            Self::DnsFakeIpRange => "preview.dns.fake_ip_range",
            Self::DnsFakeIpFilter => "preview.dns.fake_ip_filter",
            Self::DnsIpv6 => "preview.dns.ipv6",
            Self::DnsUseHosts => "preview.dns.use_hosts",
            Self::DnsUseSystemHosts => "preview.dns.use_system_hosts",
            Self::Hosts => "preview.hosts",
            Self::Rules => "preview.rules",
            Self::RuleProviders => "preview.rule_providers",
            Self::Proxies => "preview.proxies",
            Self::ProxyGroups => "preview.proxy_groups",
            Self::ProxyProviders => "preview.proxy_providers",
        }
    }
}

const ROOT: &[(&str, Label)] = &[
    ("hosts", Label::Hosts),
    ("rules", Label::Rules),
    ("rule-providers", Label::RuleProviders),
    ("proxies", Label::Proxies),
    ("proxy-groups", Label::ProxyGroups),
    ("proxy-providers", Label::ProxyProviders),
];
const DNS: &[(&str, Label)] = &[
    ("enable", Label::DnsEnable),
    ("nameserver", Label::DnsNameserver),
    ("nameserver-policy", Label::DnsNameserverPolicy),
    ("proxy-server-nameserver", Label::DnsProxyNameserver),
    (
        "proxy-server-nameserver-policy",
        Label::DnsProxyNameserverPolicy,
    ),
    ("default-nameserver", Label::DnsDefaultNameserver),
    ("fallback", Label::DnsFallback),
    ("direct-nameserver", Label::DnsDirectNameserver),
    ("respect-rules", Label::DnsRespectRules),
    ("enhanced-mode", Label::DnsEnhancedMode),
    ("fake-ip-range", Label::DnsFakeIpRange),
    ("fake-ip-filter", Label::DnsFakeIpFilter),
    ("ipv6", Label::DnsIpv6),
    ("use-hosts", Label::DnsUseHosts),
    ("use-system-hosts", Label::DnsUseSystemHosts),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayChange {
    pub label: Label,
    pub kind: ChangeKind,
    pub before: Shape,
    pub after: Shape,
}

/// Structural count of an existing Rules or ProxyGroups diff cell, never
/// content validation or the availability of an actual Core group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CollectionState {
    NotDeclared,
    ValidEmpty,
    HasItems(u16),
    WrongContainer,
    TooManyToPreview,
}

const MAX_COLLECTION_PREVIEW_ROWS: usize = crate::dns::MAX_CONTAINER;

fn sequence_state(value: Option<&Value>) -> CollectionState {
    match value {
        None => CollectionState::NotDeclared,
        Some(Value::Sequence(items)) if items.is_empty() => CollectionState::ValidEmpty,
        Some(Value::Sequence(items)) if items.len() <= MAX_COLLECTION_PREVIEW_ROWS => {
            CollectionState::HasItems(items.len() as u16)
        }
        Some(Value::Sequence(_)) => CollectionState::TooManyToPreview,
        Some(_) => CollectionState::WrongContainer,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct ChangeCounts {
    pub added: usize,
    pub removed: usize,
    pub replaced: usize,
}
impl ChangeCounts {
    pub fn total(self) -> usize {
        self.added + self.removed + self.replaced
    }
    fn add(&mut self, kind: ChangeKind) {
        match kind {
            ChangeKind::Added => self.added += 1,
            ChangeKind::Removed => self.removed += 1,
            ChangeKind::Replaced => self.replaced += 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedGuiClaims {
    pub dns_children: usize,
    pub hosts: bool,
}

/// Only redacted categories and counts. No conversion to a running config.
///
/// ```compile_fail
/// use serylane_config_preview::DisplayReport;
/// fn leaked(r: DisplayReport) { let _ = r.as_mapping(); }
/// ```
///
/// ```compile_fail
/// use serylane_config_preview::DisplayReport;
/// fn activates(r: DisplayReport) { r.activate(); }
/// ```
#[must_use]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisplayReport {
    status: ReviewStatus,
    dns_mode: Option<DnsMode>,
    claims: Option<SharedGuiClaims>,
    visible: Vec<DisplayChange>,
    rules: Option<[CollectionState; 2]>,
    proxy_groups: Option<[CollectionState; 2]>,
    omitted_named_rows: usize,
    other_root: ChangeCounts,
    other_dns: ChangeCounts,
    diagnostics: Vec<Diagnostic>,
}

impl DisplayReport {
    pub const fn disposition(&self) -> Disposition {
        Disposition::NoActiveStateChange
    }
    pub const fn status(&self) -> ReviewStatus {
        self.status
    }
    pub fn changes(&self) -> &[DisplayChange] {
        &self.visible
    }
    /// Present only for these fixed labels when their existing diff row is visible.
    /// Ordered original then proposed; never describes live rules or groups.
    pub const fn collection_states(&self, label: Label) -> Option<[CollectionState; 2]> {
        match label {
            Label::Rules => self.rules,
            Label::ProxyGroups => self.proxy_groups,
            _ => None,
        }
    }
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
    pub const fn dns_mode(&self) -> Option<DnsMode> {
        self.dns_mode
    }
    pub const fn shared_claims(&self) -> Option<SharedGuiClaims> {
        self.claims
    }
    pub const fn omitted_named_rows(&self) -> usize {
        self.omitted_named_rows
    }
    pub const fn hidden_root_counts(&self) -> ChangeCounts {
        self.other_root
    }
    pub const fn hidden_dns_counts(&self) -> ChangeCounts {
        self.other_dns
    }

    fn empty(status: ReviewStatus) -> Self {
        Self {
            status,
            dns_mode: None,
            claims: None,
            visible: Vec::new(),
            rules: None,
            proxy_groups: None,
            omitted_named_rows: 0,
            other_root: ChangeCounts::default(),
            other_dns: ChangeCounts::default(),
            diagnostics: Vec::new(),
        }
    }

    fn show(&mut self, label: Label, before: Option<&Value>, after: Option<&Value>) {
        if let Some(kind) = classify(before, after) {
            if self.visible.len() >= MAX_VISIBLE_ROWS {
                self.omitted_named_rows += 1;
            } else {
                let collection = match label {
                    Label::Rules => Some(&mut self.rules),
                    Label::ProxyGroups => Some(&mut self.proxy_groups),
                    _ => None,
                };
                if let Some(slot) = collection {
                    *slot = Some([sequence_state(before), sequence_state(after)]);
                }
                self.visible.push(DisplayChange {
                    label,
                    kind,
                    before: shape(before),
                    after: shape(after),
                });
            }
        }
    }
}

/// Synthetic read-only UI adapter: checks the original guard then compares
/// the decoded original to the final reduced Merge/DNS view. Never returns
/// maps or raw diagnostic text, and does not issue confirmation.
pub fn preview_display(
    original: RevisionSnapshot<'_>,
    settings: SettingsSnapshot<'_>,
    layers: Layers<'_>,
) -> DisplayReport {
    match adapter::prepare(original, settings, layers) {
        Ok(adapter::Outcome::Pending(pending)) => {
            let mut out = DisplayReport::empty(ReviewStatus::PendingReview);
            out.diagnostics.push(match pending.reason() {
                adapter::PendingReason::MissingSourceReview => Diagnostic::MissingSourceReview,
                adapter::PendingReason::StaleSourceReview => Diagnostic::StaleSourceReview,
            });
            out
        }
        Ok(adapter::Outcome::Reviewable(review)) => {
            let mut out = DisplayReport::empty(ReviewStatus::DisplayOnly);
            out.dns_mode = Some(review.dns_mode());
            out.claims = Some(SharedGuiClaims {
                dns_children: review.owned_dns_count(),
                hosts: review.owns_hosts(),
            });
            summarize(original.original, review.layered_review(), &mut out);
            if out.omitted_named_rows != 0 {
                out.diagnostics.push(Diagnostic::SomeNamedRowsOmitted);
            }
            if out.other_root.total() + out.other_dns.total() != 0 {
                out.diagnostics.push(Diagnostic::UnlistedFieldNamesHidden);
            }
            out
        }
        Err(failure) => {
            let mut out = DisplayReport::empty(ReviewStatus::Rejected);
            out.diagnostics
                .push(Diagnostic::InvalidFixture(problem(failure)));
            out
        }
    }
}

fn problem(failure: adapter::Failure) -> ProblemStage {
    match failure {
        adapter::Failure::Dns(adapter::DnsStage::Original, _) => ProblemStage::OriginalRevision,
        adapter::Failure::Dns(adapter::DnsStage::BeforeOverlays, _) => {
            ProblemStage::SharedGuiSettings
        }
        adapter::Failure::Dns(adapter::DnsStage::Final | adapter::DnsStage::SuppliedAfter, _) => {
            ProblemStage::FinalReview
        }
        adapter::Failure::Merge(adapter::MergeLayer::Global, _) => ProblemStage::GlobalMerge,
        adapter::Failure::Merge(adapter::MergeLayer::Profile, _) => ProblemStage::ProfileMerge,
        _ => ProblemStage::Snapshot,
    }
}

fn summarize(before: &Mapping, after: &Mapping, out: &mut DisplayReport) {
    let (a_dns, b_dns) = (before.get("dns"), after.get("dns"));
    match (a_dns, b_dns) {
        (Some(Value::Mapping(a)), Some(Value::Mapping(b))) => {
            for &(key, label) in DNS {
                out.show(label, a.get(key), b.get(key));
            }
            out.other_dns = unlisted(a, b, DNS, None);
        }
        _ => out.show(Label::DnsSection, a_dns, b_dns),
    }
    for &(key, label) in ROOT {
        out.show(label, before.get(key), after.get(key));
    }
    out.other_root = unlisted(before, after, ROOT, Some("dns"));
}

fn unlisted(
    before: &Mapping,
    after: &Mapping,
    known: &[(&str, Label)],
    excluded: Option<&str>,
) -> ChangeCounts {
    let is_unknown = |key: &Value| {
        key.as_str().is_none_or(|name| {
            Some(name) != excluded && !known.iter().any(|&(known, _)| known == name)
        })
    };
    let mut counts = ChangeCounts::default();
    for (key, value) in before {
        if is_unknown(key) {
            if let Some(kind) = classify(Some(value), after.get(key)) {
                counts.add(kind);
            }
        }
    }
    for key in after.keys() {
        if is_unknown(key) && !before.contains_key(key) {
            counts.add(ChangeKind::Added);
        }
    }
    counts
}

fn classify(before: Option<&Value>, after: Option<&Value>) -> Option<ChangeKind> {
    match (before, after) {
        (None, Some(_)) => Some(ChangeKind::Added),
        (Some(_), None) => Some(ChangeKind::Removed),
        (Some(before), Some(after)) if before != after => Some(ChangeKind::Replaced),
        _ => None,
    }
}

fn shape(value: Option<&Value>) -> Shape {
    match value {
        None => Shape::Missing,
        Some(Value::Null) => Shape::Null,
        Some(Value::Bool(_)) => Shape::Boolean,
        Some(Value::Number(_)) => Shape::Number,
        Some(Value::String(_)) => Shape::Text,
        Some(Value::Sequence(_)) => Shape::Sequence,
        Some(Value::Mapping(_)) => Shape::Mapping,
        Some(Value::Tagged(_)) => Shape::Unsupported,
    }
}
