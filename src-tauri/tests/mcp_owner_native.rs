// Wry requires the macOS main thread. Exercise the owner and visible-window
// authorization commands with a unique bundle identifier and no shared listener.
#![allow(dead_code, unused_imports)]

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    let mut context = tauri::test::mock_context(tauri::test::noop_assets());
    let identifier = format!("test.serylane.mcp.{}", uuid::Uuid::new_v4());
    context.config_mut().identifier = identifier.clone();
    let app = tauri::Builder::default()
        .manage(mcp_owner::Owner::default())
        .manage(user_rules::ConfigurationMutationGuard::default())
        .build(context)
        .unwrap();
    let root = app.path().app_data_dir().unwrap();
    assert_eq!(root.file_name().unwrap(), identifier.as_str());
    assert!(!root.exists());
    app.manage(storage::StorageOwner::acquire(&root).unwrap());
    let store = AppStorage::from_app(app.handle()).unwrap();
    let owner = app.state::<mcp_owner::Owner>();
    owner.load_ledger(&store);
    owner.listener_ready();
    let profile = store
        .create_profile(
            "fixture".into(),
            models::ProfileSource::RemoteSubscription {
                url: "https://example.invalid/private-fixture".into(),
                user_agent: "clash.meta".into(),
            },
        )
        .unwrap();
    store
        .create_profile(
            "outside-grant".into(),
            models::ProfileSource::RemoteSubscription {
                url: "https://example.invalid/other".into(),
                user_agent: "fixture".into(),
            },
        )
        .unwrap();
    let w = tauri::WebviewWindowBuilder::new(
        &app,
        "main",
        tauri::WebviewUrl::External("about:blank".parse().unwrap()),
    )
    .title("Serylane isolated MCP test")
    .focused(false)
    .inner_size(180., 80.)
    .build()
    .unwrap();
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let task = tauri::async_runtime::spawn(check_pair(handle.clone(), w, profile.id));
        handle.exit(
            if matches!(
                tokio::time::timeout(Duration::from_secs(30), task).await,
                Ok(Ok(()))
            ) {
                0
            } else {
                1
            },
        );
    });
    let code = app.run_return(|_, _| {});
    std::fs::remove_dir_all(root).unwrap();
    assert_eq!(code, 0);
}

#[cfg(target_os = "macos")]
async fn check_pair(app: tauri::AppHandle, window: tauri::WebviewWindow, profile: uuid::Uuid) {
    use serde_json::json;
    let session = uuid::Uuid::new_v4();
    let invoke = |name: &'static str, args: Value| {
        let app = app.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(165)).await;
            assert!(mcp_contract::validate(name, &args).is_some());
            let reply = mcp_owner::handle(
                &app,
                session,
                mcp_contract::Call {
                    name: name.into(),
                    arguments: args,
                },
            )
            .await;
            assert!(reply.valid_for(name), "Invalid output for {name}");
            assert!(!reply.payload.to_string().contains("private-fixture"));
            reply.payload
        }
    };
    let list = "serylane_list_subscriptions";
    let edit = "serylane_subscription_edit";
    let status = "serylane_operation_status";
    mcp_owner::mcp_ui_enable(window.clone(), app.clone(), true).unwrap();
    let pair = invoke(list, json!({})).await;
    assert_eq!(pair["pairingId"], json!(session));
    let grant =
        serde_json::from_value(json!({"tools":[list,edit,status],"profiles":[profile]})).unwrap();
    mcp_owner::mcp_ui_pair(window.clone(), app.clone(), session, true, Some(grant)).unwrap();
    let read = invoke(list, json!({})).await;
    assert_eq!(read["result"]["items"].as_array().unwrap().len(), 1);
    let item = &read["result"]["items"][0];
    assert_eq!(item["id"], json!(profile));
    let id = uuid::Uuid::new_v4();
    let mut args = json!({"profileId":profile,"expectedRevision":item["editRevision"],"displayName":"after","requestId":id,"approvalRef":"request"});
    assert_eq!(invoke(edit, args.clone()).await["code"], "AUTH_REQUIRED");
    let ui = mcp_owner::mcp_ui_state(window.clone(), app.clone()).unwrap();
    mcp_owner::mcp_ui_approve(
        window,
        app.clone(),
        id,
        ui["pending"][0]["digest"].as_str().unwrap().into(),
        true,
    )
    .await
    .unwrap();
    args["approvalRef"] = invoke(edit, args.clone()).await["approvalRef"].clone();
    assert_eq!(invoke(edit, args).await["result"]["phase"], "accepted");
    loop {
        let receipt = invoke(status, json!({"operationId":id})).await;
        if receipt["result"]["terminal"] == true {
            assert_eq!(receipt["result"]["outcome"], "completed");
            assert_eq!(receipt["result"]["result"]["name"], "after");
            break;
        }
    }
    assert_eq!(
        invoke(list, json!({})).await["result"]["items"][0]["name"],
        "after"
    );
    println!(
        "Paired scoped read, approved subscription edit, terminal receipt and readback passed."
    );
}

#[cfg(target_os = "macos")]
include!("../src/lib.rs");
