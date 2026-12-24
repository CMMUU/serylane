//! Read the runtime, never the first candidate in a selector.
use crate::{
    macos_menu_panel::{MenuProcess, Operation, Quick},
    manual_outbound::ProxyMode,
    models::RoutingMode,
    node_selection::RunningIdentity,
    node_test, openai_policy,
    openai_stability::GROUP,
    AppStorage, MihomoRuntime, OpenAiPolicyTaskManager,
};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Mutex;
use uuid::Uuid;

#[derive(Clone, PartialEq, Eq)]
struct Scope {
    profile: Uuid,
    revision: Uuid,
    mode: Uuid,
    runtime: Option<RunningIdentity>,
    routing: RoutingMode,
    ai: bool,
    enabled: bool,
}

fn scope(app: &AppHandle) -> Option<Scope> {
    let db = AppStorage::from_app(app).ok()?;
    let state = db.state().ok()?;
    let id = state.active_profile_id?;
    let profile = db.load_profile(id).ok()?;
    let settings = db.settings().ok()?;
    if profile.active_revision_id != state.active_revision_id {
        return None;
    }
    Some(Scope {
        profile: id,
        revision: state.active_revision_id?,
        mode: settings.proxy_mode_revision,
        runtime: app.state::<MihomoRuntime>().running_identity(),
        routing: profile.routing_mode,
        ai: settings.proxy_mode == ProxyMode::Ai,
        enabled: profile.openai_policy.enabled,
    })
}

fn leaf<'a>(map: &'a Value, mut name: &'a str) -> Option<&'a str> {
    for _ in 0..16 {
        let proxy = map.get(name)?;
        if !proxy["all"].is_array() {
            return (!name.is_empty() && proxy.is_object()).then_some(name);
        }
        name = proxy["now"].as_str()?;
    }
    None
}

fn target<'a>(map: &'a Value, mode: RoutingMode, rules: &'a Value) -> Option<&'a str> {
    match mode {
        RoutingMode::Direct => Some("DIRECT"),
        RoutingMode::Global => leaf(map, "GLOBAL"),
        RoutingMode::Rule => {
            if let Some(rule) = rules["rules"]
                .as_array()
                .and_then(|list| list.iter().find(|r| r["type"] == "Match"))
            {
                return leaf(map, rule["proxy"].as_str()?);
            }
            let mut groups = map.as_object()?.iter().filter(|(k, v)| {
                v["all"].is_array()
                    && !matches!(k.as_str(), GROUP | "GLOBAL" | "COMPATIBLE" | "PASS")
            });
            let (name, _) = groups.next()?;
            if groups.next().is_some() {
                return None;
            }
            leaf(map, name)
        }
    }
}

fn short(name: &str) -> String {
    let mut chars = name.chars().filter(|c| !c.is_control());
    let mut out: String = chars.by_ref().take(36).collect();
    if chars.next().is_some() {
        out.push('…')
    }
    out
}

#[derive(Default)]
struct Cache {
    identity: Option<(Scope, Option<String>)>,
    token: Uuid,
    last_sample: Option<Value>,
    measured: Option<(String, Option<Value>)>,
    notice: Option<&'static str>,
}
#[derive(Default)]
pub(crate) struct Monitor(Mutex<Cache>);

impl Cache {
    fn bind(&mut self, identity: Option<(Scope, Option<String>)>) {
        if self.identity != identity {
            *self = Self {
                identity,
                token: Uuid::new_v4(),
                ..Default::default()
            };
        }
    }
}

async fn read(app: &AppHandle, cache: &mut Cache) -> Quick {
    let mut q = Quick::default();
    let Some(s) = scope(app) else {
        cache.bind(None);
        q.ai = "暂无活动配置".into();
        return q;
    };
    let (mut map, mut rules) = (Value::Null, Value::Null);
    if s.runtime.is_some() && s.routing != RoutingMode::Direct {
        if let Ok(api) = AppStorage::from_app(app)
            .and_then(|db| db.settings())
            .and_then(|settings| {
                crate::mihomo_api::MihomoApiClient::with_timeout(
                    &settings,
                    std::time::Duration::from_millis(1200),
                )
            })
        {
            if let Ok(mut payload) = api.proxies().await {
                map = payload
                    .get_mut("proxies")
                    .map(Value::take)
                    .unwrap_or_default();
                if s.routing == RoutingMode::Rule {
                    rules = api.rules().await.unwrap_or_default();
                }
            }
        }
    }
    if scope(app).as_ref() != Some(&s) {
        cache.bind(None);
        return q;
    }
    let node = s.runtime.and_then(|_| target(&map, s.routing, &rules));
    cache.bind(Some((s.clone(), node.map(str::to_owned))));
    q.token = cache.token;
    q.node = format!(
        "当前节点 · {}",
        if s.runtime.is_none() {
            "未运行".into()
        } else {
            node.map(short).unwrap_or_else(|| "无法确定".into())
        }
    );
    if let Some(name) = node.filter(|n| {
        !matches!(
            *n,
            "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "COMPATIBLE"
        )
    }) {
        q.can_test = true;
        let last = map[name]["history"].as_array().and_then(|h| h.last());
        if cache
            .measured
            .as_ref()
            .is_some_and(|(_, sample)| last != sample.as_ref())
        {
            cache.measured = None;
        }
        let history = last.and_then(|h| h["delay"].as_u64()).filter(|d| *d > 0);
        cache.last_sample = last.cloned();
        q.latency = format!(
            "延迟 · {}　点击重测",
            cache
                .measured
                .as_ref()
                .map(|(text, _)| text.clone())
                .or_else(|| history.map(|ms| format!("{ms} ms")))
                .unwrap_or_else(|| "未测试".into())
        );
    }
    let scan = app.state::<OpenAiPolicyTaskManager>().snapshot().ok();
    let checking = app
        .state::<node_test::NodeTestManager>()
        .snapshot()
        .is_some_and(|t| t.finished_at.is_none());
    let scanning = scan.as_ref().is_some_and(|t| t.running);
    q.can_scan = s.ai && !checking && !scanning && scan.is_some();
    q.can_disable = q.can_scan && s.enabled;
    q.can_check = q.can_disable && s.runtime.is_some() && s.routing != RoutingMode::Direct;
    q.ai = if scanning {
        "正在筛选节点…".into()
    } else if checking {
        "正在检查节点…".into()
    } else if let Some(msg) = cache.notice {
        msg.into()
    } else if !s.ai {
        "请先在主窗口启用 AI 代理".into()
    } else if !s.enabled {
        "自动灾备未启用".into()
    } else {
        format!(
            "AI 节点 · {}",
            leaf(&map, GROUP).map(short).unwrap_or_else(|| "—".into())
        )
    };
    q
}

pub(crate) async fn refresh(app: &AppHandle, request: Option<(Operation, Uuid)>) {
    let monitor = app.state::<Monitor>();
    let mut cache = if request.is_some() {
        monitor.0.lock().await
    } else {
        let Ok(guard) = monitor.0.try_lock() else {
            return;
        };
        guard
    };
    let menu = app.state::<MenuProcess>();
    let mut q = read(app, &mut cache).await;
    let Some((op, token)) = request else {
        menu.set_quick(q);
        return;
    };
    let Some((s, node)) = cache.identity.clone() else {
        menu.set_quick(q);
        return;
    };
    if token != q.token
        || crate::proxy_control::current(app).busy.is_some()
        || !match op {
            Operation::Test => q.can_test,
            Operation::Scan => q.can_scan,
            Operation::Check => q.can_check,
            Operation::Disable => q.can_disable,
        }
    {
        menu.set_quick(q);
        return;
    }
    cache.token = Uuid::new_v4();
    let token = cache.token;
    cache.notice = None;
    if op == Operation::Test {
        let Some(name) = node else { return };
        q.latency = "延迟 · 测试中…".into();
        q.can_test = false;
        menu.set_quick(q);
        let result = crate::test_proxy_delay(app.clone(), name, None, None).await;
        let mut next = read(app, &mut cache).await;
        if next.token == token {
            let text = result
                .ok()
                .and_then(|v| v["delay"].as_u64())
                .filter(|d| *d > 0)
                .map(|ms| format!("{ms} ms"))
                .unwrap_or_else(|| "测试失败".into());
            next.latency = format!("延迟 · {text}　点击重测");
            cache.measured = Some((text, cache.last_sample.clone()));
        }
        menu.set_quick(next);
        return;
    }
    let ok = match op {
        Operation::Scan => openai_policy::start_generation(app, s.profile, true).is_ok(),
        Operation::Check => node_test::start_kind_guarded(
            app.clone(),
            s.profile,
            s.revision,
            s.mode,
            node_test::Kind::Ai,
            s.runtime,
            true,
        )
        .await
        .is_ok(),
        Operation::Disable => openai_policy::disable_policy(app, s.profile).await.is_ok(),
        Operation::Test => unreachable!(),
    };
    if !ok {
        cache.notice = Some("操作失败，请打开 AI 代理查看")
    }
    let _ = app.emit("tray-ai-changed", ());
    menu.set_quick(read(app, &mut cache).await);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn follows_runtime_not_first_candidate_or_ai_group() {
        let map = json!({"GLOBAL":{"all":["A","B"],"now":"B"},"first":{"all":["B"],"now":"B"},
            "fallback":{"all":["first","auto"],"now":"auto"},"auto":{"all":["B","A"],"now":"A"},
            "A":{},"B":{},(GROUP):{"all":["B"],"now":"B"}});
        let rules = json!({"rules":[{"type":"Domain","proxy":"first"},{"type":"Match","proxy":"fallback"}]});
        assert_eq!(target(&map, RoutingMode::Rule, &rules), Some("A"));
        assert_eq!(target(&map, RoutingMode::Global, &rules), Some("B"));
        assert_eq!(target(&map, RoutingMode::Direct, &rules), Some("DIRECT"));
        assert_eq!(target(&map, RoutingMode::Rule, &Value::Null), None);
    }

    #[test]
    fn unresolved_or_cyclic_groups_never_become_nodes() {
        let map =
            json!({"a":{"all":[],"now":"b"},"b":{"all":[],"now":"a"},"pool":{"all":["x"]},"x":{}});
        for name in ["a", "pool", "missing"] {
            assert_eq!(leaf(&map, name), None);
        }
    }

    #[test]
    fn measurements_are_scoped_to_node_and_revision() {
        let mut c = Cache::default();
        let mut s = Scope {
            profile: Uuid::new_v4(),
            revision: Uuid::new_v4(),
            mode: Uuid::new_v4(),
            runtime: None,
            routing: RoutingMode::Rule,
            ai: true,
            enabled: true,
        };
        c.bind(Some((s.clone(), Some("A".into()))));
        c.measured = Some(("37 ms".into(), None));
        let token = c.token;
        c.bind(c.identity.clone());
        assert_eq!(c.token, token);
        assert!(c.measured.is_some());
        c.bind(Some((s.clone(), Some("B".into()))));
        assert_ne!(c.token, token);
        assert!(c.measured.is_none());
        let token = c.token;
        s.revision = Uuid::new_v4();
        c.bind(Some((s, Some("B".into()))));
        assert_ne!(c.token, token);
    }
}
