// SPDX-License-Identifier: GPL-3.0-only
use serylane_core_metadata_preflight::{
    compare_metadata, Abi, Architecture, ArtifactMetadata, Channel, ExpectedInventory, LabelField,
    MetadataError, MetadataFields, MetadataOnlyReceipt, ObservedInventory, Os, Rejection,
    Selection, Target, APP_COMMIT, APP_TAG, MAX_DECLARED_BYTES, MAX_INVENTORY,
};

const STABLE: &str = "verge-mihomo";
const ALPHA: &str = "verge-mihomo-alpha";
const ONE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OTHER: &str = "1123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

type Row = (
    &'static str,
    Os,
    Architecture,
    Abi,
    &'static str,
    &'static str,
);
// Independent expectations of release + prebuild intersection, not computed from Target rules.
const PINNED: [Row; 7] = [
    (
        "x86_64-pc-windows-msvc",
        Os::Windows,
        Architecture::X86_64,
        Abi::Msvc,
        "mihomo-windows-amd64-v2",
        "mihomo-windows-amd64-v2",
    ),
    (
        "aarch64-pc-windows-msvc",
        Os::Windows,
        Architecture::Aarch64,
        Abi::Msvc,
        "mihomo-windows-arm64",
        "mihomo-windows-arm64",
    ),
    (
        "x86_64-apple-darwin",
        Os::MacOs,
        Architecture::X86_64,
        Abi::AppleDarwin,
        "mihomo-darwin-amd64-v2-go122",
        "mihomo-darwin-amd64-v1-go122",
    ),
    (
        "aarch64-apple-darwin",
        Os::MacOs,
        Architecture::Aarch64,
        Abi::AppleDarwin,
        "mihomo-darwin-arm64-go122",
        "mihomo-darwin-arm64-go122",
    ),
    (
        "x86_64-unknown-linux-gnu",
        Os::Linux,
        Architecture::X86_64,
        Abi::Gnu,
        "mihomo-linux-amd64-v2",
        "mihomo-linux-amd64-v2",
    ),
    (
        "aarch64-unknown-linux-gnu",
        Os::Linux,
        Architecture::Aarch64,
        Abi::Gnu,
        "mihomo-linux-arm64",
        "mihomo-linux-arm64",
    ),
    (
        "armv7-unknown-linux-gnueabihf",
        Os::Linux,
        Architecture::Armv7,
        Abi::GnuEabiHardFloat,
        "mihomo-linux-armv7",
        "mihomo-linux-armv7",
    ),
];

fn fixture(triple: &str, core: &str) -> (Selection, ArtifactMetadata) {
    let &(triple, os, _, _, stable, alpha) = PINNED.iter().find(|row| row.0 == triple).unwrap();
    let selection = Selection::parse(Some(core), triple).unwrap();
    let suffix = if os == Os::Windows { ".exe" } else { "" };
    let basename = format!("{core}-{triple}{suffix}");
    let row = ArtifactMetadata::parse(MetadataFields {
        selection,
        app_tag: "v2.5.10",
        family: if core == ALPHA { alpha } else { stable },
        build_basename: &basename,
        core_version: "fixture-0.0.1",
        declared_bytes: 4096,
        declared_sha256: ONE,
    })
    .unwrap();
    (selection, row)
}

fn fields<'a>(selection: Selection, basename: &'a str) -> MetadataFields<'a> {
    MetadataFields {
        selection,
        app_tag: "v2.5.10",
        family: selection.variant().family(),
        build_basename: basename,
        core_version: "fixture-0.0.1",
        declared_bytes: 4096,
        declared_sha256: ONE,
    }
}

fn compare(
    selection: Selection,
    expected: &[ArtifactMetadata],
    observed: &[ArtifactMetadata],
) -> Result<MetadataOnlyReceipt, Rejection> {
    compare_metadata(
        selection,
        ExpectedInventory(expected),
        ObservedInventory(observed),
    )
}

#[test]
fn all_14_explicit_app_target_and_core_pairs_match() {
    assert_eq!(APP_TAG, "v2.5.10");
    assert_eq!(APP_COMMIT, "c83f7ad529c7c9cb3d2d54a0955ef8c1b22a411b");
    let expected: Vec<_> = PINNED
        .iter()
        .flat_map(|row| {
            [STABLE, ALPHA]
                .into_iter()
                .map(|core| fixture(row.0, core).1)
        })
        .collect();
    let observed: Vec<_> = expected.iter().rev().cloned().collect();
    assert_eq!(expected.len(), 14);
    for &(triple, os, arch, abi, stable, alpha) in &PINNED {
        for (label, channel, family) in [
            (STABLE, Channel::Stable, stable),
            (ALPHA, Channel::Alpha, alpha),
        ] {
            let selection = Selection::parse(Some(label), triple).unwrap();
            assert_eq!(selection.channel, channel, "{label} {triple}");
            assert_eq!(selection.target.os(), os);
            assert_eq!(selection.target.architecture(), arch);
            assert_eq!(selection.target.abi(), abi);
            assert_eq!(selection.variant().family(), family);
            let suffix = if os == Os::Windows { ".exe" } else { "" };
            assert_eq!(
                selection.build_basename(),
                format!("{label}-{triple}{suffix}")
            );
            let ok = compare(selection, &expected, &observed).unwrap();
            assert_eq!(ok.selection(), selection);
            assert_eq!(ok.core_version(), "fixture-0.0.1");
            assert_eq!(ok.comparison(), "metadata-match-only");
        }
    }
}

#[test]
fn defaults_missing_preference_only_not_an_unknown_explicit_value() {
    let triple = "aarch64-apple-darwin";
    assert_eq!(
        Selection::parse(None, triple).unwrap().channel,
        Channel::Stable
    );
    assert_eq!(
        Selection::parse(Some(ALPHA), triple).unwrap().channel,
        Channel::Alpha
    );
    for invalid in [
        "",
        "alpha",
        "stable",
        "Verge-Mihomo",
        " verge-mihomo",
        "verge-mihomo-alpha ",
        "https://example.test/alpha",
    ] {
        assert_eq!(
            Selection::parse(Some(invalid), triple),
            Err(Rejection::InvalidPreference)
        );
    }
}

#[test]
fn prebuild_only_abis_aliases_and_wrong_case_do_not_extend_the_release() {
    for rejected in [
        "i686-pc-windows-msvc",
        "i686-unknown-linux-gnu",
        "riscv64gc-unknown-linux-gnu",
        "loongarch64-unknown-linux-gnu",
        "x86_64-unknown-linux-musl",
        "armv7-unknown-linux-gnueabi",
        "aarch64-pc-windows-gnu",
        "AARCH64-apple-darwin",
        "arm64",
        "",
    ] {
        assert_eq!(Target::parse(rejected), Err(Rejection::UnsupportedTarget));
    }
}

#[test]
fn missing_alpha_does_not_fall_back_to_stable_or_a_different_target() {
    let triple = "x86_64-unknown-linux-gnu";
    let (pick, alpha) = fixture(triple, ALPHA);
    let (_, stable) = fixture(triple, STABLE);
    let (_, other_target) = fixture("aarch64-unknown-linux-gnu", ALPHA);
    let wrong = [stable, other_target];
    assert_eq!(
        compare(pick, std::slice::from_ref(&alpha), &wrong),
        Err(Rejection::ObservedMissing)
    );
    assert_eq!(
        compare(pick, &wrong, std::slice::from_ref(&alpha)),
        Err(Rejection::ExpectedMissing)
    );
}

#[test]
fn one_linux_arm_abi_is_not_substitutable_for_another() {
    let (pick, armv7) = fixture("armv7-unknown-linux-gnueabihf", ALPHA);
    let (_, arm64) = fixture("aarch64-unknown-linux-gnu", ALPHA);
    assert_eq!(
        compare(pick, &[armv7], &[arm64]),
        Err(Rejection::ObservedMissing)
    );
}

#[test]
fn identical_but_wrong_intel_macos_alpha_variant_is_still_rejected() {
    let (pick, good) = fixture("x86_64-apple-darwin", ALPHA);
    let basename = pick.build_basename();
    let wrong = ArtifactMetadata::parse(MetadataFields {
        family: "mihomo-darwin-amd64-v2-go122",
        ..fields(pick, &basename)
    })
    .unwrap();
    let invalid = std::slice::from_ref(&wrong);
    assert_eq!(compare(pick, &[good], invalid), Err(Rejection::PinMismatch));
    assert_eq!(compare(pick, invalid, invalid), Err(Rejection::PinMismatch));
}

#[test]
fn same_wrong_release_or_basename_in_both_lists_does_not_match() {
    let (pick, _) = fixture("aarch64-pc-windows-msvc", STABLE);
    let correct = pick.build_basename();
    let no_exe = correct.strip_suffix(".exe").unwrap();
    for row in [
        MetadataFields {
            app_tag: "v2.5.11",
            ..fields(pick, &correct)
        },
        MetadataFields {
            build_basename: no_exe,
            ..fields(pick, &correct)
        },
        MetadataFields {
            family: "mihomo-windows-amd64-v2",
            ..fields(pick, &correct)
        },
    ] {
        let wrong = [ArtifactMetadata::parse(row).unwrap()];
        assert_eq!(compare(pick, &wrong, &wrong), Err(Rejection::PinMismatch));
    }
}

#[test]
fn version_count_and_digest_must_match_independently() {
    let (pick, exact) = fixture("aarch64-apple-darwin", ALPHA);
    let basename = pick.build_basename();
    for row in [
        MetadataFields {
            core_version: "fixture-0.0.2",
            ..fields(pick, &basename)
        },
        MetadataFields {
            declared_bytes: 4097,
            ..fields(pick, &basename)
        },
        MetadataFields {
            declared_sha256: OTHER,
            ..fields(pick, &basename)
        },
    ] {
        let wrong = [ArtifactMetadata::parse(row).unwrap()];
        assert_eq!(
            compare(pick, std::slice::from_ref(&exact), &wrong),
            Err(Rejection::MetadataMismatch)
        );
    }
}

#[test]
fn conflicting_or_identical_duplicate_selected_rows_fail_closed() {
    let (pick, row) = fixture("aarch64-unknown-linux-gnu", STABLE);
    let good = std::slice::from_ref(&row);
    let basename = pick.build_basename();
    let conflict = ArtifactMetadata::parse(MetadataFields {
        declared_sha256: OTHER,
        ..fields(pick, &basename)
    })
    .unwrap();
    for duplicates in [[row.clone(), row.clone()], [conflict, row.clone()]] {
        assert_eq!(
            compare(pick, good, &duplicates),
            Err(Rejection::ObservedAmbiguous)
        );
        assert_eq!(
            compare(pick, &duplicates, good),
            Err(Rejection::ExpectedAmbiguous)
        );
    }
}

#[test]
fn inventories_have_bounded_size_and_require_a_selected_pair() {
    let (pick, row) = fixture("x86_64-unknown-linux-gnu", STABLE);
    let (_, other) = fixture("aarch64-unknown-linux-gnu", STABLE);
    let good = std::slice::from_ref(&row);
    let excess = vec![other.clone(); MAX_INVENTORY + 1];
    let mut limit = vec![other; MAX_INVENTORY - 1];
    limit.push(row.clone());
    assert!(compare(pick, &limit, &limit).is_ok());
    assert_eq!(
        compare(pick, &excess, good),
        Err(Rejection::InventoryTooLarge)
    );
    assert_eq!(
        compare(pick, good, &excess),
        Err(Rejection::InventoryTooLarge)
    );
    assert_eq!(compare(pick, &[], good), Err(Rejection::ExpectedMissing));
    assert_eq!(compare(pick, good, &[]), Err(Rejection::ObservedMissing));
}

#[test]
fn label_validation_rejects_paths_urls_whitespace_and_non_ascii() {
    let (pick, _) = fixture("x86_64-unknown-linux-gnu", STABLE);
    let basename = pick.build_basename();
    let oversized = "a".repeat(97);
    for (row, field) in [
        (
            MetadataFields {
                app_tag: "../v2.5.10",
                ..fields(pick, &basename)
            },
            LabelField::AppTag,
        ),
        (
            MetadataFields {
                family: "folder/core-label",
                ..fields(pick, &basename)
            },
            LabelField::Family,
        ),
        (
            MetadataFields {
                build_basename: "C:\\core.exe",
                ..fields(pick, &basename)
            },
            LabelField::BuildBasename,
        ),
        (
            MetadataFields {
                core_version: "https://example.test/version",
                ..fields(pick, &basename)
            },
            LabelField::CoreVersion,
        ),
        (
            MetadataFields {
                core_version: "a b",
                ..fields(pick, &basename)
            },
            LabelField::CoreVersion,
        ),
        (
            MetadataFields {
                core_version: &oversized,
                ..fields(pick, &basename)
            },
            LabelField::CoreVersion,
        ),
        (
            MetadataFields {
                core_version: "1.0中",
                ..fields(pick, &basename)
            },
            LabelField::CoreVersion,
        ),
    ] {
        assert_eq!(
            ArtifactMetadata::parse(row).err(),
            Some(MetadataError::InvalidLabel(field))
        );
    }
}

#[test]
fn digest_is_exact_lowercase_fixed_hex_and_size_is_positive_bounded() {
    let (pick, _) = fixture("x86_64-unknown-linux-gnu", STABLE);
    let basename = pick.build_basename();
    let uppercase = ONE.to_uppercase();
    let extra = format!("{ONE}0");
    let bad_hex = "x".repeat(64);
    for value in [
        uppercase.as_str(),
        extra.as_str(),
        bad_hex.as_str(),
        &ONE[1..],
        "",
    ] {
        let parsed = ArtifactMetadata::parse(MetadataFields {
            declared_sha256: value,
            ..fields(pick, &basename)
        });
        assert_eq!(parsed.err(), Some(MetadataError::InvalidDigest));
    }
    for declared_bytes in [0, MAX_DECLARED_BYTES + 1, u64::MAX] {
        let row = MetadataFields {
            declared_bytes,
            ..fields(pick, &basename)
        };
        assert_eq!(
            ArtifactMetadata::parse(row).err(),
            Some(MetadataError::InvalidByteCount)
        );
    }
    for declared_bytes in [1, MAX_DECLARED_BYTES] {
        let row = MetadataFields {
            declared_bytes,
            ..fields(pick, &basename)
        };
        assert!(ArtifactMetadata::parse(row).is_ok());
    }
}

#[test]
fn success_exposes_labels_only_not_binary_trust_or_raw_digest() {
    let (pick, row) = fixture("x86_64-apple-darwin", STABLE);
    let inputs = [row];
    let receipt = compare(pick, &inputs, &inputs).unwrap();
    assert_eq!(receipt.comparison(), "metadata-match-only");
    assert!(!format!("{receipt:?}").contains(ONE));
    assert!(!format!("{receipt:?}").contains("4096"));
}
