use crate::error::{AppError, AppResult};
use crate::mihomo_api::{MihomoApiClient, ProxyWriteState};
use crate::models::{OpenAiPolicy, RoutingMode};
use crate::openai_stability::{StabilityManager, GROUP};
use crate::runtime::MihomoRuntime;
use crate::storage::AppStorage;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

const GROUP_READ_BUDGET: Duration = Duration::from_millis(1500);
pub(crate) type RunningIdentity = (u32, DateTime<Utc>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoOutlet {
    Confirmed,
    Manual,
    Saved,
    Waiting,
    Unverified,
}

pub(crate) fn valid_manual_pin(group: &Value, policy: &OpenAiPolicy, node: &str) -> bool {
    group["type"] == "Selector"
        && crate::node_metadata::eligible(node)
        && policy.selected_nodes.iter().any(|n| n.name == node)
        && validate_choice(group, node).is_ok()
}

// Only a fresh controller read can establish a pause. A missing group,
// a single failed probe or an automatic REJECT is not a failed manual pin.
fn paused_manual_pin<'a>(
    group: &Value,
    policy: &OpenAiPolicy,
    pin: Option<&'a str>,
) -> Option<&'a str> {
    pin.filter(|name| {
        crate::openai_stability::manages(policy)
            && group["type"] == "Selector"
            && group["now"] == "REJECT"
            && group["all"].is_array()
            && !valid_manual_pin(group, policy, name)
    })
}

// Called only by a completed full screening or explicit "restore auto".
// This is deliberately NOT select(): selecting a default must never save a pin.
async fn apply_first_with<'a>(
    api: &MihomoApiClient,
    ordered: impl Iterator<Item = &'a str>,
    mut current_scope: impl FnMut() -> bool,
) -> AppResult<(AutoOutlet, Option<Value>)> {
    if !current_scope() {
        return Ok((AutoOutlet::Saved, None));
    }
    let group = api.proxy_group(GROUP, GROUP_READ_BUDGET).await?;
    if !current_scope()
        || group["type"] != "Selector"
        || group_field(&group, "now").is_none()
        || !group["all"].is_array()
    {
        return Ok((AutoOutlet::Unverified, None));
    }
    let Some(first) = ordered
        .filter(|n| *n != "REJECT")
        .find(|n| validate_choice(&group, n).is_ok())
    else {
        return Ok((AutoOutlet::Waiting, Some(group)));
    };
    if group_field(&group, "now") == Some(first) {
        return Ok((AutoOutlet::Confirmed, Some(group)));
    }
    if !current_scope() {
        return Ok((AutoOutlet::Saved, None));
    }
    // At most one PUT. Even when the reply is lost the next operation is a GET.
    let _write = tokio::time::timeout(
        GROUP_READ_BUDGET,
        api.write_proxy_choice(GROUP, Some(first)),
    )
    .await;
    if !current_scope() {
        return Ok((AutoOutlet::Unverified, None));
    }
    let observed = api.proxy_group(GROUP, GROUP_READ_BUDGET).await?;
    if !current_scope() || !verified_group_shape(&observed, &group) {
        return Ok((AutoOutlet::Unverified, None));
    }
    let state = if group_field(&observed, "now") == Some(first)
        && validate_choice(&observed, first).is_ok()
    {
        AutoOutlet::Confirmed
    } else {
        AutoOutlet::Unverified
    };
    Ok((state, Some(observed)))
}

/// Caller holds the configuration mutation permit. Recheck the running core,
/// profile, mode and user intent before issuing any controller mutation.
pub(crate) async fn apply_screened_first(
    app: &AppHandle,
    storage: &AppStorage,
    profile_id: Uuid,
    revision: Uuid,
    run: RunningIdentity,
    mode_revision: Uuid,
    evidence_revision: Uuid,
) -> AppResult<(AutoOutlet, Option<Value>)> {
    let profile = storage.load_profile(profile_id)?;
    if profile.routing_mode != RoutingMode::Rule
        || !crate::openai_stability::manages(&profile.openai_policy)
    {
        return Ok((AutoOutlet::Saved, None));
    }
    if storage.openai_manual_node(profile_id)?.is_some() {
        return Ok((AutoOutlet::Manual, None));
    }
    let settings = storage.settings()?;
    let api = MihomoApiClient::for_node_selection(&settings)?;
    let costs = storage
        .openai_costs(profile_id)?
        .resolve(&storage.load_revision_source(profile_id, revision)?)?;
    let manager = app.state::<StabilityManager>();
    let order = profile
        .openai_policy
        .selected_nodes
        .iter()
        .map(|n| n.name.as_str())
        .filter(|name| {
            crate::node_metadata::eligible(name)
                && costs.allowed(name)
                && manager.permits_screened_node(profile_id, evidence_revision, name)
        });
    let result = apply_first_with(&api, order, || {
        scope_current(app, storage, profile_id, revision, run).unwrap_or(false)
            && storage.settings().is_ok_and(|s| {
                s.proxy_mode_revision == mode_revision
                    && crate::manual_outbound::require_proxy_mode(&s).is_ok()
                    && s.controller_port == settings.controller_port
                    && s.controller_secret == settings.controller_secret
            })
            && storage
                .openai_manual_node(profile_id)
                .is_ok_and(|pin| pin.is_none())
    })
    .await?;
    if result.0 == AutoOutlet::Confirmed {
        manager.confirm_screened_outlet(profile_id, revision, run);
    }
    Ok(result)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SelectionReceipt {
    write_state: ProxyWriteState,
    group: String,
    group_type: Option<String>,
    now: Option<String>,
    fixed: Option<String>,
    manual_node: Option<String>,
}

impl SelectionReceipt {
    fn new(
        write_state: ProxyWriteState,
        group: &str,
        observed: Option<&Value>,
        manual_node: Option<String>,
    ) -> Self {
        Self {
            write_state,
            group: group.into(),
            group_type: observed
                .and_then(|value| group_field(value, "type"))
                .map(str::to_owned),
            now: observed
                .and_then(|value| group_field(value, "now"))
                .map(str::to_owned),
            fixed: observed
                .and_then(|value| group_field(value, "fixed"))
                .map(str::to_owned),
            manual_node,
        }
    }
}

fn group_field<'a>(group: &'a Value, field: &str) -> Option<&'a str> {
    group[field].as_str().filter(|text| !text.is_empty())
}

fn verified_group_shape(value: &Value, expected: &Value) -> bool {
    let kind = group_field(value, "type");
    kind.is_some()
        && kind == group_field(expected, "type")
        && group_field(value, "now").is_some()
        // Missing fixed is not the same as an explicitly cleared preference.
        && (!matches!(kind, Some("Fallback" | "URLTest"))
            || value.get("fixed").and_then(Value::as_str).is_some())
}

fn confirms_requested_choice(group: &Value, node: Option<&str>) -> bool {
    match (group_field(group, "type"), node) {
        (Some("Selector"), Some(name)) => group_field(group, "now") == Some(name),
        (Some("Fallback" | "URLTest"), Some(name)) => group_field(group, "fixed") == Some(name),
        (Some("Fallback" | "URLTest"), None) => group["fixed"].as_str() == Some(""),
        _ => false,
    }
}

fn running_identity(app: &AppHandle) -> Option<RunningIdentity> {
    app.state::<MihomoRuntime>().running_identity()
}

fn scope_current(
    app: &AppHandle,
    storage: &AppStorage,
    id: Uuid,
    revision: Uuid,
    runtime: RunningIdentity,
) -> AppResult<bool> {
    let state = storage.state()?;
    Ok(state.active_profile_id == Some(id)
        && state.active_revision_id == Some(revision)
        && running_identity(app) == Some(runtime))
}

fn stale_selection() -> AppError {
    AppError::Conflict("配置或运行状态已变化，请刷新后重新选点".into())
}

pub(crate) fn validate_choice(group: &Value, node: &str) -> AppResult<()> {
    if !matches!(
        group["type"].as_str(),
        Some("Selector" | "Fallback" | "URLTest")
    ) {
        return Err(AppError::InvalidInput("该策略组不支持手动选点".into()));
    }
    if !group["all"]
        .as_array()
        .is_some_and(|all| all.iter().any(|v| v.as_str() == Some(node)))
    {
        return Err(AppError::Conflict(
            "节点已不在此策略组中，请刷新后重新选择".into(),
        ));
    }
    Ok(())
}

pub async fn proxies(app: &AppHandle) -> AppResult<Value> {
    let storage = AppStorage::from_app(app)?;
    let (generation, state, settings, runtime) =
        crate::user_rules::observe_configuration(app, |generation| {
            Ok((
                generation,
                storage.state()?,
                storage.settings()?,
                running_identity(app).ok_or_else(stale_selection)?,
            ))
        })?;
    // Do not hold the configuration permit through the controller request or
    // subscription metadata parsing. A writer can proceed during either.
    let mut payload = MihomoApiClient::new(&settings)?.proxies().await?;
    payload["modeRevision"] =
        serde_json::to_value(settings.proxy_mode_revision).unwrap_or(Value::Null);
    payload["profileId"] = serde_json::to_value(state.active_profile_id).unwrap_or(Value::Null);
    payload["revisionId"] = serde_json::to_value(state.active_revision_id).unwrap_or(Value::Null);
    if let Some(id) = state
        .active_profile_id
        .filter(|_| settings.proxy_mode == crate::manual_outbound::ProxyMode::Ai)
    {
        if let Some(revision) = state.active_revision_id {
            let source = storage.load_revision_source(id, revision)?;
            let preferences = storage.openai_costs(id)?;
            let costs = preferences.resolve(&source)?;
            let metadata: std::collections::BTreeMap<_, _> =
                crate::openai_cost::resolved_rows(&preferences, &source)?
                    .into_iter()
                    .map(|row| (row.name, row.metadata))
                    .collect();
            payload["costMode"] =
                serde_json::to_value(costs.preferences.mode).unwrap_or(Value::Null);
            if let Some(proxies) = payload["proxies"].as_object_mut() {
                for (name, node) in proxies {
                    if let Some(node) = node.as_object_mut() {
                        node.insert(
                            "trafficMultiplier".into(),
                            serde_json::to_value(costs.multiplier(name)).unwrap_or(Value::Null),
                        );
                        node.insert("withinCostBudget".into(), Value::Bool(costs.allowed(name)));
                        if let Some(metadata) = metadata.get(name) {
                            node.insert(
                                "metadata".into(),
                                serde_json::to_value(metadata).unwrap_or(Value::Null),
                            );
                        }
                    }
                }
            }
        }
        let pin = storage.openai_manual_node(id)?;
        let profile = storage.load_profile(id)?;
        let paused = (profile.active_revision_id == state.active_revision_id
            && profile.routing_mode == RoutingMode::Rule)
            .then(|| {
                paused_manual_pin(
                    &payload["proxies"][GROUP],
                    &profile.openai_policy,
                    pin.as_deref(),
                )
            })
            .flatten();
        if let Some(group) = payload["proxies"][GROUP].as_object_mut() {
            if group.get("type").and_then(Value::as_str) == Some("Selector") {
                group.insert("pausedManualNode".into(), serde_json::json!(paused));
                group.insert("manualNode".into(), serde_json::json!(pin));
            }
        }
        let snapshot = app.state::<StabilityManager>().snapshot();
        if snapshot.enabled
            && snapshot.profile_id == Some(id)
            && snapshot.revision_id == state.active_revision_id
        {
            payload["openaiRanking"] = serde_json::to_value(snapshot).unwrap_or(Value::Null);
        }
    }
    // No read from before a configuration transaction can be presented as
    // post-transaction state. Also catch runtime exit/restart and independent
    // network mode changes not reflected by the mutation generation.
    crate::user_rules::observe_configuration(app, |latest_generation| {
        if generation != latest_generation || running_identity(app) != Some(runtime) {
            return Err(stale_selection());
        }
        let latest_state = storage.state()?;
        let latest_settings = storage.settings()?;
        if state.active_profile_id != latest_state.active_profile_id
            || state.active_revision_id != latest_state.active_revision_id
            || settings.proxy_mode_revision != latest_settings.proxy_mode_revision
            || settings.proxy_mode != latest_settings.proxy_mode
            || settings.network_mode != latest_settings.network_mode
            || settings.controller_port != latest_settings.controller_port
            || settings.controller_secret != latest_settings.controller_secret
        {
            return Err(stale_selection());
        }
        Ok(payload)
    })
}

// This changes only the selected outbound. No config reload, connection close,
// core restart or request replay is performed by either command.
pub(crate) async fn select(
    app: &AppHandle,
    group: &str,
    node: Option<&str>,
    id: Uuid,
    revision: Uuid,
    mode_revision: Uuid,
) -> AppResult<SelectionReceipt> {
    select_guarded(app, group, node, id, revision, mode_revision, None).await
}

pub(crate) async fn select_guarded(
    app: &AppHandle,
    group: &str,
    node: Option<&str>,
    id: Uuid,
    revision: Uuid,
    mode_revision: Uuid,
    expected_runtime: Option<RunningIdentity>,
) -> AppResult<SelectionReceipt> {
    let runtime = running_identity(app).ok_or_else(stale_selection)?;
    if expected_runtime.is_some_and(|expected| expected != runtime) {
        return Err(stale_selection());
    }
    // Only the pre-write wait is retried. After a request is sent, no retry
    // or replay of that mutation is allowed.
    let _permit = crate::user_rules::acquire_configuration_for_node_selection(app).await?;
    let storage = AppStorage::from_app(app)?;
    let settings = storage.settings()?;
    crate::manual_outbound::require_revision(&settings, mode_revision)?;
    if group == GROUP {
        crate::manual_outbound::require_proxy_mode(&settings)?;
    } else {
        crate::manual_outbound::require_manual_mode(&settings)?;
    }
    if !scope_current(app, &storage, id, revision, runtime)? {
        return Err(stale_selection());
    }
    let profile = storage.load_profile(id)?;
    let api = MihomoApiClient::for_node_selection(&settings)?;
    let runtime_group = api.proxy_group(group, GROUP_READ_BUDGET).await?;
    let managed = group == GROUP
        && crate::openai_stability::manages(&profile.openai_policy)
        && runtime_group["type"] == "Selector";
    if let Some(node) = node {
        validate_choice(&runtime_group, node)?;
        if group == GROUP
            && !storage
                .openai_costs(id)?
                .resolve(&storage.load_revision_source(id, revision)?)?
                .allowed(node)
        {
            return Err(AppError::InvalidInput("所选节点不符合当前预算限制".into()));
        }
        if group == GROUP && !crate::node_metadata::eligible(node) {
            return Err(AppError::InvalidInput(
                crate::node_metadata::parse(node).region_reason,
            ));
        }
        if group == GROUP
            && (!profile.openai_policy.enabled
                || !profile
                    .openai_policy
                    .selected_nodes
                    .iter()
                    .any(|n| n.name == node))
        {
            return Err(AppError::InvalidInput(
                "请选择已筛选的 OpenAI 候选节点".into(),
            ));
        }
    } else if !managed && !matches!(runtime_group["type"].as_str(), Some("Fallback" | "URLTest")) {
        return Err(AppError::InvalidInput("该策略组没有自动选择模式".into()));
    }
    if !scope_current(app, &storage, id, revision, runtime)? {
        return Err(stale_selection());
    }
    let remember = group == GROUP && profile.openai_policy.enabled;
    let previous_manual = if remember {
        storage.openai_manual_node(id)?
    } else {
        None
    };
    if remember {
        // Persist first. If the controller refuses or does not confirm an
        // ambiguous write, restore prior intent so auto-maintenance won't
        // accidentally retry the unconfirmed selection.
        storage.save_openai_manual_node(id, node)?;
    }
    let result = if node.is_none() && managed {
        // Selector DELETE is rejected by Mihomo; clear the stored intent.
        Ok(ProxyWriteState::Accepted)
    } else {
        api.write_proxy_choice(group, node).await
    };
    let write_state = match result {
        Ok(state) => state,
        Err(error) => {
            if remember {
                storage.save_openai_manual_node(id, previous_manual.as_deref())?;
            }
            return Err(error);
        }
    };

    // A timeout or transport error does not show whether the core received
    // the request. In both cases inspect only this group once, never PUT again.
    let restoring_managed = node.is_none() && managed;
    let managed_restore = if restoring_managed {
        Some(
            apply_screened_first(
                app,
                &storage,
                id,
                revision,
                runtime,
                mode_revision,
                revision,
            )
            .await
            .unwrap_or((AutoOutlet::Unverified, None)),
        )
    } else {
        None
    };
    let observed = if let Some((_, view)) = &managed_restore {
        view.clone()
    } else if scope_current(app, &storage, id, revision, runtime).unwrap_or(false) {
        api.proxy_group(group, GROUP_READ_BUDGET)
            .await
            .ok()
            .filter(|value| {
                verified_group_shape(value, &runtime_group)
                    && scope_current(app, &storage, id, revision, runtime).unwrap_or(false)
            })
    } else {
        None
    };
    let confirmed = write_state == ProxyWriteState::Accepted
        || observed
            .as_ref()
            .is_some_and(|value| confirms_requested_choice(value, node));
    let manual_node = if !remember {
        None
    } else if confirmed {
        node.map(str::to_owned)
    } else {
        storage
            .save_openai_manual_node(id, previous_manual.as_deref())
            .map_err(|_| {
                AppError::Runtime(
                    "节点提交结果未知，且未能恢复上次手动选择记录，请核对当前出口".into(),
                )
            })?;
        previous_manual
    };

    if group == GROUP {
        let manager = app.state::<StabilityManager>();
        manager.invalidate_observations();
        if let Some((outlet, _)) = managed_restore {
            if outlet == AutoOutlet::Waiting {
                manager.resume_ranked_selection();
            } else {
                manager.schedule_check();
            }
        }
    }
    Ok(SelectionReceipt::new(
        write_state,
        group,
        observed.as_ref(),
        manual_node,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn paused_means_confirmed_reject_of_an_invalid_pin_only() {
        let policy: OpenAiPolicy = serde_json::from_value(json!({"enabled":true,
            "benchmarkVersion":2, "selectedNodes":[{"name":"JP sample", "latencyMs":100,
            "jitterMs":5,"score":90,"checkedAt":"2026-10-10T00:00:00Z"}]}))
        .unwrap();
        let blocked = json!({"type":"Selector","now":"REJECT","all":["JP sample","REJECT"]});
        assert_eq!(
            paused_manual_pin(&blocked, &policy, Some("JP old")),
            Some("JP old")
        );
        assert_eq!(
            paused_manual_pin(&blocked, &policy, Some("JP sample")),
            None
        );
        assert_eq!(paused_manual_pin(&blocked, &policy, None), None);
        for group in [
            json!({"type":"Selector","now":"JP sample","all":["JP sample"]}),
            json!({"type":"Selector","now":"REJECT"}),
            json!({"type":"Fallback","now":"REJECT","all":["REJECT"]}),
            Value::Null,
        ] {
            assert_eq!(paused_manual_pin(&group, &policy, Some("JP old")), None);
        }
    }

    // Isolated controller; no installed core, real subscription or system proxy.
    #[tokio::test]
    async fn full_screen_selects_first_once_reads_back_and_never_overwrites_a_late_pin() {
        use http_body_util::{BodyExt, Full};
        use hyper::{body::Bytes, server::conn::http1, service::service_fn, Request, Response};
        use hyper_util::rt::TokioIo;
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc, Mutex,
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = MihomoApiClient::for_node_selection(&crate::models::AppSettings {
            controller_port: listener.local_addr().unwrap().port(),
            ..Default::default()
        })
        .unwrap();
        let active = Arc::new(Mutex::new(String::from("A")));
        let writes = Arc::new(AtomicUsize::new(0));
        let accept_without_apply = Arc::new(AtomicBool::new(false));
        let fixture = {
            let (active, writes, ignore) =
                (active.clone(), writes.clone(), accept_without_apply.clone());
            tokio::spawn(async move {
                while let Ok((socket, _)) = listener.accept().await {
                    let (active, writes, ignore) = (active.clone(), writes.clone(), ignore.clone());
                    tokio::spawn(async move {
                        let service = service_fn(move |req: Request<hyper::body::Incoming>| {
                            let (active, writes, ignore) =
                                (active.clone(), writes.clone(), ignore.clone());
                            async move {
                                assert!(req.uri().path().starts_with("/proxies/"));
                                let body = match *req.method() {
                                    hyper::Method::GET => json!({"type":"Selector","all":["A","B","C","REJECT"],"now":*active.lock().unwrap()}).to_string(),
                                    hyper::Method::PUT => {
                                        let body=req.into_body().collect().await.unwrap().to_bytes();
                                        let value: Value=serde_json::from_slice(&body).unwrap();
                                        writes.fetch_add(1,Ordering::SeqCst);
                                        if !ignore.load(Ordering::SeqCst) { *active.lock().unwrap()=value["name"].as_str().unwrap().into(); }
                                        "{}".into()
                                    },
                                    _ => panic!("unexpected controller method"),
                                };
                                Ok::<_, std::convert::Infallible>(Response::new(Full::new(
                                    Bytes::from(body),
                                )))
                            }
                        });
                        let _ = http1::Builder::new()
                            .serve_connection(TokioIo::new(socket), service)
                            .await;
                    });
                }
            })
        };
        let run = |names: Vec<&'static str>| apply_first_with(&api, names.into_iter(), || true);
        assert_eq!(
            run(vec!["missing", "B", "A"]).await.unwrap().0,
            AutoOutlet::Confirmed
        );
        assert_eq!(active.lock().unwrap().as_str(), "B");
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        assert_eq!(run(vec!["B"]).await.unwrap().0, AutoOutlet::Confirmed);
        assert_eq!(
            run(vec!["REJECT", "not in group"]).await.unwrap().0,
            AutoOutlet::Waiting
        );
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        *active.lock().unwrap() = "C".into(); // user intent changed after initial read
        let mut checks = 0;
        assert_eq!(
            apply_first_with(&api, ["B"].into_iter(), || {
                checks += 1;
                checks < 3
            })
            .await
            .unwrap()
            .0,
            AutoOutlet::Saved
        );
        assert_eq!(active.lock().unwrap().as_str(), "C");
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        accept_without_apply.store(true, Ordering::SeqCst);
        let (status, seen) = run(vec!["B"]).await.unwrap();
        assert_eq!(status, AutoOutlet::Unverified);
        assert_eq!(seen.unwrap()["now"], "C");
        assert_eq!(writes.load(Ordering::SeqCst), 2); // HTTP 200 was not retried or called success
        fixture.abort();
    }

    #[test]
    fn only_supported_groups_and_current_members_are_selectable() {
        for kind in ["Selector", "Fallback", "URLTest"] {
            let group = json!({"type":kind,"all":["东京 / A", "DIRECT"]});
            assert!(validate_choice(&group, "东京 / A").is_ok());
            assert!(validate_choice(&group, "missing").is_err());
        }
        for kind in ["LoadBalance", "Relay", "Direct", "Unknown"] {
            assert!(validate_choice(&json!({"type":kind,"all":["A"]}), "A").is_err());
        }
        assert!(validate_choice(&Value::Null, "A").is_err());
    }

    #[tokio::test]
    async fn bundled_mihomo_switches_first_and_recovers_a_rejected_group_in_isolation() {
        let Some(binary) = std::env::var_os("MIHOMO_TEST_BINARY") else {
            return;
        };
        use std::{
            fs,
            process::{Child, Command, Stdio},
        };
        struct ChildGuard(Child);
        impl Drop for ChildGuard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        // No OS proxy, TUN, DNS listener, subscription or upstream. Only a
        // private loopback controller in a fresh directory with synthetic exits.
        let config = temp.path().join("config.yaml");
        fs::write(&config,format!("mode: rule\nallow-lan: false\nmixed-port: 0\nexternal-controller: 127.0.0.1:{port}\nsecret: isolated-test\ntun: {{enable: false}}\ndns: {{enable: false}}\nproxies:\n  - {{name: JP-A, type: direct}}\n  - {{name: JP-B, type: direct}}\nproxy-groups:\n  - name: '{GROUP}'\n    type: select\n    proxies: [REJECT, JP-A, JP-B]\nrules: ['MATCH,DIRECT']\n")).unwrap();
        let _child = ChildGuard(
            Command::new(binary)
                .arg("-d")
                .arg(temp.path())
                .arg("-f")
                .arg(&config)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let api = MihomoApiClient::for_node_selection(&crate::models::AppSettings {
            controller_port: port,
            controller_secret: "isolated-test".into(),
            ..Default::default()
        })
        .unwrap();
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                if let Ok(g) = api.proxy_group(GROUP, GROUP_READ_BUDGET).await {
                    assert_eq!(g["now"], "REJECT");
                    break;
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
        })
        .await
        .unwrap();
        // "Restore auto" from REJECT; subsequent complete screening promotes B
        // despite A still being a valid group member. No pinned intent is written.
        for (first, second) in [("JP-A", "JP-B"), ("JP-B", "JP-A")] {
            assert_eq!(
                apply_first_with(&api, [first, second].into_iter(), || true)
                    .await
                    .unwrap()
                    .0,
                AutoOutlet::Confirmed
            );
            assert_eq!(
                api.proxy_group(GROUP, GROUP_READ_BUDGET).await.unwrap()["now"],
                first
            );
        }
    }

    #[test]
    fn receipt_keeps_write_acknowledgement_separate_from_observed_state() {
        let observed = json!({"type":"Fallback","now":"实际出口","fixed":"优先节点"});
        let result = SelectionReceipt::new(ProxyWriteState::Unknown, "组", Some(&observed), None);
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({
                "writeState": "unknown",
                "group": "组",
                "groupType": "Fallback",
                "now": "实际出口",
                "fixed": "优先节点",
                "manualNode": null,
            })
        );
        let result =
            SelectionReceipt::new(ProxyWriteState::Accepted, "组", None, Some("意图".into()));
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({
                "writeState": "accepted",
                "group": "组",
                "groupType": null,
                "now": null,
                "fixed": null,
                "manualNode": "意图",
            })
        );
    }

    #[test]
    fn incomplete_fallback_readback_cannot_confirm_cleared_preference() {
        let expected = json!({"type":"Fallback"});
        assert!(verified_group_shape(
            &json!({"type":"Fallback","now":"A","fixed":""}),
            &expected
        ));
        for reply in [
            json!({"type":"Fallback","now":"A"}),
            json!({"type":"Fallback","now":"A","fixed":null}),
            json!({"type":"Fallback","fixed":""}),
            json!({"type":"Selector","now":"A"}),
        ] {
            assert!(!verified_group_shape(&reply, &expected));
        }
    }

    #[test]
    fn unknown_outcome_can_only_preserve_new_intent_with_matching_evidence() {
        let selector = json!({"type":"Selector","now":"B"});
        assert!(confirms_requested_choice(&selector, Some("B")));
        assert!(!confirms_requested_choice(&selector, Some("A")));
        let fallback = json!({"type":"Fallback","now":"A","fixed":"B"});
        assert!(confirms_requested_choice(&fallback, Some("B")));
        assert!(!confirms_requested_choice(&fallback, Some("A")));
        assert!(!confirms_requested_choice(&fallback, None));
        assert!(confirms_requested_choice(
            &json!({"type":"URLTest","fixed":""}),
            None
        ));
        assert!(!confirms_requested_choice(
            &json!({"type":"URLTest","now":"A"}),
            None
        ));
    }

    #[test]
    fn manual_intent_is_profile_scoped_and_survives_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let storage = AppStorage::from_root(dir.path().to_path_buf()).unwrap();
        let make = |label: &str| {
            storage
                .create_profile(
                    label.into(),
                    crate::models::ProfileSource::Inline {
                        label: label.into(),
                    },
                )
                .unwrap()
        };
        let first = make("first");
        let second = make("second");
        assert_eq!(storage.openai_manual_node(first.id).unwrap(), None);
        storage
            .save_openai_manual_node(first.id, Some("东京 / A"))
            .unwrap();
        let reopened = AppStorage::from_root(dir.path().to_path_buf()).unwrap();
        assert_eq!(
            reopened.openai_manual_node(first.id).unwrap().as_deref(),
            Some("东京 / A")
        );
        assert_eq!(reopened.openai_manual_node(second.id).unwrap(), None);
        reopened.save_openai_manual_node(first.id, None).unwrap();
        assert_eq!(storage.openai_manual_node(first.id).unwrap(), None);
        for invalid in ["".to_string(), "\n".to_string(), "x".repeat(2049)] {
            assert!(storage
                .save_openai_manual_node(first.id, Some(&invalid))
                .is_err());
            assert_eq!(storage.openai_manual_node(first.id).unwrap(), None);
        }
    }
}
