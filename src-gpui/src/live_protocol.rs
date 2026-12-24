//! Private stdio frames. Do not send profile sources, credentials or raw errors.
use serde::{Deserialize, Serialize};
use serylane_profile_order::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Row {
    pub id: Uuid,
    pub name: String,
    pub revision: Option<Uuid>,
    pub updated: i64,
    pub nodes: Option<usize>,
    pub remaining: Option<u64>,
    pub fetched: Option<String>,
    pub ai: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct State {
    pub rows: Vec<Row>,
    pub active: Option<Uuid>,
    pub revision: Option<Uuid>,
    pub mode: Uuid,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Frame {
    pub state: State,
    pub notice: String,
    pub test: Option<String>,
    pub testing: bool,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Action {
    Read,
    Activate(Uuid),
    Refresh(Uuid),
    Move { id: Uuid, anchor: Uuid },
    Test { ai: bool },
}
pub const LIMIT: u64 = 4 * 1024 * 1024;
