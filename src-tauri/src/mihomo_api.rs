use crate::error::{AppError, AppResult};
use crate::models::{AppSettings, RoutingMode};
use serde_json::{json, Value};
use std::time::Duration;
use url::Url;

/// Non-domain rules can be normalized by Mihomo (CIDR, regex, rule-set etc.).
/// Compare their count, and compare the entire leading domain overlay exactly.
/// Domain routes are always prepended; disabling also checks the base rule count.
struct RuleExpectation {
    mode: String,
    count: usize,
    prefix: Vec<(String, String, String)>,
}
impl RuleExpectation {
    fn from_yaml(yaml: &str) -> AppResult<Self> {
        let root: serde_yaml::Value = serde_yaml::from_str(yaml)
            .map_err(|_| AppError::Config("路由验收配置格式无效".into()))?;
        let mode = root["mode"].as_str().unwrap_or("rule").to_string();
        let rules = root["rules"].as_sequence().cloned().unwrap_or_default();
        let mut prefix = vec![];
        for rule in &rules {
            let Some(text) = rule.as_str() else { break };
            let parts: Vec<_> = text.split(',').map(str::trim).collect();
            if parts.len() != 3 || !matches!(parts[0], "DOMAIN" | "DOMAIN-WILDCARD") {
                break;
            }
            prefix.push((
                parts[0].replace('-', "").to_lowercase(),
                parts[1].to_string(),
                parts[2].to_string(),
            ));
        }
        Ok(Self {
            mode,
            count: rules.len(),
            prefix,
        })
    }
    fn check(&self, config: &Value, response: &Value) -> AppResult<()> {
        let mismatch =
            || AppError::Conflict("路由规则与核心实际状态不一致，请重新应用或关闭路由".into());
        if config["mode"].as_str() != Some(self.mode.as_str()) {
            return Err(mismatch());
        }
        let rules = response["rules"].as_array().ok_or_else(mismatch)?;
        if rules.len() != self.count {
            return Err(mismatch());
        }
        for (actual, (kind, payload, target)) in rules.iter().zip(&self.prefix) {
            if actual["type"].as_str().map(str::to_lowercase).as_ref() != Some(kind)
                || actual["payload"].as_str() != Some(payload.as_str())
                || actual["proxy"].as_str() != Some(target.as_str())
            {
                return Err(mismatch());
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct MihomoApiClient {
    client: reqwest::Client,
    base_url: Url,
    secret: String,
    #[cfg(target_os = "macos")]
    device_config: Option<serde_yaml::Value>,
}

/// The controller transport is not the tested node. Only its documented
/// delay-test 503/504 responses are probe failures; auth/reload/JSON errors
/// and an unreachable controller remain unknown.
#[derive(Debug, PartialEq, Eq)]
pub enum DelayProbe {
    Passed(u64),
    Failed,
    Unknown,
}

/// An HTTP acknowledgement is not a verified outbound. A broken or unclear
/// response can occur after the core has applied the requested mutation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyWriteState {
    Accepted,
    Unknown,
}

impl MihomoApiClient {
    pub fn new(settings: &AppSettings) -> AppResult<Self> {
        Self::from_endpoint(settings.controller_port, settings.controller_secret.clone())
    }

    pub(crate) fn for_reload(settings: &AppSettings, _app: &tauri::AppHandle) -> AppResult<Self> {
        let client = Self::new(settings)?;
        #[cfg(target_os = "macos")]
        {
            use tauri::Manager;
            Ok(Self {
                device_config: _app
                    .state::<crate::runtime::MihomoRuntime>()
                    .device_config(),
                ..client
            })
        }
        #[cfg(not(target_os = "macos"))]
        Ok(client)
    }

    pub fn from_endpoint(controller_port: u16, secret: String) -> AppResult<Self> {
        Self::from_endpoint_with_timeout(controller_port, secret, Duration::from_secs(10))
    }

    pub(crate) fn with_timeout(settings: &AppSettings, timeout: Duration) -> AppResult<Self> {
        Self::from_endpoint_with_timeout(
            settings.controller_port,
            settings.controller_secret.clone(),
            timeout,
        )
    }

    fn from_endpoint_with_timeout(
        controller_port: u16,
        secret: String,
        timeout: Duration,
    ) -> AppResult<Self> {
        Self::build_client(controller_port, secret, timeout, false)
    }

    fn build_client(
        controller_port: u16,
        secret: String,
        timeout: Duration,
        no_replay: bool,
    ) -> AppResult<Self> {
        let base_url = Url::parse(&format!("http://127.0.0.1:{controller_port}/"))
            .map_err(|error| AppError::Runtime(error.to_string()))?;
        let mut builder = reqwest::Client::builder().no_proxy().timeout(timeout);
        if no_replay {
            builder = builder
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never());
        }
        let client = builder
            .build()
            .map_err(|error| AppError::Runtime(error.to_string()))?;
        Ok(Self {
            client,
            base_url,
            secret,
            #[cfg(target_os = "macos")]
            device_config: None,
        })
    }

    /// Only this client performs user-initiated node mutations. Never follow a
    /// redirect or retry the request, even if the controller connection fails.
    pub(crate) fn for_node_selection(settings: &AppSettings) -> AppResult<Self> {
        Self::build_client(
            settings.controller_port,
            settings.controller_secret.clone(),
            Duration::from_secs(10),
            true,
        )
    }

    pub async fn wait_ready(&self, timeout: Duration) -> AppResult<Value> {
        let deadline = std::time::Instant::now() + timeout;
        let mut last_error = None;
        while std::time::Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            match tokio::time::timeout(remaining, self.get("version")).await {
                Err(_) => break,
                Ok(result) => match result {
                    Ok(value) => return Ok(value),
                    Err(error) => last_error = Some(error.to_string()),
                },
            }
            tokio::time::sleep(
                Duration::from_millis(150)
                    .min(deadline.saturating_duration_since(std::time::Instant::now())),
            )
            .await;
        }
        Err(AppError::Runtime(
            last_error.unwrap_or_else(|| "Mihomo API 启动超时".to_string()),
        ))
    }

    pub async fn proxies(&self) -> AppResult<Value> {
        self.get("proxies").await
    }

    #[cfg(windows)]
    pub(crate) async fn wait_tun_config(
        &self,
        device: &str,
        deadline: tokio::time::Instant,
    ) -> AppResult<Value> {
        // The controller starts before the TUN listener. A first successful
        // /configs response may still contain the disabled default listener.
        loop {
            if tokio::time::Instant::now() >= deadline {
                break;
            }
            if let Ok(Ok(config)) = tokio::time::timeout_at(deadline, self.get("configs")).await {
                if config["tun"]["enable"].as_bool() == Some(true) {
                    if config["tun"]["device"].as_str() == Some(device) {
                        return Ok(config);
                    }
                    return Err(AppError::TunStartup {
                        stage: crate::error::TunStage::Interface,
                        detail: "核心启用的 TUN 网卡与本次配置不一致".into(),
                        retryable: false,
                    });
                }
            }
            tokio::time::sleep_until(
                deadline.min(tokio::time::Instant::now() + Duration::from_millis(150)),
            )
            .await;
        }
        Err(AppError::TunStartup {
            stage: crate::error::TunStage::Interface,
            detail: "核心未在本地就绪总时限内确认 TUN 网卡；请查看内核初始化或驱动日志".into(),
            retryable: true,
        })
    }

    pub async fn proxy_providers(&self) -> AppResult<Value> {
        let url = self.path_url(&["providers", "proxies"])?;
        self.get_url(url).await
    }

    pub async fn rules(&self) -> AppResult<Value> {
        self.get("rules").await
    }

    /// One read of the existing controller, bounded by the caller's status budget.
    /// Reading a saved mode or a listening API alone cannot establish TUN ingress.
    pub(crate) async fn runtime_config(&self, budget: Duration) -> AppResult<Value> {
        tokio::time::timeout(budget, self.get("configs"))
            .await
            .map_err(|_| AppError::Runtime("核心入口配置读取超时，请刷新核对".into()))?
    }

    /// Verify the rule count, domain-rule prefix and runtime mode, not merely a successful PUT.
    /// No configuration or controller credentials are included in failure messages.
    pub(crate) async fn verify_rule_config(&self, yaml: &str) -> AppResult<()> {
        let expected = RuleExpectation::from_yaml(yaml)?;
        let (config, rules) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::try_join!(self.get("configs"), self.rules())
        })
        .await
        .map_err(|_| AppError::Runtime("路由核对超时，请刷新状态后重试".into()))?
        .map_err(|_| AppError::Runtime("路由核心状态读取失败，请检查核心后刷新状态".into()))?;
        expected.check(&config, &rules)
    }

    pub async fn connections(&self) -> AppResult<Value> {
        self.get("connections").await
    }

    pub async fn select_proxy(&self, group: &str, proxy: &str) -> AppResult<()> {
        let url = self.path_url(&["proxies", group])?;
        let response = self
            .client
            .put(url)
            .bearer_auth(&self.secret)
            .json(&json!({ "name": proxy }))
            .send()
            .await
            .map_err(|error| AppError::Runtime(error.to_string()))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(AppError::Runtime(format!(
                "Mihomo API HTTP {}",
                response.status().as_u16()
            )))
        }
    }

    pub(crate) async fn proxy_group(&self, group: &str, budget: Duration) -> AppResult<Value> {
        let url = self.path_url(&["proxies", group])?;
        tokio::time::timeout(budget, self.get_url(url))
            .await
            .map_err(|_| AppError::Runtime("策略组读取超时，请刷新核对".into()))?
    }

    pub(crate) async fn write_proxy_choice(
        &self,
        group: &str,
        node: Option<&str>,
    ) -> AppResult<ProxyWriteState> {
        let url = self.path_url(&["proxies", group])?;
        let request = match node {
            Some(node) => self.client.put(url).json(&json!({ "name": node })),
            None => self.client.delete(url),
        };
        let response = match request.bearer_auth(&self.secret).send().await {
            Ok(response) => response,
            Err(error) if error.is_builder() => {
                return Err(AppError::Runtime("节点请求无效，未发送".into()));
            }
            Err(_) => return Ok(ProxyWriteState::Unknown),
        };
        let status = response.status();
        if status.is_success() {
            return Ok(ProxyWriteState::Accepted);
        }
        // The bundled controller rejects invalid selection, unknown groups and
        // unauthorized requests before writing. Other outcomes are ambiguous.
        if matches!(status.as_u16(), 400 | 401 | 403 | 404 | 405) {
            return Err(AppError::Runtime(format!(
                "核心拒绝节点操作（HTTP {}）",
                status.as_u16()
            )));
        }
        Ok(ProxyWriteState::Unknown)
    }

    pub async fn delay(&self, proxy: &str, test_url: &str, timeout_ms: u32) -> AppResult<Value> {
        self.delay_expected(proxy, test_url, timeout_ms, None).await
    }

    pub async fn delay_expected(
        &self,
        proxy: &str,
        test_url: &str,
        timeout_ms: u32,
        expected_status: Option<&str>,
    ) -> AppResult<Value> {
        let mut url = self.path_url(&["proxies", proxy, "delay"])?;
        url.query_pairs_mut()
            .append_pair("url", test_url)
            .append_pair("timeout", &timeout_ms.clamp(1000, 30_000).to_string());
        if let Some(expected_status) = expected_status {
            url.query_pairs_mut()
                .append_pair("expected", expected_status);
        }
        self.get_url(url).await
    }

    /// A delay-test failure differs from a broken/auth-failed controller. Do not
    /// turn an unavailable controller into a measured zero or failed node.
    pub async fn node_latency_probe(
        &self,
        proxy: &str,
    ) -> (crate::node_test::NodeState, Option<u64>) {
        self.measured_probe(proxy, "https://www.gstatic.com/generate_204", "204", 5000)
            .await
    }

    pub(crate) async fn mcp_latency_probe(
        &self,
        proxy: &str,
        timeout_ms: u64,
    ) -> (crate::node_test::NodeState, Option<u64>) {
        self.measured_probe(
            proxy,
            "https://www.gstatic.com/generate_204",
            "204",
            timeout_ms.clamp(1000, 8000),
        )
        .await
    }

    pub async fn ai_health_probe(&self, proxy: &str) -> (crate::node_test::NodeState, Option<u64>) {
        self.measured_probe(proxy, "https://api.openai.com/v1/models", "401", 8000)
            .await
    }

    async fn measured_probe(
        &self,
        proxy: &str,
        target: &str,
        expected: &str,
        timeout_ms: u64,
    ) -> (crate::node_test::NodeState, Option<u64>) {
        use crate::node_test::NodeState;
        let Ok(mut url) = self.path_url(&["proxies", proxy, "delay"]) else {
            return (NodeState::Unavailable, None);
        };
        url.query_pairs_mut()
            .append_pair("url", target)
            .append_pair("timeout", &timeout_ms.to_string())
            .append_pair("expected", expected);
        let response = self
            .client
            .get(url)
            .bearer_auth(&self.secret)
            .timeout(Duration::from_millis(timeout_ms + 1000))
            .send()
            .await;
        match response {
            Ok(response) => match response.status().as_u16() {
                200 => match response
                    .json::<Value>()
                    .await
                    .ok()
                    .and_then(|v| v["delay"].as_u64())
                    .filter(|d| *d > 0 && *d <= timeout_ms)
                {
                    Some(delay) => (NodeState::Passed, Some(delay)),
                    _ => (NodeState::Unavailable, None),
                },
                504 => (NodeState::Timeout, None),
                503 => (NodeState::Failed, None),
                _ => (NodeState::Unavailable, None),
            },
            // A controller transport timeout is not proof of a node timeout.
            Err(_) => (NodeState::Unavailable, None),
        }
    }

    pub(crate) async fn health_probe(
        &self,
        proxy: &str,
        test_url: &str,
        expected: Option<&str>,
        timeout_ms: u64,
        controller_timeout: Duration,
    ) -> DelayProbe {
        let Ok(mut url) = self.path_url(&["proxies", proxy, "delay"]) else {
            return DelayProbe::Unknown;
        };
        url.query_pairs_mut()
            .append_pair("url", test_url)
            .append_pair("timeout", &timeout_ms.to_string());
        if let Some(expected) = expected {
            url.query_pairs_mut().append_pair("expected", expected);
        }
        let Ok(response) = self
            .client
            .get(url)
            .bearer_auth(&self.secret)
            .timeout(controller_timeout)
            .send()
            .await
        else {
            return DelayProbe::Unknown;
        };
        match response.status().as_u16() {
            200 => match response
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v["delay"].as_u64())
                .filter(|v| *v > 0 && *v <= timeout_ms)
            {
                Some(delay) => DelayProbe::Passed(delay),
                None => DelayProbe::Unknown,
            },
            503 | 504 => DelayProbe::Failed,
            _ => DelayProbe::Unknown,
        }
    }

    pub async fn group_delay(
        &self,
        group: &str,
        test_url: &str,
        timeout_ms: u32,
        expected_status: Option<&str>,
    ) -> AppResult<Value> {
        let mut url = self.path_url(&["group", group, "delay"])?;
        url.query_pairs_mut()
            .append_pair("url", test_url)
            .append_pair("timeout", &timeout_ms.clamp(1000, 30_000).to_string());
        if let Some(expected_status) = expected_status {
            url.query_pairs_mut()
                .append_pair("expected", expected_status);
        }
        self.get_url(url).await
    }

    pub async fn reload_config(&self, payload: &str) -> AppResult<()> {
        #[cfg(target_os = "macos")]
        let generated;
        #[cfg(target_os = "macos")]
        let payload = if let Some(config) = &self.device_config {
            generated = crate::runtime::with_device_config(payload, config)?;
            generated.as_str()
        } else {
            payload
        };
        let mut url = self.path_url(&["configs"])?;
        url.query_pairs_mut().append_pair("force", "true");
        let response = self
            .client
            .put(url)
            .bearer_auth(&self.secret)
            .json(&json!({ "path": "", "payload": payload }))
            .send()
            .await
            .map_err(|error| AppError::Runtime(error.to_string()))?;
        ensure_success(response.status())
    }

    pub async fn close_connection(&self, connection_id: &str) -> AppResult<()> {
        let url = self.path_url(&["connections", connection_id])?;
        let response = self
            .client
            .delete(url)
            .bearer_auth(&self.secret)
            .send()
            .await
            .map_err(|error| AppError::Runtime(error.to_string()))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(AppError::Runtime(format!(
                "Mihomo API HTTP {}",
                response.status().as_u16()
            )))
        }
    }

    pub async fn set_mode(&self, mode: RoutingMode) -> AppResult<()> {
        let url = self.path_url(&["configs"])?;
        let response = self
            .client
            .patch(url)
            .bearer_auth(&self.secret)
            .json(&json!({ "mode": mode.as_mihomo_mode() }))
            .send()
            .await
            .map_err(|error| AppError::Runtime(error.to_string()))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(AppError::Runtime(format!(
                "Mihomo API HTTP {}",
                response.status().as_u16()
            )))
        }
    }

    async fn get(&self, path: &str) -> AppResult<Value> {
        let url = self.path_url(&[path])?;
        self.get_url(url).await
    }

    async fn get_url(&self, url: Url) -> AppResult<Value> {
        let response = self
            .client
            .get(url)
            .bearer_auth(&self.secret)
            .send()
            .await
            .map_err(|error| AppError::Runtime(error.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(AppError::Runtime(format!(
                "Mihomo API HTTP {}",
                status.as_u16()
            )));
        }
        response
            .json()
            .await
            .map_err(|error| AppError::Runtime(error.to_string()))
    }

    fn path_url(&self, segments: &[&str]) -> AppResult<Url> {
        let mut url = self.base_url.clone();
        {
            let mut path = url
                .path_segments_mut()
                .map_err(|_| AppError::Runtime("无效 Mihomo API URL".to_string()))?;
            path.clear();
            for segment in segments {
                path.push(segment);
            }
        }
        Ok(url)
    }
}

fn ensure_success(status: reqwest::StatusCode) -> AppResult<()> {
    if status.is_success() {
        Ok(())
    } else {
        Err(AppError::Runtime(format!(
            "Mihomo API HTTP {}",
            status.as_u16()
        )))
    }
}

#[cfg(test)]
mod proxy_choice_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    async fn serve(listener: TcpListener, replies: Vec<(&str, Option<&str>)>) {
        for (method, reply) in replies {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_request(&mut stream).await;
            let (first, rest) = request.split_once("\r\n").unwrap();
            assert_eq!(first, format!("{method} /proxies/Group%20%2F%20A HTTP/1.1"));
            assert!(rest
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture"));
            if method == "PUT" {
                let body = rest.split_once("\r\n\r\n").unwrap().1;
                assert_eq!(
                    serde_json::from_str::<Value>(body).unwrap(),
                    json!({"name":"合成节点"})
                );
            }
            if let Some(reply) = reply {
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
        }
        // Leave the socket bound long enough to catch hidden retries/redirects.
        assert!(
            tokio::time::timeout(Duration::from_millis(80), listener.accept())
                .await
                .is_err()
        );
    }

    async fn read_request(stream: &mut TcpStream) -> String {
        let mut bytes = Vec::new();
        loop {
            let mut chunk = [0; 1024];
            let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut chunk))
                .await
                .unwrap()
                .unwrap();
            assert!(n > 0, "fixture request truncated");
            bytes.extend_from_slice(&chunk[..n]);
            assert!(bytes.len() < 8192);
            if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                let header = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                let content_len: usize = header
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .map_or(0, |value| value.parse().unwrap());
                if bytes.len() >= end + 4 + content_len {
                    return String::from_utf8(bytes).unwrap();
                }
            }
        }
    }

    async fn fixture() -> (TcpListener, MihomoApiClient) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = MihomoApiClient::for_node_selection(&AppSettings {
            controller_port: listener.local_addr().unwrap().port(),
            controller_secret: "fixture".into(),
            ..AppSettings::default()
        })
        .unwrap();
        (listener, api)
    }

    #[tokio::test]
    async fn target_group_get_put_get_has_one_write_and_no_full_list() {
        let (listener, api) = fixture().await;
        let before = "{\"type\":\"Selector\",\"now\":\"old\"}";
        let after = "{\"type\":\"Selector\",\"now\":\"合成节点\"}";
        let reply = |body: &str| {
            format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
        };
        let initial_reply = reply(before);
        let final_reply = reply(after);
        let server = serve(
            listener,
            vec![
                ("GET", Some(&initial_reply)),
                (
                    "PUT",
                    Some("HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"),
                ),
                ("GET", Some(&final_reply)),
            ],
        );
        let request = async {
            let group = "Group / A";
            let budget = Duration::from_secs(1);
            assert_eq!(api.proxy_group(group, budget).await.unwrap()["now"], "old");
            assert_eq!(
                api.write_proxy_choice(group, Some("合成节点"))
                    .await
                    .unwrap(),
                ProxyWriteState::Accepted
            );
            assert_eq!(
                api.proxy_group(group, budget).await.unwrap()["now"],
                "合成节点"
            );
        };
        tokio::join!(server, request);
    }

    #[tokio::test]
    async fn refusal_and_ambiguous_write_responses_are_distinct_and_not_replayed() {
        for (reply, outcome) in [
            (None, Some(ProxyWriteState::Unknown)),
            (Some("HTTP/1.1 307 Temporary Redirect\r\nLocation: /proxies/another\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"), Some(ProxyWriteState::Unknown)),
            (Some("HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"), Some(ProxyWriteState::Unknown)),
            (Some("HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"), None),
            (Some("HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"), Some(ProxyWriteState::Accepted)),
        ] {
            let (listener, api) = fixture().await;
            let server = serve(listener, vec![("DELETE", reply)]);
            let request = async {
                let result = api.write_proxy_choice("Group / A", None).await;
                match outcome {
                    Some(expected) => assert_eq!(result.unwrap(), expected),
                    None => assert!(result.unwrap_err().to_string().contains("HTTP 400")),
                }
            };
            tokio::join!(server, request);
        }
    }
}

#[cfg(test)]
mod readiness_deadline_tests {
    use super::*;
    #[cfg(windows)]
    #[tokio::test]
    async fn tun_config_waits_for_listener_and_shares_the_supplied_deadline() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for eventually_ready in [true, false] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client = MihomoApiClient::from_endpoint(
                listener.local_addr().unwrap().port(),
                "fixture".into(),
            )
            .unwrap();
            let server = tokio::spawn(async move {
                let mut round = 0;
                loop {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut bytes = [0; 2048];
                    let size = stream.read(&mut bytes).await.unwrap();
                    assert!(String::from_utf8_lossy(&bytes[..size]).starts_with("GET /configs "));
                    let ready = eventually_ready && round > 0;
                    round += 1;
                    let body = serde_json::json!({"tun": {"enable": ready, "device": if ready { "Serylane" } else { "" }}}).to_string();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    if stream.write_all(response.as_bytes()).await.is_err() {
                        break;
                    }
                }
            });
            let budget = if eventually_ready {
                Duration::from_secs(2)
            } else {
                Duration::from_millis(80)
            };
            let started = tokio::time::Instant::now();
            let result = client.wait_tun_config("Serylane", started + budget).await;
            if eventually_ready {
                assert_eq!(result.unwrap()["tun"]["enable"], true);
                assert!(
                    started.elapsed() >= Duration::from_millis(100),
                    "first HTTP 200 must not pass"
                );
            } else {
                assert_eq!(result.unwrap_err().stage(), "tun_interface");
                assert!(
                    started.elapsed() < Duration::from_millis(800),
                    "shared budget bounds controller wait"
                );
            }
            server.abort();
        }
    }
    #[tokio::test]
    async fn readiness_deadline_bounds_a_silent_controller_request() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client =
            MihomoApiClient::from_endpoint(listener.local_addr().unwrap().port(), "fixture".into())
                .unwrap();
        let server = tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            std::future::pending::<()>().await;
        });
        let started = std::time::Instant::now();
        assert!(client.wait_ready(Duration::from_millis(80)).await.is_err());
        assert!(
            started.elapsed() < Duration::from_millis(800),
            "must not inherit the 10s per-request timeout"
        );
        server.abort();
    }
}

#[cfg(test)]
mod node_latency_tests {
    use super::*;
    use crate::node_test::NodeState;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[tokio::test]
    async fn ai_health_uses_expected_401_not_controller_auth_status() {
        for (status, body, want) in [
            (200, r#"{"delay":75}"#, (NodeState::Passed, Some(75))),
            (200, r#"{"delay":0}"#, (NodeState::Unavailable, None)),
            (200, r#"{"delay":8001}"#, (NodeState::Unavailable, None)),
            (401, "{}", (NodeState::Unavailable, None)),
            (503, "{}", (NodeState::Failed, None)),
            (504, "{}", (NodeState::Timeout, None)),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client = MihomoApiClient::from_endpoint(
                listener.local_addr().unwrap().port(),
                "fixture".into(),
            )
            .unwrap();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut data = vec![0; 8192];
                let count = socket.read(&mut data).await.unwrap();
                let request = String::from_utf8_lossy(&data[..count]);
                assert!(request.starts_with("GET /proxies/A/delay?"));
                assert!(request.contains("timeout=8000") && request.contains("expected=401"));
                assert!(request.contains("api.openai.com"));
                socket.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            });
            assert_eq!(client.ai_health_probe("A").await, want);
            server.await.unwrap();
        }
    }
    #[tokio::test]
    async fn latency_protocol_keeps_unknown_distinct_and_uses_only_encoded_get() {
        for (status, body, want) in [
            (200, r#"{"delay":42}"#, (NodeState::Passed, Some(42))),
            (200, r#"{"delay":0}"#, (NodeState::Unavailable, None)),
            (200, r#"{"delay":5001}"#, (NodeState::Unavailable, None)),
            (200, r#"{"delay":-1}"#, (NodeState::Unavailable, None)),
            (200, "not-json", (NodeState::Unavailable, None)),
            (401, "{}", (NodeState::Unavailable, None)),
            (503, "{}", (NodeState::Failed, None)),
            (504, "{}", (NodeState::Timeout, None)),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut data = vec![0; 8192];
                let count = socket.read(&mut data).await.unwrap();
                let request = String::from_utf8_lossy(&data[..count]);
                assert!(request.starts_with("GET /proxies/A%2FB%20%3F/delay?"));
                assert!(request.contains("timeout=5000"));
                assert!(request.contains("expected=204"));
                assert!(request
                    .to_lowercase()
                    .contains("authorization: bearer fixture"));
                socket.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            });
            let client = MihomoApiClient::from_endpoint(port, "fixture".into()).unwrap();
            assert_eq!(client.node_latency_probe("A/B ?").await, want);
            server.await.unwrap();
        }
    }
}

#[cfg(test)]
mod routing_verification_tests {
    use super::*;
    #[test]
    fn routing_readback_requires_mode_count_order_domains_and_targets() {
        let expected = RuleExpectation::from_yaml("mode: rule\nrules: ['DOMAIN-WILDCARD,*.example.com,Exit','DOMAIN,example.com,Exit','MATCH,DIRECT']").unwrap();
        let actual = json!({"rules":[{"type":"DomainWildcard","payload":"*.example.com","proxy":"Exit"},{"type":"Domain","payload":"example.com","proxy":"Exit"},{"type":"Match","payload":"","proxy":"DIRECT"}]});
        expected.check(&json!({"mode":"rule"}), &actual).unwrap();
        assert!(expected.check(&json!({"mode":"global"}), &actual).is_err());
        for field in ["type", "payload", "proxy"] {
            let mut wrong = actual.clone();
            wrong["rules"][0][field] = json!("wrong");
            assert!(expected.check(&json!({"mode":"rule"}), &wrong).is_err());
        }
        let mut stale = actual.clone();
        stale["rules"].as_array_mut().unwrap().pop();
        assert!(expected.check(&json!({"mode":"rule"}), &stale).is_err());
        let mut reordered = actual.clone();
        reordered["rules"].as_array_mut().unwrap().swap(0, 1);
        assert!(expected.check(&json!({"mode":"rule"}), &reordered).is_err());
        let off = RuleExpectation::from_yaml("mode: rule\nrules: ['MATCH,DIRECT']").unwrap();
        assert!(off.check(&json!({"mode":"rule"}), &actual).is_err());
    }
    #[tokio::test]
    async fn routing_readback_connection_failure_is_not_success() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        drop(socket);
        let api = MihomoApiClient::from_endpoint(port, "fixture".into()).unwrap();
        assert!(api
            .verify_rule_config("mode: rule\nrules: []")
            .await
            .is_err());
    }
}

#[cfg(test)]
mod runtime_ingress_config_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn runtime_ingress_config_reads_actual_enablement_without_writing() {
        for enabled in [false, true] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let api = MihomoApiClient::from_endpoint(
                listener.local_addr().unwrap().port(),
                "fixture".into(),
            )
            .unwrap();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                let size = socket.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..size]);
                assert!(request.starts_with("GET /configs HTTP/1.1\r\n"));
                assert!(request
                    .to_lowercase()
                    .contains("authorization: bearer fixture"));
                let body =
                    json!({"mode":"rule","tun":{"enable":enabled,"device":"Serylane"}}).to_string();
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            });
            let config = api.runtime_config(Duration::from_secs(1)).await.unwrap();
            assert_eq!(config["tun"]["enable"].as_bool(), Some(enabled));
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn runtime_ingress_config_read_failure_is_not_proxy_off() {
        for (status, body) in [(401, "{}"), (200, "not json")] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let api = MihomoApiClient::from_endpoint(
                listener.local_addr().unwrap().port(),
                "fixture".into(),
            )
            .unwrap();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                let size = socket.read(&mut request).await.unwrap();
                assert!(size > 0);
                socket.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            });
            assert!(api.runtime_config(Duration::from_secs(1)).await.is_err());
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn runtime_ingress_config_read_honors_status_budget() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api =
            MihomoApiClient::from_endpoint(listener.local_addr().unwrap().port(), "fixture".into())
                .unwrap();
        let server = tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            std::future::pending::<()>().await;
        });
        let started = std::time::Instant::now();
        assert!(api.runtime_config(Duration::from_millis(60)).await.is_err());
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "must not wait for the controller client's 10-second timeout"
        );
        server.abort();
    }
}
