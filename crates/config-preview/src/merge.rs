// SPDX-License-Identifier: GPL-3.0-only
//! Read-only Clash Verge Rev v2.5.10 Merge subset for Serylane's native YAML type.
//! Never accepts text, paths, services, callbacks, or a runnable configuration.
#![forbid(unsafe_code)]

use serde_yaml::{Mapping, Value};
use std::collections::HashMap;
use std::fmt;

pub const MAX_DEPTH: usize = 48;
pub const MAX_INPUT_NODES: usize = 100_000;
pub const MAX_INPUT_STRING_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Source,
    Overlay,
    Global,
    Profile,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rejection {
    NonStringKey,
    MergeKey,
    TaggedValue,
    NonFiniteNumber,
    TooDeep,
    TooManyNodes,
    TooManyStringBytes,
}

/// Does not disclose input keys, values, config paths, or parser errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreviewError {
    pub stage: Stage,
    pub reason: Rejection,
}

impl fmt::Display for PreviewError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "Native Merge preview rejected {:?}: {:?}",
            self.stage, self.reason
        )
    }
}

impl std::error::Error for PreviewError {}

/// Review-only output; intentionally not Debug, Serialize or a runtime type.
#[must_use]
pub struct NativePreview(Mapping);

impl NativePreview {
    /// Borrow for offline comparison or appropriate display; never log this view.
    pub fn as_mapping(&self) -> &Mapping {
        &self.0
    }
}

/// Preview a single Merge overlay, retaining both input mappings unchanged.
pub fn preview_merge(source: &Mapping, overlay: &Mapping) -> Result<NativePreview, PreviewError> {
    build_preview(source, [(Stage::Overlay, overlay)].into_iter())
}

/// Preview optional global Merge then profile Merge, with both scripts absent.
pub fn preview_global_then_profile(
    source: &Mapping,
    global: Option<&Mapping>,
    profile: Option<&Mapping>,
) -> Result<NativePreview, PreviewError> {
    let optional = [
        global.map(|map| (Stage::Global, map)),
        profile.map(|map| (Stage::Profile, map)),
    ];
    build_preview(source, optional.into_iter().flatten())
}

fn build_preview<'a>(
    source: &Mapping,
    layers: impl Iterator<Item = (Stage, &'a Mapping)> + Clone,
) -> Result<NativePreview, PreviewError> {
    // All inputs share a budget. Complete validation before cloning or
    // normalizing anything, including case variants that will be eclipsed.
    let mut budget = Budget {
        stage: Stage::Source,
        nodes: MAX_INPUT_NODES,
        string_bytes: MAX_INPUT_STRING_BYTES,
    };
    budget.mapping(source, 0)?;
    for (stage, layer) in layers.clone() {
        budget.stage = stage;
        budget.mapping(layer, 0)?;
    }

    let mut preview = source.clone();
    for (_, layer) in layers {
        for (key, upcoming) in normalized(layer) {
            let strategy = match key.as_str() {
                "dns" => Strategy::DirectChildren,
                "hosts" => Strategy::Replace,
                _ => Strategy::Recursive,
            };
            install(&mut preview, Value::String(key), upcoming, strategy);
        }
    }
    Ok(NativePreview(preview))
}

struct Budget {
    stage: Stage,
    nodes: usize,
    string_bytes: usize,
}

impl Budget {
    fn error(&self, reason: Rejection) -> PreviewError {
        PreviewError {
            stage: self.stage,
            reason,
        }
    }

    fn node(&mut self, depth: usize) -> Result<(), PreviewError> {
        if depth > MAX_DEPTH {
            return Err(self.error(Rejection::TooDeep));
        }
        self.nodes = self
            .nodes
            .checked_sub(1)
            .ok_or_else(|| self.error(Rejection::TooManyNodes))?;
        Ok(())
    }

    fn string(&mut self, text: &str) -> Result<(), PreviewError> {
        self.string_bytes = self
            .string_bytes
            .checked_sub(text.len())
            .ok_or_else(|| self.error(Rejection::TooManyStringBytes))?;
        Ok(())
    }

    fn mapping(&mut self, map: &Mapping, depth: usize) -> Result<(), PreviewError> {
        self.node(depth)?;
        for (key, value) in map {
            self.node(depth + 1)?;
            match key {
                Value::String(key) if key == "<<" => return Err(self.error(Rejection::MergeKey)),
                Value::String(key) => self.string(key)?,
                Value::Tagged(_) => return Err(self.error(Rejection::TaggedValue)),
                _ => return Err(self.error(Rejection::NonStringKey)),
            }
            self.value(value, depth + 1)?;
        }
        Ok(())
    }

    fn value(&mut self, value: &Value, depth: usize) -> Result<(), PreviewError> {
        if let Value::Mapping(map) = value {
            return self.mapping(map, depth);
        }
        self.node(depth)?;
        match value {
            Value::String(text) => self.string(text)?,
            Value::Tagged(_) => return Err(self.error(Rejection::TaggedValue)),
            Value::Number(number) if number.is_f64() => {
                if !number.as_f64().is_some_and(f64::is_finite) {
                    return Err(self.error(Rejection::NonFiniteNumber));
                }
            }
            Value::Sequence(items) => {
                for item in items {
                    self.value(item, depth + 1)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn normalized(layer: &Mapping) -> Vec<(String, &Value)> {
    // The vector, not the hash table, determines traversal. Last case variant
    // wins, but its original slot is retained. No losing values are cloned.
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut ordered: Vec<(String, &Value)> = Vec::new();
    for (key, incoming) in layer {
        // Only reached after the validation pass accepted all map keys.
        let Value::String(key) = key else { continue };
        let key = key.to_ascii_lowercase();
        if let Some(&position) = positions.get(&key) {
            ordered[position].1 = incoming;
        } else {
            positions.insert(key.clone(), ordered.len());
            ordered.push((key, incoming));
        }
    }
    ordered
}

#[derive(Clone, Copy)]
enum Strategy {
    Recursive,
    DirectChildren,
    Replace,
}

fn install(target: &mut Mapping, key: Value, upcoming: &Value, strategy: Strategy) {
    let Some(current) = target.get_mut(&key) else {
        target.insert(key, upcoming.clone());
        return;
    };
    match (strategy, current, upcoming) {
        (Strategy::Recursive, Value::Mapping(existing), Value::Mapping(coming)) => {
            for (key, value) in coming {
                install(existing, key.clone(), value, Strategy::Recursive);
            }
        }
        (Strategy::DirectChildren, Value::Mapping(existing), Value::Mapping(coming)) => {
            existing.extend(
                coming
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        }
        (_, existing, value) => *existing = value.clone(),
    }
}
