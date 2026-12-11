use serylane_profile_order::{
    CatalogRow, Group, MoveRequest, OrderError, Placement, ProfileOrderStore, Uuid, ORDER_FILE,
};
use std::fs;

fn id(value: u128) -> Uuid {
    Uuid::from_u128(value)
}

fn row(value: u128, group: Group, seconds: i64) -> CatalogRow {
    CatalogRow { id: id(value), group, created: (seconds, 0) }
}

fn req(source: u128, anchor: u128, placement: Placement, expected: &[u128]) -> MoveRequest {
    MoveRequest {
        move_id: id(source),
        anchor_id: id(anchor),
        placement,
        group: Group::Remote,
        expected_visible_ids: expected.iter().copied().map(id).collect(),
    }
}

fn catalog() -> Vec<CatalogRow> {
    vec![
        row(1, Group::Remote, 3),
        row(2, Group::Local, 0),
        row(3, Group::Remote, 2),
        row(4, Group::Remote, 1),
    ]
}

#[test]
fn legacy_snapshot_keeps_caller_order_without_creating_any_files() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProfileOrderStore::open(dir.path()).unwrap();
    let snapshot = store.snapshot(&catalog()).unwrap();
    assert!(!snapshot.manual);
    assert_eq!(snapshot.ordered_ids, [1, 2, 3, 4].map(id));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn moving_remote_members_preserves_local_slots_and_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProfileOrderStore::open(dir.path()).unwrap();
    {
        let receipt = store.try_lock().unwrap().reorder(
            &catalog(), &req(4, 1, Placement::Before, &[1, 3, 4]),
        ).unwrap();
        assert!(receipt.changed);
        assert!(receipt.durability.is_some());
        assert_eq!(receipt.ordered_ids, [4, 2, 1, 3].map(id));
    }
    drop(store);
    let reopened = ProfileOrderStore::open(dir.path()).unwrap();
    let refreshed_catalog = vec![catalog()[3], catalog()[2], catalog()[1], catalog()[0]];
    let snapshot = reopened.snapshot(&refreshed_catalog).unwrap();
    assert!(snapshot.manual);
    assert_eq!(snapshot.ordered_ids, [4, 2, 1, 3].map(id));
    let bytes = fs::read(dir.path().join(ORDER_FILE)).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let canonical = [4, 2, 1, 3].map(|n| id(n).to_string());
    assert_eq!(value, serde_json::json!({"schemaVersion": 1, "ids": canonical}));
}

#[test]
fn removed_ids_disappear_and_new_rows_append_by_ascending_creation_and_id() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProfileOrderStore::open(dir.path()).unwrap();
    store.try_lock().unwrap().reorder(
        &catalog(), &req(4, 1, Placement::Before, &[1,3,4]),
    ).unwrap();
    let c = vec![
        row(9, Group::Local, 9), row(8, Group::Remote, 7), row(3, Group::Remote, 2),
        row(4, Group::Remote, 1), row(5, Group::Remote, 7), row(6, Group::Local, 3),
    ];
    assert_eq!(store.snapshot(&c).unwrap().ordered_ids, [4, 3, 6, 5, 8, 9].map(id));
}

#[test]
fn stale_requests_and_cross_group_anchors_do_not_write() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProfileOrderStore::open(dir.path()).unwrap();
    let mut guard = store.try_lock().unwrap();
    assert!(matches!(guard.reorder(&catalog(), &req(4, 1, Placement::Before, &[1,3])),
        Err(OrderError::Stale)));
    assert!(matches!(guard.reorder(&catalog(), &req(4, 2, Placement::Before, &[1,3,4])),
        Err(OrderError::InvalidRequest)));
    assert!(matches!(guard.reorder(&catalog(), &req(4, 1, Placement::Before, &[1,1,4])),
        Err(OrderError::InvalidRequest)));
    assert!(!dir.path().join(ORDER_FILE).exists());
}

#[test]
fn same_row_and_adjacent_no_ops_do_not_create_manual_order() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProfileOrderStore::open(dir.path()).unwrap();
    for request in [
        req(1, 1, Placement::After, &[1,3,4]),
        req(1, 3, Placement::Before, &[1,3,4]),
        req(3, 1, Placement::After, &[1,3,4]),
    ] {
        let receipt = store.try_lock().unwrap().reorder(&catalog(), &request).unwrap();
        assert!(!receipt.changed);
        assert!(receipt.durability.is_none());
        assert_eq!(receipt.ordered_ids, [1,2,3,4].map(id));
    }
    assert!(!dir.path().join(ORDER_FILE).exists());
}

#[test]
fn contention_returns_busy_and_released_lock_is_reusable() {
    let dir = tempfile::tempdir().unwrap();
    let first = ProfileOrderStore::open(dir.path()).unwrap();
    let second = ProfileOrderStore::open(dir.path()).unwrap();
    let guard = first.try_lock().unwrap();
    assert!(matches!(second.try_lock(), Err(OrderError::Busy)));
    drop(guard);
    assert!(second.try_lock().is_ok());
}

#[test]
fn malformed_oversized_and_future_documents_are_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(ORDER_FILE);
    let store = ProfileOrderStore::open(dir.path()).unwrap();
    let id = Uuid::from_u128(0xa);
    let invalid = vec![
        b"not-json".to_vec(),
        br#"{"schemaVersion":2,"ids":[]}"#.to_vec(),
        br#"{"schemaVersion":1,"schemaVersion":1,"ids":[]}"#.to_vec(),
        br#"{"schemaVersion":1,"ids":[],"extra":null}"#.to_vec(),
        format!(r#"{{"schemaVersion":1,"ids":["{id}","{id}"]}}"#).into_bytes(),
        format!(r#"{{"schemaVersion":1,"ids":["{}"]}}"#, id.to_string().to_uppercase()).into_bytes(),
        format!(r#"{{"schemaVersion":1,"ids":["{}"]}}"#, Uuid::nil()).into_bytes(),
        vec![b' '; 512 * 1024 + 1],
    ];
    for original in invalid {
        fs::write(&path, &original).unwrap();
        assert!(matches!(store.snapshot(&catalog()), Err(OrderError::InvalidDocument)));
        assert!(matches!(store.try_lock().unwrap().reorder(
            &catalog(), &req(4, 1, Placement::Before, &[1,3,4])),
            Err(OrderError::InvalidDocument)));
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

#[test]
fn a_new_order_invalidates_a_stale_ui_snapshot_even_if_ids_still_exist() {
    let dir = tempfile::tempdir().unwrap();
    let store = ProfileOrderStore::open(dir.path()).unwrap();
    let mut guard = store.try_lock().unwrap();
    guard.reorder(&catalog(), &req(4, 1, Placement::Before, &[1,3,4])).unwrap();
    assert!(matches!(
        guard.reorder(&catalog(), &req(1, 4, Placement::After, &[1,3,4])),
        Err(OrderError::Stale)
    ));
}

#[cfg(unix)]
#[test]
fn refuses_a_symlink_in_place_of_the_order_document() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("unrelated.json");
    fs::write(&target, br#"{"schemaVersion":1,"ids":[]}"#).unwrap();
    symlink(&target, dir.path().join(ORDER_FILE)).unwrap();
    let store = ProfileOrderStore::open(dir.path()).unwrap();
    assert!(matches!(store.snapshot(&catalog()), Err(OrderError::InvalidDocument)));
}

#[test]
#[ignore = "invoked by cross_process_contention_and_release"]
fn child_lock_probe() {
    let path = std::env::var_os("SERYLANE_PROFILE_ORDER_TEST_ROOT").unwrap();
    let expected = std::env::var("SERYLANE_PROFILE_ORDER_EXPECT_BUSY").unwrap();
    let store = ProfileOrderStore::open(path).unwrap();
    if expected == "yes" {
        assert!(matches!(store.try_lock(), Err(OrderError::Busy)));
    } else {
        assert!(store.try_lock().is_ok());
    }
}

#[test]
fn cross_process_contention_and_release() {
    let dir = tempfile::tempdir().unwrap();
    let own_executable = std::env::current_exe().unwrap();
    let store = ProfileOrderStore::open(dir.path()).unwrap();
    let probe = |expected| {
        let output = std::process::Command::new(&own_executable)
            .args(["--exact", "child_lock_probe", "--ignored"])
            .env("SERYLANE_PROFILE_ORDER_TEST_ROOT", dir.path())
            .env("SERYLANE_PROFILE_ORDER_EXPECT_BUSY", expected)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{stderr}");
    };
    let guard = store.try_lock().unwrap();
    probe("yes");
    drop(guard);
    probe("no");
}
