// SPDX-License-Identifier: GPL-3.0-only
#![cfg(feature = "fixture-display")]

use serylane_config_preview::{Disposition, MAX_DIAGNOSTICS, MAX_VISIBLE_ROWS};
use super::{
    page, review_fixture, FixtureCase, PanelStatus, STATUS_BANNER,
};

#[test]
fn ready_embedded_fixture_reaches_page_with_exact_fixed_columns() {
    let report = review_fixture(FixtureCase::Ready);
    let view = page(&report);
    assert_eq!(view.status(), PanelStatus::DisplayOnly);
    let rows: Vec<_> = view
        .rows()
        .iter()
        .map(|r| (r.label(), r.change(), r.before(), r.after()))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "preview.dns.nameserver",
                "preview.change.replaced",
                "preview.shape.sequence",
                "preview.shape.sequence"
            ),
            (
                "preview.hosts",
                "preview.change.replaced",
                "preview.shape.mapping",
                "preview.shape.null"
            ),
            (
                "preview.rules",
                "preview.change.added",
                "preview.shape.missing",
                "preview.shape.sequence"
            ),
            (
                "preview.proxy_groups",
                "preview.change.replaced",
                "preview.shape.sequence",
                "preview.shape.mapping"
            ),
        ]
    );
    assert_eq!(view.dns_mode(), Some("preview.dns.mode.no_guarded_source"));
    assert_eq!(view.claims().unwrap().dns_children, 1);
    assert!(!view.claims().unwrap().hosts);
    assert_eq!(view.hidden_root().added, 1);
    assert_eq!(view.hidden_dns().total(), 0);
    assert_eq!(view.omitted_named_rows(), 0);
    assert_eq!(
        view.diagnostics(),
        ["preview.problem.unlisted_names_hidden"]
    );
}

#[test]
fn guard_pending_has_no_rows_shared_metadata_or_approval_action() {
    let view = page(&review_fixture(FixtureCase::Pending));
    assert_eq!(view.status(), PanelStatus::Pending);
    assert_eq!(
        view.diagnostics(),
        ["preview.problem.source_review_pending"]
    );
    assert!(view.rows().is_empty());
    assert_eq!(view.dns_mode(), None);
    assert_eq!(view.claims(), None);
    assert_eq!(view.hidden_root().total(), 0);
}

#[test]
fn selected_malformed_text_and_invalid_typed_data_are_distinct_redacted_views() {
    let malformed = page(&review_fixture(FixtureCase::InvalidYaml));
    let invalid = page(&review_fixture(FixtureCase::InvalidTyped));
    for rejected in [&malformed, &invalid] {
        assert_eq!(rejected.status(), PanelStatus::Rejected);
        assert!(rejected.rows().is_empty());
        assert_eq!(rejected.claims(), None);
        assert_eq!(rejected.hidden_root().total(), 0);
    }
    assert_eq!(
        malformed.diagnostics(),
        ["preview.problem.fixture_original_decode"]
    );
    assert_eq!(
        invalid.diagnostics(),
        ["preview.problem.typed_final_review"]
    );
}

#[test]
fn empty_valid_fixture_has_a_view_without_claiming_an_approval() {
    let view = page(&review_fixture(FixtureCase::NoChanges));
    assert_eq!(view.status(), PanelStatus::DisplayOnly);
    assert!(view.rows().is_empty());
    assert!(view.diagnostics().is_empty());
    assert_eq!(view.omitted_named_rows(), 0);
    assert_eq!(view.hidden_root().total(), 0);
    assert_eq!(view.claims().unwrap().dns_children, 0);
}

#[test]
fn no_active_state_banner_present_for_every_case_including_early_decode_error() {
    for case in [
        FixtureCase::Ready,
        FixtureCase::Pending,
        FixtureCase::InvalidTyped,
        FixtureCase::InvalidYaml,
        FixtureCase::NoChanges,
    ] {
        let view = page(&review_fixture(case));
        assert_eq!(view.disposition(), Disposition::NoActiveStateChange);
        assert_eq!(view.banner(), STATUS_BANNER);
        assert_eq!(
            view.banner(),
            "Preview only: no active settings were changed."
        );
        assert!(view.rows().len() <= MAX_VISIBLE_ROWS);
        assert!(view.diagnostics().len() <= MAX_DIAGNOSTICS);
    }
}

#[test]
fn component_output_excludes_input_names_values_markers_and_parser_details() {
    for case in [
        FixtureCase::Ready,
        FixtureCase::Pending,
        FixtureCase::InvalidTyped,
        FixtureCase::InvalidYaml,
        FixtureCase::NoChanges,
    ] {
        let view = page(&review_fixture(case));
        let rendered = format!("{view:?}");
        for denied in [
            "embedded-config-preview-fixture",
            "hidden-original",
            "hidden-companion",
            "hidden-old-host",
            "old.fixture.test",
            "pending.fixture.test",
            "192.0.2.1",
            "hidden-unclosed",
            "0.125",
            "private-label",
            "private-root-label",
            "looks-approved",
            "hidden-global-rule",
            "hidden-profile-rule",
            "hidden-bad-group",
            "hidden-bad-shape",
            "column",
            "unexpected end",
        ] {
            assert!(
                !rendered.contains(denied),
                "{case:?} leaked non-display text: {denied}"
            );
        }
    }
}

#[test]
fn component_view_data_is_independent_of_previous_fixture_runs() {
    let ready = page(&review_fixture(FixtureCase::Ready));
    let _ = page(&review_fixture(FixtureCase::InvalidYaml));
    let _ = page(&review_fixture(FixtureCase::Pending));
    assert_eq!(page(&review_fixture(FixtureCase::Ready)), ready);
}

#[test]
fn formats_existing_rules_and_groups_cells_without_changing_the_other_row_shapes() {
    let view = page(&review_fixture(FixtureCase::Ready));
    let format = |name| {
        let row = view.rows().iter().find(|row| row.label() == name).unwrap();
        (row.before_text(), row.after_text())
    };
    assert_eq!(format("preview.rules"), ("未声明".into(), "1 项".into()));
    assert_eq!(format("preview.proxy_groups"), ("合法空（0 项）".into(), "格式错误（需为列表）".into()));
    assert_eq!(format("preview.hosts"), ("preview.shape.mapping".into(), "preview.shape.null".into()));
    for case in [FixtureCase::Pending, FixtureCase::InvalidTyped, FixtureCase::InvalidYaml, FixtureCase::NoChanges] {
        let result = page(&review_fixture(case));
        assert!(result.rows().is_empty());
        assert_eq!(result.disposition(), Disposition::NoActiveStateChange);
    }
}
