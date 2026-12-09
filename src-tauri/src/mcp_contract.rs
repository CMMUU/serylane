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
            ("approvalRef", string(256), true),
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
            Disruptive,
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
            "Switch a running core explicitly to another network mode; may interrupt traffic. When stopped, save mode and approve Start separately.",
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
        "annotations":{"readOnlyHint":t.level==Level::Read,"destructiveHint":matches!(t.level,Level::Disruptive),"openWorldHint":t.level!=Level::Read}
    })).collect::<Vec<_>>()})
}

// Result contracts constrain the projected envelope and per-tool fields.
// Nested DTOs are built explicitly by the owner (never raw core payloads).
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
                "a" => json!({"type":"array"}),
                "o" => json!({"type":"object"}),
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
    shape("phase:s sequence:n terminal:b canCancel:b verification:s outcome:s errorCode:s? taskId:s? progress:o? result:o?")
}
fn result_shape(name: &str) -> Value {
    match name {
        "serylane_status"=>shape("appVersion:s platform:s capabilities:o networkMode:s proxyMode:s routingMode:s? desiredRunning:b runtimePhase:s controllerReady:b? ingress:s stateAgeMs:n? expectedState:s? scope:o helperState:s? resumePhase:s networkVerification:s? busy:s?"),
        "serylane_operation_status"=>receipt_shape(),
        "serylane_operation_cancel"=>shape("accepted:b phase:s canCancel:b"),
        "serylane_list_subscriptions"=>shape("items:a nextCursor:s?"),
        "serylane_list_profiles"=>shape("profiles:a revisions:a? active:s? nextCursor:s?"),
        "serylane_subscription_import"=>shape("profileId:s revisionId:s updated:b validation:o created:b activated:b"),
        "serylane_subscription_edit"=>shape("id:s name:s revisionToken:s host:s? requiresRefresh:b"),
        "serylane_subscription_refresh"=>shape("profileId:s revisionId:s updated:b validation:o active:b autoMaintainAccepted:b?"),
        "serylane_profile_activate"|"serylane_profile_rollback"=>shape("profileId:s revisionId:s active:b runtimeReloaded:b? verification:s"),
        "serylane_profile_delete"=>shape("deleted:b wasActive:b cleanupVerified:b"),
        "serylane_nodes_list"=>shape("scope:o groups:a nodes:a nextCursor:s?"),
        "serylane_node_select"=>shape("receipt:o effective:b?"),
        "serylane_node_auto"=>shape("receipt:o autoRestored:b? effectiveNode:s?"),
        "serylane_node_latency"=>shape("measurements:a scope:o"),
        "serylane_node_test_start"=>json!({"anyOf":[shape("taskId:s scope:o phase:s expectedNodeCount:n"),shape("taskId:s phase:s valid:b measurements:a")]}),
        "serylane_network_mode_save"=>shape("savedMode:s phase:s requiresStart:b helperState:s?"),
        "serylane_proxy_start"|"serylane_proxy_stop"|"serylane_proxy_switch"=>shape("previousMode:s networkMode:s runtimePhase:s desiredRunning:b ingress:s cleanupVerified:b? controllerReady:b? feedbackPhase:s runtime:o network:o verification:s systemProxyRestored:b?"),
        "serylane_tun_status"=>shape("supported:b state:s permissionNeeded:b helperVersion:s? runtimeRunning:b ingress:s?"),
        "serylane_set_routing_mode"=>shape("mode:s profileId:s revisionId:s? verification:s domainRouteEffective:b?"),
        "serylane_set_proxy_mode"=>shape("mode:s modeRevision:s activeProfileId:s? legacySelection:b verification:s"),
        "serylane_domain_route_status"|"serylane_domain_route_save"|"serylane_domain_route_apply"=>shape("revision:n enabled:b draft:o applied:o? presets:a targets:a profileId:s? profileRevision:s? readiness:s verification:s ingress:s"),
        "serylane_user_rules_list"=>shape("revision:n? items:a history:a? targets:a? routingMode:s? nextCursor:s?"),
        "serylane_user_rules_validate"=>shape("valid:b errors:a warnings:a normalizedRules:a"),
        "serylane_user_rules_save"|"serylane_user_rules_rollback"=>shape("revision:n rules:a historyCount:n routingMode:s?"),
        "serylane_diagnostics"=>shape("checks:a scope:o? checkedAt:s"),
        "serylane_traffic"=>shape("uploadBytesPerSecond:n downloadBytesPerSecond:n observedAt:s source:s available:b"),
        _=>object(vec![]),
    }
}
fn output_schema(name: &str, level: Level) -> Value {
    let result = result_shape(name);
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
impl Reply {
    pub fn success(id: Uuid, result: Value, verification: &str) -> Self {
        Self {
            is_error: false,
            payload: json!({"schemaVersion":1,"operationId":id,"observedAt":chrono::Utc::now(),"result":result,"verification":verification}),
        }
    }
    pub fn error(id: Uuid, code: &str, stage: &str, outcome: &str, message: &str) -> Self {
        Self {
            is_error: true,
            payload: json!({"schemaVersion":1,"operationId":id,"observedAt":chrono::Utc::now(),"code":code,"stage":stage,"outcome":outcome,"message":message,"retryable":false}),
        }
    }
    pub fn unavailable(id: Uuid) -> Self {
        Self::error(
            id,
            "UNAVAILABLE",
            "broker",
            "not_applied",
            "Serylane owner is unavailable; start the app yourself. No proxy action was attempted.",
        )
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
