//! Local broker lives only in the Tauri owner. Transport has no generic invoke.
mod adapter;
use crate::{
    error::{AppError, AppErrorDto},
    mcp_contract::{self, Call, Level, Reply},
    mcp_transport,
    storage::{self, AppStorage},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, WebviewWindow};
use uuid::Uuid;

const SESSION_TTL: Duration = Duration::from_secs(1800);
const APPROVAL_TTL: Duration = Duration::from_secs(120);
const MAX_SESSIONS: usize = 8;
const MAX_PENDING: usize = 32;
const MAX_RECEIPTS: usize = 2048;
const MAX_ACTIVE: usize = 4;

struct Pairing {
    created: Instant,
    approved: bool,
    last_call: Option<Instant>,
}
struct Pending {
    session: Uuid,
    digest: String,
    tool: String,
    preview: Value,
    created: Instant,
    reference: Option<Uuid>,
    profile_etag: Option<String>,
}
struct SubscriptionRef {
    session: Uuid,
    created: Instant,
    url: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Receipt {
    request_id: Uuid,
    tool: String,
    session: Uuid,
    digest: String,
    created_at: chrono::DateTime<Utc>,
    phase: String,
    verification: String,
    #[serde(default)]
    outcome: String,
    error_code: Option<String>,
    task_id: Option<Uuid>,
    #[serde(skip)]
    response: Option<Reply>,
}
impl Receipt {
    fn valid_history(&self, key: Uuid, tools: &[mcp_contract::Tool]) -> bool {
        self.request_id == key
            && tools
                .iter()
                .any(|t| t.name == self.tool && t.level != Level::Read)
            && self.digest.len() == 64
            && self.digest.bytes().all(|b| b.is_ascii_hexdigit())
            && matches!(
                self.phase.as_str(),
                "running" | "task_running" | "completed" | "failed" | "unknown" | "cancelled"
            )
            && matches!(
                self.verification.as_str(),
                "pending" | "unknown" | "configured" | "verified" | "not_applicable"
            )
            && matches!(
                self.outcome.as_str(),
                "" | "pending"
                    | "completed"
                    | "unknown"
                    | "not_applied"
                    | "partial"
                    | "rolled_back"
            )
            && self.error_code.as_ref().is_none_or(|code| {
                matches!(
                    code.as_str(),
                    "AUTH_REQUIRED"
                        | "FORBIDDEN"
                        | "INVALID_INPUT"
                        | "STATE_CONFLICT"
                        | "NOT_FOUND"
                        | "IO_ERROR"
                        | "SUBSCRIPTION_ERROR"
                        | "UPDATE_ERROR"
                        | "CONFIG_ERROR"
                        | "CORE_ERROR"
                        | "NETWORK_CHECK_FAILED"
                        | "PLATFORM_ERROR"
                        | "TUN_START_FAILED"
                        | "CAPABILITY_UNAVAILABLE"
                        | "RESULT_UNKNOWN"
                        | "BUSY"
                        | "DEADLINE"
                        | "UNAVAILABLE"
                )
            })
    }
    fn terminal(&self) -> bool {
        !matches!(self.phase.as_str(), "running" | "task_running")
    }
    fn status(&self) -> Reply {
        if let Some(response) = &self.response {
            // A tool repeat returns exactly the receipt rather than executing
            // another write (even if its response was lost).
            return response.clone();
        }
        Reply::success(self.request_id, self.status_value(), &self.verification)
    }
    fn status_value(&self) -> Value {
        json!({"phase":self.phase,"sequence":if self.terminal(){2}else{1},
            "terminal":self.terminal(),"canCancel":false,"verification":self.verification,
            "outcome":if self.outcome.is_empty(){"unknown"}else{&self.outcome},
            "errorCode":self.error_code,"taskId":self.task_id})
    }
}

#[derive(Default)]
struct State {
    enabled: bool,
    ready: bool,
    ledger_healthy: bool,
    ledger_path: Option<PathBuf>,
    sessions: BTreeMap<Uuid, Pairing>,
    pending: BTreeMap<Uuid, Pending>,
    subscriptions: BTreeMap<Uuid, SubscriptionRef>,
    receipts: BTreeMap<Uuid, Receipt>,
}
impl State {
    fn purge(&mut self) {
        self.sessions
            .retain(|_, p| p.created.elapsed() < SESSION_TTL);
        self.pending.retain(|_, p| {
            p.created.elapsed() < APPROVAL_TTL && self.sessions.contains_key(&p.session)
        });
        self.subscriptions.retain(|_, p| {
            p.created.elapsed() < APPROVAL_TTL && self.sessions.contains_key(&p.session)
        });
    }
    fn persist(&mut self) -> bool {
        if let Some(path) = self.ledger_path.as_ref() {
            if storage::write_json_atomic(path, &self.receipts).is_ok() {
                return true;
            }
        }
        self.ledger_healthy = false;
        false
    }
    fn revoke(&mut self) {
        self.sessions.clear();
        self.pending.clear();
        self.subscriptions.clear();
    }
    fn load(&mut self, path: PathBuf) {
        self.ledger_path = Some(path.clone());
        let read = || -> Result<BTreeMap<Uuid, Receipt>, ()> {
            match std::fs::metadata(&path) {
                Ok(meta) if meta.len() <= 4 * 1024 * 1024 => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
                _ => return Err(()),
            }
            let bytes = std::fs::read(path).map_err(|_| ())?;
            let receipts: BTreeMap<Uuid, Receipt> =
                serde_json::from_slice(&bytes).map_err(|_| ())?;
            let tools = mcp_contract::tools();
            if receipts.len() > MAX_RECEIPTS
                || receipts
                    .iter()
                    .any(|(id, receipt)| !receipt.valid_history(*id, &tools))
            {
                return Err(());
            }
            Ok(receipts)
        };
        if let Ok(receipts) = read() {
            self.receipts = receipts;
            for receipt in self.receipts.values_mut() {
                if !receipt.terminal() {
                    receipt.phase = "unknown".into();
                    receipt.error_code = Some("RESULT_UNKNOWN".into());
                    receipt.verification = "unknown".into();
                    receipt.outcome = "unknown".into();
                }
            }
            self.ledger_healthy = self.persist();
        }
    }
}

pub(crate) struct Owner {
    state: Mutex<State>,
    salt: Uuid,
}
impl Default for Owner {
    fn default() -> Self {
        Self {
            state: Mutex::new(State::default()),
            salt: Uuid::new_v4(),
        }
    }
}
impl Owner {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn hash(value: &Value) -> String {
    let mut canonical = value.clone();
    canonical.sort_all_objects();
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&canonical).unwrap_or_default())
    )
}
fn digest(call: &Call) -> String {
    let mut params = call.arguments.clone();
    if let Some(p) = params.as_object_mut() {
        p.remove("approvalRef");
    }
    hash(&json!([call.name, params]))
}
fn code(id: Uuid, code: &str) -> Reply {
    let message = match code {
        "AUTH_REQUIRED" => "Authorize this bounded request in Serylane Settings > MCP.",
        "FORBIDDEN" => "This local session or operation is not authorized.",
        "BUSY" => "The owner is busy or its bounded request capacity was reached.",
        "ID_REUSE" => "The request ID was already used with different arguments.",
        "INVALID_INPUT" => "Unknown tool or invalid arguments.",
        "STATE_CONFLICT" => "The expected state is no longer current. Read it again.",
        "NOT_FOUND" => "The requested operation or resource is unavailable.",
        "CAPABILITY_UNAVAILABLE" => {
            "The requested capability is unavailable in the current owner state."
        }
        _ => "The operation could not be admitted.",
    };
    Reply::error(id, code, "admission", "not_applied", message)
}
fn ui_guard(window: &WebviewWindow) -> Result<(), &'static str> {
    if window.label() != "main"
        || !window.is_visible().unwrap_or(false)
        || !crate::lifecycle::PROCESS_LIFECYCLE.admitting()
    {
        return Err("MCP authorization requires the visible Serylane main window.");
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn mcp_ui_state(window: WebviewWindow, app: AppHandle) -> Result<Value, &'static str> {
    ui_guard(&window)?;
    let owner = app.state::<Owner>();
    let mut state = owner.state();
    state.purge();
    Ok(
        json!({"ready":state.ready,"enabled":state.enabled,"ledgerHealthy":state.ledger_healthy,
        "sessions":state.sessions.iter().map(|(id,p)|json!({"id":id,"approved":p.approved})).collect::<Vec<_>>(),
        "pending":state.pending.iter().map(|(id,p)|json!({"requestId":id,"digest":p.digest,"session":p.session,"tool":p.tool,"preview":p.preview,"approved":p.reference.is_some()})).collect::<Vec<_>>()}),
    )
}
#[tauri::command]
pub(crate) fn mcp_ui_enable(
    window: WebviewWindow,
    app: AppHandle,
    enabled: bool,
) -> Result<(), &'static str> {
    ui_guard(&window)?;
    let owner = app.state::<Owner>();
    let mut state = owner.state();
    if enabled && (!state.ready || !state.ledger_healthy) {
        return Err("MCP broker or receipts unavailable.");
    }
    state.enabled = enabled;
    if !enabled {
        state.revoke();
    }
    Ok(())
}
#[tauri::command]
pub(crate) fn mcp_ui_pair(
    window: WebviewWindow,
    app: AppHandle,
    session: Uuid,
    approved: bool,
) -> Result<(), &'static str> {
    ui_guard(&window)?;
    let owner = app.state::<Owner>();
    let mut state = owner.state();
    state.purge();
    if !state.enabled {
        return Err("MCP disabled.");
    }
    if approved {
        state
            .sessions
            .get_mut(&session)
            .ok_or("Pairing expired.")?
            .approved = true;
    } else {
        state.sessions.remove(&session);
        state.purge();
    }
    Ok(())
}
#[tauri::command]
pub(crate) async fn mcp_ui_approve(
    window: WebviewWindow,
    app: AppHandle,
    request_id: Uuid,
    digest: String,
    approved: bool,
) -> Result<(), &'static str> {
    ui_guard(&window)?;
    let profile_etag = if approved {
        let (tool, preview) = {
            let owner = app.state::<Owner>();
            let mut state = owner.state();
            state.purge();
            let p = state
                .pending
                .get(&request_id)
                .filter(|p| p.digest == digest)
                .ok_or("Request expired or changed.")?;
            (p.tool.clone(), p.preview.clone())
        };
        // Revisions from the user's preview must still be valid when the
        // user approves it. Each mutating service checks again at execution.
        adapter::validate_preconditions(&app, &tool, &preview)
            .await
            .map_err(|_| "Request state changed; refresh and submit a new request.")?;
        adapter::approval_profile_etag(&app, &tool, &preview)
            .map_err(|_| "Profile metadata unavailable.")?
    } else {
        None
    };
    ui_guard(&window)?;
    let owner = app.state::<Owner>();
    let mut state = owner.state();
    state.purge();
    if !state.enabled {
        return Err("MCP disabled.");
    }
    if approved {
        let pending = state
            .pending
            .get_mut(&request_id)
            .filter(|p| p.digest == digest)
            .ok_or("Request expired or changed.")?;
        if pending.reference.is_none() {
            pending.reference = Some(Uuid::new_v4());
            pending.profile_etag = profile_etag;
        }
    } else if state
        .pending
        .get(&request_id)
        .is_some_and(|p| p.digest == digest)
    {
        state.pending.remove(&request_id);
    }
    Ok(())
}
#[tauri::command]
pub(crate) fn mcp_ui_register_subscription(
    window: WebviewWindow,
    app: AppHandle,
    session: Uuid,
    url: String,
) -> Result<Uuid, &'static str> {
    ui_guard(&window)?;
    if url.len() > 8192 || crate::subscription::validate_public_url(&url).is_err() {
        return Err("Only public HTTPS subscription providers are permitted.");
    }
    let owner = app.state::<Owner>();
    let mut state = owner.state();
    state.purge();
    if !state.enabled
        || !state.sessions.get(&session).is_some_and(|p| p.approved)
        || state.subscriptions.len() >= MAX_PENDING
    {
        return Err("An approved local session is required.");
    }
    let id = Uuid::new_v4();
    state.subscriptions.insert(
        id,
        SubscriptionRef {
            session,
            created: Instant::now(),
            url,
        },
    );
    Ok(id)
}

pub(crate) fn start(app: AppHandle, storage: &AppStorage) {
    app.state::<Owner>().state().load(storage.mcp_ledger_path());
    tauri::async_runtime::spawn(async move {
        let Ok(mut listener) = mcp_transport::Listener::bind().await else {
            return;
        };
        app.state::<Owner>().state().ready = true;
        let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(MAX_SESSIONS));
        loop {
            let stream = match listener.accept().await {
                Ok(stream) => stream,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            let Ok(permit) = permits.clone().try_acquire_owned() else {
                continue;
            };
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let _permit = permit;
                let session = Uuid::new_v4();
                let mut stream = tokio::io::BufReader::new(stream);
                let end = tokio::time::Instant::now() + SESSION_TTL;
                // Each connection has its own unforgeable broker identity.
                while let Ok(Ok(Some(frame))) =
                    tokio::time::timeout_at(end, mcp_transport::read_frame(&mut stream)).await
                {
                    let reply = match serde_json::from_slice::<Call>(&frame) {
                        Ok(call) => {
                            let name = call.name.clone();
                            let id = call.request_id();
                            let reply = handle(&app, session, call).await;
                            if !reply.is_error
                                && !mcp_contract::validate_output(&name, &reply.payload)
                            {
                                Reply::error(
                                    id,
                                    "RESULT_UNKNOWN",
                                    "projection",
                                    "unknown",
                                    "Owner result did not satisfy the tool contract.",
                                )
                            } else {
                                reply
                            }
                        }
                        Err(_) => code(Uuid::new_v4(), "INVALID_INPUT"),
                    };
                    if !matches!(
                        tokio::time::timeout(
                            Duration::from_secs(3),
                            mcp_transport::write_frame(stream.get_mut(), &reply),
                        )
                        .await,
                        Ok(Ok(()))
                    ) {
                        break;
                    }
                }
                let owner = app.state::<Owner>();
                let mut state = owner.state();
                state.sessions.remove(&session);
                state.purge();
            });
        }
    });
}

/// Admission returns an error, an existing receipt, or exactly one run.
/// It holds the ledger lock through durable registration; no raw inputs or
/// credentials are ever written to the ledger or emitted as audit log text.
enum Admission {
    Reply(Reply),
    Run(ApprovalContext),
}
#[derive(Default)]
pub(super) struct ApprovalContext {
    subscription: Option<String>,
    profile_etag: Option<String>,
}
fn admit(state: &mut State, session: Uuid, call: &Call, level: Level) -> Admission {
    let id = call.request_id();
    let refuse = |c| Admission::Reply(code(id, c));
    state.purge();
    if !state.enabled {
        return refuse("AUTH_REQUIRED");
    }
    if !state.sessions.contains_key(&session) && state.sessions.len() < MAX_SESSIONS {
        state.sessions.insert(
            session,
            Pairing {
                created: Instant::now(),
                approved: false,
                last_call: None,
            },
        );
    }
    let Some(pair) = state.sessions.get_mut(&session) else {
        return refuse("BUSY");
    };
    if !pair.approved {
        let mut reply = code(id, "AUTH_REQUIRED");
        reply.payload["pairingId"] = json!(session);
        return Admission::Reply(reply);
    }
    if pair
        .last_call
        .is_some_and(|last| last.elapsed() < Duration::from_millis(150))
    {
        return refuse("BUSY");
    }
    pair.last_call = Some(Instant::now());
    if level == Level::Read {
        return Admission::Run(ApprovalContext::default());
    }
    let digest = digest(call);
    if let Some(receipt) = state.receipts.get(&id) {
        if receipt.digest != digest {
            return refuse("ID_REUSE");
        }
        // The persisted receipt belongs to the local user's explicit request;
        // no new operation is run, including after reconnect/restart.
        return Admission::Reply(if receipt.session == session {
            receipt.status()
        } else {
            Reply::success(id, receipt.status_value(), &receipt.verification)
        });
    }
    if !state.ledger_healthy || state.receipts.len() >= MAX_RECEIPTS {
        return refuse("CAPABILITY_UNAVAILABLE");
    }
    if call.name != "serylane_operation_cancel"
        && state.receipts.values().filter(|r| !r.terminal()).count() >= MAX_ACTIVE
    {
        return refuse("BUSY");
    }
    if call.arguments["approvalRef"] == "request" {
        if let Some(pending) = state.pending.get(&id) {
            if pending.session != session {
                return refuse("FORBIDDEN");
            }
            if pending.digest != digest {
                return refuse("ID_REUSE");
            }
            let mut reply = code(id, "AUTH_REQUIRED");
            if let Some(reference) = pending.reference {
                reply.payload["approvalRef"] = json!(reference);
            }
            return Admission::Reply(reply);
        }
        if state.pending.len() >= MAX_PENDING {
            return refuse("BUSY");
        }
        let mut preview = call.arguments.clone();
        preview
            .as_object_mut()
            .expect("validated object")
            .remove("approvalRef");
        state.pending.insert(
            id,
            Pending {
                session,
                digest,
                tool: call.name.clone(),
                preview,
                created: Instant::now(),
                reference: None,
                profile_etag: None,
            },
        );
        return refuse("AUTH_REQUIRED");
    }
    let Some(pending) = state.pending.get(&id) else {
        return refuse("AUTH_REQUIRED");
    };
    if pending.session != session {
        return refuse("FORBIDDEN");
    }
    if pending.digest != digest {
        return refuse("ID_REUSE");
    }
    let reference = call.arguments["approvalRef"]
        .as_str()
        .and_then(|s| Uuid::parse_str(s).ok());
    if reference.is_none() || reference != pending.reference {
        return refuse("AUTH_REQUIRED");
    }
    let profile_etag = pending.profile_etag.clone();
    let subscription = if let Some(raw) = call.arguments.get("subscriptionRef") {
        let Some(reference) = raw.as_str().and_then(|s| Uuid::parse_str(s).ok()) else {
            return refuse("INVALID_INPUT");
        };
        if !state
            .subscriptions
            .get(&reference)
            .is_some_and(|p| p.session == session)
        {
            return refuse("FORBIDDEN");
        }
        state.subscriptions.remove(&reference).map(|p| p.url)
    } else {
        None
    };
    state.pending.remove(&id);
    state.receipts.insert(
        id,
        Receipt {
            request_id: id,
            tool: call.name.clone(),
            session,
            digest,
            created_at: Utc::now(),
            phase: "running".into(),
            verification: "pending".into(),
            outcome: "pending".into(),
            error_code: None,
            task_id: None,
            response: None,
        },
    );
    if !state.persist() {
        state.receipts.remove(&id);
        return refuse("CAPABILITY_UNAVAILABLE");
    }
    Admission::Run(ApprovalContext {
        subscription,
        profile_etag,
    })
}

async fn handle(app: &AppHandle, session: Uuid, call: Call) -> Reply {
    let id = call.request_id();
    let Some(tool) = mcp_contract::validate(&call.name, &call.arguments) else {
        return code(id, "INVALID_INPUT");
    };
    if !crate::lifecycle::PROCESS_LIFECYCLE.admitting() {
        return Reply::unavailable(id);
    }
    let owner = app.state::<Owner>();
    let admission = admit(&mut owner.state(), session, &call, tool.level);
    let context = match admission {
        Admission::Reply(reply) => return reply,
        Admission::Run(context) => context,
    };
    if tool.level == Level::Read {
        let budget = if matches!(
            call.name.as_str(),
            "serylane_status"
                | "serylane_nodes_list"
                | "serylane_domain_route_status"
                | "serylane_tun_status"
        ) {
            12
        } else {
            3
        };
        return match tokio::time::timeout(
            Duration::from_secs(budget),
            adapter::dispatch(app, session, id, &call, context),
        )
        .await
        {
            Ok(reply) => reply,
            Err(_) => Reply::error(
                id,
                "DEADLINE",
                "read",
                "unknown",
                "Owner read exceeded its time budget.",
            ),
        };
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let reply = adapter::dispatch(&app, session, id, &call, context).await;
        let task_id = {
            let owner = app.state::<Owner>();
            let mut state = owner.state();
            let mut task_id = None;
            if let Some(receipt) = state.receipts.get_mut(&id) {
                receipt.verification = reply.payload["verification"]
                    .as_str()
                    .unwrap_or("unknown")
                    .to_owned();
                receipt.error_code = reply.payload["code"].as_str().map(str::to_owned);
                receipt.task_id = if call.name == "serylane_node_test_start" && !reply.is_error {
                    serde_json::from_value(reply.payload["result"]["taskId"].clone()).ok()
                } else {
                    None
                };
                receipt.phase = if reply.is_error {
                    "failed"
                } else if receipt.task_id.is_some() {
                    "task_running"
                } else {
                    "completed"
                }
                .into();
                receipt.outcome = if reply.is_error {
                    reply.payload["outcome"].as_str().unwrap_or("unknown")
                } else if receipt.task_id.is_some() {
                    "pending"
                } else {
                    "completed"
                }
                .into();
                task_id = receipt.task_id;
                receipt.response = Some(reply);
            }
            let _ = state.persist();
            task_id
        };
        if let Some(task) = task_id {
            // Terminal receipts must be settled even if the original MCP host
            // never polls or disconnects. No second test is started.
            adapter::observe_node_task(&app, id, task).await;
        }
    });
    Reply::success(
        id,
        json!({"phase":"accepted","terminal":false,"canCancel":false}),
        "pending",
    )
}

pub(crate) async fn verify_network_state(
    app: &AppHandle,
    expected: &str,
) -> Result<(), AppErrorDto> {
    adapter::verify_network_state(app, expected)
        .await
        .map_err(|_| {
            AppError::Conflict("MCP network state changed; refresh before proceeding.".into()).dto()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn durable_admission_requires_actual_pairing_and_approval_and_never_replays() {
        let directory = tempfile::tempdir().unwrap();
        let mut state = State {
            enabled: true,
            ready: true,
            ..Default::default()
        };
        state.load(directory.path().join("receipts.json"));
        let session = Uuid::new_v4();
        let id = Uuid::new_v4();
        let mut call = Call {
            name: "serylane_proxy_stop".into(),
            arguments: json!({"requestId":id,"expectedState":"test","approvalRef":"request"}),
        };
        assert!(matches!(
            admit(&mut state, session, &call, Level::Disruptive),
            Admission::Reply(_)
        ));
        assert!(state.pending.is_empty());
        state.sessions.get_mut(&session).unwrap().approved = true;
        assert!(matches!(
            admit(&mut state, session, &call, Level::Disruptive),
            Admission::Reply(_)
        ));
        let reference = Uuid::new_v4();
        state.pending.get_mut(&id).unwrap().reference = Some(reference);
        state.sessions.get_mut(&session).unwrap().last_call = None;
        call.arguments["approvalRef"] = json!(reference);
        assert!(matches!(
            admit(&mut state, session, &call, Level::Disruptive),
            Admission::Run(_)
        ));
        state.sessions.get_mut(&session).unwrap().last_call = None;
        assert!(matches!(
            admit(&mut state, session, &call, Level::Disruptive),
            Admission::Reply(_)
        ));
        let mut restarted = State::default();
        restarted.load(directory.path().join("receipts.json"));
        assert_eq!(restarted.receipts[&id].phase, "unknown");
        assert!(
            !std::fs::read_to_string(directory.path().join("receipts.json"))
                .unwrap()
                .contains("test")
        );
    }
    #[test]
    fn fake_adapter_cannot_run_on_forged_expired_reused_or_revoked_approval() {
        let directory = tempfile::tempdir().unwrap();
        let mut state = State {
            enabled: true,
            ready: true,
            ..Default::default()
        };
        state.load(directory.path().join("receipts.json"));
        let session = Uuid::new_v4();
        state.sessions.insert(
            session,
            Pairing {
                created: Instant::now(),
                approved: true,
                last_call: None,
            },
        );
        let request = Uuid::new_v4();
        let mut call = Call {
            name: "serylane_node_select".into(),
            arguments: json!({"requestId":request,"scope":{"profileId":Uuid::new_v4(),"revisionId":Uuid::new_v4(),"modeRevision":Uuid::new_v4(),"runtimeIdentity":"fake-runtime"},"group":"fake-group","node":"fake-node","approvalRef":Uuid::new_v4()}),
        };
        let mut called = 0;
        let mut invoke = |state: &mut State, call: &Call| {
            if let Some(pair) = state.sessions.get_mut(&session) {
                pair.last_call = None;
            }
            match admit(state, session, call, Level::Write) {
                Admission::Run(_) => {
                    called += 1;
                    "RUN".to_owned()
                }
                Admission::Reply(r) => r.payload["code"].as_str().unwrap_or("RECEIPT").to_owned(),
            }
        };
        assert_eq!(invoke(&mut state, &call), "AUTH_REQUIRED");
        call.arguments["approvalRef"] = json!("request");
        assert_eq!(invoke(&mut state, &call), "AUTH_REQUIRED");
        let reference = Uuid::new_v4();
        state.pending.get_mut(&request).unwrap().reference = Some(reference);
        state.pending.get_mut(&request).unwrap().created = Instant::now() - APPROVAL_TTL;
        call.arguments["approvalRef"] = json!(reference);
        assert_eq!(invoke(&mut state, &call), "AUTH_REQUIRED");
        call.arguments["approvalRef"] = json!("request");
        assert_eq!(invoke(&mut state, &call), "AUTH_REQUIRED");
        state.pending.get_mut(&request).unwrap().reference = Some(reference);
        call.arguments["approvalRef"] = json!(reference);
        assert_eq!(invoke(&mut state, &call), "RUN");
        assert_eq!(invoke(&mut state, &call), "RECEIPT");
        call.arguments["node"] = json!("different-node");
        assert_eq!(invoke(&mut state, &call), "ID_REUSE");
        state.revoke();
        assert_eq!(invoke(&mut state, &call), "AUTH_REQUIRED");
        assert_eq!(called, 1);
        let ledger = std::fs::read_to_string(directory.path().join("receipts.json")).unwrap();
        for field in [
            "fake-runtime",
            "fake-group",
            "fake-node",
            "different-node",
            &reference.to_string(),
        ] {
            assert!(!ledger.contains(field));
        }
    }
}
