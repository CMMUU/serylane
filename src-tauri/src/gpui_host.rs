// Only opt-in hybrid builds know the digest of their packaged companion.
use crate::{error::AppResult, models::ProfileSource, storage::AppStorage};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const DIGEST: Option<&str> = option_env!("SERYLANE_DASHBOARD_SHA256");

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
                        "gpui-0.1.2 {} {}\n",
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    )
                    .as_bytes()
        });
    if !ok {
        std::process::exit(1);
    }
    println!("serylane-{} gpui-0.1.2", env!("CARGO_PKG_VERSION"));
    true
}

pub fn open(app: tauri::AppHandle, storage: AppStorage) -> bool {
    if DIGEST.is_none() {
        return false;
    }
    std::thread::Builder::new()
        .spawn(move || {
            let _ = (|| -> Option<()> {
                let values = summary(&storage).ok()?;
                let mut cmd = companion()?;
                let admission = crate::lifecycle::PROCESS_LIFECYCLE.admission().ok()?;
                let mut child = cmd
                    .arg("--serylane-dashboard")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .spawn()
                    .ok()?;
                drop(admission);
                let data = values.map(|n| n.to_string()).join(" ");
                let mut pipe = child.stdin.take()?;
                let _ = writeln!(pipe, "{data}");
                let _ = child.wait();
                drop(pipe);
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
