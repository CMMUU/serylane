//! Explicit, typed adaptation to the owner services. Never serialize raw
//! profiles, YAML, controller payloads, diagnostics text, or AppErrorDto.
use super::{code, hash, ApprovalContext, Owner, Receipt};
use crate::{
    error::{AppError, AppErrorDto, RollbackStatus},
    mcp_contract::{Call, Reply},
    models::{NetworkMode, ProfileSource, RuntimePhase},
    node_selection::RunningIdentity,
    profile_service,
    runtime::MihomoRuntime,
    storage::AppStorage,
    subscription_task::{DownloadOptions, DownloadPath, TaskManager},
};
use chrono::Utc;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

type Result<T> = std::result::Result<T, Failure>;
#[derive(Debug)]
pub(super) struct Failure {
    code: &'static str,
    stage: &'static str,
    outcome: &'static str,
    rollback: Option<RollbackStatus>,
}
impl Failure {
    fn new(code: &'static str) -> Self {
        Self {
            code,
            stage: "admission",
            outcome: "not_applied",
            rollback: None,
        }
    }
    fn response(self, id: Uuid) -> Reply {
        let mut reply = Reply::error(id, self.code, self.stage, self.outcome);
        if let Some(rollback) = self.rollback {
            reply.payload["rollback"] = json!(rollback);
        }
        reply
    }
}
impl From<AppError> for Failure {
    fn from(e: AppError) -> Self {
        let rollback = e.rollback_status();
        Self {
            rollback,
            code: e.code(),
            stage: e.stage(),
            outcome: match e.restored() {
                Some(true) => "rolled_back",
                Some(false) => "partial",
                None => "unknown",
            },
        }
    }
}
impl From<AppErrorDto> for Failure {
    fn from(e: AppErrorDto) -> Self {
        let code = match e.code.as_str() {
            "AUTH_REQUIRED" => "AUTH_REQUIRED",
            "CAPABILITY_UNAVAILABLE" => "CAPABILITY_UNAVAILABLE",
            "INVALID_INPUT" => "INVALID_INPUT",
            "NOT_FOUND" => "NOT_FOUND",
            "STATE_CONFLICT" => "STATE_CONFLICT",
            "IO_ERROR" => "IO_ERROR",
            "SUBSCRIPTION_ERROR" => "SUBSCRIPTION_ERROR",
            "CONFIG_ERROR" => "CONFIG_ERROR",
            "CORE_ERROR" => "CORE_ERROR",
            "NETWORK_CHECK_FAILED" => "NETWORK_CHECK_FAILED",
            "PLATFORM_ERROR" => "PLATFORM_ERROR",
            "TUN_START_FAILED" => "TUN_START_FAILED",
            _ => "RESULT_UNKNOWN",
        };
        let stage = match e.stage.as_str() {
            "input" => "input",
            "state" => "state",
            "storage" => "storage",
            "subscription" => "subscription",
            "config" => "config",
            "runtime" => "runtime",
            "network" => "network",
            "platform" => "platform",
            "tun_interface" => "tun_interface",
            "tun_route" => "tun_route",
            "tun_dns" => "tun_dns",
            "tun_internet" => "tun_internet",
            "tun_cancelled" => "tun_cancelled",
            _ => "owner",
        };
        Self {
            rollback: e.rollback,
            code,
            stage,
            outcome: if let Some(rollback) = e.rollback {
                if rollback.restored {
                    "rolled_back"
                } else {
                    "partial"
                }
            } else if matches!(code, "AUTH_REQUIRED" | "CAPABILITY_UNAVAILABLE") {
                "not_applied"
            } else {
                "unknown"
            },
        }
    }
}
fn unavailable() -> Failure {
    Failure::new("CAPABILITY_UNAVAILABLE")
}
fn conflict() -> Failure {
    Failure::new("STATE_CONFLICT")
}
fn invalid() -> Failure {
    Failure::new("INVALID_INPUT")
}
fn not_found() -> Failure {
    Failure::new("NOT_FOUND")
}
fn decode<T: DeserializeOwned>(value: &Value) -> Result<T> {
    serde_json::from_value(value.clone()).map_err(|_| invalid())
}
fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key].as_str().ok_or_else(invalid)
}
fn number(value: &Value, key: &str) -> Result<u64> {
    value[key].as_u64().ok_or_else(invalid)
}
fn id(value: &Value, key: &str) -> Result<Uuid> {
    decode(&value[key])
}
fn storage(app: &AppHandle) -> Result<AppStorage> {
    Ok(AppStorage::from_app(app)?)
}
fn running(app: &AppHandle) -> Result<RunningIdentity> {
    app.state::<MihomoRuntime>()
        .running_identity()
        .ok_or_else(unavailable)
}
fn identity(app: &AppHandle, run: RunningIdentity) -> String {
    hash(&json!([app.state::<Owner>().salt, run]))
}
fn edit_token(app: &AppHandle, revision: &str) -> String {
    hash(&json!([
        app.state::<Owner>().salt,
        "subscription-edit",
        revision
    ]))
}
fn live_scope(app: &AppHandle) -> Result<(Value, RunningIdentity)> {
    let store = storage(app)?;
    let persistent = store.state()?;
    let settings = store.settings()?;
    let run = running(app)?;
    Ok((
        json!({"profileId":persistent.active_profile_id.ok_or_else(unavailable)?,
        "revisionId":persistent.active_revision_id.ok_or_else(unavailable)?,
        "modeRevision":settings.proxy_mode_revision,"runtimeIdentity":identity(app,run)}),
        run,
    ))
}
fn checked_scope(app: &AppHandle, value: &Value) -> Result<RunningIdentity> {
    let (current, run) = live_scope(app)?;
    if &current != value {
        return Err(conflict());
    }
    Ok(run)
}
fn scope_ids(value: &Value) -> Result<(Uuid, Uuid, Uuid)> {
    Ok((
        id(value, "profileId")?,
        id(value, "revisionId")?,
        id(value, "modeRevision")?,
    ))
}
async fn network_fingerprint(app: &AppHandle) -> Result<Value> {
    let storage = storage(app)?;
    let settings = storage.settings()?;
    let state = storage.state()?;
    let runtime = app.state::<MihomoRuntime>().status(Some(app));
    let ownership = crate::system_proxy_status(app.clone()).await?;
    let ingress = if runtime.phase == RuntimePhase::Running {
        Some(crate::domain_routing::proxy_ingress(app, &settings).await)
    } else {
        None
    };
    if matches!(
        ingress,
        Some(
            crate::domain_routing::ingress::IngressState::Unknown
                | crate::domain_routing::ingress::IngressState::Unavailable
        )
    ) {
        return Err(unavailable());
    }
    let resume = app
        .state::<crate::session_resume::SessionResumeManager>()
        .snapshot()
        .phase;
    if matches!(
        resume,
        crate::session_resume::ResumePhase::Pending
            | crate::session_resume::ResumePhase::Restoring
            | crate::session_resume::ResumePhase::WaitingNetwork
    ) || matches!(
        runtime.phase,
        RuntimePhase::Validating
            | RuntimePhase::Starting
            | RuntimePhase::Stopping
            | RuntimePhase::Recovering
    ) {
        return Err(conflict());
    }
    // This value remains within the owner. Only a salted opaque token is
    // returned; include all config identity and actual ownership fields.
    let owner_app = app.clone();
    let ownership_digest =
        tokio::task::spawn_blocking(move || crate::platform::ownership_fingerprint(&owner_app))
            .await
            .map_err(|_| unavailable())??;
    Ok(json!([
        state.active_profile_id,
        state.active_revision_id,
        state.desired_running,
        state.clean_shutdown,
        state.system_proxy_snapshot_present,
        state.updated_at,
        settings.network_mode,
        settings.proxy_mode_revision,
        settings.mixed_port,
        settings.controller_port,
        settings.controller_secret,
        runtime.phase,
        runtime.pid,
        runtime.started_at,
        ownership.active,
        ownership.snapshot_path.is_some(),
        ingress,
        resume,
        ownership_digest
    ]))
}
fn state_token(app: &AppHandle, fingerprint: &Value, expiry: i64) -> String {
    format!(
        "{expiry}:{}",
        hash(&json!([app.state::<Owner>().salt, expiry, fingerprint]))
    )
}
pub(super) async fn verify_network_state(app: &AppHandle, token: &str) -> Result<()> {
    let expiry = token
        .split_once(':')
        .and_then(|(time, _)| time.parse::<i64>().ok())
        .ok_or_else(conflict)?;
    if expiry < Utc::now().timestamp() || expiry > Utc::now().timestamp() + 120 {
        return Err(conflict());
    }
    let current = network_fingerprint(app).await?;
    if state_token(app, &current, expiry) != token {
        return Err(conflict());
    }
    Ok(())
}

pub(super) async fn validate_preconditions(
    app: &AppHandle,
    tool: &str,
    args: &Value,
) -> Result<()> {
    let store = storage(app)?;
    if let Some(token) = args["expectedState"].as_str() {
        verify_network_state(app, token).await?;
    }
    if let Some(scope) = args.get("scope") {
        checked_scope(app, scope)?;
    }
    match tool {
        "serylane_subscription_edit" => {
            let edit = crate::subscription_edit::read_subscription_edit(
                app.clone(),
                id(args, "profileId")?,
            )
            .await?;
            if edit_token(app, &edit.expected_revision) != text(args, "expectedRevision")? {
                return Err(conflict());
            }
        }
        "serylane_profile_activate" | "serylane_profile_rollback" => {
            if store.state()?.active_revision_id != decode(&args["expectedActiveRevision"])? {
                return Err(conflict());
            }
        }
        "serylane_subscription_refresh"
        | "serylane_profile_delete"
        | "serylane_set_routing_mode" => {
            if store
                .load_profile(id(args, "profileId")?)?
                .active_revision_id
                != Some(id(args, "expectedRevision")?)
            {
                return Err(conflict());
            }
        }
        "serylane_set_proxy_mode" => {
            if store.settings()?.proxy_mode_revision != id(args, "expectedRevision")? {
                return Err(conflict());
            }
        }
        "serylane_domain_route_save" | "serylane_domain_route_apply" => {
            if crate::domain_routing::Document::read(&store)?.revision
                != number(args, "expectedRevision")?
            {
                return Err(conflict());
            }
            if tool == "serylane_domain_route_apply" {
                let state = store.state()?;
                if state.active_profile_id != decode(&args["profileId"])?
                    || state.active_revision_id != decode(&args["profileRevision"])?
                {
                    return Err(conflict());
                }
            }
        }
        "serylane_user_rules_save" | "serylane_user_rules_rollback" => {
            if store.user_rules()?.revision != number(args, "expectedRevision")? {
                return Err(conflict());
            }
        }
        "serylane_proxy_start" => {
            let state = store.state()?;
            if state.active_profile_id != Some(id(args, "profileId")?)
                || state.active_revision_id != Some(id(args, "revisionId")?)
                || store.settings()?.proxy_mode_revision != id(args, "modeRevision")?
            {
                return Err(conflict());
            }
        }
        _ => (),
    }
    Ok(())
}
pub(super) fn approval_profile_etag(
    app: &AppHandle,
    tool: &str,
    args: &Value,
) -> Result<Option<String>> {
    if matches!(
        tool,
        "serylane_subscription_refresh"
            | "serylane_profile_activate"
            | "serylane_profile_rollback"
            | "serylane_profile_delete"
            | "serylane_set_routing_mode"
    ) {
        let p = storage(app)?.load_profile(id(args, "profileId")?)?;
        Ok(Some(crate::subscription_edit::revision(&p)?))
    } else {
        Ok(None)
    }
}

// Strip known sensitive values from any free-form data field. Only positive
// projection of DTOs below is allowed; this is a second line of defense for
// names, notes and remote text that happen to contain account material.
#[derive(Default)]
struct Secrets {
    values: Vec<String>,
    external_providers: bool,
    node_salt: Option<Uuid>,
}
impl Secrets {
    fn add(&mut self, value: &str) {
        if !value.is_empty() && self.values.len() < 16384 && !self.values.iter().any(|x| x == value)
        {
            self.values.push(value.to_owned());
        }
    }
    fn url(&mut self, raw: &str) {
        self.add(raw);
        if let Ok(url) = url::Url::parse(raw) {
            self.add(url.username());
            if let Some(p) = url.password() {
                self.add(p);
            }
            for (_, value) in url.query_pairs() {
                self.add(&value);
            }
            if let Some(segments) = url.path_segments() {
                for segment in segments.filter(|s| s.len() >= 8) {
                    self.add(segment);
                }
            }
        }
    }
    fn yaml(&mut self, value: &serde_yaml::Value, sensitive: bool) {
        match value {
            serde_yaml::Value::Mapping(map) => {
                for (key, value) in map {
                    let key = key.as_str().unwrap_or_default().to_lowercase();
                    let credential = [
                        "secret",
                        "password",
                        "passwd",
                        "token",
                        "uuid",
                        "auth",
                        "private-key",
                        "private_key",
                        "psk",
                        "username",
                        "credential",
                        "obfs-password",
                        "short-id",
                        "client-id",
                        "client-secret",
                    ]
                    .iter()
                    .any(|term| key.contains(term));
                    self.yaml(value, sensitive || credential);
                }
            }
            serde_yaml::Value::Sequence(values) => {
                for value in values {
                    self.yaml(value, sensitive);
                }
            }
            serde_yaml::Value::String(value) => {
                if sensitive {
                    self.add(value);
                }
                if value.contains("://") {
                    self.url(value);
                }
            }
            serde_yaml::Value::Number(value) if sensitive => self.add(&value.to_string()),
            _ => (),
        }
    }
    fn inventory(storage: &AppStorage) -> Result<Self> {
        let mut secrets = Self::default();
        secrets.add(&storage.settings()?.controller_secret);
        if let Some(token) =
            crate::local_routing::RouteDocument::existing_access_token(&storage.routing_dir())?
        {
            secrets.add(&token);
        }
        let mut bytes = 0usize;
        for p in storage.list_profiles()? {
            match &p.source {
                ProfileSource::RemoteSubscription { url, .. } => secrets.url(url),
                ProfileSource::LocalFile { source_path } => secrets.add(source_path),
                _ => (),
            }
            for revision in storage.list_revisions(p.id)? {
                let source = storage.load_revision_source(p.id, revision.id)?;
                bytes = bytes.saturating_add(source.len());
                if bytes > 64 * 1024 * 1024 {
                    return Err(unavailable());
                }
                let doc: serde_yaml::Value =
                    serde_yaml::from_str(&source).map_err(|_| unavailable())?;
                secrets.yaml(&doc, false);
                // An external provider can change independently of the saved revision.
                // Its arbitrary display strings cannot be vouched for by this inventory.
                secrets.external_providers |= doc
                    .get("proxy-providers")
                    .and_then(serde_yaml::Value::as_mapping)
                    .is_some_and(|m| m.values().any(|p| p["type"].as_str() != Some("inline")));
                if secrets.values.len() >= 16384 {
                    return Err(unavailable());
                }
            }
        }
        Ok(secrets)
    }
    fn redact(&self, value: &mut Value) {
        match value {
            Value::String(text) => {
                if self.values.iter().any(|s| text.contains(s)) || text.contains("://") {
                    *text = "[redacted]".into();
                } else {
                    *text = crate::app_log::sanitize(text);
                }
            }
            Value::Array(values) => {
                for v in values {
                    self.redact(v);
                }
            }
            Value::Object(values) => {
                for (key, v) in values.iter_mut() {
                    if self.external_providers
                        && matches!(
                            key.as_str(),
                            "name"
                                | "group"
                                | "now"
                                | "fixed"
                                | "members"
                                | "manualNode"
                                | "effectiveNode"
                                | "note"
                                | "rule"
                                | "payload"
                                | "target"
                                | "targets"
                                | "host"
                                | "domains"
                                | "customDomains"
                                | "type"
                                | "groupType"
                        )
                    {
                        let salt = if matches!(
                            key.as_str(),
                            "name"
                                | "group"
                                | "now"
                                | "fixed"
                                | "members"
                                | "manualNode"
                                | "effectiveNode"
                        ) {
                            self.node_salt
                        } else {
                            None
                        };
                        mask_text(v, salt);
                    } else {
                        self.redact(v);
                    }
                }
            }
            _ => (),
        }
    }
}

fn node_reference(salt: Uuid, name: &str) -> String {
    format!("mcp-node-{}", hash(&json!([salt, name])))
}

fn mask_text(value: &mut Value, salt: Option<Uuid>) {
    match value {
        Value::String(s) => {
            *s = salt
                .map(|salt| node_reference(salt, s))
                .unwrap_or_else(|| "[redacted]".into())
        }
        Value::Array(items) => items.iter_mut().for_each(|v| mask_text(v, salt)),
        _ => {}
    }
}

async fn resolve_node_references(app: &AppHandle, call: &mut Call, salt: Uuid) -> Result<()> {
    let references: Vec<_> = ["group", "node"]
        .into_iter()
        .filter_map(|key| {
            call.arguments[key]
                .as_str()
                .filter(|s| s.starts_with("mcp-node-") && s.len() == 73)
                .map(|v| (key, v.to_owned()))
        })
        .collect();
    if references.is_empty() {
        return Ok(());
    }
    let proxies = crate::node_selection::proxies(app).await?;
    let nodes = proxies["proxies"].as_object().ok_or_else(unavailable)?;
    for (key, reference) in references {
        let name = nodes
            .keys()
            .find(|name| node_reference(salt, name) == reference)
            .ok_or_else(not_found)?;
        call.arguments[key] = json!(name);
    }
    Ok(())
}

async fn load_secrets(app: &AppHandle) -> Result<Secrets> {
    let app = app.clone();
    tokio::task::spawn_blocking(move || Secrets::inventory(&storage(&app)?))
        .await
        .map_err(|_| unavailable())?
}
fn page(
    app: &AppHandle,
    call: &Call,
    revision: Value,
    items: Vec<Value>,
) -> Result<(Vec<Value>, Option<String>)> {
    let args = &call.arguments;
    let count = args["pageSize"].as_u64().unwrap_or(50) as usize;
    let mut scope = args.clone();
    scope.as_object_mut().ok_or_else(invalid)?.remove("cursor");
    let fingerprint = hash(&json!([
        app.state::<Owner>().salt,
        call.name,
        scope,
        revision,
        items
    ]));
    let start = if let Some(cursor) = args["cursor"].as_str() {
        let (offset, proof) = cursor.split_once(':').ok_or_else(conflict)?;
        if proof != fingerprint {
            return Err(conflict());
        }
        offset.parse::<usize>().map_err(|_| conflict())?
    } else {
        0
    };
    if start > items.len() {
        return Err(conflict());
    }
    let end = items.len().min(start.saturating_add(count));
    let next = (end < items.len()).then(|| format!("{end}:{fingerprint}"));
    Ok((items.into_iter().skip(start).take(count).collect(), next))
}
fn profile(p: &crate::models::PublicProfileRecord) -> Value {
    let source = match p.source {
        crate::models::PublicProfileSource::RemoteSubscription { .. } => "remote_subscription",
        crate::models::PublicProfileSource::LocalFile { .. } => "local_file",
        crate::models::PublicProfileSource::Inline { .. } => "inline",
    };
    json!({"id":p.id,"name":p.display_name,"sourceType":source,"routeMode":p.routing_mode,
        "activeRevisionId":p.active_revision_id,"lastKnownGoodRevisionId":p.last_known_good_revision_id})
}
fn operation(p: &profile_service::ProfileOperationResult) -> Value {
    json!({"profileId":p.profile.id,"revisionId":p.revision.id,"updated":p.updated,
        "validation":{"valid":p.revision.validation.valid,"nativeValidated":p.revision.validation.native_core_validated}})
}
fn route(s: crate::domain_routing::Snapshot) -> Value {
    json!({"revision":s.document.revision,"enabled":s.document.enabled,"draft":s.document.draft,"applied":s.document.applied,
        "presets":s.presets.iter().map(|p|json!({"id":p.id,"label":p.name})).collect::<Vec<_>>(),
        "targets":s.targets,"profileId":s.profile_id,"profileRevision":s.profile_revision,
        "readiness":s.readiness,"verification":s.verification,"ingress":s.ingress.state})
}
fn route_verification(result: &Value) -> &'static str {
    match result["verification"].as_str() {
        Some("verified") => "verified",
        Some("configured" | "off" | "waiting_core") => "configured",
        Some("pending") => "pending",
        _ => "unknown",
    }
}
fn allowed_rules(value: &Value) -> Result<Vec<crate::user_rules::UserRule>> {
    let rules: Vec<crate::user_rules::UserRule> = decode(value)?;
    if rules.iter().any(|r| {
        let kind = r
            .rule
            .split(',')
            .next()
            .unwrap_or_default()
            .trim()
            .to_uppercase();
        !matches!(
            kind.as_str(),
            "DOMAIN"
                | "DOMAIN-SUFFIX"
                | "DOMAIN-KEYWORD"
                | "DOMAIN-WILDCARD"
                | "IP-CIDR"
                | "IP-CIDR6"
                | "GEOIP"
                | "GEOSITE"
                | "MATCH"
        )
    }) {
        return Err(invalid());
    }
    Ok(rules)
}
fn rule_issue(code: &str, message: &str) -> Value {
    let row = message
        .split_once("第 ")
        .and_then(|(_, tail)| tail.split_whitespace().next())
        .and_then(|n| n.parse::<usize>().ok());
    json!({"code":code,"row":row})
}
fn rules_state(s: crate::user_rules::UserRulesState) -> Value {
    json!({"revision":s.revision,"rules":s.rules,"historyCount":s.history.len(),"routingMode":s.routing_mode})
}
fn node_rows(raw: &Value, filter: Option<&str>) -> Result<Vec<Value>> {
    let map = raw["proxies"].as_object().ok_or_else(unavailable)?;
    if map.len() > 20_000 {
        return Err(unavailable());
    }
    let members = filter
        .map(|g| {
            map.get(g)
                .and_then(|v| v["all"].as_array())
                .ok_or_else(not_found)
        })
        .transpose()?;
    Ok(map.iter().filter(|(name,_)|filter.is_none()||filter==Some(name.as_str())||members.is_some_and(|list|list.iter().any(|n|n==*name))).map(|(name,v)|{
        if let Some(members)=v["all"].as_array(){
            let include=members.len()<=100 && members.iter().filter_map(Value::as_str).map(str::len).sum::<usize>()<=4096;
            json!({"isGroup":true,"name":name,"type":v["type"].as_str(),"now":v["now"].as_str(),"fixed":v["fixed"].as_str(),
                "selectable":matches!(v["type"].as_str(),Some("Selector"|"Fallback"|"URLTest")),
                "members":if include{Some(members.iter().filter_map(Value::as_str).collect::<Vec<_>>())}else{None}})
        }else{
            let delay=v["history"].as_array().and_then(|h|h.last()).and_then(|h|h["delay"].as_u64()).filter(|&n|n>0);
            json!({"isGroup":false,"name":name,"type":v["type"].as_str(),"delayMs":delay,
                "health":v["alive"].as_bool(),"trafficMultiplier":v["trafficMultiplier"].as_f64(),"eligible":v["withinCostBudget"].as_bool()})
        }
    }).collect())
}
async fn config_verification(app: &AppHandle) -> &'static str {
    if running(app).is_err() {
        return "configured";
    }
    let Ok(storage) = storage(app) else {
        return "unknown";
    };
    let Ok(settings) = storage.settings() else {
        return "unknown";
    };
    let Ok(candidate) = crate::active_effective_config(app, &settings) else {
        return "unknown";
    };
    let Ok(api) = crate::mihomo_api::MihomoApiClient::new(&settings) else {
        return "unknown";
    };
    if api.verify_rule_config(&candidate.yaml).await.is_ok() {
        "verified"
    } else {
        "unknown"
    }
}
fn download(args: &Value) -> Result<DownloadOptions> {
    let path = if let Some(value) = args.get("downloadPath") {
        decode(value)?
    } else {
        DownloadPath::FollowCore
    };
    Ok(DownloadOptions {
        path,
        proxy_port: None,
    })
}
fn ensure_download_available(app: &AppHandle, options: &DownloadOptions) -> Result<()> {
    if options.path == DownloadPath::FollowCore && running(app).is_ok() {
        return Err(unavailable());
    }
    Ok(())
}
async fn tun_ready(app: &AppHandle, mode: NetworkMode) -> Result<()> {
    if mode != NetworkMode::Tun {
        return Ok(());
    }
    let helper = crate::tun_helper_status(app.clone(), app.state::<MihomoRuntime>()).await?;
    if !helper.supported {
        return Err(unavailable());
    }
    if !helper.ready() {
        return Err(Failure::new("AUTH_REQUIRED"));
    }
    Ok(())
}
fn operation_receipt(app: &AppHandle, operation: Uuid) -> Result<Receipt> {
    app.state::<Owner>()
        .state()
        .receipts
        .get(&operation)
        .cloned()
        .ok_or_else(not_found)
}
fn receipt_status(app: &AppHandle, session: Uuid, operation: Uuid) -> Result<Value> {
    let receipt = operation_receipt(app, operation)?;
    let mut value = receipt.status_value();
    if receipt.session == session {
        if let Some(response) = receipt
            .response
            .as_ref()
            .filter(|r| !r.is_error && r.valid_for(&receipt.tool))
        {
            value["result"] = response.payload["result"].clone();
        }
    }
    if matches!(
        receipt.tool.as_str(),
        "serylane_subscription_import" | "serylane_subscription_refresh"
    ) && !receipt.terminal()
    {
        if let Some(task) = app.state::<TaskManager>().get(operation) {
            let s = task.snapshot();
            value["phase"] = json!(s.phase);
            value["sequence"] = json!(s.sequence);
            value["canCancel"] = json!(s.can_cancel && receipt.session == session);
            value["progress"] = json!({"bytes":s.bytes,"elapsedMs":s.elapsed_ms});
        }
    }
    if receipt.phase == "task_running" {
        if let Some(s) = crate::node_test::status(app).filter(|s| Some(s.id) == receipt.task_id) {
            let terminal = !matches!(
                s.phase,
                crate::node_test::Phase::Running | crate::node_test::Phase::Cancelling
            );
            value["phase"] = json!(s.phase);
            value["sequence"] = json!(s.sequence);
            value["canCancel"] = json!(!terminal && receipt.session == session);
            value["terminal"] = json!(terminal);
            value["verification"] = json!(if terminal && s.valid {
                "verified"
            } else if terminal {
                "unknown"
            } else {
                "pending"
            });
            value["outcome"] = json!(if terminal
                && s.valid
                && s.phase == crate::node_test::Phase::Completed
            {
                "completed"
            } else if terminal {
                "unknown"
            } else {
                "pending"
            });
            value["result"] = json!({"valid":s.valid,"measurements":s.nodes});
        } else {
            value["phase"] = json!("unknown");
            value["terminal"] = json!(true);
            value["verification"] = json!("unknown");
            value["outcome"] = json!("unknown");
        }
    }
    Ok(value)
}

pub(super) async fn observe_node_task(app: &AppHandle, operation: Uuid, task: Uuid) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15 * 60 + 10);
    loop {
        let snapshot = crate::node_test::status(app).filter(|s| s.id == task);
        if snapshot.as_ref().is_some_and(|s| {
            matches!(
                s.phase,
                crate::node_test::Phase::Running | crate::node_test::Phase::Cancelling
            )
        }) && tokio::time::Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(500)).await;
            continue;
        }
        let (phase, verification, response) = match snapshot {
            Some(s)
                if !matches!(
                    s.phase,
                    crate::node_test::Phase::Running | crate::node_test::Phase::Cancelling
                ) =>
            {
                let phase = if s.phase == crate::node_test::Phase::Completed && s.valid {
                    "completed"
                } else if s.phase == crate::node_test::Phase::Cancelled {
                    "cancelled"
                } else {
                    "unknown"
                };
                let verification = if phase == "completed" {
                    "verified"
                } else {
                    "unknown"
                };
                let response=load_secrets(app).await.ok().map(|secrets|{
                    let mut result=json!({"operationId":operation,"taskId":task,"phase":s.phase,"valid":s.valid,"measurements":s.nodes});
                    secrets.redact(&mut result);
                    Reply::success(operation,result,verification)
                });
                (phase, verification, response)
            }
            _ => ("unknown", "unknown", None),
        };
        let owner = app.state::<Owner>();
        let mut state = owner.state();
        if let Some(r) = state.receipts.get_mut(&operation) {
            r.phase = phase.into();
            r.verification = verification.into();
            r.outcome = if verification == "verified" {
                "completed"
            } else {
                "unknown"
            }
            .into();
            r.response = response;
            if phase == "unknown" {
                r.error_code = Some("RESULT_UNKNOWN".into());
            }
        }
        state.persist_progress(operation);
        return;
    }
}

async fn run(
    app: &AppHandle,
    session: Uuid,
    operation_id: Uuid,
    call: &Call,
    context: ApprovalContext,
) -> Result<(Value, &'static str)> {
    let a = &call.arguments;
    let ApprovalContext {
        active_refresh_approved,
        profiles: granted_profiles,
        subscription,
        profile_etag,
    } = context;
    let approved_etag = profile_etag.as_deref();
    let store = storage(app)?;
    use crate::proxy_control::{self, ExternalGuard, Request};
    match call.name.as_str() {
        "serylane_status" => {
            let observed = std::time::Instant::now();
            let settings = store.settings()?;
            let state = store.state()?;
            let runtime = app.state::<MihomoRuntime>().status(Some(app));
            let (proxy, helper, fingerprint) = tokio::join!(
                proxy_control::observe(app),
                crate::tun_helper_status(app.clone(), app.state::<MihomoRuntime>()),
                network_fingerprint(app)
            );
            let controller_ready = if runtime.phase == RuntimePhase::Running {
                Some(
                    crate::mihomo_api::MihomoApiClient::new(&settings)?
                        .wait_ready(Duration::from_secs(2))
                        .await
                        .is_ok(),
                )
            } else {
                None
            };
            let route_mode = state
                .active_profile_id
                .map(|p| store.load_profile(p).map(|p| p.routing_mode))
                .transpose()?;
            let ingress = match proxy.network.state {
                "closed" => "stopped",
                "local_only" => "local_only",
                "system_proxy" => "system_proxy",
                "tun" => "tun",
                "checking" => "unknown",
                _ => "unavailable",
            };
            let exact = fingerprint.as_ref().is_ok_and(|v| {
                v[0] == json!(state.active_profile_id)
                    && v[1] == json!(state.active_revision_id)
                    && v[2] == json!(state.desired_running)
                    && v[6] == json!(settings.network_mode)
                    && v[7] == json!(settings.proxy_mode_revision)
                    && v[11] == json!(runtime.phase)
                    && v[12] == json!(runtime.pid)
                    && v[13] == json!(runtime.started_at)
            });
            Ok((
                json!({"appVersion":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,
                "capabilities":{"mcp":true,"tun":helper.as_ref().ok().map(|h|h.supported),"programProxy":false,"enhancedStability":false,"codexAttach":false},
                "networkMode":settings.network_mode,"proxyMode":settings.proxy_mode,"routingMode":route_mode,
                "desiredRunning":state.desired_running,"runtimePhase":runtime.phase,"controllerReady":controller_ready,
                "ingress":ingress,"stateAgeMs":if proxy.busy.is_none()&&exact{Some(observed.elapsed().as_millis() as u64)}else{None},"expectedState":fingerprint.ok().filter(|_|proxy.busy.is_none()&&exact).map(|v|state_token(app,&v,Utc::now().timestamp()+120)),
                "scope":{"profileId":state.active_profile_id,"revisionId":state.active_revision_id,"modeRevision":settings.proxy_mode_revision,
                    "runtimeIdentity":app.state::<MihomoRuntime>().running_identity().map(|run|identity(app,run))},
                "helperState":helper.ok().map(|h|h.state),"resumePhase":app.state::<crate::session_resume::SessionResumeManager>().snapshot().phase,
                "networkVerification":app.state::<crate::connection_feedback::ConnectionFeedback>().snapshot().health,"busy":proxy.busy}),
                if ingress == "unknown" || ingress == "unavailable" || !exact {
                    "unknown"
                } else {
                    "verified"
                },
            ))
        }
        "serylane_operation_status" => {
            let v = receipt_status(app, session, id(a, "operationId")?)?;
            Ok((v, "not_applicable"))
        }
        "serylane_operation_cancel" => {
            let oid = id(a, "operationId")?;
            let r = operation_receipt(app, oid)?;
            if r.session != session {
                return Err(Failure::new("FORBIDDEN"));
            }
            let accepted = match r.tool.as_str() {
                "serylane_subscription_import" | "serylane_subscription_refresh" => app
                    .state::<TaskManager>()
                    .get(oid)
                    .is_some_and(|task| task.cancel()),
                "serylane_node_test_start" => {
                    let task = r.task_id.ok_or_else(conflict)?;
                    let manager = app.state::<crate::node_test::NodeTestManager>();
                    let result = manager.cancel(task)?;
                    result.phase == crate::node_test::Phase::Cancelling
                }
                _ => false,
            };
            if !accepted {
                return Err(conflict());
            }
            Ok((
                json!({"accepted":true,"phase":"cancelling","canCancel":false}),
                "pending",
            ))
        }
        "serylane_list_profiles" => {
            let visible = |id: &Uuid| granted_profiles.as_ref().is_none_or(|ids| ids.contains(id));
            let active = store.state()?.active_profile_id.filter(visible);
            if let Some(raw) = a.get("profileId") {
                let details = profile_service::profile_details(app, decode(raw)?)?;
                let revisions=details.revisions.iter().map(|r|json!({"id":r.id,"createdAt":r.fetched_at,
                    "validationValid":r.validation.valid,"nativeValidated":r.validation.native_core_validated})).collect();
                let (items, cursor) = page(
                    app,
                    call,
                    json!(details.profile.active_revision_id),
                    revisions,
                )?;
                return Ok((
                    json!({"profiles":[profile(&details.profile)],"revisions":items,"active":active,"nextCursor":cursor}),
                    "not_applicable",
                ));
            }
            let profiles = profile_service::list_profiles(app)?
                .iter()
                .filter(|p| visible(&p.id))
                .map(profile)
                .collect();
            let (items, cursor) = page(app, call, json!(active), profiles)?;
            Ok((
                json!({"profiles":items,"active":active,"nextCursor":cursor}),
                "not_applicable",
            ))
        }
        "serylane_list_subscriptions" => {
            let subscriptions = profile_service::list_subscriptions(app)?;
            let mut items = Vec::new();
            for s in subscriptions {
                if granted_profiles
                    .as_ref()
                    .is_some_and(|ids| !ids.contains(&s.profile.id))
                {
                    continue;
                }
                let edit =
                    crate::subscription_edit::read_subscription_edit(app.clone(), s.profile.id)
                        .await?;
                let status = s.status.as_ref();
                let config = status.and_then(|s| s.config.as_ref());
                let quota = status.and_then(|s| s.quota.as_ref());
                let host = match &s.profile.source {
                    crate::models::PublicProfileSource::RemoteSubscription { host, .. } => {
                        Some(host)
                    }
                    _ => None,
                };
                items.push(json!({"id":s.profile.id,"name":s.profile.display_name,"host":host,"active":s.active,
                    "revisionId":s.profile.active_revision_id,"nodeCount":s.summary.as_ref().map(|s|s.node_count),"revisionCount":s.revision_count,
                    "editRevision":edit_token(app,&edit.expected_revision),"usage":status.and_then(|s|s.usage.as_ref()),"configObservedAt":config.and_then(|s|s.checked_at),
                    "quotaObservedAt":quota.and_then(|s|s.checked_at),
                    "status":{"config":config.map(|s|if s.last_error.is_some(){"failed"}else if s.last_success_at.is_some(){"observed"}else{"unknown"}),
                    "quota":quota.map(|s|if s.last_error.is_some(){"failed"}else if s.last_success_at.is_some(){"observed"}else{"unknown"})}}));
            }
            let (items, cursor) = page(app, call, Value::Null, items)?;
            Ok((json!({"items":items,"nextCursor":cursor}), "not_applicable"))
        }
        "serylane_subscription_import" => {
            let url = subscription.ok_or_else(|| Failure::new("AUTH_REQUIRED"))?;
            crate::subscription::validate_public_url(&url)?;
            let options = download(a)?;
            ensure_download_available(app, &options)?;
            let guard = app.state::<crate::SubscriptionImportGuard>();
            let _permit = guard.acquire()?;
            let task = app.state::<TaskManager>().start(
                Some(operation_id),
                "import",
                None,
                Some(app.clone()),
            )?;
            task.restrict_mcp(None);
            let result = profile_service::create_subscription_profile(
                app,
                text(a, "displayName")?.to_owned(),
                url,
                "clash.meta".into(),
                false,
                &options,
                task.clone(),
            )
            .await;
            task.finish(result.as_ref().err());
            let result = result?;
            let mut v = operation(&result.operation);
            v["operationId"] = json!(operation_id);
            v["created"] = json!(result.created);
            v["activated"] = json!(false);
            Ok((v, "configured"))
        }
        "serylane_subscription_edit" => {
            let pid = id(a, "profileId")?;
            let mut edit =
                crate::subscription_edit::read_subscription_edit(app.clone(), pid).await?;
            if edit_token(app, &edit.expected_revision) != text(a, "expectedRevision")? {
                return Err(conflict());
            }
            if let Some(name) = a["displayName"].as_str() {
                edit.display_name = name.into();
            }
            if let Some(url) = subscription {
                edit.url = crate::subscription::validate_public_url(&url)?.to_string();
            }
            if a.get("userAgentPreset").is_some() {
                edit.user_agent = "clash.meta".into();
            }
            let saved = crate::subscription_edit::save_subscription_edit(app.clone(), edit, true)?;
            Ok((
                json!({"id":saved.profile_id,"name":saved.display_name,"revisionToken":edit_token(app,&saved.expected_revision),
                "requiresRefresh":a.get("subscriptionRef").is_some()||a.get("userAgentPreset").is_some()}),
                "configured",
            ))
        }
        "serylane_subscription_refresh" => {
            let pid = id(a, "profileId")?;
            let revision = id(a, "expectedRevision")?;
            let p = store.load_profile(pid)?;
            if p.active_revision_id != Some(revision) {
                return Err(conflict());
            }
            let ProfileSource::RemoteSubscription { url, .. } = &p.source else {
                return Err(invalid());
            };
            crate::subscription::validate_public_url(url)?;
            let options = download(a)?;
            ensure_download_available(app, &options)?;
            let task = app.state::<TaskManager>().start(
                Some(operation_id),
                "refresh",
                Some(pid),
                Some(app.clone()),
            )?;
            task.restrict_mcp(Some(revision));
            task.bind_mcp_profile(profile_etag.ok_or_else(conflict)?, active_refresh_approved);
            let result = profile_service::refresh_profile(app, pid, &options, task.clone()).await;
            task.finish(result.as_ref().err());
            let result = result?;
            let active = store.state()?.active_profile_id == Some(pid);
            let mut v = operation(&result);
            v["active"] = json!(active);
            v["operationId"] = json!(operation_id);
            v["autoMaintainAccepted"] = json!(crate::refresh_auto_maintain(app, &result));
            Ok((
                v,
                if active {
                    config_verification(app).await
                } else {
                    "configured"
                },
            ))
        }
        "serylane_profile_activate" | "serylane_profile_rollback" => {
            let pid = id(a, "profileId")?;
            let revision = id(
                a,
                if call.name == "serylane_profile_activate" {
                    "revisionId"
                } else {
                    "targetRevisionId"
                },
            )?;
            let expected = decode(&a["expectedActiveRevision"])?;
            let was_running = running(app).is_ok();
            let details = profile_service::activate_profile_guarded(
                app,
                pid,
                Some(revision),
                Some(expected),
                approved_etag,
            )
            .await?;
            app.state::<crate::openai_stability::StabilityManager>()
                .update_policy_status(app);
            let actual = store.state()?;
            if actual.active_profile_id != Some(pid) || actual.active_revision_id != Some(revision)
            {
                return Err(conflict());
            }
            let verification = config_verification(app).await;
            Ok((
                json!({"profileId":details.profile.id,"revisionId":revision,"active":true,
                "runtimeReloaded":if was_running&&verification=="verified"{Some(true)}else if !was_running{Some(false)}else{None},"verification":verification}),
                verification,
            ))
        }
        "serylane_profile_delete" => {
            let pid = id(a, "profileId")?;
            crate::delete_profile_guarded(
                app.clone(),
                pid,
                true,
                Some(id(a, "expectedRevision")?),
                approved_etag,
            )
            .await?;
            let deleted = !store.list_profiles()?.iter().any(|p| p.id == pid);
            Ok((
                json!({"deleted":deleted,"wasActive":false,"cleanupVerified":deleted}),
                if deleted { "verified" } else { "unknown" },
            ))
        }
        "serylane_nodes_list" => {
            let (scope, run) = live_scope(app)?;
            let raw = crate::node_selection::proxies(app).await?;
            if running(app)? != run || live_scope(app)?.0 != scope {
                return Err(conflict());
            }
            let mut rows = node_rows(&raw, a["group"].as_str())?;
            let group = a["group"].as_str();
            let policy = store.load_profile(id(&scope, "profileId")?)?.openai_policy;
            for row in rows.iter_mut().filter(|row| row["isGroup"] == false) {
                let name = row["name"].as_str().unwrap_or_default();
                row["eligible"] = if group == Some(crate::openai_stability::GROUP) {
                    row["eligible"]
                        .as_bool()
                        .map(|budget| {
                            budget
                                && policy.enabled
                                && crate::node_metadata::eligible(name)
                                && policy.selected_nodes.iter().any(|n| n.name == name)
                        })
                        .into()
                } else if let Some(group) = group {
                    json!(
                        crate::node_selection::validate_choice(&raw["proxies"][group], name)
                            .is_ok()
                    )
                } else {
                    Value::Null
                };
            }
            let (mut page, cursor) = page(app, call, scope.clone(), rows)?;
            let (mut groups, mut nodes) = (Vec::new(), Vec::new());
            for mut row in page.drain(..) {
                let is_group = row["isGroup"] == true;
                row.as_object_mut()
                    .expect("projected row")
                    .remove("isGroup");
                if is_group {
                    groups.push(row);
                } else {
                    nodes.push(row);
                }
            }
            Ok((
                json!({"scope":scope,"groups":groups,"nodes":nodes,"nextCursor":cursor}),
                "verified",
            ))
        }
        "serylane_node_select" | "serylane_node_auto" => {
            let scope = &a["scope"];
            let run = checked_scope(app, scope)?;
            let (pid, revision, mode) = scope_ids(scope)?;
            let group = text(a, "group")?;
            let node = a["node"].as_str();
            let r = crate::node_selection::select_guarded(
                app,
                group,
                node,
                pid,
                revision,
                mode,
                Some(run),
            )
            .await?;
            let receipt = serde_json::to_value(r).map_err(|_| unavailable())?;
            let receipt = json!({"writeState":receipt["writeState"].as_str(),"group":receipt["group"].as_str(),
                "groupType":receipt["groupType"].as_str(),"now":receipt["now"].as_str(),"fixed":receipt["fixed"].as_str(),
                "manualNode":receipt["manualNode"].as_str()});
            let same = checked_scope(app, scope).is_ok();
            if let Some(node) = node {
                let effective = if same {
                    receipt["now"].as_str().map(|now| now == node)
                } else {
                    None
                };
                Ok((
                    json!({"receipt":receipt,"effective":effective}),
                    if effective == Some(true) {
                        "verified"
                    } else {
                        "unknown"
                    },
                ))
            } else {
                let verified = same
                    && receipt["writeState"] == "accepted"
                    && receipt["fixed"].is_null()
                    && receipt["manualNode"].is_null()
                    && receipt["now"].is_string();
                Ok((
                    json!({"receipt":receipt,"autoRestored":if verified{Some(true)}else{None},"effectiveNode":receipt["now"]}),
                    if verified { "verified" } else { "unknown" },
                ))
            }
        }
        "serylane_node_latency" => {
            let scope = &a["scope"];
            checked_scope(app, scope)?;
            // Keep existing guard across the membership check and probe; a
            // second owner mutation cannot change the actual test target.
            let _permit = crate::user_rules::acquire_configuration(app)?;
            checked_scope(app, scope)?;
            let settings = store.settings()?;
            let api = crate::mihomo_api::MihomoApiClient::new(&settings)?;
            let payload = api.proxies().await?;
            let map = payload["proxies"].as_object().ok_or_else(unavailable)?;
            let name = a["node"]
                .as_str()
                .or_else(|| a["group"].as_str())
                .ok_or_else(invalid)?;
            let target = map.get(name).ok_or_else(not_found)?;
            let timeout = a["timeoutMs"].as_u64().unwrap_or(5000);
            let measurements = if a.get("group").is_some() {
                let members = target["all"].as_array().ok_or_else(invalid)?;
                if members.is_empty() || members.len() > 100 {
                    return Err(unavailable());
                }
                let result = api
                    .group_delay(
                        name,
                        "https://www.gstatic.com/generate_204",
                        timeout as u32,
                        Some("204"),
                    )
                    .await?;
                let result = result.as_object().ok_or_else(unavailable)?;
                members.iter().filter_map(Value::as_str).map(|name|{
                    let delay=result.get(name).and_then(Value::as_u64).filter(|&n|n>0);
                    json!({"name":name,"state":if delay.is_some(){"passed"}else{"unavailable"},"delayMs":delay,"observedAt":Utc::now()})
                }).collect::<Vec<_>>()
            } else {
                if target["all"].is_array() {
                    return Err(invalid());
                }
                let (state, delay) = api.mcp_latency_probe(name, timeout).await;
                vec![json!({"name":name,"state":state,"delayMs":delay,"observedAt":Utc::now()})]
            };
            checked_scope(app, scope)?;
            let verification = if measurements.iter().all(|m| m["state"] == "unavailable") {
                "unknown"
            } else {
                "verified"
            };
            Ok((
                json!({"measurements":measurements,"scope":scope}),
                verification,
            ))
        }
        "serylane_node_test_start" => {
            let scope = &a["scope"];
            let run = checked_scope(app, scope)?;
            let (pid, rev, mode) = scope_ids(scope)?;
            let kind = if a["kind"] == "ai_health" {
                crate::node_test::Kind::Ai
            } else {
                crate::node_test::Kind::Manual
            };
            let snap = crate::node_test::start_kind_guarded(
                app.clone(),
                pid,
                rev,
                mode,
                kind,
                Some(run),
                true,
            )
            .await?;
            Ok((
                json!({"operationId":operation_id,"taskId":snap.id,"scope":scope,"phase":snap.phase,"expectedNodeCount":snap.nodes.len()}),
                "pending",
            ))
        }
        "serylane_network_mode_save" => {
            let _permit = crate::user_rules::acquire_configuration(app)?;
            verify_network_state(app, text(a, "expectedState")?).await?;
            let state = app.state::<MihomoRuntime>();
            let phase = state.status(Some(app)).phase;
            if !matches!(
                phase,
                RuntimePhase::Stopped | RuntimePhase::Uninitialized | RuntimePhase::Crashed
            ) {
                return Err(conflict());
            }
            let mode = decode(&a["mode"])?;
            tun_ready(app, mode).await?;
            app.state::<crate::session_resume::SessionResumeManager>()
                .cancel_pending(app);
            crate::set_network_mode_with_permit(app, &state, mode).await?;
            let helper = crate::read_tun_helper_status().await.ok();
            Ok((
                json!({"savedMode":store.settings()?.network_mode,"phase":phase,"requiresStart":true,"helperState":helper.map(|h|h.state)}),
                "configured",
            ))
        }
        "serylane_proxy_start" | "serylane_proxy_stop" | "serylane_proxy_switch" => {
            let expected = text(a, "expectedState")?.to_owned();
            verify_network_state(app, &expected).await?;
            let previous = store.settings()?.network_mode;
            let desired_before = store.state()?.desired_running;
            let (request, start_scope, interruption) = match call.name.as_str() {
                "serylane_proxy_start" => {
                    tun_ready(app, previous).await?;
                    (
                        Request::Start { mode: None },
                        Some((
                            id(a, "profileId")?,
                            id(a, "revisionId")?,
                            id(a, "modeRevision")?,
                        )),
                        false,
                    )
                }
                "serylane_proxy_stop" => (Request::Stop { mode: None }, None, true),
                _ => {
                    let mode = decode(&a["mode"])?;
                    tun_ready(app, mode).await?;
                    (
                        Request::Switch { mode },
                        None,
                        a["allowInterruption"] == true,
                    )
                }
            };
            let execution = proxy_control::execute_guarded(
                app,
                request,
                Some(ExternalGuard {
                    expected_state: expected,
                    start_scope,
                    allow_interruption: interruption,
                }),
            )
            .await;
            let (snap, restored) = match execution {
                Ok(snap) => snap,
                Err(error) => {
                    let mut failure = Failure::from(error);
                    // The existing stop transaction records intent before
                    // cleanup. A successful intent write with later failure
                    // is partial, not a retryable or completed stop.
                    if call.name == "serylane_proxy_stop"
                        && failure.outcome == "unknown"
                        && desired_before
                        && store.state().is_ok_and(|state| !state.desired_running)
                    {
                        failure.outcome = "partial";
                    }
                    return Err(failure);
                }
            };
            let state = store.state()?;
            let settings = store.settings()?;
            let runtime = app.state::<MihomoRuntime>().status(Some(app));
            let verified = snap.network.state != "checking";
            let ingress = match snap.network.state {
                "closed" => "stopped",
                "local_only" => "local_only",
                "system_proxy" => "system_proxy",
                "tun" => "tun",
                _ => "unknown",
            };
            let stopped = ingress == "stopped" && !state.desired_running && state.clean_shutdown;
            let verification = if call.name == "serylane_proxy_stop" && !stopped {
                "unknown"
            } else if call.name == "serylane_proxy_switch" && ingress == "stopped" {
                "configured"
            } else if verified && ingress != "unknown" {
                "verified"
            } else {
                "unknown"
            };
            let mut result = json!({"previousMode":previous,"networkMode":settings.network_mode,"phase":runtime.phase,"runtimePhase":runtime.phase,
                "desiredRunning":state.desired_running,"ingress":ingress,"cleanupVerified":if call.name=="serylane_proxy_stop"{Some(stopped)}else{None},
                "runtime":{"phase":runtime.phase,"running":runtime.phase==RuntimePhase::Running},
                "network":{"mode":settings.network_mode,"systemProxyActive":snap.network.system_proxy_active,"tunActive":snap.network.tun_active},
                "verification":verification,
                "systemProxyRestored":if call.name=="serylane_proxy_stop"&&previous==NetworkMode::SystemProxy{Some(stopped)}else{None},
                "controllerReady":if runtime.phase==RuntimePhase::Running{Some(crate::mihomo_api::MihomoApiClient::new(&settings)?.wait_ready(Duration::from_secs(2)).await.is_ok())}else{None},
                "feedbackPhase":app.state::<crate::connection_feedback::ConnectionFeedback>().snapshot().phase});
            if matches!(request, Request::Switch { .. }) {
                result["restored"] = json!(restored);
            }
            Ok((result, verification))
        }
        "serylane_tun_status" => {
            let helper =
                crate::tun_helper_status(app.clone(), app.state::<MihomoRuntime>()).await?;
            let mode = store.settings()?;
            let ingress = if running(app).is_ok() {
                Some(crate::domain_routing::proxy_ingress(app, &mode).await)
            } else {
                let phase = app.state::<MihomoRuntime>().status(Some(app)).phase;
                Some(
                    if matches!(
                        phase,
                        RuntimePhase::Stopped | RuntimePhase::Uninitialized | RuntimePhase::Crashed
                    ) {
                        crate::domain_routing::ingress::IngressState::Stopped
                    } else {
                        crate::domain_routing::ingress::IngressState::Unknown
                    },
                )
            };
            Ok((
                json!({"supported":helper.supported,"state":helper.state,"permissionNeeded":helper.supported&&!helper.ready(),
                "helperVersion":helper.helper_version,"runtimeRunning":helper.runtime_running,"ingress":ingress}),
                "not_applicable",
            ))
        }
        "serylane_set_routing_mode" => {
            let pid = id(a, "profileId")?;
            let details = crate::set_profile_routing_mode_guarded(
                app.clone(),
                app.state::<MihomoRuntime>(),
                pid,
                decode(&a["mode"])?,
                Some(id(a, "expectedRevision")?),
                approved_etag,
            )
            .await?;
            let verification = if store.state()?.active_profile_id == Some(pid) {
                config_verification(app).await
            } else {
                "configured"
            };
            let effective = if store.state()?.active_profile_id != Some(pid) {
                Some(false)
            } else {
                crate::domain_routing::verified_state(app)
                    .await
                    .ok()
                    .and_then(|s| {
                        if !s.document.enabled {
                            Some(false)
                        } else {
                            match route(s)["verification"].as_str() {
                                Some("verified") => Some(true),
                                _ => None,
                            }
                        }
                    })
            };
            Ok((
                json!({"mode":details.profile.routing_mode,"profileId":pid,"revisionId":details.profile.active_revision_id,
                "verification":verification,"domainRouteEffective":effective}),
                verification,
            ))
        }
        "serylane_set_proxy_mode" => {
            let result = crate::manual_outbound::set(
                app,
                decode(&a["mode"])?,
                id(a, "expectedRevision")?,
                true,
            )
            .await?;
            let verification = config_verification(app).await;
            Ok((
                json!({"mode":result.mode,"modeRevision":result.revision,"activeProfileId":result.active_profile_id,
                "legacySelection":result.legacy_selection,"verification":verification}),
                verification,
            ))
        }
        "serylane_domain_route_status"
        | "serylane_domain_route_save"
        | "serylane_domain_route_apply" => {
            let snap = match call.name.as_str() {
                "serylane_domain_route_status" => {
                    crate::domain_routing::verified_state(app).await?
                }
                "serylane_domain_route_save" => {
                    crate::domain_routing::save_domain_route(
                        app.clone(),
                        decode(&a["policy"])?,
                        number(a, "expectedRevision")?,
                    )
                    .await?
                }
                _ => {
                    proxy_control::apply_route(
                        app,
                        proxy_control::RouteIntent {
                            enabled: a["enabled"] == true,
                            expected_revision: number(a, "expectedRevision")?,
                            profile_id: decode(&a["profileId"])?,
                            profile_revision: decode(&a["profileRevision"])?,
                            confirmed: true,
                        },
                    )
                    .await?
                }
            };
            let v = route(snap);
            let verification = if call.name == "serylane_domain_route_save" {
                "configured"
            } else {
                route_verification(&v)
            };
            Ok((v, verification))
        }
        "serylane_user_rules_list" => {
            if a["view"] == "user" {
                let snapshot = crate::user_rules::get(app)?;
                let (items, cursor) = page(
                    app,
                    call,
                    json!(snapshot.revision),
                    snapshot.rules.iter().map(|r| json!(r)).collect(),
                )?;
                Ok((
                    json!({"revision":snapshot.revision,"items":items,"history":snapshot.history,"targets":snapshot.targets,
                    "routingMode":snapshot.routing_mode,"nextCursor":cursor}),
                    "not_applicable",
                ))
            } else {
                let (scope, _) = live_scope(app)?;
                let result = crate::get_rules(app.clone()).await?;
                let rows=result["rules"].as_array().ok_or_else(unavailable)?.iter().map(|r|json!({"type":r["type"].as_str(),"payload":r["payload"].as_str(),"target":r["proxy"].as_str()})).collect();
                checked_scope(app, &scope)?;
                let (items, cursor) = page(app, call, scope.clone(), rows)?;
                Ok((
                    json!({"items":items,"source":"controller","scope":scope,"nextCursor":cursor}),
                    "verified",
                ))
            }
        }
        "serylane_user_rules_validate" => {
            let result = crate::user_rules::validate(app, allowed_rules(&a["rules"])?).await?;
            Ok((
                json!({"valid":result.valid,"errors":result.errors.iter().map(|message| rule_issue("RULE_VALIDATION_ERROR", message)).collect::<Vec<_>>(),
                "warnings":result.warnings.iter().map(|message| rule_issue("RULE_VALIDATION_WARNING", message)).collect::<Vec<_>>(),"normalizedRules":result.normalized_rules}),
                "not_applicable",
            ))
        }
        "serylane_user_rules_save" | "serylane_user_rules_rollback" => {
            let result = if call.name == "serylane_user_rules_save" {
                crate::user_rules::save(
                    app,
                    allowed_rules(&a["rules"])?,
                    number(a, "expectedRevision")?,
                )
                .await?
            } else {
                crate::user_rules::rollback(
                    app,
                    text(a, "revisionId")?,
                    number(a, "expectedRevision")?,
                )
                .await?
            };
            let verification = config_verification(app).await;
            let mut result = rules_state(result);
            result["verification"] = json!(verification);
            Ok((result, verification))
        }
        "serylane_diagnostics" => {
            let checks = a["checks"].as_array().cloned().unwrap_or_else(|| {
                vec![
                    json!("local_proxy"),
                    json!("controller"),
                    json!("http_proxy"),
                    json!("network_safety"),
                ]
            });
            let mut results = Vec::new();
            let scope = live_scope(app).ok().map(|s| s.0);
            for check in checks {
                let name = check.as_str().ok_or_else(invalid)?;
                if scope.is_none() || live_scope(app).ok().map(|s| s.0) != scope {
                    results.push(json!({"stage":name,"state":"unavailable","success":null,"detailCode":"CORE_UNAVAILABLE"}));
                    continue;
                }
                if name == "network_safety" {
                    // Existing product diagnostic has a fixed probe set and
                    // never starts or switches a proxy.
                    let result = crate::run_network_safety_check(app.clone()).await;
                    results.push(json!({"stage":name,"state":if result.is_ok(){"observed"}else{"unavailable"},
                        "success":result.ok().map(|r|r.success),"detailCode":"NETWORK_SAFETY"}));
                } else {
                    let result =
                        crate::run_connectivity_diagnostic_step(app.clone(), decode(&check)?)
                            .await?;
                    results.push(json!({"stage":name,"state":if result.success{"passed"}else{"failed"},"success":result.success,
                        "latencyMs":result.latency_ms,"detailCode":if result.success{"OK"}else{"CHECK_FAILED"}}));
                }
            }
            Ok((
                json!({"checks":results,"scope":scope,"checkedAt":Utc::now()}),
                "not_applicable",
            ))
        }
        "serylane_traffic" => {
            let snap = app
                .state::<crate::traffic_monitor::GlobalTrafficMonitor>()
                .snapshot();
            let available =
                snap.enabled && snap.sampled_at.is_some() && !snap.interfaces.is_empty();
            if !available {
                return Err(unavailable());
            }
            Ok((
                json!({"uploadBytesPerSecond":snap.upload_bytes_per_second,"downloadBytesPerSecond":snap.download_bytes_per_second,
                "observedAt":snap.sampled_at,"source":"system_interfaces","available":true}),
                "not_applicable",
            ))
        }
        _ => Err(invalid()),
    }
}
pub(super) async fn dispatch(
    app: &AppHandle,
    session: Uuid,
    id: Uuid,
    call: &Call,
    context: ApprovalContext,
) -> Reply {
    if !crate::lifecycle::PROCESS_LIFECYCLE.admitting() {
        return Reply::unavailable(id);
    }
    if let Err(error) = validate_preconditions(app, &call.name, &call.arguments).await {
        return error.response(id);
    }
    // Require the secret inventory *before* dispatch, and check again after a
    // new subscription/configuration commit before allowing any data out.
    let Ok(mut secrets) = load_secrets(app).await else {
        return code(id, "CAPABILITY_UNAVAILABLE");
    };
    if let Some(url) = &context.subscription {
        secrets.url(url);
    }
    let mut resolved = call.clone();
    if call.name.starts_with("serylane_node") {
        let salt = app.state::<Owner>().salt;
        secrets.node_salt = Some(salt);
        if secrets.external_providers {
            if let Err(error) = resolve_node_references(app, &mut resolved, salt).await {
                return error.response(id);
            }
        }
    }
    match run(app, session, id, &resolved, context).await {
        Ok((mut result, verification)) => {
            let Ok(latest) = load_secrets(app).await else {
                return Reply::error(id, "RESULT_UNKNOWN", "projection", "unknown");
            };
            secrets.external_providers |= latest.external_providers;
            secrets.values.extend(latest.values);
            if let Some(source) = crate::mcp_contract::read_source(&call.name) {
                result["source"] = result
                    .get("source")
                    .cloned()
                    .unwrap_or_else(|| json!(source));
                if result.get("scope").is_none() {
                    result["scope"] = match call
                        .arguments
                        .get("profileId")
                        .or_else(|| result.get("profileId"))
                    {
                        Some(id) => {
                            json!({"profileId":id,"revisionId":result.get("profileRevision")})
                        }
                        None => json!({}),
                    };
                }
            }
            secrets.redact(&mut result);
            Reply::success(id, result, verification)
        }
        Err(error) => error.response(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn historical_and_dynamic_credentials_are_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let store = AppStorage::from_root(dir.path().into()).unwrap();
        let profile = store
            .create_profile(
                "test".into(),
                ProfileSource::Inline {
                    label: "test".into(),
                },
            )
            .unwrap();
        let old = "password: old-fixture
proxy-providers: {vendor: {type: http}}";
        store
            .save_revision(
                profile.id,
                old,
                old,
                None,
                Default::default(),
                Default::default(),
            )
            .unwrap();
        let inventory = Secrets::inventory(&store).unwrap();
        let mut view =
            json!({"items":[{"note":"contains old-fixture","name":"external-dynamic-token"}]});
        inventory.redact(&mut view);
        assert_eq!(
            view,
            json!({"items":[{"note":"[redacted]","name":"[redacted]"}]})
        );
        assert!(inventory.values.iter().any(|v| v == "old-fixture"));
        let salt = Uuid::new_v4();
        let mut inventory = inventory;
        inventory.node_salt = Some(salt);
        let mut row = json!({"name":"external-dynamic-token","members":["external-dynamic-token"]});
        inventory.redact(&mut row);
        assert_eq!(row["name"], node_reference(salt, "external-dynamic-token"));
        assert_eq!(row["members"][0], row["name"]);
    }

    #[test]
    fn rollback_outcome_survives_both_error_adapters() {
        for (files, core, restored, outcome) in [
            (true, Some(true), true, "rolled_back"),
            (true, Some(false), false, "partial"),
            (false, Some(true), false, "partial"),
            (false, None, false, "partial"),
        ] {
            let error = AppError::Rollback {
                cause: Box::new(AppError::Config("fixture-secret".into())),
                status: core.map_or_else(
                    || RollbackStatus::files(files),
                    |ok| RollbackStatus::core(ok, Some(files)),
                ),
            };
            for failure in [Failure::from(error.dto()), Failure::from(error)] {
                let reply = failure.response(Uuid::new_v4());
                assert_eq!(reply.payload["outcome"], outcome);
                assert_eq!(reply.payload["rollback"]["restored"], restored);
                assert_eq!(reply.payload["rollback"]["filesRestored"], files);
                assert_eq!(reply.payload["rollback"]["coreRestored"], json!(core));
                assert!(!reply.payload.to_string().contains("fixture-secret"));
                assert!(reply.valid_for("serylane_user_rules_save"));
            }
        }
    }

    #[test]
    fn fake_controller_and_credentials_are_projected_not_serialized() {
        let mut secrets = Secrets::default();
        secrets.url("https://example.invalid/sub?token=subscription-fake-secret");
        secrets.add("controller-fake-secret");
        secrets.yaml(&serde_yaml::from_str("proxies:\n  - name: fake\n    password: node-fake-secret\n    uuid: uuid-fake-secret\n").unwrap(),false);
        let mut value = json!({"items":[{"name":"subscription-fake-secret"},{"name":"node-fake-secret"},{"name":"controller-fake-secret"},{"name":"uuid-fake-secret"},{"name":"healthy node"}]});
        secrets.redact(&mut value);
        let string = value.to_string();
        for fixture in [
            "subscription-fake-secret",
            "node-fake-secret",
            "controller-fake-secret",
            "uuid-fake-secret",
        ] {
            assert!(!string.contains(fixture));
        }
        assert!(string.contains("healthy node"));
    }
    #[tokio::test]
    async fn fake_loopback_core_projection_uses_only_allowed_fields_and_no_zero_delay() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let size = stream.read(&mut request).await.unwrap();
            // The fake core authenticates only the existing internal client.
            assert!(String::from_utf8_lossy(&request[..size])
                .to_lowercase()
                .contains("authorization: bearer controller-fake-secret"));
            let body=json!({"proxies":{"group":{"type":"Selector","now":"node","all":["node"]},"node":{
                "type":"Shadowsocks","server":"secret-host.example","port":443,"password":"node-fake-secret","history":[{"delay":0}],"alive":false}}}).to_string();
            let bytes=format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
            stream.write_all(bytes.as_bytes()).await.unwrap();
        });
        let client = crate::mihomo_api::MihomoApiClient::from_endpoint(
            port,
            "controller-fake-secret".into(),
        )
        .unwrap();
        let raw = client.proxies().await.unwrap();
        let rows = node_rows(&raw, Some("group")).unwrap();
        let stored = json!(rows);
        assert_eq!(stored.as_array().unwrap().len(), 2);
        assert_eq!(stored[1]["delayMs"], Value::Null);
        for secret in [
            "controller-fake-secret",
            "node-fake-secret",
            "secret-host.example",
            "password",
            "server",
        ] {
            assert!(!stored.to_string().contains(secret));
        }
        server.await.unwrap();
        assert!(node_rows(&json!({"proxies":null}), None).is_err());
    }
}
