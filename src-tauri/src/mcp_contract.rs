//! Versioned external tool contract. No AppHandle, runtime, or storage.
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use uuid::Uuid;

pub const MAX_FRAME: usize = 1024 * 1024;
pub const PROTOCOL_VERSION: &str = "2025-11-25";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Read,
    Probe,
    Write,
    Disruptive,
}

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub level: Level,
    pub input: Value,
}

fn string(max: usize) -> Value {
    json!({"type":"string","minLength":1,"maxLength":max})
}
fn uuid() -> Value {
    json!({"type":"string","format":"uuid"})
}
fn nullable(value: Value) -> Value {
    json!({"anyOf":[value,{"type":"null"}]})
}
fn integer(min: u64, max: u64) -> Value {
    json!({"type":"integer","minimum":min,"maximum":max})
}
fn revision() -> Value {
    integer(0, 9007199254740991)
}
fn boolean() -> Value {
    json!({"type":"boolean"})
}
fn choice(values: &[&str]) -> Value {
    json!({"type":"string","enum":values})
}
fn array(items: Value, max: usize) -> Value {
    json!({"type":"array","items":items,"maxItems":max})
}
fn object(fields: Vec<(&str, Value, bool)>) -> Value {
    let required: Vec<_> = fields.iter().filter(|x| x.2).map(|x| x.0).collect();
    let properties: Map<String, Value> = fields
        .into_iter()
        .map(|(name, v, _)| (name.to_owned(), v))
        .collect();
    json!({"type":"object","additionalProperties":false,"required":required,"properties":properties})
}
fn scope() -> Value {
    object(vec![
        ("profileId", uuid(), true),
        ("revisionId", uuid(), true),
        ("modeRevision", uuid(), true),
        ("runtimeIdentity", string(256), true),
    ])
}
fn page() -> Vec<(&'static str, Value, bool)> {
    vec![
        ("pageSize", integer(1, 100), false),
        ("cursor", string(256), false),
    ]
}
fn network_mode() -> Value {
    choice(&["manual", "system_proxy", "tun"])
}
fn rules() -> Value {
    array(
        object(vec![
            ("id", string(256), true),
            ("enabled", boolean(), true),
            ("rule", string(8192), true),
            ("note", json!({"type":"string","maxLength":1024}), false),
        ]),
        1000,
    )
}
fn path() -> Value {
    choice(&["follow_core", "direct"])
}
fn tool(
    name: &'static str,
    description: &'static str,
    level: Level,
    mut fields: Vec<(&'static str, Value, bool)>,
) -> Tool {
    if level != Level::Read {
        fields.extend([
            ("requestId", uuid(), true),
            ("approvalRef", string(256), level != Level::Probe),
        ]);
    }
    let mut input = object(fields);
    if name == "serylane_node_latency" {
        input["oneOf"] = json!([{"required":["node"],"not":{"required":["group"]}},{"required":["group"],"not":{"required":["node"]}}]);
    }
    Tool {
        name,
        description,
        level,
        input,
    }
}

pub fn tools() -> Vec<Tool> {
    use Level::*;
    vec![
        tool(
            "serylane_status",
            "Read saved intent, runtime, and actual ingress separately.",
            Read,
            vec![],
        ),
        tool(
            "serylane_operation_status",
            "Read an operation receipt; never replay an unknown write.",
            Read,
            vec![("operationId", uuid(), true)],
        ),
        tool(
            "serylane_operation_cancel",
            "Request cancellation of a cancellable owned operation.",
            Write,
            vec![("operationId", uuid(), true)],
        ),
        tool(
            "serylane_list_subscriptions",
            "List subscription metadata and observations, never source URLs.",
            Read,
            page(),
        ),
        tool(
            "serylane_list_profiles",
            "List managed profiles and optional revision history.",
            Read,
            [vec![("profileId", uuid(), false)], page()].concat(),
        ),
        tool(
            "serylane_subscription_import",
            "Import a subscription registered in the trusted app, without activation.",
            Write,
            vec![
                ("displayName", string(200), true),
                ("subscriptionRef", string(256), true),
                ("userAgentPreset", choice(&["default"]), false),
                ("downloadPath", path(), false),
            ],
        ),
        tool(
            "serylane_subscription_edit",
            "Edit metadata using an expected revision and optional trusted subscription reference.",
            Write,
            vec![
                ("profileId", uuid(), true),
                ("expectedRevision", string(256), true),
                ("displayName", string(200), false),
                ("subscriptionRef", string(256), false),
                ("userAgentPreset", choice(&["default"]), false),
            ],
        ),
        tool(
            "serylane_subscription_refresh",
            "Refresh an explicitly selected subscription; may reload active configuration.",
            Write,
            vec![
                ("profileId", uuid(), true),
                ("expectedRevision", uuid(), true),
                ("downloadPath", path(), false),
            ],
        ),
        tool(
            "serylane_profile_activate",
            "Activate an explicit profile revision without starting the core.",
            Disruptive,
            vec![
                ("profileId", uuid(), true),
                ("revisionId", uuid(), true),
                ("expectedActiveRevision", nullable(uuid()), true),
            ],
        ),
        tool(
            "serylane_profile_rollback",
            "Activate an explicit historical revision.",
            Disruptive,
            vec![
                ("profileId", uuid(), true),
                ("targetRevisionId", uuid(), true),
                ("expectedActiveRevision", uuid(), true),
            ],
        ),
        tool(
            "serylane_profile_delete",
            "Delete an explicitly identified profile revision.",
            Disruptive,
            vec![
                ("profileId", uuid(), true),
                ("expectedRevision", uuid(), true),
            ],
        ),
        tool(
            "serylane_nodes_list",
            "List live strategy groups and nodes; no credentials.",
            Read,
            [vec![("group", string(512), false)], page()].concat(),
        ),
        tool(
            "serylane_node_select",
            "Select an existing node in a live group with scope and readback.",
            Write,
            vec![
                ("scope", scope(), true),
                ("group", string(512), true),
                ("node", string(512), true),
            ],
        ),
        tool(
            "serylane_node_auto",
            "Restore automatic selection for a supported group.",
            Write,
            vec![("scope", scope(), true), ("group", string(512), true)],
        ),
        tool(
            "serylane_node_latency",
            "Run only the managed latency probe against an existing node or group.",
            Probe,
            vec![
                ("scope", scope(), true),
                ("node", string(512), false),
                ("group", string(512), false),
                ("probe", choice(&["latency"]), true),
                ("timeoutMs", integer(1000, 8000), false),
            ],
        ),
        tool(
            "serylane_node_test_start",
            "Start a bounded managed latency or AI health batch.",
            Probe,
            vec![
                ("scope", scope(), true),
                ("kind", choice(&["latency", "ai_health"]), true),
            ],
        ),
        tool(
            "serylane_network_mode_save",
            "Save network mode while stopped; does not start the core.",
            Disruptive,
            vec![
                ("mode", network_mode(), true),
                ("expectedState", string(256), true),
            ],
        ),
        tool(
            "serylane_proxy_start",
            "Start the saved mode and explicitly scoped active profile.",
            Disruptive,
            vec![
                ("profileId", uuid(), true),
                ("revisionId", uuid(), true),
                ("modeRevision", uuid(), true),
                ("expectedState", string(256), true),
            ],
        ),
        tool(
            "serylane_proxy_stop",
            "Stop only the owner's proxy and restore its owned ingress.",
            Disruptive,
            vec![("expectedState", string(256), true)],
        ),
        tool(
            "serylane_proxy_switch",
            "Switch a running core; may interrupt traffic. A stopped core needs a separate Start approval. result.restored is true when system-proxy restoration is confirmed, false for a different live setting, or null for no lease or unavailable readback.",
            Disruptive,
            vec![
                ("mode", network_mode(), true),
                ("expectedState", string(256), true),
                ("allowInterruption", boolean(), true),
            ],
        ),
        tool(
            "serylane_tun_status",
            "Read platform and TUN permission status; never install or elevate.",
            Read,
            vec![],
        ),
        tool(
            "serylane_set_routing_mode",
            "Set rule/global/direct on the expected profile revision.",
            Disruptive,
            vec![
                ("profileId", uuid(), true),
                ("expectedRevision", uuid(), true),
                ("mode", choice(&["rule", "global", "direct"]), true),
            ],
        ),
        tool(
            "serylane_set_proxy_mode",
            "Set manual/AI with an expected mode revision.",
            Disruptive,
            vec![
                ("mode", choice(&["manual", "ai"]), true),
                ("expectedRevision", uuid(), true),
            ],
        ),
        tool(
            "serylane_domain_route_status",
            "Read saved draft, applied routing, and ingress verification.",
            Read,
            vec![],
        ),
        tool(
            "serylane_domain_route_save",
            "Save only the domain-route draft using a revision guard.",
            Write,
            vec![
                (
                    "policy",
                    object(vec![
                        ("tools", array(string(64), 100), true),
                        ("customDomains", array(string(253), 100), true),
                        ("target", string(512), true),
                    ]),
                    true,
                ),
                ("expectedRevision", revision(), true),
            ],
        ),
        tool(
            "serylane_domain_route_apply",
            "Explicitly apply or disable a saved domain route.",
            Disruptive,
            vec![
                ("enabled", boolean(), true),
                ("expectedRevision", revision(), true),
                ("profileId", nullable(uuid()), true),
                ("profileRevision", nullable(uuid()), true),
            ],
        ),
        tool(
            "serylane_user_rules_list",
            "Read editable rules or current effective rules.",
            Read,
            [vec![("view", choice(&["user", "effective"]), true)], page()].concat(),
        ),
        tool(
            "serylane_user_rules_validate",
            "Validate a bounded set of supported rules, without applying.",
            Probe,
            vec![("rules", rules(), true)],
        ),
        tool(
            "serylane_user_rules_save",
            "Save and apply validated rules using a revision guard.",
            Disruptive,
            vec![
                ("rules", rules(), true),
                ("expectedRevision", revision(), true),
            ],
        ),
        tool(
            "serylane_user_rules_rollback",
            "Restore an explicit saved rules revision.",
            Disruptive,
            vec![
                ("revisionId", string(256), true),
                ("expectedRevision", revision(), true),
            ],
        ),
        tool(
            "serylane_diagnostics",
            "Run bounded product-defined connectivity checks only.",
            Probe,
            vec![(
                "checks",
                json!({"type":"array","items":choice(&["local_proxy","controller","http_proxy","network_safety"]),"maxItems":4,"uniqueItems":true}),
                false,
            )],
        ),
        tool(
            "serylane_traffic",
            "Read aggregate system traffic only; no connection destinations.",
            Read,
            vec![],
        ),
    ]
}

pub fn tool_list() -> Value {
    json!({"tools":tools().into_iter().map(|t|json!({
        "name":t.name,"description":t.description,"inputSchema":t.input,"outputSchema":output_schema(t.name,t.level),
        "_meta":{"com.cmmuu.serylane/level":match t.level { Level::Read=>"R", Level::Probe=>"P", Level::Write=>"W1", Level::Disruptive=>"W2" }, "com.cmmuu.serylane/activeLevel":if t.name=="serylane_subscription_refresh"{Some("W2")}else{None}},
        "annotations":{"readOnlyHint":t.level==Level::Read,"destructiveHint":matches!(t.level,Level::Disruptive),"openWorldHint":t.level!=Level::Read}
    })).collect::<Vec<_>>()})
}

// Result contracts constrain the projected envelope and per-tool fields.
// Nested DTOs are built explicitly by the owner (never raw core payloads).
fn shape_string() -> Value {
    json!({"type":"string","maxLength":8192})
}
fn shape(fields: &str) -> Value {
    let fields: Vec<_> = fields
        .split_whitespace()
        .map(|field| {
            let (name, kind) = field.split_once(':').expect("static result shape");
            let (kind, required) = kind.strip_suffix('?').map_or((kind, true), |k| (k, false));
            let schema = match kind {
                "s" => json!({"type":"string","maxLength":8192}),
                "n" => json!({"type":"integer","minimum":0}),
                "b" => boolean(),
                "nullableBool" => nullable(boolean()),
                "rollback" => rollback_shape(),
                "num" => json!({"type":"number"}),
                "strings" => array(shape_string(), 8192),
                "capabilities" => shape("mcp:b tun:b? programProxy:b enhancedStability:b codexAttach:b"),
                "scope" => shape("profileId:s? revisionId:s? modeRevision:s? runtimeIdentity:s?"),
                "receipt" => shape("writeState:s group:s groupType:s? now:s? fixed:s? manualNode:s?"),
                "progress" => shape("bytes:n? elapsedMs:n"),
                "result" => shape("valid:b measurements:measurements"),
                "validation" => shape("valid:b nativeValidated:b"),
                "policy" => shape("domains:strings target:s tools:strings customDomains:strings"),
                "runtime" => shape("phase:s running:b"),
                "network" => shape("mode:s systemProxyActive:b? tunActive:b?"),
                "status" => shape("config:s? quota:s?"),
                "usage" => shape("uploadBytes:n? downloadBytes:n? totalBytes:n? expiresAt:n?"),
                "subscriptions" => array(shape("id:s name:s host:s? active:b revisionId:s? nodeCount:n? revisionCount:n editRevision:s usage:usage? configObservedAt:s? quotaObservedAt:s? status:status"),100),
                "profiles" => array(shape("id:s name:s sourceType:s routeMode:s activeRevisionId:s? lastKnownGoodRevisionId:s?"),100),
                "revisions" => array(shape("id:s createdAt:s validationValid:b nativeValidated:b"),100),
                "groups" => array(shape("name:s type:s? now:s? fixed:s? selectable:b members:strings?"),100),
                "nodes" => array(shape("name:s type:s? delayMs:n? health:b? trafficMultiplier:num? eligible:b?"),100),
                "rules" => rules(),
                "items" => array(json!({"anyOf":[rules()["items"],shape("type:s? payload:s? target:s?")]}),100),
                "history" => array(shape("id:s createdAt:s count:n"),1000),
                "measurements" => array(shape("name:s state:s delayMs:n? observedAt:s?"),1000),
                "presets" => array(shape("id:s label:s"),1000),
                "issues" => array(shape("code:s row:n?"),1000),
                "checks" => array(shape("stage:s state:s success:b? detailCode:s latencyMs:n?"),16),
                _ => unreachable!("static result type"),
            };
            (
                name,
                if required { schema } else { nullable(schema) },
                required,
            )
        })
        .collect();
    object(fields)
}
fn receipt_shape() -> Value {
    shape("phase:s sequence:n terminal:b canCancel:b verification:s outcome:s errorCode:s? rollback:rollback? taskId:s? progress:progress? result:result?")
}
fn rollback_shape() -> Value {
    shape("restored:b filesRestored:b? coreRestored:b?")
}
fn result_shape(name: &str) -> Value {
    const PROXY_RESULT: &str = "previousMode:s networkMode:s phase:s runtimePhase:s desiredRunning:b ingress:s cleanupVerified:b? controllerReady:b? feedbackPhase:s runtime:runtime network:network verification:s systemProxyRestored:b?";
    match name {
        "serylane_status"=>shape("appVersion:s platform:s capabilities:capabilities networkMode:s proxyMode:s routingMode:s? desiredRunning:b runtimePhase:s controllerReady:b? ingress:s stateAgeMs:n? expectedState:s? scope:scope helperState:s? resumePhase:s networkVerification:s? busy:s?"),
        "serylane_operation_status"=>{
            let mut receipt = receipt_shape();
            let mut alternatives: Vec<_> = tools().iter().filter(|t|t.level!=Level::Read)
                .map(|t|result_shape(t.name)).collect();
            alternatives.push(shape("valid:b measurements:measurements"));
            receipt["properties"]["result"] = nullable(json!({"anyOf":alternatives}));
            receipt
        },
        "serylane_operation_cancel"=>shape("accepted:b phase:s canCancel:b"),
        "serylane_list_subscriptions"=>shape("items:subscriptions nextCursor:s?"),
        "serylane_list_profiles"=>shape("profiles:profiles revisions:revisions? active:s? nextCursor:s?"),
        "serylane_subscription_import"=>shape("operationId:s profileId:s revisionId:s updated:b validation:validation created:b activated:b"),
        "serylane_subscription_edit"=>shape("id:s name:s revisionToken:s host:s? requiresRefresh:b"),
        "serylane_subscription_refresh"=>shape("operationId:s profileId:s revisionId:s updated:b validation:validation active:b autoMaintainAccepted:b?"),
        "serylane_profile_activate"|"serylane_profile_rollback"=>shape("profileId:s revisionId:s active:b runtimeReloaded:b? verification:s"),
        "serylane_profile_delete"=>shape("deleted:b wasActive:b cleanupVerified:b"),
        "serylane_nodes_list"=>shape("scope:scope groups:groups nodes:nodes nextCursor:s?"),
        "serylane_node_select"=>shape("receipt:receipt effective:b?"),
        "serylane_node_auto"=>shape("receipt:receipt autoRestored:b? effectiveNode:s?"),
        "serylane_node_latency"=>shape("measurements:measurements scope:scope"),
        "serylane_node_test_start"=>json!({"anyOf":[shape("operationId:s taskId:s scope:scope phase:s expectedNodeCount:n"),shape("operationId:s taskId:s phase:s valid:b measurements:measurements")]}),
        "serylane_network_mode_save"=>shape("savedMode:s phase:s requiresStart:b helperState:s?"),
        "serylane_proxy_start"|"serylane_proxy_stop"=>shape(PROXY_RESULT),
        "serylane_proxy_switch"=>shape(&format!("{PROXY_RESULT} restored:nullableBool")),
        "serylane_tun_status"=>shape("supported:b state:s permissionNeeded:b helperVersion:s? runtimeRunning:b ingress:s?"),
        "serylane_set_routing_mode"=>shape("mode:s profileId:s revisionId:s? verification:s domainRouteEffective:b?"),
        "serylane_set_proxy_mode"=>shape("mode:s modeRevision:s activeProfileId:s? legacySelection:b verification:s"),
        "serylane_domain_route_status"|"serylane_domain_route_save"|"serylane_domain_route_apply"=>shape("revision:n enabled:b draft:policy applied:policy? presets:presets targets:strings profileId:s? profileRevision:s? readiness:s verification:s ingress:s"),
        "serylane_user_rules_list"=>shape("revision:n? items:items history:history? targets:strings? routingMode:s? nextCursor:s?"),
        "serylane_user_rules_validate"=>shape("valid:b errors:issues warnings:issues normalizedRules:rules"),
        "serylane_user_rules_save"|"serylane_user_rules_rollback"=>shape("revision:n rules:rules historyCount:n routingMode:s? verification:s"),
        "serylane_diagnostics"=>shape("checks:checks scope:scope? checkedAt:s"),
        "serylane_traffic"=>shape("uploadBytesPerSecond:n downloadBytesPerSecond:n observedAt:s source:s available:b"),
        _=>object(vec![]),
    }
}
fn error_schema() -> Value {
    object(vec![
        ("schemaVersion", integer(1, 1), true),
        ("operationId", uuid(), true),
        ("observedAt", string(64), true),
        (
            "code",
            choice(&[
                "UNAVAILABLE",
                "RESULT_UNKNOWN",
                "AUTH_REQUIRED",
                "CAPABILITY_UNAVAILABLE",
                "INVALID_INPUT",
                "FORBIDDEN",
                "NOT_FOUND",
                "STATE_CONFLICT",
                "IO_ERROR",
                "SUBSCRIPTION_ERROR",
                "UPDATE_ERROR",
                "CONFIG_ERROR",
                "CORE_ERROR",
                "NETWORK_CHECK_FAILED",
                "PLATFORM_ERROR",
                "TUN_START_FAILED",
                "BUSY",
                "DEADLINE",
                "ID_REUSE",
            ]),
            true,
        ),
        (
            "stage",
            choice(&[
                "broker",
                "projection",
                "schema",
                "admission",
                "read",
                "input",
                "state",
                "storage",
                "subscription",
                "config",
                "runtime",
                "network",
                "platform",
                "tun_interface",
                "tun_route",
                "tun_dns",
                "tun_internet",
                "tun_cancelled",
                "owner",
                "update",
            ]),
            true,
        ),
        (
            "outcome",
            choice(&["not_applied", "unknown", "partial", "rolled_back"]),
            true,
        ),
        ("rollback", rollback_shape(), false),
        ("message", string(512), true),
        ("retryable", boolean(), true),
        ("pairingId", uuid(), false),
        ("approvalRef", uuid(), false),
    ])
}
fn output_schema(name: &str, level: Level) -> Value {
    json!({"type":"object","anyOf":[success_schema(name,level),error_schema()]})
}
pub(crate) fn read_source(name: &str) -> Option<&'static str> {
    Some(match name {
        "serylane_status" | "serylane_tun_status" | "serylane_domain_route_status" => "owner",
        "serylane_operation_status" => "receipt",
        "serylane_list_profiles" | "serylane_list_subscriptions" => "storage",
        "serylane_nodes_list" => "controller",
        "serylane_user_rules_list" => "rules",
        "serylane_traffic" => "system_interfaces",
        _ => return None,
    })
}
fn success_schema(name: &str, level: Level) -> Value {
    let mut result = result_shape(name);
    if read_source(name).is_some() {
        result["properties"]["source"] = string(64);
        result["properties"]["scope"] =
            shape("profileId:s? revisionId:s? modeRevision:s? runtimeIdentity:s?");
        let required = result["required"].as_array_mut().expect("read object");
        for key in ["source", "scope"] {
            if !required.iter().any(|v| v == key) {
                required.push(json!(key));
            }
        }
    }
    let result = if level == Level::Read {
        result
    } else {
        json!({"anyOf":[result,shape("phase:s terminal:b canCancel:b"),receipt_shape()]})
    };
    object(vec![
        ("schemaVersion", integer(1, 1), true),
        ("operationId", uuid(), true),
        (
            "observedAt",
            json!({"type":"string","format":"date-time"}),
            true,
        ),
        ("result", result, true),
        ("changed", boolean(), false),
        (
            "verification",
            choice(&[
                "verified",
                "configured",
                "pending",
                "unknown",
                "not_applicable",
            ]),
            true,
        ),
    ])
}
pub fn validate_output(name: &str, value: &Value) -> bool {
    tools()
        .into_iter()
        .find(|t| t.name == name)
        .is_some_and(|t| valid(&output_schema(name, t.level), value))
}

fn valid(schema: &Value, value: &Value) -> bool {
    if let Some(options) = schema["anyOf"].as_array() {
        return options.iter().any(|s| valid(s, value));
    }
    if let Some(options) = schema["enum"].as_array() {
        if !options.contains(value) {
            return false;
        }
    }
    match schema["type"].as_str() {
        Some("object") => {
            let Some(fields) = value.as_object() else {
                return false;
            };
            if schema.get("properties").is_none() {
                return true;
            }
            schema["required"].as_array().is_some_and(|required| {
                required
                    .iter()
                    .all(|k| fields.contains_key(k.as_str().unwrap_or_default()))
            }) && fields.iter().all(|(key, value)| {
                schema["properties"]
                    .get(key)
                    .is_some_and(|s| valid(s, value))
            })
        }
        Some("string") => value.as_str().is_some_and(|s| {
            !s.chars().any(char::is_control)
                && s.chars().count() as u64 >= schema["minLength"].as_u64().unwrap_or(0)
                && s.chars().count() as u64 <= schema["maxLength"].as_u64().unwrap_or(512)
                && (schema["format"] != "uuid" || Uuid::parse_str(s).is_ok())
        }),
        Some("boolean") => value.is_boolean(),
        Some("number") => value.is_number(),
        Some("integer") => value.as_u64().is_some_and(|n| {
            n >= schema["minimum"].as_u64().unwrap_or(0)
                && n <= schema["maximum"].as_u64().unwrap_or(u64::MAX)
        }),
        Some("null") => value.is_null(),
        Some("array") => value.as_array().is_some_and(|a| {
            a.len() as u64 <= schema["maxItems"].as_u64().unwrap_or(1000)
                && (schema.get("items").is_none() || a.iter().all(|v| valid(&schema["items"], v)))
                && (schema["uniqueItems"] != true
                    || a.iter().enumerate().all(|(i, v)| !a[..i].contains(v)))
        }),
        _ => false,
    }
}

pub fn validate(name: &str, args: &Value) -> Option<Tool> {
    let t = tools().into_iter().find(|t| t.name == name)?;
    if !valid(&t.input, args)
        || contains_url(args)
        || (name == "serylane_node_latency"
            && (args.get("node").is_some() == args.get("group").is_some()))
    {
        return None;
    }
    Some(t)
}
fn contains_url(value: &Value) -> bool {
    match value {
        Value::String(s) => s.contains("://"),
        Value::Object(m) => m.values().any(contains_url),
        Value::Array(a) => a.iter().any(contains_url),
        _ => false,
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Call {
    pub name: String,
    pub arguments: Value,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reply {
    pub is_error: bool,
    pub payload: Value,
}
fn error_message(code: &str, stage: &str) -> &'static str {
    match (code, stage) {
        ("AUTH_REQUIRED", _) => "Authorize this bounded request in Serylane Settings > MCP.",
        ("FORBIDDEN", _) => "This session or operation is outside the approved scope.",
        ("INVALID_INPUT", _) => "Invalid tool arguments.",
        ("BUSY", _) => "The owner is busy or the session quota was reached.",
        ("ID_REUSE", _) => "The request ID was already used with different arguments.",
        ("STATE_CONFLICT", _) => "The expected state changed. Read the current state.",
        ("NOT_FOUND", _) => "The requested operation or resource was not found.",
        ("UNAVAILABLE", "broker") => "Serylane owner is unavailable; start the app yourself.",
        ("CAPABILITY_UNAVAILABLE", _) => "The requested capability is unavailable.",
        ("DEADLINE", _) => "Owner read exceeded its time budget.",
        _ => "Read status or the operation receipt before deciding on another operation.",
    }
}
impl Reply {
    pub fn valid_for(&self, name: &str) -> bool {
        if self.is_error {
            valid(&error_schema(), &self.payload)
                && self.payload["message"]
                    == error_message(
                        self.payload["code"].as_str().unwrap_or_default(),
                        self.payload["stage"].as_str().unwrap_or_default(),
                    )
        } else {
            tools()
                .into_iter()
                .find(|t| t.name == name)
                .is_some_and(|t| valid(&success_schema(t.name, t.level), &self.payload))
        }
    }
    pub fn success(id: Uuid, result: Value, verification: &str) -> Self {
        Self {
            is_error: false,
            payload: json!({"schemaVersion":1,"operationId":id,"observedAt":chrono::Utc::now(),"result":result,"verification":verification}),
        }
    }
    pub fn error(id: Uuid, code: &str, stage: &str, outcome: &str) -> Self {
        let message = error_message(code, stage);
        Self {
            is_error: true,
            payload: json!({"schemaVersion":1,"operationId":id,"observedAt":chrono::Utc::now(),"code":code,"stage":stage,"outcome":outcome,"message":message,"retryable":false}),
        }
    }
    pub fn unavailable(id: Uuid) -> Self {
        Self::error(id, "UNAVAILABLE", "broker", "not_applied")
    }
    pub fn mcp_result(self) -> Value {
        json!({"isError":self.is_error,"structuredContent":self.payload,"content":[{"type":"text","text":self.payload.to_string()}]})
    }
}

impl Call {
    pub fn request_id(&self) -> Uuid {
        self.arguments
            .get("requestId")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
            .unwrap_or_else(Uuid::new_v4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_fields_and_error_envelopes_are_closed() {
        let id = Uuid::new_v4();
        let mut reply = Reply::success(
            id,
            json!({"receipt":{"writeState":"accepted","group":"g"},"effective":null}),
            "unknown",
        );
        assert!(reply.valid_for("serylane_node_select"));
        reply.payload["result"]["receipt"]["password"] = json!("fixture");
        assert!(!reply.valid_for("serylane_node_select"));
        let mut injected = Reply::unavailable(id);
        injected.payload["message"] = json!("external-secret");
        assert!(!injected.valid_for("serylane_status"));
        let mut error = Reply::unavailable(id);
        assert!(error.valid_for("serylane_status"));
        error.payload["detail"] = json!({"url":"fixture"});
        assert!(!error.valid_for("serylane_status"));
    }
    #[test]
    fn contracts_are_unique_and_validate_nested_shape() {
        let ts = tools();
        assert_eq!(ts.len(), 32);
        assert_eq!(
            ts.iter()
                .map(|t| t.name)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            32
        );
        assert!(validate("serylane_status", &json!({})).is_some());
        assert!(validate("serylane_status", &json!({"raw":true})).is_none());
        assert!(validate("serylane_proxy_start", &json!({"confirmed":true})).is_none());
        assert!(validate("serylane_list_subscriptions", &json!({"pageSize":101})).is_none());
        assert!(validate("serylane_domain_route_apply",&json!({"enabled":false,"expectedRevision":9007199254740992u64,"profileId":null,"profileRevision":null,"requestId":Uuid::new_v4(),"approvalRef":"request"})).is_none());
    }
    #[test]
    fn completed_switch_requires_its_own_nullable_restoration_result() {
        let name = "serylane_proxy_switch";
        let mut result = json!({"previousMode":"manual","networkMode":"tun","phase":"running",
            "runtimePhase":"running","desiredRunning":true,"ingress":"tun","feedbackPhase":"enabled",
            "runtime":{"phase":"running","running":true},"network":{"mode":"tun"},"verification":"verified",
            "systemProxyRestored":null});
        assert!(!valid(&result_shape(name), &result));
        for (previous, restored) in [
            ("manual", None),
            ("system_proxy", Some(true)),
            ("system_proxy", Some(false)),
        ] {
            result["previousMode"] = json!(previous);
            result["restored"] = json!(restored);
            let reply = Reply::success(Uuid::new_v4(), result.clone(), "verified");
            assert!(reply.valid_for(name));
            assert!(reply.payload.get("rollback").is_none());
        }
    }

    #[test]
    fn pending_is_not_a_completed_result_and_output_rejects_unlisted_fields() {
        let id = Uuid::new_v4();
        let pending = Reply::success(
            id,
            json!({"phase":"accepted","terminal":false,"canCancel":false}),
            "pending",
        );
        assert!(validate_output("serylane_proxy_start", &pending.payload));
        assert!(!validate_output("serylane_status", &pending.payload));
        let mut leaked = pending.payload;
        leaked["result"]["controllerSecret"] = json!("fake-secret");
        assert!(!validate_output("serylane_proxy_start", &leaked));
    }
}
