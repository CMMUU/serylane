use crate::config::{inspect_profile, is_subscription_metadata_node_name, ProfileSummary};
use crate::error::{AppError, AppResult};
use crate::models::{AppSettings, NetworkMode, OpenAiPolicy, RoutingMode};
use serde_yaml::{Mapping, Number, Value};
use std::collections::BTreeSet;

pub const OPENAI_GROUP_NAME: &str = "🤖 OpenAI 自动灾备";

#[cfg(windows)]
pub(crate) const WINDOWS_TUN_DEVICE: &str = "Serylane";

const OPENAI_RULES: &[(&str, &str)] = &[
    ("DOMAIN-SUFFIX", "openai.com"),
    ("DOMAIN-SUFFIX", "chatgpt.com"),
    ("DOMAIN-SUFFIX", "oaistatic.com"),
    ("DOMAIN-SUFFIX", "oaiusercontent.com"),
    ("DOMAIN-SUFFIX", "oaistatsig.com"),
    ("DOMAIN-SUFFIX", "openaimerge.com"),
    ("DOMAIN", "cdn.workos.com"),
    ("DOMAIN", "forwarder.workos.com"),
    ("DOMAIN", "images.workoscdn.com"),
    ("DOMAIN", "setup.workos.com"),
    ("DOMAIN", "workos.imgix.net"),
    ("DOMAIN", "challenges.cloudflare.com"),
    ("DOMAIN", "js.intercomcdn.com"),
    ("DOMAIN", "js.stripe.com"),
];

#[derive(Debug, Clone)]
pub struct EffectiveConfig {
    pub yaml: String,
    pub summary: ProfileSummary,
}

pub fn build_effective_config(
    source: &str,
    settings: &AppSettings,
    routing_mode: RoutingMode,
) -> AppResult<EffectiveConfig> {
    build_effective_config_with_policy(source, settings, routing_mode, None)
}

pub fn build_effective_config_with_policy(
    source: &str,
    settings: &AppSettings,
    routing_mode: RoutingMode,
    openai_policy: Option<&OpenAiPolicy>,
) -> AppResult<EffectiveConfig> {
    if settings.mixed_port == settings.controller_port {
        return Err(AppError::Config(
            "mixed port 与 controller port 不能相同".to_string(),
        ));
    }
    let mut summary = inspect_profile(source).map_err(AppError::Config)?;
    let mut document: Value =
        serde_yaml::from_str(source).map_err(|error| AppError::Config(error.to_string()))?;
    let root = document
        .as_mapping_mut()
        .ok_or_else(|| AppError::Config("配置根节点必须是 YAML 对象".to_string()))?;

    if root.contains_key(Value::String("script".to_string())) {
        return Err(AppError::Config(
            "MVP 不接受包含 script 的远程配置".to_string(),
        ));
    }

    for controlled in [
        "port",
        "socks-port",
        "redir-port",
        "tproxy-port",
        "external-controller-unix",
        "external-controller-pipe",
        "external-controller-tls",
        "external-controller-cors",
        "external-ui",
        "external-ui-url",
        "authentication",
        "skip-auth-prefixes",
        "lan-allowed-ips",
        "lan-disallowed-ips",
        "listeners",
        "tunnels",
    ] {
        root.remove(Value::String(controlled.to_string()));
    }

    insert(
        root,
        "mixed-port",
        Value::Number(Number::from(settings.mixed_port)),
    );
    insert(root, "allow-lan", Value::Bool(false));
    insert(root, "bind-address", Value::String("127.0.0.1".to_string()));
    insert(
        root,
        "external-controller",
        Value::String(format!("127.0.0.1:{}", settings.controller_port)),
    );
    insert(
        root,
        "secret",
        Value::String(settings.controller_secret.clone()),
    );
    insert(
        root,
        "mode",
        Value::String(routing_mode.as_mihomo_mode().to_string()),
    );
    enable_selection_cache(root)?;
    // Desktop long-lived CONNECT streams should not depend on OS-specific TCP
    // idle defaults. Respect explicit subscription choices, including disable.
    for (key, value) in [("keep-alive-idle", 30), ("keep-alive-interval", 15)] {
        root.entry(Value::String(key.into()))
            .or_insert(Value::Number(Number::from(value)));
    }
    root.entry(Value::String("disable-keep-alive".into()))
        .or_insert(Value::Bool(false));

    root.remove(Value::String("tun".to_string()));
    let mut tun = Mapping::new();
    match settings.network_mode {
        NetworkMode::Tun => {
            prepare_tun_dns(root, &mut summary)?;
            insert(&mut tun, "enable", Value::Bool(true));
            #[cfg(windows)]
            insert(&mut tun, "device", Value::String(WINDOWS_TUN_DEVICE.into()));
            insert(&mut tun, "stack", Value::String("mixed".to_string()));
            insert(&mut tun, "auto-route", Value::Bool(true));
            insert(&mut tun, "auto-detect-interface", Value::Bool(true));
            let ipv6 = match root.get(Value::String("ipv6".into())) {
                Some(Value::Bool(enabled)) => *enabled,
                None | Some(Value::Null) => true, // Mihomo's default.
                _ => {
                    return Err(AppError::Config(
                        "TUN 预检失败：ipv6 必须为 true 或 false".into(),
                    ))
                }
            };
            insert(
                &mut tun,
                "inet6-address",
                Value::Sequence(if ipv6 {
                    vec![Value::String("fdfe:dcba:9876::1/126".into())]
                } else {
                    Vec::new()
                }),
            );
            insert(
                &mut tun,
                "dns-hijack",
                Value::Sequence(vec![
                    Value::String("any:53".to_string()),
                    Value::String("tcp://any:53".to_string()),
                ]),
            );
        }
        NetworkMode::Manual | NetworkMode::SystemProxy => {
            insert(&mut tun, "enable", Value::Bool(false));
        }
    }
    insert(root, "tun", Value::Mapping(tun));

    normalize_proxy_groups(root, &mut summary)?;

    crate::manual_outbound::require_profile(settings, uuid::Uuid::nil())?;
    if settings.proxy_mode == crate::manual_outbound::ProxyMode::Ai {
        if let Some(policy) = openai_policy.filter(|policy| policy.enabled) {
            apply_openai_policy(
                root,
                policy,
                &policy.runtime_costs.resolve(source)?,
                routing_mode,
                &mut summary,
            )?;
        }
    }
    crate::user_rules::merge_into_config(root, &settings.user_rules, &mut summary)?;
    crate::domain_routing::merge(root, &settings.domain_routing, &mut summary)?;

    let yaml =
        serde_yaml::to_string(&document).map_err(|error| AppError::Config(error.to_string()))?;
    Ok(EffectiveConfig { yaml, summary })
}

// TUN's DNS hijacker calls the core's internal DNS service. With enable=false
// Mihomo 1.19.30 returns SERVFAIL here; unlike ordinary outbound resolution,
// this path does not fall back to the system resolver. Only the derived runtime
// document is changed: the subscription source remains untouched.
fn prepare_tun_dns(root: &mut Mapping, summary: &mut ProfileSummary) -> AppResult<()> {
    let value = root
        .entry(Value::String("dns".into()))
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    if value.is_null() {
        *value = Value::Mapping(Mapping::new());
    }
    let dns = value
        .as_mapping_mut()
        .ok_or_else(|| AppError::Config("TUN DNS 预检失败：dns 必须是对象".into()))?;
    for field in ["enable", "respect-rules"] {
        if dns
            .get(Value::String(field.into()))
            .is_some_and(|value| !value.is_null() && value.as_bool().is_none())
        {
            return Err(AppError::Config(format!(
                "TUN DNS 预检失败：dns.{field} 必须为 true 或 false"
            )));
        }
    }
    if dns
        .get(Value::String("enable".into()))
        .and_then(Value::as_bool)
        != Some(true)
    {
        summary
            .warnings
            .push("TUN 运行配置已启用内置 DNS 以处理 DNS 劫持；原始订阅未修改".into());
    }
    insert(dns, "enable", Value::Bool(true));

    // Match the bundled core's existing defaults, rather than replacing an
    // explicit upstream with a new provider. Native `mihomo -t` remains the
    // authority for URI syntax, rule/provider references and DNS option types.
    for (field, defaults) in [
        (
            "nameserver",
            &["https://doh.pub/dns-query", "tls://223.5.5.5:853"][..],
        ),
        (
            "default-nameserver",
            &["114.114.114.114", "223.5.5.5", "8.8.8.8", "1.0.0.1"][..],
        ),
    ] {
        if dns_server_list(dns, field)?.is_empty() {
            insert(
                dns,
                field,
                Value::Sequence(
                    defaults
                        .iter()
                        .map(|entry| Value::String((*entry).into()))
                        .collect(),
                ),
            );
            summary.warnings.push(format!(
                "TUN DNS 的 {field} 未配置，运行配置采用内核默认解析器；原始订阅未修改"
            ));
        }
    }
    for field in ["fallback", "proxy-server-nameserver", "direct-nameserver"] {
        dns_server_list(dns, field)?;
    }
    if dns
        .get(Value::String("respect-rules".into()))
        .and_then(Value::as_bool)
        == Some(true)
        && dns_server_list(dns, "proxy-server-nameserver")?.is_empty()
    {
        return Err(AppError::Config(
            "TUN DNS 预检失败：respect-rules 已启用，请配置独立的 proxy-server-nameserver，避免节点域名解析依赖代理自身".into(),
        ));
    }
    // A subscription may have kept an all-interface listener dormant behind
    // enable=false. Enabling internal DNS must not expose that listener. TUN
    // interception needs no additional TCP/UDP DNS socket on the host.
    if let Some(listen) = dns.get(Value::String("listen".into())) {
        if !listen.is_null() && listen.as_str().is_none() {
            return Err(AppError::Config(
                "TUN DNS 预检失败：dns.listen 必须是字符串".into(),
            ));
        }
        if listen.as_str().is_some_and(|listen| !listen.is_empty()) {
            summary.warnings.push(
                "TUN 仅使用内置 DNS 劫持，运行配置未开放额外 DNS 监听端口；原始订阅未修改".into(),
            );
        }
    }
    insert(dns, "listen", Value::String(String::new()));
    Ok(())
}

fn dns_server_list<'a>(dns: &'a Mapping, field: &str) -> AppResult<Vec<&'a str>> {
    let Some(value) = dns
        .get(Value::String(field.into()))
        .filter(|value| !value.is_null())
    else {
        return Ok(Vec::new());
    };
    let entries = value
        .as_sequence()
        .ok_or_else(|| AppError::Config(format!("TUN DNS 预检失败：dns.{field} 必须是地址列表")))?;
    entries
        .iter()
        .map(|entry| {
            entry
                .as_str()
                .filter(|entry| !entry.trim().is_empty())
                .ok_or_else(|| {
                    // Do not include DNS URLs, user info or provider parameters.
                    AppError::Config(format!(
                        "TUN DNS 预检失败：dns.{field} 包含空地址或非字符串值"
                    ))
                })
        })
        .collect()
}

fn enable_selection_cache(root: &mut Mapping) -> AppResult<()> {
    let profile = root
        .entry(Value::String("profile".to_string()))
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    if profile.is_null() {
        *profile = Value::Mapping(Mapping::new());
    }
    let profile = profile
        .as_mapping_mut()
        .ok_or_else(|| AppError::Config("profile 必须是 YAML 对象".to_string()))?;
    // Mihomo persists API group selections in its stable -d runtime directory.
    // Keep other cache choices (especially store-fake-ip) from the source.
    // This remembers a selection, not the health of its node or an active stream.
    insert(profile, "store-selected", Value::Bool(true));
    Ok(())
}

fn normalize_proxy_groups(root: &mut Mapping, summary: &mut ProfileSummary) -> AppResult<()> {
    let proxies_key = Value::String("proxies".to_string());
    let mut metadata_nodes = BTreeSet::new();
    if let Some(proxies) = root.get_mut(&proxies_key).and_then(Value::as_sequence_mut) {
        proxies.retain(|proxy| {
            let Some(name) = proxy
                .as_mapping()
                .and_then(|mapping| mapping.get(Value::String("name".to_string())))
                .and_then(Value::as_str)
            else {
                return true;
            };
            if is_subscription_metadata_node_name(name) {
                metadata_nodes.insert(name.to_string());
                false
            } else {
                true
            }
        });
    }

    let Some(groups) = root
        .get_mut(Value::String("proxy-groups".to_string()))
        .and_then(Value::as_sequence_mut)
    else {
        if !metadata_nodes.is_empty() {
            summary.warnings.push(format!(
                "已从有效配置排除 {} 个订阅状态伪节点",
                metadata_nodes.len()
            ));
        }
        return Ok(());
    };

    let mut automatic_groups = 0usize;
    for group in groups.iter_mut().filter_map(Value::as_mapping_mut) {
        if let Some(members) = group
            .get_mut(Value::String("proxies".to_string()))
            .and_then(Value::as_sequence_mut)
        {
            members.retain(|member| {
                member
                    .as_str()
                    .is_none_or(|name| !metadata_nodes.contains(name))
            });
        }
        let group_type = group
            .get(Value::String("type".to_string()))
            .and_then(Value::as_str);
        if !matches!(group_type, Some("url-test" | "fallback")) {
            continue;
        }
        let is_url_test = group_type == Some("url-test");
        automatic_groups += 1;
        let url_key = Value::String("url".into());
        // Subscription-specific probe targets/statuses may be essential on a
        // different network. Fill missing defaults, never replace valid choices.
        if !group.contains_key(&url_key) {
            group.insert(
                url_key,
                Value::String("https://www.gstatic.com/generate_204".into()),
            );
            group
                .entry(Value::String("expected-status".into()))
                .or_insert(Value::Number(Number::from(204)));
        }
        for (key, value) in [
            ("interval", 300),
            ("timeout", 8_000),
            ("max-failed-times", 2),
        ] {
            group
                .entry(Value::String(key.into()))
                .or_insert(Value::Number(Number::from(value)));
        }
        if is_url_test {
            group
                .entry(Value::String("tolerance".into()))
                .or_insert(Value::Number(Number::from(150)));
        }
        group
            .entry(Value::String("lazy".into()))
            .or_insert(Value::Bool(false));
    }

    if !metadata_nodes.is_empty() {
        summary.warnings.push(format!(
            "已从有效配置排除 {} 个订阅状态伪节点",
            metadata_nodes.len()
        ));
    }
    if automatic_groups > 0 {
        summary.warnings.push(format!(
            "已为 {automatic_groups} 个自动代理组补齐健康检查默认值；保留订阅自定义检测参数"
        ));
    }
    Ok(())
}

fn apply_openai_policy(
    root: &mut Mapping,
    policy: &OpenAiPolicy,
    costs: &crate::openai_cost::ResolvedCosts,
    routing_mode: RoutingMode,
    summary: &mut ProfileSummary,
) -> AppResult<()> {
    if !policy.enabled {
        return Ok(());
    }

    let managed = routing_mode == RoutingMode::Rule && crate::openai_stability::manages(policy);
    let available_nodes: BTreeSet<String> = root
        .get(Value::String("proxies".to_string()))
        .and_then(Value::as_sequence)
        .into_iter()
        .flatten()
        .filter_map(Value::as_mapping)
        .filter_map(|node| {
            node.get(Value::String("name".to_string()))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    let mut selected = Vec::new();
    let mut seen = BTreeSet::new();
    for node in &policy.selected_nodes {
        if selected.len() >= usize::from(policy.max_nodes.clamp(1, 10)) {
            break;
        }
        if available_nodes.contains(&node.name)
            && crate::node_metadata::eligible(&node.name)
            && costs.allowed(&node.name)
            && seen.insert(node.name.clone())
        {
            selected.push(node.name.clone());
        }
    }

    // Put a valid manual choice first during startup, before the live manager
    // can apply it. Legacy Fallback continues to treat this as priority.
    if !managed || crate::openai_ranking::is_ranked(policy) {
        if let Some(index) = policy
            .runtime_manual_node
            .as_ref()
            .and_then(|name| selected.iter().position(|n| n == name))
        {
            let preferred = selected.remove(index);
            selected.insert(0, preferred);
            if !managed {
                summary.warnings.push(
                    "增强稳定策略已暂停；原手动节点作为基础 Fallback 优先项，失效时仍可回退".into(),
                );
            }
        }
    }
    let insufficient = selected.is_empty();
    if insufficient {
        summary.warnings.push(
            "OpenAI 符合地区与预算限制的有效节点为 0 个；托管路径拒绝新请求，请重新生成灾备"
                .to_string(),
        );
        selected.clear();
    }

    let groups_key = Value::String("proxy-groups".to_string());
    let groups = root
        .entry(groups_key)
        .or_insert_with(|| Value::Sequence(Vec::new()))
        .as_sequence_mut()
        .ok_or_else(|| AppError::Config("proxy-groups 必须是数组".to_string()))?;
    groups.retain(|group| {
        group
            .as_mapping()
            .and_then(|mapping| mapping.get(Value::String("name".to_string())))
            .and_then(Value::as_str)
            != Some(OPENAI_GROUP_NAME)
    });

    let mut group = Mapping::new();
    insert(
        &mut group,
        "name",
        Value::String(OPENAI_GROUP_NAME.to_string()),
    );
    insert(
        &mut group,
        "type",
        Value::String(
            if managed || insufficient {
                "select"
            } else {
                "fallback"
            }
            .to_string(),
        ),
    );
    // The previous manual pin can disappear on reload. If Mihomo cannot
    // restore it, the first selectable member must be REJECT, not another
    // user's exit, even before the stability worker gets its first tick.
    if managed || insufficient {
        let invalid_pin = managed
            && policy
                .runtime_manual_node
                .as_ref()
                .is_some_and(|pin| !selected.contains(pin));
        if invalid_pin {
            selected.insert(0, "REJECT".into());
        } else {
            selected.push("REJECT".into());
        }
    }
    insert(
        &mut group,
        "proxies",
        Value::Sequence(selected.into_iter().map(Value::String).collect()),
    );
    insert(
        &mut group,
        "url",
        Value::String("https://api.openai.com/v1/models".to_string()),
    );
    insert(&mut group, "interval", Value::Number(Number::from(300)));
    insert(&mut group, "lazy", Value::Bool(false));
    insert(&mut group, "timeout", Value::Number(Number::from(8_000)));
    insert(
        &mut group,
        "max-failed-times",
        Value::Number(Number::from(2)),
    );
    insert(
        &mut group,
        "expected-status",
        Value::Number(Number::from(401)),
    );
    insert(
        &mut group,
        "empty-fallback",
        Value::String("REJECT".to_string()),
    );
    groups.insert(0, Value::Mapping(group));

    for existing in groups.iter_mut().filter_map(Value::as_mapping_mut) {
        let is_global = existing
            .get(Value::String("name".to_string()))
            .and_then(Value::as_str)
            == Some("GLOBAL");
        if !is_global {
            continue;
        }
        let proxies = existing
            .entry(Value::String("proxies".to_string()))
            .or_insert_with(|| Value::Sequence(Vec::new()))
            .as_sequence_mut()
            .ok_or_else(|| AppError::Config("GLOBAL.proxies 必须是数组".to_string()))?;
        if !proxies
            .iter()
            .any(|value| value.as_str() == Some(OPENAI_GROUP_NAME))
        {
            proxies.insert(0, Value::String(OPENAI_GROUP_NAME.to_string()));
        }
    }

    let rules = root
        .entry(Value::String("rules".to_string()))
        .or_insert_with(|| Value::Sequence(Vec::new()))
        .as_sequence_mut()
        .ok_or_else(|| AppError::Config("rules 必须是数组".to_string()))?;
    rules.retain(|rule| {
        rule.as_str()
            .and_then(|value| value.rsplit(',').next())
            .map(str::trim)
            != Some(OPENAI_GROUP_NAME)
    });
    for (index, (rule_type, payload)) in OPENAI_RULES.iter().enumerate() {
        rules.insert(
            index,
            Value::String(format!("{rule_type},{payload},{OPENAI_GROUP_NAME}")),
        );
    }
    Ok(())
}

fn insert(mapping: &mut Mapping, key: &str, value: Value) {
    mapping.insert(Value::String(key.to_string()), value);
}

#[cfg(test)]
mod tests {
    use super::{build_effective_config, build_effective_config_with_policy, OPENAI_GROUP_NAME};
    use crate::models::{AppSettings, NetworkMode, OpenAiNodeScore, OpenAiPolicy, RoutingMode};
    use chrono::Utc;
    use serde_yaml::Value;

    const SOURCE: &str = r#"
mixed-port: 8888
allow-lan: true
external-controller: 0.0.0.0:9090
external-controller-unix: /tmp/untrusted.sock
listeners:
  - name: untrusted
    type: mixed
    port: 9999
proxies:
  - name: sample
    type: socks5
    server: 127.0.0.1
    port: 1080
proxy-groups:
  - name: PROXY
    type: select
    proxies: [sample]
rules:
  - MATCH,PROXY
"#;

    #[test]
    fn overrides_local_control_fields() {
        let settings = AppSettings {
            mixed_port: 7895,
            controller_port: 9095,
            ..Default::default()
        };
        let effective =
            build_effective_config(SOURCE, &settings, RoutingMode::Rule).expect("effective config");
        let document: Value = serde_yaml::from_str(&effective.yaml).expect("yaml");
        let root = document.as_mapping().expect("mapping");
        assert_eq!(
            root.get(Value::String("mixed-port".to_string()))
                .and_then(Value::as_u64),
            Some(7895)
        );
        assert_eq!(
            root.get(Value::String("allow-lan".to_string()))
                .and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(
            root.get(Value::String("external-controller".to_string()))
                .and_then(Value::as_str),
            Some("127.0.0.1:9095")
        );
        assert!(!root.contains_key(Value::String("external-controller-unix".to_string())));
        assert!(!root.contains_key(Value::String("listeners".to_string())));
    }

    #[test]
    fn only_enables_tun_for_tun_mode() {
        let settings = AppSettings {
            network_mode: NetworkMode::Tun,
            ..Default::default()
        };
        let effective =
            build_effective_config(SOURCE, &settings, RoutingMode::Rule).expect("effective config");
        let document: Value = serde_yaml::from_str(&effective.yaml).expect("yaml");
        let tun = document
            .as_mapping()
            .and_then(|root| root.get(Value::String("tun".to_string())))
            .and_then(Value::as_mapping)
            .expect("tun");
        assert_eq!(
            tun.get(Value::String("enable".to_string()))
                .and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(document["dns"]["enable"], true);
        assert_eq!(document["dns"]["listen"], "");
        #[cfg(windows)]
        assert_eq!(document["tun"]["device"], super::WINDOWS_TUN_DEVICE);
        assert_eq!(document["tun"]["inet6-address"][0], "fdfe:dcba:9876::1/126");
    }

    #[test]
    fn tun_dns_enables_internal_resolver_without_rewriting_subscription_choices() {
        let source = format!("{SOURCE}\ndns:\n  enable: false\n  listen: 0.0.0.0:1053\n  nameserver: ['https://dns.alidns.com/dns-query']\n  default-nameserver: [223.5.5.5]\n  fallback: ['tls://1.1.1.1:853']\n  nameserver-policy: {{'example.org': 119.29.29.29}}\n  enhanced-mode: fake-ip\n  fake-ip-range: 198.19.0.1/16\n  use-hosts: false\n  ipv6: false\n");
        let original = source.clone();
        let before: Value = serde_yaml::from_str(&source).unwrap();
        let settings = AppSettings {
            network_mode: NetworkMode::Tun,
            ..Default::default()
        };
        let effective = build_effective_config(&source, &settings, RoutingMode::Rule).unwrap();
        let after: Value = serde_yaml::from_str(&effective.yaml).unwrap();
        assert_eq!(source, original);
        assert_eq!(after["dns"]["enable"], true);
        assert_eq!(after["dns"]["listen"], "");
        for field in [
            "nameserver",
            "default-nameserver",
            "fallback",
            "nameserver-policy",
            "enhanced-mode",
            "fake-ip-range",
            "use-hosts",
            "ipv6",
        ] {
            assert_eq!(
                after["dns"][field], before["dns"][field],
                "preserve {field}"
            );
        }
        assert!(effective
            .summary
            .warnings
            .iter()
            .any(|warning| warning.contains("原始订阅未修改")));
        for network_mode in [NetworkMode::Manual, NetworkMode::SystemProxy] {
            let settings = AppSettings {
                network_mode,
                ..Default::default()
            };
            let other = build_effective_config(&source, &settings, RoutingMode::Rule).unwrap();
            let other: Value = serde_yaml::from_str(&other.yaml).unwrap();
            assert_eq!(other["dns"], before["dns"]);
        }
    }

    #[test]
    fn tun_dns_absent_or_empty_upstreams_use_core_defaults_and_native_validation() {
        let settings = AppSettings {
            network_mode: NetworkMode::Tun,
            ..Default::default()
        };
        for suffix in [
            "",
            "dns: null",
            "dns: {}",
            "dns: {enable: false, nameserver: [], default-nameserver: []}",
        ] {
            let source = format!("{SOURCE}\n{suffix}\n");
            let first = build_effective_config(&source, &settings, RoutingMode::Rule).unwrap();
            let document: Value = serde_yaml::from_str(&first.yaml).unwrap();
            assert_eq!(document["dns"]["enable"], true);
            assert_eq!(
                document["dns"]["nameserver"][0],
                "https://doh.pub/dns-query"
            );
            assert_eq!(
                document["dns"]["default-nameserver"]
                    .as_sequence()
                    .unwrap()
                    .len(),
                4
            );
            assert!(document["dns"]["respect-rules"].is_null());
            assert!(document["dns"]["skip-cert-verify"].is_null());
            let second = build_effective_config(&first.yaml, &settings, RoutingMode::Rule).unwrap();
            assert_eq!(first.yaml, second.yaml);
            if let Some(binary) = std::env::var_os("MIHOMO_TEST_BINARY") {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("tun-dns.yaml");
                std::fs::write(&path, &first.yaml).unwrap();
                crate::runtime::validate_file(std::path::Path::new(&binary), dir.path(), &path)
                    .expect("native TUN DNS config validation only");
            }
        }
    }

    #[test]
    fn tun_dns_rejects_malformed_values_without_echoing_credentials() {
        let settings = AppSettings {
            network_mode: NetworkMode::Tun,
            ..Default::default()
        };
        for dns in [
            "false",
            "[]",
            "{enable: wrong}",
            "{nameserver: not-a-list}",
            "{nameserver: [null]}",
            "{nameserver: ['  ']}",
            "{default-nameserver: 123}",
            "{fallback: false}",
            "{listen: 53}",
            "{respect-rules: true}",
            "{proxy-server-nameserver: {token: private-token}}",
        ] {
            let source = format!("{SOURCE}\ndns: {dns}\n");
            let error = build_effective_config(&source, &settings, RoutingMode::Rule)
                .unwrap_err()
                .to_string();
            assert!(error.contains("TUN DNS 预检失败"), "{dns}: {error}");
            assert!(!error.contains("private-token"));
        }
    }

    #[test]
    fn tun_dns_keeps_explicit_independent_proxy_resolution() {
        let settings = AppSettings {
            network_mode: NetworkMode::Tun,
            ..Default::default()
        };
        let source = format!("{SOURCE}\ndns:\n  enable: false\n  respect-rules: true\n  nameserver: ['https://dns.example.org/dns-query#PROXY']\n  proxy-server-nameserver: ['tls://1.1.1.1:853']\n  default-nameserver: [1.1.1.1]\n");
        let before: Value = serde_yaml::from_str(&source).unwrap();
        let effective = build_effective_config(&source, &settings, RoutingMode::Rule).unwrap();
        let after: Value = serde_yaml::from_str(&effective.yaml).unwrap();
        assert_eq!(after["dns"]["respect-rules"], true);
        assert_eq!(after["dns"]["nameserver"], before["dns"]["nameserver"]);
        assert_eq!(
            after["dns"]["proxy-server-nameserver"],
            before["dns"]["proxy-server-nameserver"]
        );
    }

    #[test]
    fn tun_address_family_follows_global_ipv6_without_enabling_dns_aaaa() {
        let settings = AppSettings {
            network_mode: NetworkMode::Tun,
            ..Default::default()
        };
        for enabled in [false, true] {
            let source = format!("{SOURCE}\nipv6: {enabled}\ndns: {{ipv6: false}}\n");
            let effective = build_effective_config(&source, &settings, RoutingMode::Rule).unwrap();
            let doc: Value = serde_yaml::from_str(&effective.yaml).unwrap();
            assert_eq!(
                doc["tun"]["inet6-address"].as_sequence().unwrap().len(),
                usize::from(enabled)
            );
            assert_eq!(doc["dns"]["ipv6"], false);
        }
    }

    #[test]
    fn overrides_subscription_routing_mode() {
        let effective =
            build_effective_config(SOURCE, &AppSettings::default(), RoutingMode::Global)
                .expect("effective config");
        let document: Value = serde_yaml::from_str(&effective.yaml).expect("yaml");
        assert_eq!(
            document
                .as_mapping()
                .and_then(|root| root.get(Value::String("mode".to_string())))
                .and_then(Value::as_str),
            Some("global")
        );
    }

    #[test]
    fn tcp_keepalive_defaults_preserve_explicit_subscription_choices() {
        let effective =
            build_effective_config(SOURCE, &AppSettings::default(), RoutingMode::Rule).unwrap();
        let document: Value = serde_yaml::from_str(&effective.yaml).unwrap();
        assert_eq!(document["keep-alive-idle"].as_i64(), Some(30));
        assert_eq!(document["keep-alive-interval"].as_i64(), Some(15));
        assert_eq!(document["disable-keep-alive"].as_bool(), Some(false));
        let source = format!(
            "{SOURCE}\nkeep-alive-idle: 45\nkeep-alive-interval: 20\ndisable-keep-alive: true\n"
        );
        let effective =
            build_effective_config(&source, &AppSettings::default(), RoutingMode::Rule).unwrap();
        let document: Value = serde_yaml::from_str(&effective.yaml).unwrap();
        assert_eq!(document["keep-alive-idle"].as_i64(), Some(45));
        assert_eq!(document["keep-alive-interval"].as_i64(), Some(20));
        assert_eq!(document["disable-keep-alive"].as_bool(), Some(true));
    }

    #[test]
    fn remembers_api_selections_in_every_network_mode() {
        for network_mode in [
            NetworkMode::Manual,
            NetworkMode::SystemProxy,
            NetworkMode::Tun,
        ] {
            let settings = AppSettings {
                network_mode,
                ..Default::default()
            };
            let effective = build_effective_config(SOURCE, &settings, RoutingMode::Rule).unwrap();
            let document: Value = serde_yaml::from_str(&effective.yaml).unwrap();
            assert_eq!(document["profile"]["store-selected"].as_bool(), Some(true));
            assert!(document["profile"]["store-fake-ip"].is_null());
            // Enabling persistence must not invent a successful or fixed node.
            assert_eq!(
                document["proxy-groups"][0]["proxies"][0].as_str(),
                Some("sample")
            );
            assert!(document["proxy-groups"][0]["default-selected"].is_null());
        }
    }

    #[test]
    fn selection_cache_preserves_other_profile_options() {
        for store_fake_ip in [true, false] {
            let source = format!(
                "{SOURCE}\nprofile:\n  store-selected: false\n  store-fake-ip: {store_fake_ip}\n"
            );
            let effective =
                build_effective_config(&source, &AppSettings::default(), RoutingMode::Rule)
                    .unwrap();
            let document: Value = serde_yaml::from_str(&effective.yaml).unwrap();
            assert_eq!(document["profile"]["store-selected"].as_bool(), Some(true));
            assert_eq!(
                document["profile"]["store-fake-ip"].as_bool(),
                Some(store_fake_ip)
            );
        }
    }

    #[test]
    fn selection_cache_accepts_empty_profile_and_is_idempotent() {
        let source = format!("{SOURCE}\nprofile:\n");
        let settings = AppSettings::default();
        let first = build_effective_config(&source, &settings, RoutingMode::Rule).unwrap();
        let second = build_effective_config(&first.yaml, &settings, RoutingMode::Rule).unwrap();
        assert_eq!(first.yaml, second.yaml);
        let document: Value = serde_yaml::from_str(&second.yaml).unwrap();
        assert_eq!(document["profile"]["store-selected"].as_bool(), Some(true));
    }

    #[test]
    fn selection_cache_rejects_malformed_profile_instead_of_dropping_it() {
        for malformed in ["false", "[]", "unexpected"] {
            let source = format!("{SOURCE}\nprofile: {malformed}\n");
            let result =
                build_effective_config(&source, &AppSettings::default(), RoutingMode::Rule);
            assert!(
                result.is_err(),
                "invalid profile must not be silently replaced"
            );
        }
    }

    #[test]
    fn injects_openai_fallback_and_priority_rules() {
        let mut policy = OpenAiPolicy {
            enabled: true,
            auto_maintain: true,
            selected_nodes: vec![node("JP sample", 96.0), node("JP sample-2", 88.0)],
            candidate_count: 2,
            healthy_count: 2,
            last_benchmarked_at: Some(Utc::now()),
            ..Default::default()
        };
        let source = SOURCE.replace(
            "  - name: sample\n    type: socks5\n    server: 127.0.0.1\n    port: 1080",
            "  - name: sample\n    type: socks5\n    server: 127.0.0.1\n    port: 1080\n  - name: sample-2\n    type: socks5\n    server: 127.0.0.1\n    port: 1081",
        );
        let source = source
            .replace("name: sample", "name: JP sample")
            .replace("proxies: [sample]", "proxies: [JP sample]");
        let effective = build_effective_config_with_policy(
            &source,
            &AppSettings {
                proxy_mode: crate::manual_outbound::ProxyMode::Ai,
                ..Default::default()
            },
            RoutingMode::Rule,
            Some(&policy),
        )
        .expect("effective config");
        let document: Value = serde_yaml::from_str(&effective.yaml).expect("yaml");
        let root = document.as_mapping().expect("root");
        let groups = root
            .get(Value::String("proxy-groups".to_string()))
            .and_then(Value::as_sequence)
            .expect("groups");
        let managed = groups[0].as_mapping().expect("managed group");
        assert_eq!(
            managed
                .get(Value::String("name".to_string()))
                .and_then(Value::as_str),
            Some(OPENAI_GROUP_NAME)
        );
        assert_eq!(
            managed
                .get(Value::String("type".to_string()))
                .and_then(Value::as_str),
            Some("fallback")
        );
        assert_eq!(
            managed
                .get(Value::String("expected-status".to_string()))
                .and_then(Value::as_u64),
            Some(401)
        );
        assert_eq!(
            managed
                .get(Value::String("proxies".to_string()))
                .and_then(Value::as_sequence)
                .map(Vec::len),
            Some(2)
        );
        let first_rule = root
            .get(Value::String("rules".to_string()))
            .and_then(Value::as_sequence)
            .and_then(|rules| rules.first())
            .and_then(Value::as_str)
            .expect("first rule");
        assert_eq!(
            first_rule,
            format!("DOMAIN-SUFFIX,openai.com,{OPENAI_GROUP_NAME}")
        );
        policy.stability_enabled = true;
        let stable = build_effective_config_with_policy(
            &source,
            &AppSettings {
                proxy_mode: crate::manual_outbound::ProxyMode::Ai,
                ..Default::default()
            },
            RoutingMode::Rule,
            Some(&policy),
        )
        .unwrap();
        let stable_doc: Value = serde_yaml::from_str(&stable.yaml).unwrap();
        assert_eq!(
            stable_doc["proxy-groups"][0]["type"].as_str(),
            Some("fallback")
        );
        let candidates = stable_doc["proxy-groups"][0]["proxies"]
            .as_sequence()
            .unwrap();
        assert_eq!(candidates.len(), 2);
        assert!(!candidates.iter().any(|n| n.as_str() == Some("REJECT")));
        policy.benchmark_version = crate::openai_ranking::BENCHMARK_VERSION;
        policy.stability_enabled = false;
        policy.runtime_manual_node = Some("JP sample-2".into());
        let ranked = build_effective_config_with_policy(
            &source,
            &AppSettings {
                proxy_mode: crate::manual_outbound::ProxyMode::Ai,
                ..Default::default()
            },
            RoutingMode::Rule,
            Some(&policy),
        )
        .unwrap();
        let ranked_doc: Value = serde_yaml::from_str(&ranked.yaml).unwrap();
        let group = &ranked_doc["proxy-groups"][0];
        assert_eq!(group["type"].as_str(), Some("select"));
        assert_eq!(group["proxies"][0].as_str(), Some("JP sample-2"));
        assert_eq!(group["proxies"][1].as_str(), Some("JP sample"));
        assert_eq!(group["proxies"][2].as_str(), Some("REJECT"));
        let mut missing = policy.clone();
        missing.runtime_manual_node = Some("JP removed".into());
        let blocked = build_effective_config_with_policy(
            &source,
            &AppSettings {
                proxy_mode: crate::manual_outbound::ProxyMode::Ai,
                ..Default::default()
            },
            RoutingMode::Rule,
            Some(&missing),
        )
        .unwrap();
        let blocked: Value = serde_yaml::from_str(&blocked.yaml).unwrap();
        let members = blocked["proxy-groups"][0]["proxies"].as_sequence().unwrap();
        assert_eq!(members[0].as_str(), Some("REJECT"));
        assert_eq!(
            members
                .iter()
                .filter(|m| m.as_str() == Some("REJECT"))
                .count(),
            1
        );
        assert!(members.iter().any(|m| m.as_str() == Some("JP sample"))); // recoverable in-place
        if let Some(binary) = std::env::var_os("MIHOMO_TEST_BINARY") {
            let root = tempfile::tempdir().unwrap();
            for (name, yaml) in [
                ("legacy-fallback.yaml", stable.yaml),
                ("ranked-selector.yaml", ranked.yaml),
            ] {
                let path = root.path().join(name);
                std::fs::write(&path, yaml).unwrap();
                crate::runtime::validate_file(std::path::Path::new(&binary), root.path(), &path)
                    .expect("native OpenAI strategy config");
            }
        }
    }

    #[test]
    fn paused_stability_keeps_value_budget_fail_closed() {
        let source="proxies:\n - {name: 'JP 1x', type: socks5, server: a.invalid, port: 1080}\n - {name: 'US 5x', type: socks5, server: b.invalid, port: 1080}\nproxy-groups: []\nrules: ['MATCH,DIRECT']";
        let policy = OpenAiPolicy {
            enabled: true,
            stability_enabled: true,
            selected_nodes: vec![node("JP 1x", 90.0), node("US 5x", 80.0)],
            runtime_costs: crate::openai_cost::CostPreferences {
                mode: crate::openai_cost::CostMode::Value,
                max_multiplier: Some(2.0),
                ..Default::default()
            },
            ..Default::default()
        };
        let settings = AppSettings {
            proxy_mode: crate::manual_outbound::ProxyMode::Ai,
            ..Default::default()
        };
        let result =
            build_effective_config_with_policy(source, &settings, RoutingMode::Rule, Some(&policy))
                .unwrap();
        let doc: Value = serde_yaml::from_str(&result.yaml).unwrap();
        assert_eq!(
            doc["proxy-groups"][0]["proxies"].as_sequence().unwrap(),
            &vec![Value::String("JP 1x".into())]
        );
        assert_eq!(doc["proxy-groups"][0]["type"], "fallback");
    }
    #[test]
    fn small_ai_pools_survive_policy_roundtrip_and_native_validation() {
        for count in [1usize, 2, 3, 10] {
            let mut source = "proxies:\n".to_string();
            for i in 0..count {
                source.push_str(&format!(
                    " - {{name: JP-{i}, type: socks5, server: 127.0.0.1, port: 1080}}\n"
                ));
            }
            source.push_str("proxy-groups:\n - {name: PROXY, type: select, proxies: [JP-0]}\nrules:\n - MATCH,PROXY\n");
            let original = OpenAiPolicy {
                enabled: true,
                stability_enabled: true,
                selected_nodes: (0..count).map(|i| node(&format!("JP-{i}"), 80.0)).collect(),
                candidate_count: count,
                healthy_count: count,
                ..Default::default()
            };
            let restored: OpenAiPolicy =
                serde_json::from_str(&serde_json::to_string(&original).unwrap()).unwrap();
            let settings = AppSettings {
                proxy_mode: crate::manual_outbound::ProxyMode::Ai,
                ..Default::default()
            };
            let effective = build_effective_config_with_policy(
                &source,
                &settings,
                RoutingMode::Rule,
                Some(&restored),
            )
            .unwrap();
            let document: Value = serde_yaml::from_str(&effective.yaml).unwrap();
            assert_eq!(
                document["proxy-groups"][0]["proxies"]
                    .as_sequence()
                    .unwrap()
                    .len(),
                count
            );
            if let Some(binary) = std::env::var_os("MIHOMO_TEST_BINARY") {
                let root = tempfile::tempdir().unwrap();
                let path = root.path().join("pool.yaml");
                std::fs::write(&path, effective.yaml).unwrap();
                crate::runtime::validate_file(std::path::Path::new(&binary), root.path(), &path)
                    .expect("native small pool config");
            }
        }
    }

    #[test]
    fn rejects_new_requests_when_no_eligible_nodes_still_exist() {
        let policy = OpenAiPolicy {
            enabled: true,
            selected_nodes: vec![node("removed", 80.0)],
            ..Default::default()
        };
        let effective = build_effective_config_with_policy(
            SOURCE,
            &AppSettings {
                proxy_mode: crate::manual_outbound::ProxyMode::Ai,
                ..Default::default()
            },
            RoutingMode::Rule,
            Some(&policy),
        )
        .expect("effective config");
        assert!(effective
            .summary
            .warnings
            .iter()
            .any(|warning| warning.contains("为 0 个")));
        assert!(effective.yaml.contains(OPENAI_GROUP_NAME));
        let doc: Value = serde_yaml::from_str(&effective.yaml).unwrap();
        assert_eq!(
            doc["proxy-groups"][0]["proxies"],
            serde_yaml::to_value(vec!["REJECT"]).unwrap()
        );
        assert!(doc["rules"][0]
            .as_str()
            .unwrap()
            .contains(OPENAI_GROUP_NAME));
    }

    #[test]
    fn filters_metadata_nodes_without_overriding_subscription_probes() {
        let source = r#"
proxies:
  - name: 剩余流量：15.61 GB
    type: socks5
    server: status.example.com
    port: 1080
  - name: node-a
    type: socks5
    server: a.example.com
    port: 1081
proxy-groups:
  - name: AUTO
    type: url-test
    proxies: [剩余流量：15.61 GB, node-a]
    url: http://www.gstatic.com/generate_204
    expected-status: 200
    tolerance: 80
rules:
  - MATCH,AUTO
"#;
        let effective = build_effective_config(source, &AppSettings::default(), RoutingMode::Rule)
            .expect("effective config");
        let document: Value = serde_yaml::from_str(&effective.yaml).expect("yaml");
        let root = document.as_mapping().expect("root");
        let proxies = root
            .get(Value::String("proxies".to_string()))
            .and_then(Value::as_sequence)
            .expect("proxies");
        assert_eq!(proxies.len(), 1);
        let group = root
            .get(Value::String("proxy-groups".to_string()))
            .and_then(Value::as_sequence)
            .and_then(|groups| groups.first())
            .and_then(Value::as_mapping)
            .expect("group");
        assert_eq!(
            group
                .get(Value::String("proxies".to_string()))
                .and_then(Value::as_sequence)
                .map(Vec::len),
            Some(1)
        );
        assert_eq!(
            group
                .get(Value::String("url".to_string()))
                .and_then(Value::as_str),
            Some("http://www.gstatic.com/generate_204")
        );
        assert_eq!(
            group
                .get(Value::String("expected-status".to_string()))
                .and_then(Value::as_u64),
            Some(200)
        );
        assert_eq!(
            group
                .get(Value::String("lazy".to_string()))
                .and_then(Value::as_bool),
            Some(false)
        );
        assert!(effective
            .summary
            .warnings
            .iter()
            .any(|warning| warning.contains("订阅状态伪节点")));
    }

    fn node(name: &str, score: f64) -> OpenAiNodeScore {
        OpenAiNodeScore {
            name: name.to_string(),
            latency_ms: 100,
            jitter_ms: 5,
            bandwidth_mbps: Some(50.0),
            connection_samples: 0,
            connection_successes: 0,
            quality_score: None,
            score,
            checked_at: Utc::now(),
        }
    }
}
