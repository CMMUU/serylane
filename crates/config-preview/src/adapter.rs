// SPDX-License-Identifier: GPL-3.0-only
//! Immutable review-only adapter fixture for the native Merge and DNS proofs.
//! Not a product handler, consent system, persistent setting, or runtime config.
#![forbid(unsafe_code)]

use serde_yaml::Mapping;
use crate::merge;
use crate::dns;
use std::{fmt, num::NonZeroU64, sync::Arc};

pub use dns::{Confirmation, Preference, Preferences, ProfileId};

/// Read-only, already-decoded data from a synthetic stable revision.
#[derive(Clone, Copy)]
pub struct RevisionSnapshot<'a> {
    pub profile: &'a ProfileId,
    pub revision: NonZeroU64,
    pub original: &'a Mapping,
}
#[derive(Clone, Copy)]
pub struct SettingsSnapshot<'a> {
    pub generation: NonZeroU64,
    pub preferences: &'a Preferences,
}
#[derive(Clone, Copy)]
pub struct VersionedFixture<'a> {
    pub revision: NonZeroU64,
    pub data: &'a Mapping,
}
#[derive(Clone, Copy, Default)]
pub struct Layers<'a> {
    pub shared_dns: Option<VersionedFixture<'a>>,
    pub global_merge: Option<VersionedFixture<'a>>,
    pub profile_merge: Option<VersionedFixture<'a>>,
}

/// Redacted stable data identity for a preview, not verification of trust.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreviewStamp {
    profile: ProfileId,
    original_revision: NonZeroU64,
    settings_generation: NonZeroU64,
    shared_dns_revision: Option<NonZeroU64>,
    global_merge_revision: Option<NonZeroU64>,
    profile_merge_revision: Option<NonZeroU64>,
}
impl PreviewStamp {
    pub fn profile(&self) -> &ProfileId {
        &self.profile
    }
    pub const fn original_revision(&self) -> NonZeroU64 {
        self.original_revision
    }
    pub const fn settings_generation(&self) -> NonZeroU64 {
        self.settings_generation
    }
    pub fn layer_revisions(&self) -> [Option<NonZeroU64>; 3] {
        [
            self.shared_dns_revision,
            self.global_merge_revision,
            self.profile_merge_revision,
        ]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DnsStage {
    Original,
    BeforeOverlays,
    Final,
    SuppliedAfter,
    Recheck,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeLayer {
    Global,
    Profile,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Dns(DnsStage, dns::Rejection),
    Merge(MergeLayer, merge::PreviewError),
    NoExplicitFixtureReview,
    StaleReview,
    ForeignAfterFixture,
}
impl fmt::Display for Failure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "Immutable config preview rejected: {self:?}")
    }
}
impl std::error::Error for Failure {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PendingReason {
    MissingSourceReview,
    StaleSourceReview,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DnsMode {
    DisabledByPreference,
    NoGuardedSource,
    MatchingInMemoryConfirmation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FixtureReply {
    NotConfirmed,
    Affirmative,
}

/// A pending guard returns no configuration or after-stage API.
///
/// ```compile_fail
/// use serylane_config_preview_adapter_fixture::PendingReview;
/// fn cannot_open_pending(pending: &PendingReview) {
///     let _ = pending.layered_review();
/// }
/// ```
#[derive(Debug)]
#[must_use]
pub struct PendingReview {
    stamp: PreviewStamp,
    reason: PendingReason,
    challenge: dns::SourceChallenge,
    expected: Preference,
}

impl PendingReview {
    pub fn stamp(&self) -> &PreviewStamp {
        &self.stamp
    }
    pub fn reason(&self) -> PendingReason {
        self.reason
    }

    /// Check only a synthetic explicit reply. Never writes the setting, and
    /// does not accept a missing reply, another revision, or a stale snapshot.
    pub fn recheck_fixture_reply(
        &self,
        reply: FixtureReply,
        current: RevisionSnapshot<'_>,
        settings: SettingsSnapshot<'_>,
    ) -> Result<Confirmation, Failure> {
        if reply != FixtureReply::Affirmative {
            return Err(Failure::NoExplicitFixtureReview);
        }
        if current.profile != &self.stamp.profile
            || current.revision != self.stamp.original_revision
            || settings.generation != self.stamp.settings_generation
            || settings.preferences.requested(current.profile) != self.expected
        {
            return Err(Failure::StaleReview);
        }
        dns::verify_review(&self.challenge, current.profile, current.original).map_err(|why| {
            if why == dns::Rejection::ChangedSinceReview {
                Failure::StaleReview
            } else {
                Failure::Dns(DnsStage::Recheck, why)
            }
        })
    }
}

/// Reviewable means only that the data passed the fixture rules, not approved
/// to save, run, register settings, apply overrides, or change any routes.
#[must_use]
pub enum Outcome {
    Pending(PendingReview),
    Reviewable(Box<PreparedReview>),
}

/// No Debug or Serialize for preview maps. No alternative runtime representation.
#[must_use]
pub struct PreparedReview {
    stamp: PreviewStamp,
    dns_mode: DnsMode,
    dns: dns::Preview,
    after_global: Option<merge::NativePreview>,
    after_layers: dns::Review,
    plan_identity: Arc<()>,
}
impl PreparedReview {
    pub fn stamp(&self) -> &PreviewStamp {
        &self.stamp
    }
    pub fn dns_mode(&self) -> DnsMode {
        self.dns_mode
    }
    pub fn before_layers(&self) -> &Mapping {
        self.dns.before_extensions()
    }
    /// Raw intermediate data, before authoritative GUI claims are reinstated.
    pub fn raw_after_global(&self) -> Option<&Mapping> {
        self.after_global
            .as_ref()
            .map(merge::NativePreview::as_mapping)
    }
    pub fn layered_review(&self) -> &Mapping {
        self.after_layers.as_mapping()
    }
    pub fn owned_dns_count(&self) -> usize {
        self.dns.owned_dns_count()
    }
    pub fn owns_hosts(&self) -> bool {
        self.dns.owns_hosts()
    }

    /// Attach caller-supplied synthetic data for this review. No executable
    /// hooks or callbacks, and the fixture does not establish provenance.
    pub fn label_after_fixture<'a>(&self, data: &'a Mapping) -> AfterFixture<'a> {
        AfterFixture {
            plan_identity: Arc::clone(&self.plan_identity),
            data,
        }
    }

    pub fn review_supplied_after(&self, input: AfterFixture<'_>) -> Result<AfterReview, Failure> {
        if !Arc::ptr_eq(&self.plan_identity, &input.plan_identity) {
            return Err(Failure::ForeignAfterFixture);
        }
        let inner = self
            .dns
            .review_after_extensions(input.data)
            .map_err(|why| Failure::Dns(DnsStage::SuppliedAfter, why))?;
        Ok(AfterReview {
            stamp: self.stamp.clone(),
            dns_mode: self.dns_mode,
            inner,
        })
    }
}

/// Tied to one in-memory adapter run to catch accidental replay/mix-up.
#[must_use]
pub struct AfterFixture<'a> {
    plan_identity: Arc<()>,
    data: &'a Mapping,
}

#[must_use]
pub struct AfterReview {
    stamp: PreviewStamp,
    dns_mode: DnsMode,
    inner: dns::Review,
}
impl AfterReview {
    pub fn stamp(&self) -> &PreviewStamp {
        &self.stamp
    }
    pub fn dns_mode(&self) -> DnsMode {
        self.dns_mode
    }
    pub fn as_mapping(&self) -> &Mapping {
        self.inner.as_mapping()
    }
}

/// Order: original guard, shared DNS claims, global Merge, profile Merge,
/// and final reapplication of GUI claims. Pending stops before all
/// overlays. Unrelated upstream script/control-plane stages are not modeled.
pub fn prepare(
    original: RevisionSnapshot<'_>,
    settings: SettingsSnapshot<'_>,
    layers: Layers<'_>,
) -> Result<Outcome, Failure> {
    let stamp = PreviewStamp {
        profile: original.profile.clone(),
        original_revision: original.revision,
        settings_generation: settings.generation,
        shared_dns_revision: layers.shared_dns.map(|layer| layer.revision),
        global_merge_revision: layers.global_merge.map(|layer| layer.revision),
        profile_merge_revision: layers.profile_merge.map(|layer| layer.revision),
    };
    let decision = dns::decide(original.profile, original.original, settings.preferences)
        .map_err(|why| Failure::Dns(DnsStage::Original, why))?;
    let requested = settings.preferences.requested(original.profile);
    if requested.enabled && !decision.enabled_in_preview() {
        if let Some(challenge) = decision.source() {
            let reason = if decision.confirmation_is_stale() {
                PendingReason::StaleSourceReview
            } else {
                PendingReason::MissingSourceReview
            };
            return Ok(Outcome::Pending(PendingReview {
                stamp,
                reason,
                challenge: challenge.clone(),
                expected: requested,
            }));
        }
        // Defensive: the DNS API must never report disabled without a source
        // when effective preference requested enable. Do not proceed if it changes.
        return Err(Failure::StaleReview);
    }
    let dns_mode = if !requested.enabled {
        DnsMode::DisabledByPreference
    } else if decision.source().is_none() {
        DnsMode::NoGuardedSource
    } else {
        DnsMode::MatchingInMemoryConfirmation
    };
    let dns = dns::preview(
        original.profile,
        original.original,
        settings.preferences,
        original.original,
        layers.shared_dns.map(|layer| layer.data),
    )
    .map_err(|why| Failure::Dns(DnsStage::BeforeOverlays, why))?;

    let after_global = layers
        .global_merge
        .map(|layer| {
            merge::preview_merge(dns.before_extensions(), layer.data)
                .map_err(|why| Failure::Merge(MergeLayer::Global, why))
        })
        .transpose()?;
    let profile_base = after_global
        .as_ref()
        .map_or_else(|| dns.before_extensions(), merge::NativePreview::as_mapping);
    let after_profile = layers
        .profile_merge
        .map(|layer| {
            merge::preview_merge(profile_base, layer.data)
                .map_err(|why| Failure::Merge(MergeLayer::Profile, why))
        })
        .transpose()?;
    let end = after_profile
        .as_ref()
        .map_or(profile_base, merge::NativePreview::as_mapping);
    let after_layers = dns
        .review_after_extensions(end)
        .map_err(|why| Failure::Dns(DnsStage::Final, why))?;
    Ok(Outcome::Reviewable(Box::new(PreparedReview {
        stamp,
        dns_mode,
        dns,
        after_global,
        after_layers,
        plan_identity: Arc::new(()),
    })))
}
