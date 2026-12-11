// SPDX-License-Identifier: GPL-3.0-only
//! Closed, immutable review of embedded rule-list examples. Not a rule editor or runtime parser.
#![forbid(unsafe_code)]

use super::{Preview, shows_rules_fixture, theme};
use gpui::{Context, IntoElement, Role, div, prelude::*, px, rgb};
use serde_yaml::{Mapping, Value};

const MAX_BYTES: usize = 4 * 1024;
const MAX_ROWS: usize = 12;
const MAX_LINE_BYTES: usize = 160;

const STANDARD: &str = r"rules:
  - 'DOMAIN,api.fixture.test,fixture-policy-a'
  - 'DOMAIN-SUFFIX,fixture.test,fixture-policy-b'
  - 'DOMAIN,worker.fixture.test,fixture-policy-c'
  - 'DOMAIN,api.fixture.test,fixture-policy-d'
  - 'DOMAIN-REGEX,^v[0-9]{1,2}\.fixture\.test$,fixture-policy-e'
  - 'DOMAIN-SUFFIX,api.fixture.test,fixture-policy-f'
  - 'MATCH,fixture-policy-fallback'
";
const EMPTY: &str = "rules: []";
const INVALID: &str =
    "rules:\n  - 'DOMAIN,api.fixture.test,fixture-policy-a'\n  - 'DOMAIN,invalid-fixture-row'";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Sample {
    #[default]
    Standard,
    Empty,
    Invalid,
}

impl Sample {
    fn document(self) -> &'static str {
        match self {
            Self::Standard => STANDARD,
            Self::Empty => EMPTY,
            Self::Invalid => INVALID,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Domain,
    Suffix,
    Regex,
    Match,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Domain => "DOMAIN",
            Self::Suffix => "DOMAIN-SUFFIX",
            Self::Regex => "DOMAIN-REGEX",
            Self::Match => "MATCH",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Payload {
    Api,
    ExampleSuffix,
    Worker,
    NumberedRegex,
}

impl Payload {
    // Construct display labels from finite synthetic values, not from parser input.
    fn label(self) -> &'static str {
        match self {
            Self::Api => "api.fixture.test",
            Self::ExampleSuffix => "fixture.test",
            Self::Worker => "worker.fixture.test",
            Self::NumberedRegex => "编号域名表达式样例",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Rule {
    ordinal: usize,
    kind: Kind,
    payload: Option<Payload>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Rejection {
    Limits,
    Yaml,
    Shape,
    Row(usize),
}

// Match only the finite example forms: ordinary type,payload,target; comma-bearing regex
// with final target; MATCH,target. Never interpret payloads, targets or rule priority.
fn row(ordinal: usize, text: &str) -> Option<Rule> {
    if text.len() > MAX_LINE_BYTES || text.chars().any(char::is_control) {
        return None;
    }
    let fields: Vec<_> = text.split(',').map(str::trim).collect();
    let (kind, payload) = match fields.as_slice() {
        ["DOMAIN", token, target] if !target.is_empty() => {
            let token = match *token {
                "api.fixture.test" => Payload::Api,
                "worker.fixture.test" => Payload::Worker,
                _ => return None,
            };
            (Kind::Domain, Some(token))
        }
        ["DOMAIN-SUFFIX", token, target] if !target.is_empty() => {
            let token = match *token {
                "fixture.test" => Payload::ExampleSuffix,
                "api.fixture.test" => Payload::Api,
                _ => return None,
            };
            (Kind::Suffix, Some(token))
        }
        ["DOMAIN-REGEX", left, right, target]
            if !target.is_empty() && *left == "^v[0-9]{1" && *right == r"2}\.fixture\.test$" =>
        {
            (Kind::Regex, Some(Payload::NumberedRegex))
        }
        ["MATCH", target] if !target.is_empty() => (Kind::Match, None),
        _ => return None,
    };
    Some(Rule {
        ordinal,
        kind,
        payload,
    })
}

fn decode(text: &str) -> Result<Vec<Rule>, Rejection> {
    if text.len() > MAX_BYTES {
        return Err(Rejection::Limits);
    }
    let document: Mapping = serde_yaml::from_str(text).map_err(|_| Rejection::Yaml)?;
    let Some(Value::Sequence(entries)) = document.get("rules") else {
        return Err(Rejection::Shape);
    };
    if document.len() != 1 {
        return Err(Rejection::Shape);
    }
    if entries.len() > MAX_ROWS {
        return Err(Rejection::Limits);
    }
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let ordinal = index + 1;
            entry
                .as_str()
                .and_then(|raw| row(ordinal, raw))
                .ok_or(Rejection::Row(ordinal))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Choice {
    Sample(Sample),
    Type(Option<Kind>),
    Content(Option<Payload>),
}

const SAMPLES: [(Choice, &str); 3] = [
    (Choice::Sample(Sample::Standard), "有规则样例"),
    (Choice::Sample(Sample::Empty), "空规则样例"),
    (Choice::Sample(Sample::Invalid), "无效规则样例"),
];
const TYPES: [(Choice, &str); 5] = [
    (Choice::Type(None), "全部类型"),
    (Choice::Type(Some(Kind::Domain)), "DOMAIN"),
    (Choice::Type(Some(Kind::Suffix)), "DOMAIN-SUFFIX"),
    (Choice::Type(Some(Kind::Regex)), "DOMAIN-REGEX"),
    (Choice::Type(Some(Kind::Match)), "MATCH"),
];
const CONTENTS: [(Choice, &str); 3] = [
    (Choice::Content(None), "全部内容"),
    (Choice::Content(Some(Payload::Api)), "api.fixture.test"),
    (
        Choice::Content(Some(Payload::NumberedRegex)),
        "编号域名表达式样例",
    ),
];
pub(super) const FOCUS_COUNT: usize = SAMPLES.len() + TYPES.len() + CONTENTS.len();

pub(super) struct RulesPreview {
    sample: Sample,
    kind: Option<Kind>,
    payload: Option<Payload>,
    decoded: Result<Vec<Rule>, Rejection>,
}

impl Default for RulesPreview {
    fn default() -> Self {
        let sample = Sample::default();
        Self {
            sample,
            kind: None,
            payload: None,
            decoded: decode(sample.document()),
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
enum ResultView {
    Rules { total: usize, visible: Vec<Rule> },
    Empty,
    NoMatches { total: usize },
    Rejected(Rejection),
}

impl ResultView {
    fn status(&self) -> String {
        match self {
            Self::Rules { total, visible } => {
                format!("显示 {} / {total} 条，保留原顺序。", visible.len())
            }
            Self::Empty => "这个样例没有规则。".to_owned(),
            Self::NoMatches { total } => format!("没有符合条件的规则（样例共 {total} 条）。"),
            Self::Rejected(Rejection::Limits) => "样例超过预览上限，未显示规则。".to_owned(),
            Self::Rejected(Rejection::Yaml) => "规则样例的 YAML 格式无效，未显示规则。".to_owned(),
            Self::Rejected(Rejection::Shape) => "规则样例不是规则列表，未显示规则。".to_owned(),
            Self::Rejected(Rejection::Row(index)) => {
                format!("样例第 {index} 条规则无效，未显示任何规则。")
            }
        }
    }
}

impl RulesPreview {
    fn selected(&self, choice: Choice) -> bool {
        match choice {
            Choice::Sample(sample) => self.sample == sample,
            Choice::Type(kind) => self.kind == kind,
            Choice::Content(payload) => self.payload == payload,
        }
    }

    fn edit(&mut self, choice: Choice) -> bool {
        if self.selected(choice) {
            return false;
        }
        match choice {
            Choice::Sample(sample) => {
                self.sample = sample;
                self.kind = None;
                self.payload = None;
                self.decoded = decode(sample.document());
            }
            Choice::Type(kind) => self.kind = kind,
            Choice::Content(payload) => self.payload = payload,
        }
        true
    }

    fn presentation(&self) -> ResultView {
        let rules = match &self.decoded {
            Ok(rules) if rules.is_empty() => return ResultView::Empty,
            Ok(rules) => rules,
            Err(reason) => return ResultView::Rejected(*reason),
        };
        let visible: Vec<_> = rules
            .iter()
            .copied()
            .filter(|item| {
                self.kind.is_none_or(|kind| item.kind == kind)
                    && self
                        .payload
                        .is_none_or(|payload| item.payload == Some(payload))
            })
            .collect();
        if visible.is_empty() {
            ResultView::NoMatches { total: rules.len() }
        } else {
            ResultView::Rules {
                total: rules.len(),
                visible,
            }
        }
    }
}

fn choice_button(
    index: usize,
    group: &str,
    label: &str,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(("rule-preview-filter", index))
        .role(Role::Button)
        .aria_label(format!("{group}：{label}"))
        .aria_toggled(if selected {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
}

fn status_region(status: String) -> gpui::Stateful<gpui::Div> {
    div()
        .id("rule-preview-status")
        .role(Role::Status)
        .aria_label(status.clone())
        .child(status)
}

pub(super) fn render(
    view: &Preview,
    p: &theme::Palette,
    cx: &mut Context<Preview>,
) -> impl IntoElement {
    let mut panel = div()
        .id("fixture-rules")
        .role(Role::Group)
        .aria_label("静态规则样例")
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(px(12.))
        .bg(rgb(p.panel))
        .child(div().text_lg().child("静态规则样例"))
        .child(
            div()
                .text_sm()
                .text_color(rgb(p.muted))
                .child("仅查看内置样例。按完整类型与样例内容筛选，不读取或修改生效规则。"),
        );
    let mut offset = 0;
    for (id, label, choices) in [
        ("rules-samples", "样例来源", SAMPLES.as_slice()),
        ("rules-kinds", "精确类型", TYPES.as_slice()),
        ("rules-payloads", "精确内容", CONTENTS.as_slice()),
    ] {
        let group = div()
            .id(id)
            .role(Role::Group)
            .aria_label(label)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(label)
            .children(choices.iter().enumerate().map(|(index, &(choice, name))| {
                let index = offset + index;
                let selected = view.rules.selected(choice);
                choice_button(index, label, name, selected)
                    .track_focus(&view.rules_focus[index])
                    .px_2()
                    .py_1()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(p.line))
                    .bg(rgb(if selected { p.accent } else { p.soft }))
                    .text_color(rgb(if selected { p.panel } else { p.text }))
                    .focus_visible(|style| {
                        style.border_color(rgb(if selected { p.panel } else { p.accent }))
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |preview, _, window, cx| {
                        if shows_rules_fixture(preview.selected) {
                            preview.rules_focus[index].focus(window, cx);
                            if preview.rules.edit(choice) {
                                cx.notify();
                            }
                        }
                    }))
                    .child(name)
            }));
        offset += choices.len();
        panel = panel.child(group);
    }
    let result = view.rules.presentation();
    let status = result.status();
    let panel = panel.child(status_region(status).text_sm().text_color(rgb(p.muted)));
    if let ResultView::Rules { visible, .. } = result {
        return panel.children(visible.into_iter().map(|rule| {
            let content = rule.payload.map_or("无匹配内容", Payload::label);
            let caption = format!("第 {} 条 · {} · {content}", rule.ordinal, rule.kind.name());
            div()
                .id(("rule-preview-row", rule.ordinal))
                .p_2()
                .rounded(px(6.))
                .bg(rgb(p.soft))
                .child(caption)
        }));
    }
    panel
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(view: ResultView) -> Vec<(usize, Kind, Option<Payload>)> {
        let ResultView::Rules { visible, .. } = view else {
            panic!("expected parsed display rows");
        };
        visible
            .into_iter()
            .map(|line| (line.ordinal, line.kind, line.payload))
            .collect()
    }

    #[test]
    fn fixture_parses_regex_with_comma_and_payloadless_match_without_reordering() {
        let actual = rows(RulesPreview::default().presentation());
        assert_eq!(
            actual.iter().map(|item| item.0).collect::<Vec<_>>(),
            (1..=7).collect::<Vec<_>>()
        );
        assert_eq!(actual[4], (5, Kind::Regex, Some(Payload::NumberedRegex)));
        assert_eq!(actual[6], (7, Kind::Match, None));
    }

    #[test]
    fn exact_fixture_filters_combine_and_preserve_original_ordinals_and_duplicates() {
        let mut preview = RulesPreview::default();
        assert!(preview.edit(CONTENTS[1].0));
        assert_eq!(
            rows(preview.presentation()),
            [
                (1, Kind::Domain, Some(Payload::Api)),
                (4, Kind::Domain, Some(Payload::Api)),
                (6, Kind::Suffix, Some(Payload::Api)),
            ]
        );
        assert!(preview.edit(TYPES[1].0));
        assert!(!preview.edit(TYPES[1].0));
        assert_eq!(
            rows(preview.presentation()),
            [
                (1, Kind::Domain, Some(Payload::Api)),
                (4, Kind::Domain, Some(Payload::Api))
            ]
        );
        assert!(preview.edit(TYPES[2].0));
        assert_eq!(
            rows(preview.presentation()),
            [(6, Kind::Suffix, Some(Payload::Api))]
        );
        assert!(preview.edit(CONTENTS[0].0));
        assert_eq!(
            rows(preview.presentation()),
            [
                (2, Kind::Suffix, Some(Payload::ExampleSuffix)),
                (6, Kind::Suffix, Some(Payload::Api))
            ]
        );
    }

    #[test]
    fn no_result_empty_and_rejection_are_distinct_and_sample_changes_reset_filters() {
        let mut preview = RulesPreview::default();
        assert!(preview.edit(TYPES[4].0));
        assert!(preview.edit(CONTENTS[1].0));
        let none = preview.presentation();
        assert_eq!(none, ResultView::NoMatches { total: 7 });
        assert_eq!(none.status(), "没有符合条件的规则（样例共 7 条）。");
        assert!(preview.edit(SAMPLES[1].0));
        assert!(preview.selected(TYPES[0].0) && preview.selected(CONTENTS[0].0));
        let empty = preview.presentation();
        assert_eq!(empty, ResultView::Empty);
        assert_eq!(empty.status(), "这个样例没有规则。");
        assert!(preview.edit(SAMPLES[2].0));
        let invalid = preview.presentation();
        assert_eq!(invalid, ResultView::Rejected(Rejection::Row(2)));
        assert_eq!(invalid.status(), "样例第 2 条规则无效，未显示任何规则。");
        assert!(preview.edit(SAMPLES[0].0));
        assert_eq!(rows(preview.presentation()).len(), 7);
    }

    #[test]
    fn unrecognized_rules_and_private_data_are_rejected_without_raw_errors_or_partial_rows() {
        const SENTINEL: &str = "do-not-show-fixture";
        let text = format!(
            "rules:\n  - 'DOMAIN,api.fixture.test,{SENTINEL}-target'\n  - 'DOMAIN,{SENTINEL},DIRECT'\n"
        );
        let mut preview = RulesPreview {
            decoded: decode(&text),
            ..RulesPreview::default()
        };
        assert_eq!(
            preview.presentation(),
            ResultView::Rejected(Rejection::Row(2))
        );
        assert!(!preview.presentation().status().contains(SENTINEL));
        assert!(preview.edit(CONTENTS[1].0));
        assert_eq!(
            preview.presentation(),
            ResultView::Rejected(Rejection::Row(2))
        );
        let allowed = format!("rules: ['DOMAIN,api.fixture.test,{SENTINEL}-target']");
        assert!(!format!("{:?}", decode(&allowed)).contains(SENTINEL));
        assert_eq!(decode("rules: [unterminated"), Err(Rejection::Yaml));
        assert_eq!(decode("rules: null"), Err(Rejection::Shape));
        assert_eq!(
            decode("rules: []\nprivate: sentinel"),
            Err(Rejection::Shape)
        );
        assert_eq!(decode("rules: [[1, 2]]"), Err(Rejection::Row(1)));
        assert_eq!(decode("rules: ['MATCH,']"), Err(Rejection::Row(1)));
        assert_eq!(decode("rules: ['MATCH,ok,extra']"), Err(Rejection::Row(1)));
        assert_eq!(
            decode("rules: ['RULE-SET,hidden,DIRECT']"),
            Err(Rejection::Row(1))
        );
    }

    #[test]
    fn actual_filter_and_status_elements_expose_button_state_and_accessibility_labels() {
        use gpui::Element;
        let mut ids = Vec::new();
        let groups = [
            ("样例来源", SAMPLES.as_slice()),
            ("精确类型", TYPES.as_slice()),
            ("精确内容", CONTENTS.as_slice()),
        ];
        for (group, choices) in groups {
            for (_, label) in choices {
                for selected in [false, true] {
                    let button =
                        choice_button(ids.len(), group, label, selected).on_click(|_, _, _| {});
                    assert_eq!(button.a11y_role(), Some(Role::Button));
                    let mut node = Default::default();
                    button.write_a11y_info(&mut node);
                    assert_eq!(node.label(), Some(format!("{group}：{label}").as_str()));
                    assert_eq!(
                        node.toggled(),
                        Some(if selected {
                            gpui::Toggled::True
                        } else {
                            gpui::Toggled::False
                        })
                    );
                    assert!(node.supports_action(gpui::AccessibleAction::Click));
                    if selected {
                        let id = Element::id(&button).unwrap();
                        assert!(!ids.contains(&id));
                        ids.push(id);
                    }
                }
            }
        }
        assert_eq!(ids.len(), FOCUS_COUNT);
        let text = ResultView::Rejected(Rejection::Row(2)).status();
        let status = status_region(text.clone());
        assert_eq!(status.a11y_role(), Some(Role::Status));
        let mut node = Default::default();
        status.write_a11y_info(&mut node);
        assert_eq!(node.label(), Some(text.as_str()));
        assert!(!node.supports_action(gpui::AccessibleAction::Click));
        for key in ["enter", "space"] {
            assert_eq!(
                crate::navigation::key_action(key, false, false, false),
                None
            );
        }
    }

    #[test]
    fn bounds_and_control_characters_fail_closed() {
        let many = "rules:\n".to_owned() + &"  - 'MATCH,fixture'\n".repeat(MAX_ROWS + 1);
        assert_eq!(decode(&many), Err(Rejection::Limits));
        assert_eq!(decode(&" ".repeat(MAX_BYTES + 1)), Err(Rejection::Limits));
        let long = format!("rules: ['MATCH,{}']", "s".repeat(MAX_LINE_BYTES));
        assert_eq!(decode(&long), Err(Rejection::Row(1)));
        assert_eq!(
            decode("rules: [\"MATCH,\\u0007redacted\"]"),
            Err(Rejection::Row(1))
        );
    }
}
