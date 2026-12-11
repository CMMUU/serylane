// SPDX-License-Identifier: GPL-3.0-only
//! DNS settings precedence and source-confirmation **data**. Not a resolver,
//! stored settings format, runtime config, or activation interface.
#![forbid(unsafe_code)]

use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;
use std::fmt;

pub const MAX_DEPTH: usize = 16;
pub const MAX_NODES: usize = 4_096;
pub const MAX_CONTAINER: usize = 256;
pub const MAX_STRING_BYTES: usize = 8_192;
pub const MAX_TOTAL_STRING_BYTES: usize = 256 * 1024;
const FIELDS: [&str; 3] = [
    "proxy-server-nameserver",
    "proxy-server-nameserver-policy",
    "nameserver-policy",
];

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProfileId(String);

impl ProfileId {
    /// An exact stable storage identifier, never a display name.
    pub fn parse(raw: &str) -> Result<Self, Rejection> {
        if raw.is_empty()
            || raw.len() > 80
            || !raw
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(Rejection::InvalidProfileId);
        }
        Ok(Self(raw.to_owned()))
    }
}

impl fmt::Debug for ProfileId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("ProfileId([redacted])")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rejection {
    InvalidProfileId,
    ChangedSinceReview,
    Depth,
    Nodes,
    Container,
    StringBytes,
    NonStringKey,
    UnsupportedValue,
}

impl fmt::Display for Rejection {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "DNS data preview rejected: {self:?}")
    }
}

impl std::error::Error for Rejection {}

/// Structured equality of the guarded canonical source. Deliberately an
/// in-memory token, not upstream's persisted SHA-256 or a grant of consent.
#[derive(Clone, Eq, PartialEq)]
pub struct SourceChallenge {
    profile: ProfileId,
    guarded: BTreeMap<String, Canonical>,
}

impl fmt::Debug for SourceChallenge {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("SourceChallenge([redacted])")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Confirmation(SourceChallenge);

/// Check a *caller-reviewed* challenge against a fresh original source.
/// The caller is responsible for separately obtaining user consent.
pub fn verify_review(
    reviewed: &SourceChallenge,
    current_profile: &ProfileId,
    current_original: &Mapping,
) -> Result<Confirmation, Rejection> {
    let current = source_challenge(current_profile, current_original)?;
    match current {
        Some(current) if &current == reviewed => Ok(Confirmation(current)),
        _ => Err(Rejection::ChangedSinceReview),
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Preference {
    pub enabled: bool,
    pub confirmation: Option<Confirmation>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Preferences {
    legacy_enabled: bool,
    by_profile: BTreeMap<ProfileId, Preference>,
}

impl Preferences {
    pub fn new(legacy_enabled: bool, by_profile: BTreeMap<ProfileId, Preference>) -> Self {
        Self {
            legacy_enabled,
            by_profile,
        }
    }

    pub fn requested(&self, profile: &ProfileId) -> Preference {
        self.by_profile.get(profile).cloned().unwrap_or(Preference {
            enabled: self.legacy_enabled,
            confirmation: None,
        })
    }

    pub fn explicit(&self, profile: &ProfileId) -> Option<&Preference> {
        self.by_profile.get(profile)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Decision {
    profile: ProfileId,
    source: Option<SourceChallenge>,
    requested: Preference,
    enabled: bool,
}

impl Decision {
    pub fn enabled_in_preview(&self) -> bool {
        self.enabled
    }
    pub fn source(&self) -> Option<&SourceChallenge> {
        self.source.as_ref()
    }
    pub fn confirmation_is_stale(&self) -> bool {
        self.requested
            .confirmation
            .as_ref()
            .is_some_and(|confirmed| self.source.as_ref() != Some(&confirmed.0))
    }

    /// Return a proposal only. Compare the effective setting again; a newer
    /// value wins. A real store would also need an atomic version/CAS check.
    pub fn propose_reconciliation(&self, current: &Preferences) -> Option<PreferenceChange> {
        if current.requested(&self.profile) != self.requested {
            return None;
        }
        let stale = self.confirmation_is_stale();
        if self.enabled == self.requested.enabled
            && !stale
            && current.explicit(&self.profile).is_some()
        {
            return None;
        }
        Some(PreferenceChange {
            profile: self.profile.clone(),
            expected: self.requested.clone(),
            replacement: Preference {
                enabled: self.enabled,
                confirmation: if stale {
                    None
                } else {
                    self.requested.confirmation.clone()
                },
            },
        })
    }
}

/// A data-only comparison/patch proposal. There is deliberately no apply API.
#[derive(Clone, Debug, Eq, PartialEq)]
#[must_use]
pub struct PreferenceChange {
    profile: ProfileId,
    expected: Preference,
    replacement: Preference,
}

impl PreferenceChange {
    pub fn profile(&self) -> &ProfileId {
        &self.profile
    }
    pub fn expected(&self) -> &Preference {
        &self.expected
    }
    pub fn replacement(&self) -> &Preference {
        &self.replacement
    }
}

pub fn decide(
    profile: &ProfileId,
    original: &Mapping,
    settings: &Preferences,
) -> Result<Decision, Rejection> {
    let source = source_challenge(profile, original)?;
    let requested = settings.requested(profile);
    let enabled = requested.enabled
        && source.as_ref().is_none_or(|source| {
            requested
                .confirmation
                .as_ref()
                .is_some_and(|confirmed| &confirmed.0 == source)
        });
    Ok(Decision {
        profile: profile.clone(),
        source,
        requested,
        enabled,
    })
}

pub fn source_challenge(
    profile: &ProfileId,
    original: &Mapping,
) -> Result<Option<SourceChallenge>, Rejection> {
    check_mapping(original)?;
    let Some(dns) = original.get("dns").and_then(Value::as_mapping) else {
        return Ok(None);
    };
    let mut guarded = BTreeMap::new();
    for field in FIELDS {
        if let Some(value) = dns
            .get(field)
            .filter(|value| populated_collection_or_text(value))
        {
            guarded.insert(field.to_owned(), Canonical::from_checked(value)?);
        }
    }
    Ok((!guarded.is_empty()).then(|| SourceChallenge {
        profile: profile.clone(),
        guarded,
    }))
}

#[derive(Clone, Eq, PartialEq)]
enum Canonical {
    Null,
    Bool(bool),
    Int(i64),
    Text(String),
    Seq(Vec<Self>),
    Map(BTreeMap<String, Self>),
}

impl Canonical {
    fn from_checked(value: &Value) -> Result<Self, Rejection> {
        match value {
            Value::Null => Ok(Self::Null),
            Value::Bool(value) => Ok(Self::Bool(*value)),
            Value::Number(value) => value
                .as_i64()
                .map(Self::Int)
                .ok_or(Rejection::UnsupportedValue),
            Value::String(value) => Ok(Self::Text(value.clone())),
            Value::Sequence(items) => items
                .iter()
                .map(Self::from_checked)
                .collect::<Result<_, _>>()
                .map(Self::Seq),
            Value::Mapping(map) => map
                .iter()
                .map(|(key, value)| {
                    let key = key.as_str().ok_or(Rejection::NonStringKey)?;
                    Ok((key.to_owned(), Self::from_checked(value)?))
                })
                .collect::<Result<_, _>>()
                .map(Self::Map),
            Value::Tagged(_) => Err(Rejection::UnsupportedValue),
        }
    }
}

fn populated_collection_or_text(value: &Value) -> bool {
    match value {
        Value::Mapping(map) => !map.is_empty(),
        Value::Sequence(items) => !items.is_empty(),
        Value::String(text) => !text.trim().is_empty(),
        _ => false,
    }
}

fn gui_claims(value: &Value) -> bool {
    matches!(value, Value::Bool(true) | Value::Number(_)) || populated_collection_or_text(value)
}

/// Review only; no Debug/Serialize runtime representation.
#[must_use]
pub struct Preview {
    decision: Decision,
    before_extensions: Mapping,
    claims: ClaimedGuiFields,
}

impl Preview {
    pub fn decision(&self) -> &Decision {
        &self.decision
    }
    pub fn before_extensions(&self) -> &Mapping {
        &self.before_extensions
    }
    pub fn owned_dns_count(&self) -> usize {
        self.claims.dns.as_ref().map_or(0, Mapping::len)
    }
    pub fn owns_hosts(&self) -> bool {
        self.claims.hosts.is_some()
    }

    /// Inspect a separately supplied **data** result. No scripts or other
    /// extension execution, no config activation, and no policy I/O.
    pub fn review_after_extensions(&self, extension_result: &Mapping) -> Result<Review, Rejection> {
        check_mapping(extension_result)?;
        let mut outcome = extension_result.clone();
        self.claims.enforce(&mut outcome, false);
        Ok(Review(outcome))
    }
}

/// Final review map is still not an effective or runnable configuration.
#[must_use]
pub struct Review(Mapping);

impl Review {
    pub fn as_mapping(&self) -> &Mapping {
        &self.0
    }
}

/// Decide from immutable original data, and copy populated fields from the
/// shared GUI companion before the extension stage. This previews no other
/// app-owned policy or fake-IP side effects.
pub fn preview(
    profile: &ProfileId,
    original: &Mapping,
    settings: &Preferences,
    before_settings: &Mapping,
    shared_gui: Option<&Mapping>,
) -> Result<Preview, Rejection> {
    let decision = decide(profile, original, settings)?;
    check_mapping(before_settings)?;
    if let Some(gui) = shared_gui {
        check_mapping(gui)?;
    }
    let claims = if decision.enabled {
        shared_gui
            .map(ClaimedGuiFields::from_gui)
            .unwrap_or_default()
    } else {
        ClaimedGuiFields::default()
    };
    let mut before_extensions = before_settings.clone();
    claims.enforce(&mut before_extensions, true);
    Ok(Preview {
        decision,
        before_extensions,
        claims,
    })
}

#[derive(Default)]
struct ClaimedGuiFields {
    // None means no valid companion DNS mapping; Some(empty) makes a DNS
    // mapping in the before view, but is not an authoritative after-claim.
    dns: Option<Mapping>,
    hosts: Option<Mapping>,
}

impl ClaimedGuiFields {
    fn from_gui(gui: &Mapping) -> Self {
        let hosts = gui
            .get("hosts")
            .and_then(Value::as_mapping)
            .filter(|map| !map.is_empty())
            .cloned();
        let dns = match gui.get("dns") {
            Some(Value::Mapping(map)) => Some(
                map.iter()
                    .filter(|(_, value)| gui_claims(value))
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
            ),
            Some(_) => None,
            None => Some(
                gui.iter()
                    .filter(|(key, value)| key.as_str() != Some("hosts") && gui_claims(value))
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
            ),
        };
        Self { dns, hosts }
    }

    fn enforce(&self, target: &mut Mapping, before: bool) {
        if let Some(dns) = self.dns.as_ref().filter(|dns| before || !dns.is_empty()) {
            let existing = target.entry(Value::from("dns")).or_insert(Value::Null);
            if !matches!(existing, Value::Mapping(_)) {
                *existing = Value::Mapping(Mapping::new());
            }
            if let Value::Mapping(existing) = existing {
                existing.extend(dns.iter().map(|(key, value)| (key.clone(), value.clone())));
            }
        }
        if let Some(hosts) = &self.hosts {
            target.insert(Value::from("hosts"), Value::Mapping(hosts.clone()));
        }
    }
}

fn check_mapping(map: &Mapping) -> Result<(), Rejection> {
    Budget {
        remaining_nodes: MAX_NODES,
        remaining_string_bytes: MAX_TOTAL_STRING_BYTES,
    }
    .mapping(map, 0)
}
struct Budget {
    remaining_nodes: usize,
    remaining_string_bytes: usize,
}

impl Budget {
    fn node(&mut self, depth: usize) -> Result<(), Rejection> {
        if depth > MAX_DEPTH {
            return Err(Rejection::Depth);
        }
        self.remaining_nodes = self
            .remaining_nodes
            .checked_sub(1)
            .ok_or(Rejection::Nodes)?;
        Ok(())
    }

    fn string(&mut self, raw: &str) -> Result<(), Rejection> {
        if raw.len() > MAX_STRING_BYTES {
            return Err(Rejection::StringBytes);
        }
        self.remaining_string_bytes = self
            .remaining_string_bytes
            .checked_sub(raw.len())
            .ok_or(Rejection::StringBytes)?;
        Ok(())
    }

    fn mapping(&mut self, map: &Mapping, depth: usize) -> Result<(), Rejection> {
        self.node(depth)?;
        if map.len() > MAX_CONTAINER {
            return Err(Rejection::Container);
        }
        for (key, value) in map {
            self.node(depth + 1)?;
            match key {
                Value::String(key) => self.string(key)?,
                _ => return Err(Rejection::NonStringKey),
            }
            self.value(value, depth + 1)?;
        }
        Ok(())
    }

    fn value(&mut self, value: &Value, depth: usize) -> Result<(), Rejection> {
        if let Value::Mapping(map) = value {
            return self.mapping(map, depth);
        }
        self.node(depth)?;
        match value {
            Value::Tagged(_) => Err(Rejection::UnsupportedValue),
            Value::Number(num) if num.as_i64().is_none() => Err(Rejection::UnsupportedValue),
            Value::String(raw) => self.string(raw),
            Value::Sequence(items) => {
                if items.len() > MAX_CONTAINER {
                    return Err(Rejection::Container);
                }
                for item in items {
                    self.value(item, depth + 1)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}
