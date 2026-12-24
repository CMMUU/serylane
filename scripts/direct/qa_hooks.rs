// Copied into the temporary runner source tree only.
#[tauri::command]
async fn qa_pass(app: AppHandle) -> u32 {
    std::fs::write(std::env::var_os("QA_STARTED").unwrap(), b"ipc").unwrap();
    let frame = std::path::PathBuf::from(std::env::var_os("QA_FRAME").unwrap());
    if !std::path::PathBuf::from(std::env::var_os("QA_CONTINUE").unwrap()).exists()
        || !frame.is_file()
        || !app
            .get_webview_window("main")
            .unwrap()
            .is_visible()
            .unwrap()
    {
        return 0;
    }
    std::env::var("QA_PASS").unwrap().parse().unwrap()
}

#[tauri::command]
fn qa_finish(app: AppHandle, mut stage: u32) {
    if stage == 0 {
        let store = AppStorage::from_app(&app).unwrap();
        let id = store.state().unwrap().active_profile_id.unwrap();
        let settings = store.settings().unwrap();
        let legacy = std::env::var("QA_PASS").unwrap().parse::<u32>().unwrap() <= 2;
        let selection_ok = if legacy {
            settings
                .manual_outbound
                .is_some_and(|m| m.profile_id == id && m.node_name == "node")
        } else {
            settings.manual_outbound.is_none()
        };
        if !app
            .get_webview_window("main")
            .unwrap()
            .is_visible()
            .unwrap()
            || settings.theme != "light"
            || !selection_ok
            || store.openai_manual_node(id).unwrap().as_deref() != Some("node")
            || !store
                .load_revision_effective(id, store.state().unwrap().active_revision_id.unwrap())
                .unwrap()
                .contains("MATCH,QA")
        {
            stage = 6;
        }
    }
    std::fs::write(std::env::var_os("QA_RESULT").unwrap(), stage.to_string()).unwrap();
    app.exit(stage as i32);
}

// Private runner only. Keep the legacy seed and signed-package seed untouched.
fn qa_second_subscription(storage: &AppStorage) {
    use std::io::{Read, Write};
    if std::env::var("QA_PASS").as_deref() != Ok("3") {
        return;
    }
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    let profile = storage
        .create_profile(
            "loopback".into(),
            crate::models::ProfileSource::RemoteSubscription {
                url: format!("http://{addr}/test"),
                user_agent: "clash.meta".into(),
            },
        )
        .unwrap();
    let current = storage.state().unwrap();
    let source = storage
        .load_revision_source(
            current.active_profile_id.unwrap(),
            current.active_revision_id.unwrap(),
        )
        .unwrap();
    let revision = storage
        .save_revision(
            profile.id,
            &source,
            &source,
            None,
            Default::default(),
            Default::default(),
        )
        .unwrap();
    storage
        .update_profile_revision(profile.id, revision.id)
        .unwrap();
    std::thread::spawn(move || {
        for socket in server.incoming() {
            let mut socket = socket.unwrap();
            let _ = socket.read(&mut [0u8; 4096]);
            let body="mode: rule\nproxies:\n  - {name: second, type: socks5, server: 127.0.0.1, port: 65529}\nproxy-groups:\n  - {name: QA, type: select, proxies: [second, DIRECT]}\nrules:\n  - MATCH,QA\n";
            let _=write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/yaml\r\nSubscription-Userinfo: upload=0; download=2048; total=4096\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
        }
    });
}
