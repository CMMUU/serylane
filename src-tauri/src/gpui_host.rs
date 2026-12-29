// Only opt-in hybrid builds know the digest of their packaged companion.
#[cfg(test)]
use crate::models::ProfileSource;
use crate::{error::AppResult, storage::AppStorage};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const DIGEST: Option<&str> = option_env!("SERYLANE_DASHBOARD_SHA256");

#[cfg(test)]
fn summary(storage: &AppStorage) -> AppResult<[usize; 6]> {
    let profiles = storage.list_profiles_in_display_order()?;
    let active = storage.state()?.active_profile_id;
    let rules = storage.user_rules()?;
    let mut totals = [
        profiles.len(),
        0,
        0,
        0,
        rules.rules.len(),
        rules.history.len(),
    ];
    for p in profiles {
        totals[1] += usize::from(matches!(p.source, ProfileSource::RemoteSubscription { .. }));
        totals[2] += usize::from(Some(p.id) == active);
        totals[3] += usize::from(storage.openai_manual_node(p.id)?.is_some());
        totals[5] += storage.list_revisions(p.id)?.len();
    }
    Ok(totals)
}

#[path = "../../src-gpui/src/live_protocol.rs"]
pub(crate) mod live_protocol;
use live_protocol::{Action, Frame, Row, State, TestTarget, LIMIT};
use std::io::{BufRead, BufReader, Read};

fn test_target(
    settings: &crate::models::AppSettings,
    mode: crate::models::RoutingMode,
    policy: bool,
) -> TestTarget {
    use crate::{manual_outbound::ProxyMode, models::RoutingMode};
    if mode == RoutingMode::Direct {
        return TestTarget::Direct;
    }
    match settings.proxy_mode {
        ProxyMode::Manual if settings.manual_outbound.is_some() => TestTarget::Unavailable,
        ProxyMode::Manual => TestTarget::Manual,
        ProxyMode::Ai if policy => TestTarget::Ai,
        ProxyMode::Ai => TestTarget::Setup,
    }
}

fn read_state(app: &tauri::AppHandle, storage: &AppStorage) -> AppResult<State> {
    let state = storage.state()?;
    let settings = storage.settings()?;
    let mut target = TestTarget::Unavailable;
    let rows = crate::profile_service::list_subscriptions(app)?
        .into_iter()
        .map(|sub| {
            let p = sub.profile;
            if state.active_profile_id == Some(p.id)
                && state.active_revision_id.is_some()
                && state.active_revision_id == p.active_revision_id
            {
                target = test_target(&settings, p.routing_mode, p.openai_policy.enabled);
            }
            let usage = sub.latest_metadata.and_then(|m| m.usage);
            let total = usage.as_ref().and_then(|u| u.total_bytes);
            let remaining = usage.and_then(|u| {
                Some(
                    u.total_bytes?
                        .saturating_sub(u.upload_bytes?.saturating_add(u.download_bytes?)),
                )
            });
            Row {
                id: p.id,
                name: p
                    .display_name
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(128)
                    .collect(),
                revision: p.active_revision_id,
                updated: p.updated_at.timestamp_micros(),
                nodes: sub.summary.map(|s| s.node_count),
                remaining,
                total,
                fetched: sub.latest_fetched_at.map(|v| {
                    v.with_timezone(&chrono::Local)
                        .format("%m-%d %H:%M")
                        .to_string()
                }),
                ai: p.openai_policy.enabled,
            }
        })
        .collect();
    Ok(State {
        rows,
        active: state.active_profile_id,
        revision: state.active_revision_id,
        mode: settings.proxy_mode_revision,
        test_target: target,
    })
}

fn frame(app: &tauri::AppHandle, state: State, notice: &str) -> Frame {
    let mut testing = false;
    let test = crate::node_test::status(app)
        .filter(|s| {
            s.valid
                && Some(s.scope.profile_id) == state.active
                && Some(s.scope.revision_id) == state.revision
                && s.scope.mode_revision == state.mode
        })
        .map(|s| {
            use crate::node_test::{Kind, Phase};
            testing = matches!(s.phase, Phase::Running | Phase::Cancelling);
            let kind = if s.scope.kind == Kind::Ai {
                "AI 健康检查"
            } else {
                "节点测速"
            };
            let stage = match s.phase {
                Phase::Running => "进行中",
                Phase::Cancelling => "取消中",
                Phase::Completed => "完成",
                Phase::Cancelled => "已取消",
                Phase::Failed => "失败",
            };
            let valid = s.nodes.iter().filter_map(|n| n.delay_ms);
            let count = valid.clone().count();
            let best = valid
                .min()
                .map(|v| format!("最低 {v} ms"))
                .unwrap_or_else(|| "暂无延迟数据".into());
            format!(
                "{kind} · {stage} · 有效 {}/{} · {best}",
                count,
                s.nodes.len()
            )
        });
    Frame {
        state,
        notice: notice.into(),
        test,
        testing,
    }
}

pub(crate) fn movement(
    state: &State,
    id: uuid::Uuid,
    anchor: uuid::Uuid,
) -> Option<serylane_profile_order::MoveRequest> {
    use serylane_profile_order::{Group, MoveRequest, Placement};
    let ids = state.rows.iter().map(|r| r.id).collect::<Vec<_>>();
    let from = ids.iter().position(|v| *v == id)?;
    let to = ids.iter().position(|v| *v == anchor)?;
    (from != to).then_some(MoveRequest {
        move_id: id,
        anchor_id: anchor,
        group: Group::Remote,
        placement: if from < to {
            Placement::After
        } else {
            Placement::Before
        },
        expected_visible_ids: ids,
    })
}

async fn execute(app: tauri::AppHandle, state: &State, op: Action) -> Option<&'static str> {
    match op {
        Action::Read => Some("已读取最新状态"),
        Action::Move { id, anchor } => {
            super::reorder_profile(app, movement(state, id, anchor)?)
                .await
                .ok()?;
            Some("已保存订阅顺序")
        }
        Action::Activate(id) => {
            let revision = state.rows.iter().find(|r| r.id == id)?.revision?;
            super::activate_profile(app, id, Some(revision))
                .await
                .ok()?;
            Some("已选用订阅")
        }
        Action::Refresh(id) => {
            state.rows.iter().find(|r| r.id == id)?;
            let result = super::refresh_profile(app, id, None, None).await.ok()?;
            Some(if result.updated {
                "订阅已更新"
            } else {
                "订阅内容无变化"
            })
        }
        Action::Test { ai } => {
            let (id, rev, mode) = (state.active?, state.revision?, state.mode);
            if ai {
                super::start_ai_health_check(app, id, rev, mode)
                    .await
                    .ok()?;
            } else {
                super::start_node_test(app, id, rev, mode).await.ok()?;
            }
            Some("已提交检测")
        }
    }
}

fn serve(
    app: &tauri::AppHandle,
    storage: &AppStorage,
    child: &mut std::process::Child,
) -> Option<()> {
    let mut out = child.stdin.take()?;
    let mut input = BufReader::new(child.stdout.take()?);
    let mut state = read_state(app, storage).ok()?;
    let mut notice = "";
    loop {
        let reply = serde_json::to_string(&frame(app, state.clone(), notice)).ok()?;
        if reply.len() >= LIMIT as usize {
            return None;
        }
        writeln!(out, "{reply}").ok()?;
        let mut line = String::new();
        input.by_ref().take(512).read_line(&mut line).ok()?;
        if !line.ends_with('\n') || !crate::lifecycle::PROCESS_LIFECYCLE.admitting() {
            return None;
        }
        let op = serde_json::from_str::<Action>(&line).ok()?;
        let latest = read_state(app, storage).ok()?;
        notice = if latest != state && !matches!(op, Action::Read) {
            "配置已变化，请核对后重试"
        } else {
            tauri::async_runtime::block_on(execute(app.clone(), &latest, op)).unwrap_or(match op {
                Action::Test { .. } => {
                    "检测未完成，请在「完整管理」核对代理核心和当前模式。检测不会自动启动代理。"
                }
                _ => "操作未完成，请在完整管理界面检查配置和运行状态",
            })
        };
        // The preflight snapshot already is the answer for Read, including progress polls.
        // Writes still require an independent committed readback before notifying the UI.
        if matches!(op, Action::Read) {
            state = latest;
        } else {
            state = read_state(app, storage).ok()?;
            use tauri::Emitter;
            let _ = app.emit("gpui-profile-changed", ());
        }
    }
}

fn companion() -> Option<Command> {
    let digest = DIGEST?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let path = std::env::current_exe().ok()?.with_file_name(format!(
        "serylane-dashboard-{digest}{}",
        std::env::consts::EXE_SUFFIX
    ));
    if !path.symlink_metadata().ok()?.is_file()
        || format!("{:x}", Sha256::digest(std::fs::read(&path).ok()?)) != digest
    {
        return None;
    }
    let mut command = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command.stderr(Stdio::null());
    Some(command)
}

pub fn probe() -> bool {
    if std::env::args_os().nth(1).as_deref() != Some("--serylane-dashboard-probe".as_ref()) {
        return false;
    }
    let ok = companion()
        .and_then(|mut cmd| cmd.arg("--serylane-update-probe").output().ok())
        .is_some_and(|r| {
            r.status.success()
                && r.stdout
                    == format!(
                        "gpui-0.1.3 {} {}\n",
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    )
                    .as_bytes()
        });
    if !ok {
        std::process::exit(1);
    }
    println!("serylane-{} gpui-0.1.3", env!("CARGO_PKG_VERSION"));
    true
}

pub fn open(app: tauri::AppHandle, storage: AppStorage) -> bool {
    if DIGEST.is_none() {
        return false;
    }
    std::thread::Builder::new()
        .spawn(move || {
            let _ = (|| -> Option<()> {
                let mut cmd = companion()?;
                let admission = crate::lifecycle::PROCESS_LIFECYCLE.admission().ok()?;
                let mut child = cmd
                    .arg("--serylane-dashboard")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()
                    .ok()?;
                drop(admission);
                let _ = serve(&app, &storage, &mut child);
                let _ = child.wait();
                Some(())
            })();
            if !crate::lifecycle::PROCESS_LIFECYCLE.admitting() {
                return;
            }
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                super::reveal_main_window(&handle);
            });
        })
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_offer_the_matching_test_in_the_dashboard() {
        use crate::{
            manual_outbound::ProxyMode,
            models::{AppSettings, RoutingMode},
        };
        let mut settings = AppSettings::default();
        for ai in [false, true] {
            settings.proxy_mode = if ai { ProxyMode::Ai } else { ProxyMode::Manual };
            for policy in [false, true] {
                assert_eq!(
                    test_target(&settings, RoutingMode::Direct, policy),
                    TestTarget::Direct
                );
                let expected = if !ai {
                    TestTarget::Manual
                } else if policy {
                    TestTarget::Ai
                } else {
                    TestTarget::Setup
                };
                assert_eq!(test_target(&settings, RoutingMode::Rule, policy), expected);
                assert_eq!(
                    test_target(&settings, RoutingMode::Global, policy),
                    expected
                );
            }
        }
    }

    use crate::{
        manual_outbound::ManualOutbound,
        user_rules::{UserRule, UserRulesDocument, UserRulesRevision},
    };

    #[test]
    fn reopen_storage() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("com.cmmuu.mihomodesktop");
        {
            let store = AppStorage::from_root(root.clone()).unwrap();
            let profile = store
                .create_profile(
                    "test".into(),
                    ProfileSource::RemoteSubscription {
                        url: "https://example.invalid/test".into(),
                        user_agent: String::new(),
                    },
                )
                .unwrap();
            for mode in ["global", "rule"] {
                let config = format!("mode: {mode}\nproxies:\n  - {{name: node, type: socks5, server: 127.0.0.1, port: 65530}}\nproxy-groups:\n  - {{name: QA, type: select, proxies: [node, DIRECT]}}\nrules:\n  - MATCH,QA\n");
                let config = config.as_str();
                let r = store
                    .save_revision(
                        profile.id,
                        config,
                        config,
                        None,
                        Default::default(),
                        Default::default(),
                    )
                    .unwrap();
                store.activate_revision(profile.id, r.id).unwrap();
            }
            store
                .save_openai_manual_node(profile.id, Some("node"))
                .unwrap();
            let mut settings = store.settings().unwrap();
            settings.theme = "dark".into();
            settings.language_selection_pending = false;
            settings.auto_check_updates = false;
            settings.restore_last_session = false;
            settings.show_global_traffic = false;
            settings.manual_outbound = Some(ManualOutbound {
                profile_id: profile.id,
                node_name: "node".into(),
                identity: "test".into(),
            });
            store.save_settings(&settings).unwrap();
            let mut rules = UserRulesDocument::default();
            rules.revision = 2;
            rules.rules.push(UserRule {
                id: "sample".into(),
                enabled: true,
                rule: "DOMAIN,example.invalid,DIRECT".into(),
                note: String::new(),
            });
            rules.history.push(UserRulesRevision {
                id: "1".into(),
                created_at: chrono::Utc::now(),
                rules: rules.rules.clone(),
            });
            store.save_user_rules(&rules).unwrap();
        }
        if let Some(script) = std::env::var_os("SERYLANE_ISOLATED_INSTALL_TEST") {
            assert!(
                Command::new(if cfg!(windows) { "python" } else { "python3" })
                    .arg(script)
                    .arg(temp.path())
                    .status()
                    .unwrap()
                    .success()
            );
        }
        assert!(Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "gpui_host::tests::check_reopened", "--ignored"])
            .env("SERYLANE_TEST_ROOT", root)
            .status()
            .unwrap()
            .success());
    }

    #[test]
    #[ignore = "spawned by reopen_storage"]
    fn check_reopened() {
        let store =
            AppStorage::from_root(std::env::var_os("SERYLANE_TEST_ROOT").unwrap().into()).unwrap();
        assert_eq!(summary(&store).unwrap(), [1, 1, 1, 1, 1, 3]);
        let id = store.state().unwrap().active_profile_id.unwrap();
        let profile = store.load_profile(id).unwrap();
        assert!(
            matches!(profile.source,ProfileSource::RemoteSubscription{url,..} if url=="https://example.invalid/test")
        );
        assert!(store.openai_manual_node(id).unwrap().as_deref() == Some("node"));
        let settings = store.settings().unwrap();
        assert!(
            settings.theme == "dark"
                && settings
                    .manual_outbound
                    .is_some_and(|m| m.profile_id == id && m.node_name == "node")
        );
        assert!(store
            .active_effective_config()
            .unwrap()
            .starts_with("mode: rule"));
        assert!(store.user_rules().unwrap().history[0].rules[0].enabled);
    }
}
