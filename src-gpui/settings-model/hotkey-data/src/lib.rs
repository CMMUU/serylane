// SPDX-License-Identifier: GPL-3.0-only
//! Static shortcut data and conflict preview. No registration or event capture.
#![forbid(unsafe_code)]
use std::fmt;

pub const MAX_CHORD_BYTES: usize = 64;
pub const MAX_ROW_BYTES: usize = 128;
pub const MAX_ROWS: usize = 64;

const SHIFT: u8 = 1;
const CONTROL: u8 = 2;
const ALT: u8 = 4;
const SUPER: u8 = 8;
const PRIMARY: u8 = 16;
const MODIFIER_NAMES: [(u8, &str); 5] = [
    (SHIFT, "Shift"),
    (CONTROL, "Control"),
    (ALT, "Alt"),
    (SUPER, "Super"),
    (PRIMARY, "CmdOrCtrl"),
];

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Target {
    MacOs,
    Windows,
    Linux,
}

impl Target {
    pub const ALL: [Self; 3] = [Self::MacOs, Self::Windows, Self::Linux];

    fn primary(self) -> u8 {
        if self == Self::MacOs {
            SUPER
        } else {
            CONTROL
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Action {
    OpenOrCloseDashboard,
    ClashModeRule,
    ClashModeGlobal,
    ClashModeDirect,
    ToggleSystemProxy,
    ToggleTunMode,
    EntryLightweightMode,
    ReactivateProfiles,
}

impl Action {
    pub const ALL: [Self; 8] = [
        Self::OpenOrCloseDashboard,
        Self::ClashModeRule,
        Self::ClashModeGlobal,
        Self::ClashModeDirect,
        Self::ToggleSystemProxy,
        Self::ToggleTunMode,
        Self::EntryLightweightMode,
        Self::ReactivateProfiles,
    ];
    pub fn from_editor_id(raw: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.editor_id() == raw)
    }
    pub const fn editor_id(self) -> &'static str {
        match self {
            Self::OpenOrCloseDashboard => "open_or_close_dashboard",
            Self::ClashModeRule => "clash_mode_rule",
            Self::ClashModeGlobal => "clash_mode_global",
            Self::ClashModeDirect => "clash_mode_direct",
            Self::ToggleSystemProxy => "toggle_system_proxy",
            Self::ToggleTunMode => "toggle_tun_mode",
            Self::EntryLightweightMode => "entry_lightweight_mode",
            Self::ReactivateProfiles => "reactivate_profiles",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Key(&'static str);

impl Key {
    pub const fn name(self) -> &'static str {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChordError {
    Malformed,
    ModifierRequired,
    DuplicateModifier,
    UnsupportedKey,
}

impl fmt::Display for ChordError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "Shortcut rejected: {self:?}")
    }
}

impl std::error::Error for ChordError {}

/// Canonical parsed data that retains the target-independent CmdOrCtrl token.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PortableChord {
    modifiers: u8,
    key: Key,
}

impl PortableChord {
    pub const fn key(self) -> Key {
        self.key
    }

    /// Data string that preserves a portable primary modifier. Never writes it.
    pub fn canonical(self) -> String {
        render(self.modifiers, self.key)
    }

    pub fn resolve(self, target: Target) -> Result<ResolvedChord, ChordError> {
        let mut modifiers = self.modifiers & !PRIMARY;
        if self.modifiers & PRIMARY != 0 {
            let platform_modifier = target.primary();
            if modifiers & platform_modifier != 0 {
                return Err(ChordError::DuplicateModifier);
            }
            modifiers |= platform_modifier;
        }
        Ok(ResolvedChord {
            target,
            modifiers,
            key: self.key,
        })
    }
}

/// Physical chord identity for conflict comparison within one specified target.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ResolvedChord {
    target: Target,
    modifiers: u8,
    key: Key,
}

impl ResolvedChord {
    pub const fn target(self) -> Target {
        self.target
    }
    pub const fn key(self) -> Key {
        self.key
    }

    /// Target-specific display only. Do not persist it in place of CmdOrCtrl.
    pub fn display(self) -> String {
        render(self.modifiers, self.key)
    }

    fn is_app_owned(self) -> bool {
        self.target == Target::MacOs
            && self.modifiers == SUPER
            && matches!(self.key.name(), "KeyQ" | "KeyW")
    }
}

fn render(modifiers: u8, key: Key) -> String {
    let mut rendered = String::new();
    for (flag, name) in MODIFIER_NAMES {
        if modifiers & flag != 0 {
            rendered.push_str(name);
            rendered.push('+');
        }
    }
    rendered.push_str(key.name());
    rendered
}

fn printable_ascii(raw: &str, max: usize) -> bool {
    !raw.is_empty() && raw.len() <= max && raw.bytes().all(|byte| matches!(byte, b' '..=b'~'))
}

/// Parse modifier(s) followed by exactly one physical key. Literal comma is
/// supported here only; the upstream row grammar requires the named Comma.
pub fn parse_chord(raw: &str) -> Result<PortableChord, ChordError> {
    if !printable_ascii(raw, MAX_CHORD_BYTES) {
        return Err(ChordError::Malformed);
    }
    let raw = raw.to_ascii_uppercase();
    let Some((modifier_part, terminal)) = raw.rsplit_once('+') else {
        return Err(if key_name(raw.trim_matches(' ')).is_some() {
            ChordError::ModifierRequired
        } else {
            ChordError::Malformed
        });
    };
    let terminal = terminal.trim_matches(' ');
    if terminal.is_empty() || modifier(terminal).is_some() {
        return Err(ChordError::Malformed);
    }
    let mut flags = 0;
    for spelling in modifier_part
        .split('+')
        .map(|value| value.trim_matches(' '))
    {
        let flag = modifier(spelling).ok_or(ChordError::Malformed)?;
        if flags & flag != 0 {
            return Err(ChordError::DuplicateModifier);
        }
        flags |= flag;
    }
    let key = key_name(terminal).ok_or(ChordError::UnsupportedKey)?;
    Ok(PortableChord {
        modifiers: flags,
        key: Key(key),
    })
}

fn modifier(spelling: &str) -> Option<u8> {
    match spelling {
        "SHIFT" => Some(SHIFT),
        "CONTROL" | "CTRL" => Some(CONTROL),
        "ALT" | "OPTION" => Some(ALT),
        "SUPER" | "CMD" | "COMMAND" => Some(SUPER),
        "CMDORCTRL" | "CMDORCONTROL" | "COMMANDORCTRL" | "COMMANDORCONTROL" => Some(PRIMARY),
        _ => None,
    }
}

const LETTERS: [&str; 26] = [
    "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK", "KeyL",
    "KeyM", "KeyN", "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX",
    "KeyY", "KeyZ",
];
const DIGITS: [&str; 10] = [
    "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8",
    "Digit9",
];
const NUMS: [&str; 10] = [
    "Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7",
    "Numpad8", "Numpad9",
];
const FUNCTION_KEYS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

const NAMED_KEYS: &[(&str, &[&str])] = &[
    ("ArrowUp", &["UP"]),
    ("ArrowDown", &["DOWN"]),
    ("ArrowLeft", &["LEFT"]),
    ("ArrowRight", &["RIGHT"]),
    ("Escape", &["ESC"]),
    ("Pause", &["PAUSEBREAK"]),
    ("Backspace", &[]),
    ("CapsLock", &[]),
    ("Enter", &[]),
    ("Space", &[]),
    ("Tab", &[]),
    ("Delete", &[]),
    ("End", &[]),
    ("Home", &[]),
    ("Insert", &[]),
    ("PageDown", &[]),
    ("PageUp", &[]),
    ("PrintScreen", &[]),
    ("ScrollLock", &[]),
    ("NumLock", &[]),
    ("Backquote", &["`"]),
    ("Backslash", &["\\"]),
    ("BracketLeft", &["["]),
    ("BracketRight", &["]"]),
    ("Comma", &[","]),
    ("Equal", &["="]),
    ("Minus", &["-"]),
    ("Period", &["."]),
    ("Quote", &["'"]),
    ("Semicolon", &[";"]),
    ("Slash", &["/"]),
    ("NumpadAdd", &["NUMADD", "NUMPADPLUS", "NUMPLUS"]),
    ("NumpadDecimal", &["NUMDECIMAL"]),
    ("NumpadDivide", &["NUMDIVIDE"]),
    ("NumpadEnter", &["NUMENTER"]),
    ("NumpadEqual", &["NUMEQUAL"]),
    ("NumpadMultiply", &["NUMMULTIPLY"]),
    ("NumpadSubtract", &["NUMSUBTRACT"]),
    ("AudioVolumeDown", &["VOLUMEDOWN"]),
    ("AudioVolumeUp", &["VOLUMEUP"]),
    ("AudioVolumeMute", &["VOLUMEMUTE"]),
    ("MediaPlay", &[]),
    ("MediaPause", &[]),
    ("MediaPlayPause", &[]),
    ("MediaStop", &[]),
    ("MediaTrackNext", &[]),
    ("MediaTrackPrevious", &["MEDIATRACKPREV"]),
];

fn single(raw: &str) -> Option<u8> {
    match raw.as_bytes() {
        [byte] => Some(*byte),
        _ => None,
    }
}
fn digit(raw: &str) -> Option<usize> {
    single(raw)
        .filter(u8::is_ascii_digit)
        .map(|byte| usize::from(byte - b'0'))
}
fn key_name(raw: &str) -> Option<&'static str> {
    let letter = raw.strip_prefix("KEY").unwrap_or(raw);
    if let Some(byte) = single(letter).filter(u8::is_ascii_uppercase) {
        return Some(LETTERS[usize::from(byte - b'A')]);
    }
    if let Some(index) = digit(raw.strip_prefix("DIGIT").unwrap_or(raw)) {
        return Some(DIGITS[index]);
    }
    if let Some(index) = raw
        .strip_prefix("NUMPAD")
        .or_else(|| raw.strip_prefix("NUM"))
        .and_then(digit)
    {
        return Some(NUMS[index]);
    }
    if raw.starts_with('F') {
        return FUNCTION_KEYS
            .iter()
            .copied()
            .find(|canonical| *canonical == raw);
    }
    NAMED_KEYS.iter().find_map(|&(canonical, aliases)| {
        (canonical.eq_ignore_ascii_case(raw) || aliases.contains(&raw)).then_some(canonical)
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Issue {
    TooManyRows,
    MalformedRow,
    UnknownAction,
    InvalidChord(ChordError),
    DuplicateAction,
    AppOwnedChord,
    Conflict,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub row: Option<usize>,
    pub prior_row: Option<usize>,
    pub reason: Issue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DraftBinding<'a> {
    pub action: Action,
    pub chord: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Binding {
    action: Action,
    portable: PortableChord,
    resolved: ResolvedChord,
}

impl Binding {
    pub const fn action(self) -> Action {
        self.action
    }
    pub const fn portable(self) -> PortableChord {
        self.portable
    }
    pub const fn resolved(self) -> ResolvedChord {
        self.resolved
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[must_use]
pub struct StaticPreview {
    target: Target,
    bindings: Vec<Binding>,
}

impl StaticPreview {
    pub const fn target(&self) -> Target {
        self.target
    }
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }
}

/// Inspect the pinned editor's single-comma action/chord representation.
pub fn preview_rows(target: Target, rows: &[&str]) -> Result<StaticPreview, Vec<Diagnostic>> {
    preview(target, rows.len(), rows.iter().map(|row| split_row(row)))
}

/// Inspect already-typed editor actions, without the legacy row delimiter.
pub fn preview_assignments(
    target: Target,
    input: &[DraftBinding<'_>],
) -> Result<StaticPreview, Vec<Diagnostic>> {
    preview(target, input.len(), input.iter().copied().map(Ok))
}

fn split_row(row: &str) -> Result<DraftBinding<'_>, Issue> {
    if !printable_ascii(row, MAX_ROW_BYTES) {
        return Err(Issue::MalformedRow);
    }
    let (action, chord) = row.split_once(',').ok_or(Issue::MalformedRow)?;
    if chord.contains(',') {
        return Err(Issue::MalformedRow);
    }
    let action = Action::from_editor_id(action.trim_matches(' ')).ok_or(Issue::UnknownAction)?;
    Ok(DraftBinding {
        action,
        chord: chord.trim_matches(' '),
    })
}

fn preview<'a>(
    target: Target,
    len: usize,
    input: impl Iterator<Item = Result<DraftBinding<'a>, Issue>>,
) -> Result<StaticPreview, Vec<Diagnostic>> {
    if len > MAX_ROWS {
        return Err(vec![Diagnostic {
            row: None,
            prior_row: None,
            reason: Issue::TooManyRows,
        }]);
    }
    let mut accepted: Vec<(usize, Binding)> = Vec::new();
    let mut issues = Vec::new();
    for (row, candidate) in input.enumerate() {
        match validate(target, candidate, &accepted) {
            Ok(binding) => accepted.push((row, binding)),
            Err((reason, prior_row)) => issues.push(Diagnostic {
                row: Some(row),
                prior_row,
                reason,
            }),
        }
    }
    if issues.is_empty() {
        Ok(StaticPreview {
            target,
            bindings: accepted.into_iter().map(|(_, binding)| binding).collect(),
        })
    } else {
        Err(issues)
    }
}

fn validate(
    target: Target,
    candidate: Result<DraftBinding<'_>, Issue>,
    prior: &[(usize, Binding)],
) -> Result<Binding, (Issue, Option<usize>)> {
    let candidate = candidate.map_err(|reason| (reason, None))?;
    let portable = parse_chord(candidate.chord).map_err(|why| (Issue::InvalidChord(why), None))?;
    let resolved = portable
        .resolve(target)
        .map_err(|why| (Issue::InvalidChord(why), None))?;
    if let Some((row, _)) = prior
        .iter()
        .find(|(_, bound)| bound.action == candidate.action)
    {
        return Err((Issue::DuplicateAction, Some(*row)));
    }
    if resolved.is_app_owned() {
        return Err((Issue::AppOwnedChord, None));
    }
    if let Some((row, _)) = prior.iter().find(|(_, bound)| bound.resolved == resolved) {
        return Err((Issue::Conflict, Some(*row)));
    }
    Ok(Binding {
        action: candidate.action,
        portable,
        resolved,
    })
}
