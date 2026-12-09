use crate::error::{AppError, AppResult};
use crate::lifecycle::{Purpose, PROCESS_LIFECYCLE};
use crate::models::RuntimePhase;
use crate::tun_service;
use crate::tun_service::lifecycle::HeartbeatState;
use chrono::{DateTime, Utc};
#[cfg(not(windows))]
use rand::RngCore;
use regex::Regex;
use serde::Serialize;
use std::collections::VecDeque;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
#[cfg(not(target_os = "macos"))]
use std::net::TcpListener;
#[cfg(target_os = "macos")]
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::Child;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

#[cfg(windows)]
#[path = "windows_process.rs"]
mod windows_process;
#[cfg(windows)]
use windows_process::Child;

const MAX_LOG_LINES: usize = 2_000;
const VALIDATION_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_VALIDATION_LOG_BYTES: u64 = 2 * 1024 * 1024;
const VALIDATION_DIAGNOSTIC_BYTES: u64 = 32 * 1024;

#[cfg(target_os = "macos")]
const TUN_PORT_HANDOFF_TIMEOUT: Duration = Duration::from_secs(35);

type ProxyPorts = [(&'static str, Option<u16>); 2];

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
enum TunPorts {
    Running(ProxyPorts),
    Released {
        ports: ProxyPorts,
        deadline: Instant,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BinaryInfo {
    pub available: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeLog {
    pub timestamp: DateTime<Utc>,
    pub level: String,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub state: String,
    pub phase: RuntimePhase,
    pub binary_available: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub config_path: Option<String>,
    pub message: String,
    pub pid: Option<u32>,
    pub started_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

#[derive(Default)]
pub struct MihomoRuntime {
    child: Mutex<Option<Child>>,
    phase: Mutex<RuntimePhase>,
    binary_path: Mutex<Option<PathBuf>>,
    binary_version: Mutex<Option<String>>,
    config_path: Mutex<Option<PathBuf>>,
    started_at: Mutex<Option<DateTime<Utc>>>,
    last_error: Mutex<Option<String>>,
    logs: Arc<Mutex<VecDeque<RuntimeLog>>>,
    tun_lease: Mutex<Option<String>>,
    tun_pid: Mutex<Option<u32>>,
    tun_heartbeat_stop: Mutex<Option<Arc<AtomicBool>>>,
    tun_heartbeat_state: Arc<Mutex<HeartbeatState>>,
    #[cfg(target_os = "macos")]
    tun_ports: Mutex<Option<TunPorts>>,
    #[cfg(target_os = "macos")]
    device_config: Mutex<Option<serde_yaml::Value>>,
    #[cfg(target_os = "macos")]
    device_proxy_owned: AtomicBool,
}

impl MihomoRuntime {
    pub fn start(&self, app: &AppHandle, source: &str) -> AppResult<RuntimeStatus> {
        self.start_attempt(|| {
            self.start_process(
                app,
                source,
                #[cfg(target_os = "macos")]
                None,
            )
        })
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn start_with_device(
        &self,
        app: &AppHandle,
        source: &str,
    ) -> AppResult<RuntimeStatus> {
        let base: serde_yaml::Value =
            serde_yaml::from_str(source).map_err(|error| AppError::Config(error.to_string()))?;
        let mut device = base
            .get("tun")
            .cloned()
            .filter(serde_yaml::Value::is_mapping)
            .ok_or_else(|| AppError::Config("缺少 TUN 配置".into()))?;
        let ipv6 = device
            .get("inet6-address")
            .and_then(serde_yaml::Value::as_sequence)
            .is_some_and(|addresses| !addresses.is_empty());
        device["stack"] = serde_yaml::Value::String("gvisor".into());
        device["auto-route"] = serde_yaml::Value::Bool(false);
        self.start_attempt(|| {
            let lease = new_tun_lease();
            let descriptor = tun_service::open_device(&lease, ipv6).map_err(AppError::Platform)?;
            device["file-descriptor"] = serde_yaml::Value::Number(descriptor.as_raw_fd().into());
            let result = with_device_config(source, &device)
                .and_then(|yaml| self.start_process(app, &yaml, Some(&descriptor)));
            let status = match result {
                Ok(status) => status,
                Err(error) => {
                    let _ = tun_service::stop_lease(&lease);
                    return Err(error);
                }
            };
            *lock(&self.tun_lease, "tun lease")? = Some(lease.clone());
            *lock(&self.device_config, "delegated device config")? = Some(device);
            self.start_tun_heartbeat(lease);
            if let Err(error) = self.set_device_route(false) {
                self.stop(Some(app))?;
                return Err(error);
            }
            Ok(status)
        })
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn device_config(&self) -> Option<serde_yaml::Value> {
        self.device_config.lock().ok()?.clone()
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn device_descriptor(&self) -> Option<i64> {
        self.device_config
            .lock()
            .ok()?
            .as_ref()?
            .get("file-descriptor")?
            .as_i64()
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn set_device_route(&self, enabled: bool) -> AppResult<()> {
        let pid = self
            .running_identity()
            .map(|identity| identity.0)
            .ok_or_else(|| AppError::Runtime("TUN 核心未运行".into()))?;
        let lease = lock(&self.tun_lease, "tun lease")?
            .clone()
            .ok_or_else(|| AppError::Runtime("TUN 会话已失效".into()))?;
        tun_service::set_device_route(&lease, pid, enabled).map_err(AppError::Platform)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn device_proxy_owned(&self) -> bool {
        self.device_proxy_owned.load(Ordering::Acquire)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn set_device_proxy(&self, proxy: Option<(u16, &str)>) -> AppResult<()> {
        let lease = lock(&self.tun_lease, "tun lease")?
            .clone()
            .ok_or_else(|| AppError::Runtime("TUN 会话已失效".into()))?;
        if proxy.is_some() {
            self.device_proxy_owned.store(true, Ordering::Release);
        }
        tun_service::set_device_proxy(&lease, proxy).map_err(AppError::Platform)?;
        if proxy.is_none() {
            self.device_proxy_owned.store(false, Ordering::Release);
        }
        Ok(())
    }

    fn start_attempt<T>(&self, operation: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
        if self.is_running()? {
            return Err(AppError::Conflict("Mihomo 已经在运行".to_string()));
        }
        {
            let mut phase = lock(&self.phase, "phase")?;
            if matches!(
                *phase,
                RuntimePhase::Validating
                    | RuntimePhase::Starting
                    | RuntimePhase::Running
                    | RuntimePhase::Stopping
                    | RuntimePhase::Recovering
            ) {
                return Err(AppError::Conflict(
                    "Mihomo 正在处理运行状态，请稍后重试".to_string(),
                ));
            }
            *phase = RuntimePhase::Validating;
        }
        let result = operation();
        if let Err(error) = &result {
            // Only this failed attempt with no owned process/lease can become
            // retryable. Never stop a live session or relax in-flight guards.
            if let (Ok(child), Ok(lease)) = (self.child.lock(), self.tun_lease.lock()) {
                if child.is_none() && lease.is_none() {
                    if let Ok(mut phase) = self.phase.lock() {
                        if matches!(*phase, RuntimePhase::Validating | RuntimePhase::Starting) {
                            if let Ok(mut last_error) = self.last_error.lock() {
                                *last_error = Some(redact(&error.to_string()));
                            }
                            *phase = RuntimePhase::Crashed;
                        }
                    }
                }
            }
        }
        result
    }

    fn start_process(
        &self,
        app: &AppHandle,
        source: &str,
        #[cfg(target_os = "macos")] descriptor: Option<&OwnedFd>,
    ) -> AppResult<RuntimeStatus> {
        let binary = resolve_binary(Some(app))
            .ok_or_else(|| AppError::Runtime("未找到 Mihomo sidecar".to_string()))?;
        let ports = preflight_ports(source)?;
        #[cfg(not(target_os = "macos"))]
        let _ = ports;
        let profile_dir = runtime_directory(app)?;
        let config_path = profile_dir.join("active.yaml");
        write_private_file(&config_path, source.as_bytes())?;
        validate_file(&binary, &profile_dir, &config_path)?;

        self.set_phase(RuntimePhase::Starting);
        if let Some(feedback) = app.try_state::<crate::connection_feedback::ConnectionFeedback>() {
            feedback.starting(app);
        }
        let version = binary_version(&binary).ok();
        let mut command = Command::new(&binary);
        command
            .arg("-d")
            .arg(&profile_dir)
            .arg("-f")
            .arg(&config_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(target_os = "macos")]
        if let Some(descriptor) = descriptor {
            use std::os::unix::process::CommandExt;
            let raw = descriptor.as_raw_fd();
            unsafe {
                command.pre_exec(move || inherit_device(raw));
            }
        }
        // Timestamp the run before the core can emit any startup diagnostics.
        let started_at = Utc::now();
        let mut child = spawn_core_command(&mut command, None, Purpose::Runtime)
            .map_err(|error| AppError::Runtime(error.to_string()))?;
        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(self.logs.clone(), "stdout", stdout);
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(self.logs.clone(), "stderr", stderr);
        }
        let pid = child.id();
        *lock(&self.child, "child")? = Some(child);
        #[cfg(target_os = "macos")]
        {
            *lock(&self.tun_ports, "TUN proxy ports")? =
                descriptor.map(|_| TunPorts::Running(ports));
        }
        *lock(&self.binary_path, "binary path")? = Some(binary);
        *lock(&self.binary_version, "binary version")? = version;
        *lock(&self.config_path, "config path")? = Some(config_path);
        *lock(&self.started_at, "started at")? = Some(started_at);
        *lock(&self.last_error, "last error")? = None;
        self.set_phase(RuntimePhase::Running);
        self.push_log("info", "runtime", format!("Mihomo started with pid {pid}"));
        Ok(self.status(Some(app)))
    }

    pub fn start_tun(&self, app: &AppHandle, source: &str) -> AppResult<RuntimeStatus> {
        #[cfg(windows)]
        {
            let session = tun_service::status();
            if !session.ready() {
                return Err(AppError::Platform(session.message));
            }
            // Elevated Windows sessions own the core directly. They do not
            // create a macOS helper lease or claim a persistent service exists.
            self.start(app, source)
        }
        #[cfg(not(windows))]
        {
            self.start_attempt(|| self.start_privileged_tun(app, source))
        }
    }

    #[cfg(not(windows))]
    fn start_privileged_tun(&self, app: &AppHandle, source: &str) -> AppResult<RuntimeStatus> {
        let helper = tun_service::status();
        if !helper.ready() {
            return Err(AppError::Platform(helper.message));
        }
        let ports = preflight_ports(source)?;
        #[cfg(not(target_os = "macos"))]
        validate_source(app, source)?;
        self.set_phase(RuntimePhase::Starting);

        let lease = new_tun_lease();
        let started_at = Utc::now();
        let started = tun_service::start(source, &lease)?;
        let config_path = PathBuf::from(&started.config_path);
        let binary_path = config_path.parent().map(|parent| parent.join("mihomo"));

        *lock(&self.tun_lease, "tun lease")? = Some(lease.clone());
        *lock(&self.tun_pid, "tun pid")? = Some(started.pid);
        #[cfg(target_os = "macos")]
        {
            *lock(&self.tun_ports, "TUN proxy ports")? = Some(TunPorts::Running(ports));
        }
        #[cfg(not(target_os = "macos"))]
        let _ = ports;
        *lock(&self.binary_path, "binary path")? = binary_path;
        *lock(&self.binary_version, "binary version")? = started.version;
        *lock(&self.config_path, "config path")? = Some(config_path);
        *lock(&self.started_at, "started at")? = Some(started_at);
        *lock(&self.last_error, "last error")? = None;
        self.start_tun_heartbeat(lease);
        self.set_phase(RuntimePhase::Running);
        self.push_log(
            "info",
            "runtime",
            format!("Privileged TUN Mihomo started with pid {}", started.pid),
        );
        Ok(self.status(Some(app)))
    }

    pub fn stop(&self, app: Option<&AppHandle>) -> AppResult<RuntimeStatus> {
        if let Some(app) = app {
            crate::node_test::invalidate(app);
        }
        if let Some(app) = app {
            if let Some(feedback) =
                app.try_state::<crate::connection_feedback::ConnectionFeedback>()
            {
                feedback.invalidate(app);
            }
        }
        self.set_phase(RuntimePhase::Stopping);
        self.stop_tun_heartbeat();
        #[cfg(target_os = "macos")]
        {
            lock(&self.device_config, "delegated device config")?.take();
            self.device_proxy_owned.store(false, Ordering::Release);
        }
        let lease = lock(&self.tun_lease, "tun lease")?.take();
        #[cfg(target_os = "macos")]
        let had_lease = lease.is_some();
        let tun_stop_result = match lease {
            Some(lease) => tun_service::stop_lease(&lease),
            None => Ok(()),
        };
        #[cfg(target_os = "macos")]
        if had_lease {
            let mut ownership = lock(&self.tun_ports, "TUN proxy ports")?;
            if let Some(TunPorts::Running(ports)) = ownership.take() {
                if tun_stop_result.is_ok() {
                    *ownership = Some(TunPorts::Released {
                        ports,
                        deadline: Instant::now() + TUN_PORT_HANDOFF_TIMEOUT,
                    });
                }
            }
        }
        *lock(&self.tun_pid, "tun pid")? = None;
        {
            let mut child_guard = lock(&self.child, "child")?;
            if let Some(child) = child_guard.as_mut() {
                let pid = child.id();
                let _ = child.kill();
                let _ = child.wait();
                self.push_log("info", "runtime", format!("Mihomo stopped with pid {pid}"));
            }
            *child_guard = None;
        }
        *lock(&self.started_at, "started at")? = None;
        self.set_phase(RuntimePhase::Stopped);
        let status = self.status(app);
        tun_stop_result?;
        Ok(status)
    }

    /// The TUN owner and the replacement use different macOS UIDs. An
    /// acknowledged stop can leave the old TCP sockets in the kernel for two
    /// MSLs. Keep the saved ports and wait only on that handoff.
    #[cfg(target_os = "macos")]
    pub(crate) fn wait_for_tun_ports(
        &self,
        mixed_port: u16,
        controller_port: u16,
        admitting: impl Fn() -> bool,
    ) -> AppResult<()> {
        let Some(TunPorts::Released { ports, deadline }) =
            *lock(&self.tun_ports, "TUN proxy ports")?
        else {
            return Ok(());
        };
        wait_for_port_handoff(
            [
                ("mixed port", mixed_port),
                ("controller port", controller_port),
            ],
            ports,
            deadline,
            admitting,
            bind_local_port,
            |deadline| tcp_socket_snapshot(deadline).ok(),
            std::thread::sleep,
        )
    }

    pub fn status(&self, app: Option<&AppHandle>) -> RuntimeStatus {
        let mut phase = self
            .phase
            .lock()
            .map(|value| *value)
            .unwrap_or(RuntimePhase::Crashed);
        let mut pid = None;
        if let Ok(mut child_guard) = self.child.lock() {
            if let Some(child) = child_guard.as_mut() {
                pid = Some(child.id());
                match child.try_wait() {
                    Ok(Some(exit)) => {
                        let message = format!("Mihomo exited with {exit}");
                        if let Ok(mut error) = self.last_error.lock() {
                            *error = Some(message.clone());
                        }
                        self.push_log("error", "runtime", message);
                        *child_guard = None;
                        phase = RuntimePhase::Crashed;
                        self.set_phase(phase);
                        pid = None;
                    }
                    Ok(None) => {
                        phase = RuntimePhase::Running;
                    }
                    Err(error) => {
                        if let Ok(mut last_error) = self.last_error.lock() {
                            *last_error = Some(error.to_string());
                        }
                        phase = RuntimePhase::Crashed;
                        self.set_phase(phase);
                    }
                }
            }
        }

        let tun_active = self
            .tun_lease
            .lock()
            .ok()
            .is_some_and(|lease| lease.is_some());
        if tun_active {
            let privileged = self.tun_pid.lock().ok().and_then(|value| *value);
            pid = pid.or(privileged);
            let heartbeat_error = self
                .tun_heartbeat_state
                .lock()
                .ok()
                .and_then(|value| value.error.clone());
            if let Some(error) = heartbeat_error {
                if let Ok(mut last_error) = self.last_error.lock() {
                    *last_error = Some(error);
                }
                phase = RuntimePhase::Crashed;
                self.set_phase(phase);
            } else if privileged.is_some() && phase != RuntimePhase::Crashed {
                phase = RuntimePhase::Running;
            }
        }

        let cached_path = self.binary_path.lock().ok().and_then(|p| p.clone());
        let cached_version = self.binary_version.lock().ok().and_then(|v| v.clone());
        let binary_info = if let Some(path) = cached_path.filter(|p| p.is_file()) {
            BinaryInfo {
                available: true,
                path: Some(path.display().to_string()),
                version: if pid.is_some() || tun_active {
                    cached_version
                } else {
                    VERSION_CACHE.get().and_then(|cache| cache.version(&path))
                },
                message: "代理服务文件已就绪".into(),
            }
        } else {
            binary_snapshot(app)
        };
        let binary_path = self
            .binary_path
            .lock()
            .ok()
            .and_then(|value| value.as_ref().map(|path| path.display().to_string()))
            .or(binary_info.path.clone());
        let version = binary_info.version.clone();
        let config_path = self
            .config_path
            .lock()
            .ok()
            .and_then(|value| value.as_ref().map(|path| path.display().to_string()));
        let started_at = self.started_at.lock().ok().and_then(|value| *value);
        let last_error = self.last_error.lock().ok().and_then(|value| value.clone());

        let message = match phase {
            RuntimePhase::Running => "Mihomo 正在运行".to_string(),
            RuntimePhase::Validating => "正在校验配置".to_string(),
            RuntimePhase::Starting => "正在启动 Mihomo".to_string(),
            RuntimePhase::Stopping => "正在停止 Mihomo".to_string(),
            RuntimePhase::Crashed => last_error
                .clone()
                .unwrap_or_else(|| "Mihomo 异常退出".to_string()),
            _ if binary_info.available => "Mihomo 已停止".to_string(),
            _ => binary_info.message.clone(),
        };
        RuntimeStatus {
            state: if phase == RuntimePhase::Running {
                "running"
            } else {
                "stopped"
            }
            .to_string(),
            phase,
            binary_available: binary_info.available,
            binary_path,
            version,
            config_path,
            message,
            pid,
            started_at,
            last_error,
        }
    }

    pub fn logs(&self, limit: usize) -> Vec<RuntimeLog> {
        let limit = limit.clamp(1, MAX_LOG_LINES);
        let mut logs: Vec<RuntimeLog> = self
            .logs
            .lock()
            .map(|logs| {
                logs.iter()
                    .rev()
                    .take(limit)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect()
            })
            .unwrap_or_default();
        let include_tun = self
            .tun_lease
            .lock()
            .ok()
            .is_some_and(|lease| lease.is_some())
            || self.tun_pid.lock().ok().is_some_and(|pid| pid.is_some());
        if include_tun {
            logs.extend(tun_service::logs(limit).into_iter().map(|log| RuntimeLog {
                timestamp: log.timestamp,
                level: log.level,
                source: format!("tun-helper/{}", log.source),
                message: log.message,
            }));
            logs.sort_by_key(|log| log.timestamp);
            if logs.len() > limit {
                logs.drain(..logs.len() - limit);
            }
        }
        logs
    }

    pub(crate) fn running_identity(&self) -> Option<(u32, DateTime<Utc>)> {
        if !self.is_running().ok()? {
            return None;
        }
        let started = (*self.started_at.lock().ok()?)?;
        let pid = self
            .child
            .lock()
            .ok()?
            .as_ref()
            .map(|child| child.id())
            .or_else(|| self.tun_pid.lock().ok().and_then(|pid| *pid))?;
        Some((pid, started))
    }

    /// Reap only our local child; never infer a crash from an empty PID or
    /// perform an XPC or connectivity probe in the supervisor's polling path.
    #[cfg(target_os = "macos")]
    pub(crate) fn crashed_run(&self, started: DateTime<Utc>) -> bool {
        if self.started_at.lock().ok().and_then(|v| *v) != Some(started) {
            return false;
        }
        let _ = self.is_running();
        self.phase
            .lock()
            .is_ok_and(|phase| *phase == RuntimePhase::Crashed)
            || self
                .tun_heartbeat_state
                .lock()
                .is_ok_and(|state| state.error.is_some())
    }

    pub fn clear_logs(&self) {
        if let Ok(mut logs) = self.logs.lock() {
            logs.clear();
        }
    }

    fn is_running(&self) -> AppResult<bool> {
        if lock(&self.tun_pid, "tun pid")?.is_some()
            && self
                .tun_heartbeat_state
                .lock()
                .map_err(|_| AppError::Runtime("tun heartbeat lock poisoned".to_string()))?
                .error
                .is_none()
        {
            return Ok(true);
        }
        let mut child_guard = lock(&self.child, "child")?;
        match child_guard.as_mut() {
            Some(child) => match child
                .try_wait()
                .map_err(|error| AppError::Runtime(error.to_string()))?
            {
                Some(exit) => {
                    *child_guard = None;
                    self.set_phase(RuntimePhase::Crashed);
                    let message = format!("Mihomo exited with {exit}");
                    self.push_log("error", "runtime", message.clone());
                    *lock(&self.last_error, "last error")? = Some(message);
                    Ok(false)
                }
                None => Ok(true),
            },
            None => Ok(false),
        }
    }

    fn set_phase(&self, phase: RuntimePhase) {
        if let Ok(mut value) = self.phase.lock() {
            *value = phase;
        }
    }

    fn push_log(&self, level: &str, source: &str, message: String) {
        push_log(&self.logs, level, source, message);
    }

    #[cfg(not(windows))]
    fn start_tun_heartbeat(&self, lease: String) {
        self.stop_tun_heartbeat();
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.tun_heartbeat_stop.lock() {
            *guard = Some(stop.clone());
        }
        let heartbeat_state = self.tun_heartbeat_state.clone();
        let generation = match heartbeat_state.lock() {
            Ok(mut state) => state.begin(),
            Err(_) => return,
        };
        std::thread::spawn(move || {
            let mut failures = 0_u8;
            #[cfg(target_os = "macos")]
            let mut silence =
                tun_service::lifecycle::LeaseWindow::new(tun_service::lifecycle::awake_time());
            while !stop.load(Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_secs(4));
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let result = tun_service::heartbeat(&lease);
                // The request can finish after stop/start. Fence both local
                // reporting and the daemon stop separately, not just the sleep.
                if stop.load(Ordering::Acquire) {
                    break;
                }
                match result {
                    Ok(()) => {
                        failures = 0;
                        #[cfg(target_os = "macos")]
                        {
                            silence = tun_service::lifecycle::LeaseWindow::new(
                                tun_service::lifecycle::awake_time(),
                            );
                        }
                    }
                    Err(error) => {
                        failures = failures.saturating_add(1);
                        #[cfg(target_os = "macos")]
                        let expired = silence.expired(tun_service::lifecycle::awake_time());
                        #[cfg(not(target_os = "macos"))]
                        let expired = true;
                        if failures >= 3 && expired {
                            let current = heartbeat_state.lock().is_ok_and(|mut state| {
                                state.fail_if_current(
                                    generation,
                                    format!("TUN Helper 心跳失败：{error}"),
                                )
                            });
                            if current {
                                let _ = tun_service::stop_lease(&lease);
                            }
                            break;
                        }
                    }
                }
            }
        });
    }

    fn stop_tun_heartbeat(&self) {
        // Invalidate before stopping the worker, under the same lock used by
        // late error publication. A replaced worker cannot poison a new run.
        if let Ok(mut state) = self.tun_heartbeat_state.lock() {
            state.invalidate();
        }
        if let Ok(mut guard) = self.tun_heartbeat_stop.lock() {
            if let Some(stop) = guard.take() {
                stop.store(true, Ordering::Release);
            }
        }
    }
}

#[cfg(not(windows))]
fn new_tun_lease() -> String {
    let mut lease_bytes = [0_u8; 32];
    rand::rng().fill_bytes(&mut lease_bytes);
    lease_bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(target_os = "macos")]
fn inherit_device(raw: RawFd) -> std::io::Result<()> {
    if unsafe { libc::fcntl(raw, libc::F_SETFD, 0) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn with_device_config(source: &str, device: &serde_yaml::Value) -> AppResult<String> {
    let mut root: serde_yaml::Value =
        serde_yaml::from_str(source).map_err(|error| AppError::Config(error.to_string()))?;
    let ipv6 = root
        .get("ipv6")
        .and_then(serde_yaml::Value::as_bool)
        .unwrap_or(true);
    let configured_ipv6 = device
        .get("inet6-address")
        .and_then(serde_yaml::Value::as_sequence)
        .is_some_and(|addresses| !addresses.is_empty());
    if ipv6 != configured_ipv6 {
        return Err(AppError::Conflict(
            "配置的 IPv6 设置已变化，请停止代理后重新应用配置".into(),
        ));
    }
    let mapping = root
        .as_mapping_mut()
        .ok_or_else(|| AppError::Config("配置根节点必须是 YAML 对象".into()))?;
    mapping.insert(serde_yaml::Value::String("tun".into()), device.clone());
    serde_yaml::to_string(&root).map_err(|error| AppError::Config(error.to_string()))
}

static VERSION_CACHE: OnceLock<crate::binary_probe::ProbeCache> = OnceLock::new();

fn binary_snapshot(app: Option<&AppHandle>) -> BinaryInfo {
    let path = resolve_binary(app);
    BinaryInfo {
        available: path.is_some(),
        version: path.as_ref().and_then(|p| VERSION_CACHE.get()?.version(p)),
        path: path.as_ref().map(|p| p.display().to_string()),
        message: if path.is_some() {
            "代理服务文件已就绪"
        } else {
            "未找到 Mihomo sidecar"
        }
        .into(),
    }
}

pub fn probe_binary(app: Option<&AppHandle>) -> BinaryInfo {
    let Some(path) = resolve_binary(app) else {
        return BinaryInfo {
            available: false,
            path: None,
            version: None,
            message: "未找到 Mihomo sidecar".to_string(),
        };
    };
    match binary_version(&path) {
        Ok(version) => BinaryInfo {
            available: true,
            path: Some(path.display().to_string()),
            version: Some(version),
            message: "已找到 Mihomo 内核".to_string(),
        },
        Err(error) => BinaryInfo {
            available: false,
            path: Some(path.display().to_string()),
            version: None,
            message: error.to_string(),
        },
    }
}

pub fn validate_source(app: &AppHandle, source: &str) -> AppResult<()> {
    let binary = resolve_binary(Some(app))
        .ok_or_else(|| AppError::Runtime("未找到 Mihomo sidecar".to_string()))?;
    let profile_dir = runtime_directory(app)?;
    let candidate = profile_dir.join("candidate.yaml");
    write_private_file(&candidate, source.as_bytes())?;
    let result = validate_file(&binary, &profile_dir, &candidate);
    let _ = fs::remove_file(candidate);
    result
}

fn runtime_directory(app: &AppHandle) -> AppResult<PathBuf> {
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|error| AppError::Io(error.to_string()))?
        .join("runtime");
    fs::create_dir_all(&directory)?;
    set_private_directory_permissions(&directory)?;
    Ok(directory)
}

pub(crate) fn validate_file(binary: &Path, data_dir: &Path, config_path: &Path) -> AppResult<()> {
    validate_file_cancellable(binary, data_dir, config_path, None)
}

pub(crate) fn validate_file_cancellable(
    binary: &Path,
    data_dir: &Path,
    config_path: &Path,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> AppResult<()> {
    let mut command = Command::new(binary);
    command
        .arg("-t")
        .arg("-d")
        .arg(data_dir)
        .arg("-f")
        .arg(config_path);
    match cancel {
        Some(cancel) => run_validation_command_cancellable(
            &mut command,
            data_dir,
            VALIDATION_TIMEOUT,
            Some(cancel),
        ),
        None => run_validation_command(&mut command, data_dir, VALIDATION_TIMEOUT),
    }
}

struct ValidationLogCleanup(PathBuf);

impl Drop for ValidationLogCleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(crate) fn run_validation_command(
    command: &mut Command,
    data_dir: &Path,
    timeout: Duration,
) -> AppResult<()> {
    run_validation_command_cancellable(command, data_dir, timeout, None)
}

fn run_validation_command_cancellable(
    command: &mut Command,
    data_dir: &Path,
    timeout: Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> AppResult<()> {
    let log_path = data_dir.join(format!("validation-output-{}.log", uuid::Uuid::new_v4()));
    let _cleanup = ValidationLogCleanup(log_path.clone());
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut log = options.open(&log_path)?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log.try_clone()?));
    let spawned = spawn_core_command(command, Some(&log), Purpose::Validation);
    // Release the Command's copies as well as the child's handles before the
    // cleanup guard removes its private file, including on Windows.
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = spawned.map_err(|error| AppError::Runtime(error.to_string()))?;
    let status = wait_for_validation(&mut child, &log, timeout, cancel)?;
    if status.success() {
        return Ok(());
    }
    let length = log.metadata()?.len();
    log.seek(SeekFrom::Start(
        length.saturating_sub(VALIDATION_DIAGNOSTIC_BYTES),
    ))?;
    let mut bytes = Vec::new();
    log.take(VALIDATION_DIAGNOSTIC_BYTES)
        .read_to_end(&mut bytes)?;
    let lower = validation_diagnostic(&bytes).to_ascii_lowercase();
    if cancel.is_some()
        && (lower.contains("geoip") || lower.contains("geosite") || lower.contains("mmdb"))
        && (lower.contains("download")
            || lower.contains("no such file")
            || lower.contains("not found"))
    {
        return Err(AppError::Subscription("校验所需地理规则资源未就绪".into()));
    }
    Err(AppError::Config(validation_diagnostic(&bytes)))
}

fn wait_for_validation(
    child: &mut Child,
    log: &fs::File,
    timeout: Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> AppResult<ExitStatus> {
    let started = Instant::now();
    loop {
        if !PROCESS_LIFECYCLE.admitting() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AppError::Conflict(
                "会话正在结束或安装更新，已停止核心检查".into(),
            ));
        }
        if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(crate::subscription_task::cancel_error());
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::Runtime(error.to_string()));
            }
        }
        let exceeded_log = match log.metadata() {
            Ok(metadata) => metadata.len() > MAX_VALIDATION_LOG_BYTES,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::Io(error.to_string()));
            }
        };
        if started.elapsed() >= timeout || exceeded_log {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AppError::Runtime(if exceeded_log {
                "Mihomo 校验日志超过 2 MiB，已终止校验进程".to_string()
            } else {
                format!(
                    "Mihomo 配置校验超时（{} 秒），已终止校验进程",
                    timeout.as_secs_f64()
                )
            }));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn validation_diagnostic(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let detail = text
        .lines()
        .rev()
        .find(|line| {
            let line = line.to_ascii_lowercase();
            line.contains("level=fatal") || line.contains("level=error") || line.contains("error:")
        })
        .or_else(|| text.lines().rev().find(|line| !line.trim().is_empty()))
        .unwrap_or("配置校验失败");
    let redacted = redact(detail);
    let mut end = redacted.len().min(2048);
    while !redacted.is_char_boundary(end) {
        end -= 1;
    }
    redacted[..end].to_string()
}

fn preflight_ports(source: &str) -> AppResult<ProxyPorts> {
    let document: serde_yaml::Value =
        serde_yaml::from_str(source).map_err(|error| AppError::Config(error.to_string()))?;
    let root = document
        .as_mapping()
        .ok_or_else(|| AppError::Config("配置根节点必须是 YAML 对象".to_string()))?;
    let mixed_port = root
        .get(serde_yaml::Value::String("mixed-port".to_string()))
        .and_then(serde_yaml::Value::as_u64)
        .and_then(|value| u16::try_from(value).ok());
    let controller_port = root
        .get(serde_yaml::Value::String("external-controller".to_string()))
        .and_then(serde_yaml::Value::as_str)
        .and_then(|value| value.rsplit_once(':'))
        .and_then(|(_, port)| port.parse::<u16>().ok());
    let ports = [
        ("mixed port", mixed_port),
        ("controller port", controller_port),
    ];
    for (label, port) in ports {
        if let Some(port) = port {
            bind_local_port(port).map_err(|error| port_startup_error(label, port, error))?;
        }
    }
    Ok(ports)
}

fn bind_local_port(port: u16) -> std::io::Result<()> {
    #[cfg(not(target_os = "macos"))]
    return TcpListener::bind(("127.0.0.1", port)).map(drop);

    #[cfg(target_os = "macos")]
    {
        use std::os::fd::FromRawFd;
        let socket = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, libc::IPPROTO_TCP) };
        if socket < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(socket) };
        let reuse: libc::c_int = 1;
        let address = libc::sockaddr_in {
            sin_len: std::mem::size_of::<libc::sockaddr_in>() as u8,
            sin_family: libc::AF_INET as u8,
            sin_port: port.to_be(),
            sin_addr: libc::in_addr {
                s_addr: libc::INADDR_LOOPBACK.to_be(),
            },
            sin_zero: [0; 8],
        };
        let raw = fd.as_raw_fd();
        // Match Mihomo's macOS TCP listener options for same-owner restarts.
        // SO_REUSEPORT is deliberately absent, so a live listener still fails.
        if unsafe {
            libc::fcntl(raw, libc::F_SETFD, libc::FD_CLOEXEC) < 0
                || libc::setsockopt(
                    raw,
                    libc::SOL_SOCKET,
                    libc::SO_REUSEADDR,
                    (&reuse as *const libc::c_int).cast(),
                    std::mem::size_of_val(&reuse) as u32,
                ) < 0
                || libc::bind(
                    raw,
                    (&address as *const libc::sockaddr_in).cast(),
                    address.sin_len.into(),
                ) < 0
                || libc::listen(raw, 1) < 0
        } {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}

fn port_startup_error(label: &str, port: u16, error: std::io::Error) -> AppError {
    AppError::startup(
        crate::error::StartupReason::PortInUse,
        format!("{label} {port}: {error}"),
        None,
    )
}

#[cfg(target_os = "macos")]
fn wait_for_port_handoff(
    requested: [(&str, u16); 2],
    released: ProxyPorts,
    deadline: Instant,
    admitting: impl Fn() -> bool,
    mut bind: impl FnMut(u16) -> std::io::Result<()>,
    mut snapshot: impl FnMut(Instant) -> Option<String>,
    mut sleep: impl FnMut(Duration),
) -> AppResult<()> {
    loop {
        if !admitting() {
            return Err(AppError::Conflict("应用正在退出，模式切换已取消".into()));
        }
        let mut sockets = None;
        let mut waiting = false;
        for (label, port) in requested {
            let Err(error) = bind(port) else {
                continue;
            };
            if error.kind() != std::io::ErrorKind::AddrInUse
                || !released
                    .iter()
                    .any(|&(name, old)| name == label && old == Some(port))
                || Instant::now() >= deadline
            {
                return Err(port_startup_error(label, port, error));
            }
            let view = sockets.get_or_insert_with(|| snapshot(deadline));
            if !view
                .as_deref()
                .is_some_and(|text| only_closing_tcp_sockets(text, port))
            {
                // The port can become free between the failed bind and the
                // snapshot. A fresh bind settles that race. A live listener
                // or unreadable/ambiguous snapshot never authorizes waiting.
                bind(port).map_err(|error| port_startup_error(label, port, error))?;
                continue;
            }
            waiting = true;
        }
        if !waiting {
            return Ok(());
        }
        sleep(Duration::from_millis(500).min(deadline.saturating_duration_since(Instant::now())));
    }
}

#[cfg(target_os = "macos")]
fn only_closing_tcp_sockets(snapshot: &str, port: u16) -> bool {
    let mut found_closing = false;
    for line in snapshot.lines() {
        let mut columns = line.split_ascii_whitespace();
        let (Some(proto), Some(local)) = (columns.next(), columns.nth(2)) else {
            continue;
        };
        let Some((address, number)) = local.rsplit_once('.') else {
            continue;
        };
        if !matches!(proto, "tcp4" | "tcp6" | "tcp46")
            || !matches!(address, "127.0.0.1" | "::ffff:127.0.0.1" | "*")
            || number.parse::<u16>() != Ok(port)
        {
            continue;
        }
        if !matches!(
            columns.nth(1),
            Some("TIME_WAIT" | "FIN_WAIT_1" | "FIN_WAIT_2" | "CLOSING" | "LAST_ACK")
        ) {
            return false;
        }
        found_closing = true;
    }
    found_closing
}

#[cfg(target_os = "macos")]
fn tcp_socket_snapshot(handoff_deadline: Instant) -> std::io::Result<String> {
    const MAX_BYTES: u64 = 2 * 1024 * 1024;
    let mut output = tempfile::tempfile()?;
    let mut child = Command::new("/usr/sbin/netstat")
        .args(["-an", "-p", "tcp"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = handoff_deadline.min(Instant::now() + Duration::from_millis(750));
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None)
                if Instant::now() < deadline
                    && output
                        .metadata()
                        .is_ok_and(|metadata| metadata.len() <= MAX_BYTES) =>
            {
                std::thread::sleep(Duration::from_millis(15));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::Error::other("无法在时限内核对 TCP 端口"));
            }
        }
    }
    output.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    output.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(std::io::Error::other("TCP 端口核对输出超限"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn binary_version(path: &Path) -> AppResult<String> {
    VERSION_CACHE
        .get_or_init(Default::default)
        .probe(path, || {
            binary_version_uncached(path).map_err(|e| e.to_string())
        })
        .map_err(AppError::Runtime)
}

fn binary_version_uncached(path: &Path) -> AppResult<String> {
    #[cfg(not(windows))]
    let (status, stdout, stderr) = {
        // File-backed output avoids reader threads held by inherited pipes and
        // gives Unix probes the same bounded execution as Windows probes.
        let mut log = tempfile::tempfile()?;
        let mut command = Command::new(path);
        command
            .arg("-v")
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log.try_clone()?));
        let mut child = spawn_core_command(&mut command, None, Purpose::Version)?;
        command.stdout(Stdio::null()).stderr(Stdio::null());
        let status = wait_for_validation(&mut child, &log, Duration::from_secs(5), None)?;
        log.seek(SeekFrom::Start(0))?;
        let mut bytes = Vec::new();
        log.take(32 * 1024).read_to_end(&mut bytes)?;
        (status, bytes, Vec::new())
    };
    #[cfg(windows)]
    let (status, stdout, stderr) = {
        let output = windows_process::output(Command::new(path).arg("-v"))?;
        (output.status, output.stdout, output.stderr)
    };
    crate::app_log::record(
        if status.success() { 0 } else { 1 },
        crate::app_log::Area::Runtime,
        &format!("core_process purpose=version action=exit status={status}"),
    );
    if !status.success() {
        return Err(AppError::Runtime(format!("核心版本检查未完成（{status}）")));
    }
    first_non_empty_line(&stdout)
        .or_else(|| first_non_empty_line(&stderr))
        .ok_or_else(|| AppError::Runtime("Mihomo 未返回版本信息".into()))
}

fn spawn_core_command(
    command: &mut Command,
    log: Option<&fs::File>,
    purpose: Purpose,
) -> std::io::Result<Child> {
    #[cfg(windows)]
    {
        windows_process::spawn_for(command, log, purpose)
    }
    #[cfg(not(windows))]
    {
        let _ = log;
        let _admission = crate::lifecycle::admission(purpose)?;
        command.spawn()
    }
}

#[cfg(test)]
thread_local! { static TEST_BINARY: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) }; }

pub(crate) fn resolve_binary(app: Option<&AppHandle>) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(path) = TEST_BINARY.with(|v| v.borrow().clone()) {
        return Some(path);
    }
    if let Ok(value) = env::var("MIHOMO_BIN") {
        let path = PathBuf::from(value);
        if is_executable_file(&path) {
            return Some(path);
        }
    }
    if let Some(app) = app {
        if let Ok(resource_dir) = app.path().resource_dir() {
            for candidate in binary_candidates(&resource_dir) {
                if is_executable_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    if let Some(directory) = env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
    {
        for candidate in binary_candidates(&directory) {
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    let path_variable = env::var_os("PATH")?;
    for directory in env::split_paths(&path_variable) {
        for candidate in binary_candidates(&directory) {
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn binary_candidates(directory: &Path) -> Vec<PathBuf> {
    if cfg!(windows) {
        vec![directory.join("mihomo.exe"), directory.join("mihomo")]
    } else {
        vec![directory.join("mihomo")]
    }
}

fn spawn_log_reader<R>(logs: Arc<Mutex<VecDeque<RuntimeLog>>>, source: &'static str, reader: R)
where
    R: std::io::Read + Send + 'static,
{
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            let level = if line.contains("level=error") || line.contains("level=fatal") {
                "error"
            } else if line.contains("level=warn") {
                "warn"
            } else {
                "info"
            };
            push_log(&logs, level, source, line);
        }
    });
}

fn push_log(logs: &Arc<Mutex<VecDeque<RuntimeLog>>>, level: &str, source: &str, message: String) {
    if source != "runtime" {
        if let Some(summary) = crate::app_log::core_network_summary(level, &message) {
            crate::app_log::record(
                if level == "error" { 2 } else { 1 },
                crate::app_log::Area::CoreNetwork,
                summary,
            );
        }
    }
    if source == "runtime" {
        crate::app_log::record(
            if level == "error" { 2 } else { 0 },
            crate::app_log::Area::Runtime,
            &message,
        );
    }
    if let Ok(mut lines) = logs.lock() {
        lines.push_back(RuntimeLog {
            timestamp: Utc::now(),
            level: level.to_string(),
            source: source.to_string(),
            message: if source == "runtime" {
                redact(&message)
            } else {
                crate::app_log::core_network_summary(level, &message)
                    .unwrap_or("Mihomo core event")
                    .into()
            },
        });
        while lines.len() > MAX_LOG_LINES {
            lines.pop_front();
        }
    }
}

pub(crate) fn redact(value: &str) -> String {
    static URL_QUERY: OnceLock<Regex> = OnceLock::new();
    static UUID: OnceLock<Regex> = OnceLock::new();
    static SECRET_FIELD: OnceLock<Regex> = OnceLock::new();
    let value = URL_QUERY
        .get_or_init(|| Regex::new(r"(?i)[a-z][a-z0-9+.-]*://[^\s]+").expect("valid regex"))
        .replace_all(value, "[REDACTED]")
        .to_string();
    let value = UUID
        .get_or_init(|| {
            Regex::new(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
                .expect("valid regex")
        })
        .replace_all(&value, "[UUID]")
        .to_string();
    SECRET_FIELD
        .get_or_init(|| {
            Regex::new(r#"(?i)\b(token|secret|password|passwd|uuid)(\s*[:=]\s*["']?)[^\s"',}]+"#)
                .expect("valid regex")
        })
        .replace_all(&value, "$1$2[REDACTED]")
        .to_string()
}

fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

fn first_non_empty_line(bytes: &[u8]) -> Option<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

pub(crate) fn write_private_file(path: &Path, bytes: &[u8]) -> AppResult<()> {
    fs::write(path, bytes)?;
    set_private_file_permissions(path)
}

fn set_private_file_permissions(path: &Path) -> AppResult<()> {
    #[cfg(not(unix))]
    let _ = path;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub(crate) fn set_private_directory_permissions(path: &Path) -> AppResult<()> {
    #[cfg(not(unix))]
    let _ = path;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn lock<'a, T>(mutex: &'a Mutex<T>, label: &str) -> AppResult<std::sync::MutexGuard<'a, T>> {
    mutex
        .lock()
        .map_err(|_| AppError::Runtime(format!("{label} state lock poisoned")))
}

#[cfg(test)]
mod tests {
    use super::TEST_BINARY;
    use super::{
        preflight_ports, redact, run_validation_command, run_validation_command_cancellable,
        spawn_core_command, validation_diagnostic, MihomoRuntime,
    };
    use crate::error::{AppError, AppResult};
    use crate::lifecycle::Purpose;
    use crate::models::RuntimePhase;
    use std::process::Command;
    use std::time::{Duration, Instant};

    #[test]
    fn idle_status_and_stop_never_execute_a_version_probe() {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                TEST_BINARY.with(|v| *v.borrow_mut() = None);
            }
        }
        let _reset = Reset;
        // libtest rejects -v, so the old executable-probing status path would
        // return unavailable. The fixed path only observes the existing file.
        let path = std::env::current_exe().unwrap();
        TEST_BINARY.with(|v| *v.borrow_mut() = Some(path));
        let runtime = MihomoRuntime::default();
        for _ in 0..100 {
            let status = runtime.status(None);
            assert!(status.binary_available);
            assert_eq!(status.version, None);
            assert_eq!(status.phase, RuntimePhase::Stopped);
            let status = runtime.stop(None).unwrap();
            assert!(status.binary_available);
            assert_eq!(status.version, None);
        }
    }

    #[test]
    fn core_stream_never_stores_raw_dynamic_credentials() {
        use super::{push_log, Arc, Mutex, VecDeque};
        let logs = Arc::new(Mutex::new(VecDeque::new()));
        for source in ["stdout", "stderr"] {
            push_log(
                &logs,
                "warn",
                source,
                "external-node-password https://secret.invalid/path token-fixture".into(),
            );
        }
        assert!(logs
            .lock()
            .unwrap()
            .iter()
            .all(|line| line.message == "Mihomo core event"));
    }

    #[test]
    fn redacts_urls_and_uuids() {
        let input = "https://example.com/sub?token=secret 123e4567-e89b-12d3-a456-426614174000";
        let output = redact(input);
        assert!(!output.contains("example.com/sub"));
        assert!(!output.contains("secret"));
        assert!(!output.contains("123e4567"));
        assert!(!redact("password: top-secret").contains("top-secret"));
    }

    #[test]
    fn rejects_an_occupied_port() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("listener");
        let port = listener.local_addr().expect("local address").port();
        let source =
            format!("mixed-port: {port}\nexternal-controller: 127.0.0.1:19090\nproxies: []\n");
        assert!(preflight_ports(&source).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_confirmed_closing_sockets_are_eligible_for_port_handoff() {
        use super::only_closing_tcp_sockets;

        let closing = "tcp4 0 0 127.0.0.1.7890 127.0.0.1.54321 TIME_WAIT\n";
        assert!(only_closing_tcp_sockets(closing, 7890));
        assert!(!only_closing_tcp_sockets(closing, 9090));
        for conflicting in [
            "tcp4 0 0 127.0.0.1.7890 *.* LISTEN",
            "tcp46 0 0 *.7890 *.* LISTEN",
            "tcp4 0 0 127.0.0.1.7890 127.0.0.1.54322 ESTABLISHED",
            "tcp4 0 0 127.0.0.1.7890 *.*",
        ] {
            assert!(!only_closing_tcp_sockets(
                &format!("{closing}{conflicting}"),
                7890
            ));
        }
        assert!(only_closing_tcp_sockets(
            &format!("{closing}tcp4 0 0 127.0.0.1.9090 *.* LISTEN"),
            7890
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn port_handoff_waits_for_its_old_port_and_rechecks_both_ports() {
        use super::wait_for_port_handoff;
        use std::cell::Cell;
        use std::io::{Error, ErrorKind};

        let requested = [("mixed port", 7890), ("controller port", 9090)];
        let released = [("mixed port", Some(7890)), ("controller port", Some(9090))];
        let closing = "tcp4 0 0 127.0.0.1.7890 127.0.0.1.54321 TIME_WAIT\n";
        let waits = Cell::new(0);
        wait_for_port_handoff(
            requested,
            released,
            std::time::Instant::now() + Duration::from_secs(1),
            || true,
            |port| {
                if port == 7890 && waits.get() == 0 {
                    Err(Error::from(ErrorKind::AddrInUse))
                } else {
                    Ok(())
                }
            },
            |_| Some(closing.to_string()),
            |_| waits.set(waits.get() + 1),
        )
        .unwrap();
        assert_eq!(waits.get(), 1);

        let error = wait_for_port_handoff(
            requested,
            released,
            std::time::Instant::now() + Duration::from_secs(1),
            || true,
            |_| Err(Error::from(ErrorKind::AddrInUse)),
            |_| Some(format!("{closing}tcp4 0 0 127.0.0.1.9090 *.* LISTEN")),
            |_| panic!("an actual listener must be reported immediately"),
        )
        .unwrap_err();
        assert!(error.to_string().contains("controller port 9090"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn port_handoff_is_bounded_by_ownership_expiry_and_shutdown() {
        use super::wait_for_port_handoff;
        use std::io::{Error, ErrorKind};
        use std::time::Instant;

        let requested = [("mixed port", 7890), ("controller port", 9090)];
        let released = [("mixed port", Some(7890)), ("controller port", Some(9090))];
        let future = Instant::now() + Duration::from_secs(1);
        for (ports, deadline) in [
            (released, Instant::now()),
            ([("mixed port", Some(7895)), released[1]], future),
        ] {
            assert!(wait_for_port_handoff(
                requested,
                ports,
                deadline,
                || true,
                |_| Err(Error::from(ErrorKind::AddrInUse)),
                |_| panic!("expired or unrelated handoff does not inspect sockets"),
                |_| panic!("expired or unrelated handoff does not wait"),
            )
            .is_err());
        }
        assert!(matches!(
            wait_for_port_handoff(
                requested,
                released,
                future,
                || false,
                |_| panic!("shutdown forbids starting the handoff"),
                |_| panic!("shutdown forbids inspecting sockets"),
                |_| panic!("shutdown forbids waiting"),
            ),
            Err(AppError::Conflict(_))
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn clean_exit_of_owned_child_is_a_crash_only_for_its_confirmed_run() {
        let runtime = MihomoRuntime::default();
        let started = chrono::Utc::now();
        *runtime.started_at.lock().unwrap() = Some(started);
        *runtime.child.lock().unwrap() = Some(Command::new("/usr/bin/true").spawn().unwrap());
        runtime.set_phase(RuntimePhase::Running);
        // No real helper RPC: simulate remaining lease bookkeeping after exit.
        *runtime.tun_lease.lock().unwrap() = Some("fixture".into());
        let deadline = Instant::now() + Duration::from_secs(3);
        while !runtime.crashed_run(started) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(runtime.status(None).phase, RuntimePhase::Crashed);
        assert!(runtime
            .last_error
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .contains("0"));
        assert!(!runtime.crashed_run(started + chrono::Duration::seconds(1)));
        runtime.tun_lease.lock().unwrap().take();
        runtime.stop(None).unwrap();
        assert!(!runtime.crashed_run(started));
    }

    #[test]
    fn failed_port_preflight_converges_to_crashed_and_can_retry() {
        let runtime = MihomoRuntime::default();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("listener");
        let port = listener.local_addr().expect("address").port();
        let source = format!("mixed-port: {port}\nproxies: []\n");
        runtime
            .start_attempt(|| preflight_ports(&source))
            .expect_err("occupied port");
        assert_eq!(*runtime.phase.lock().unwrap(), RuntimePhase::Crashed);
        assert!(runtime.last_error.lock().unwrap().is_some());
        drop(listener);
        runtime
            .start_attempt(|| {
                // The free port may be allocated to another parallel test as
                // soon as the listener drops (seen on macOS). The occupied-port
                // check above covers the real bind; this checks state recovery.
                runtime.set_phase(RuntimePhase::Stopped);
                Ok(())
            })
            .expect("failed attempt must be retryable");
    }

    #[test]
    fn failed_process_spawn_converges_to_crashed_and_can_retry() {
        let runtime = MihomoRuntime::default();
        let missing = std::env::temp_dir()
            .join(format!("routedeck-missing-core-{}", uuid::Uuid::new_v4()))
            .join("mihomo.exe");
        assert!(!missing.exists());
        let result: AppResult<()> = runtime.start_attempt(|| {
            runtime.set_phase(RuntimePhase::Starting);
            spawn_core_command(&mut Command::new(&missing), None, Purpose::Runtime)
                .map_err(|error| AppError::Runtime(error.to_string()))?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(*runtime.phase.lock().unwrap(), RuntimePhase::Crashed);
        assert!(runtime.child.lock().unwrap().is_none());
        assert!(runtime.last_error.lock().unwrap().is_some());
        runtime
            .start_attempt(|| {
                runtime.set_phase(RuntimePhase::Stopped);
                Ok(())
            })
            .expect("failed spawn must be retryable");
    }

    #[test]
    fn start_attempt_keeps_inflight_and_existing_lease_guards() {
        let runtime = MihomoRuntime::default();
        let result: AppResult<()> = runtime.start_attempt(|| {
            assert!(runtime.start_attempt(|| Ok(())).is_err());
            assert_eq!(*runtime.phase.lock().unwrap(), RuntimePhase::Validating);
            Err(AppError::Runtime(
                "synthetic validation failure".to_string(),
            ))
        });
        assert!(result.is_err());
        assert_eq!(*runtime.phase.lock().unwrap(), RuntimePhase::Crashed);
        *runtime.tun_lease.lock().unwrap() = Some("synthetic-owned-lease".to_string());
        runtime.set_phase(RuntimePhase::Running);
        assert!(runtime.start_attempt(|| Ok(())).is_err());
        assert_eq!(*runtime.phase.lock().unwrap(), RuntimePhase::Running);
        assert_eq!(
            runtime.tun_lease.lock().unwrap().as_deref(),
            Some("synthetic-owned-lease")
        );
    }

    #[test]
    fn validation_timeout_child_fixture() {
        if std::env::var("MIHOMO_VALIDATION_TIMEOUT_FIXTURE").as_deref() == Ok("1") {
            loop {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }

    #[test]
    fn validation_timeout_kills_reaps_and_cleans_up_synthetic_child() {
        let root = std::env::temp_dir().join(format!(
            "routedeck-validation-timeout-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&root).expect("fixture directory");
        let mut command = Command::new(std::env::current_exe().expect("test binary"));
        command
            .args([
                "--exact",
                "runtime::tests::validation_timeout_child_fixture",
                "--nocapture",
            ])
            .env("MIHOMO_VALIDATION_TIMEOUT_FIXTURE", "1");
        let started = Instant::now();
        let result = run_validation_command(&mut command, &root, Duration::from_millis(100))
            .expect_err("synthetic child must time out");
        assert!(result.to_string().contains("校验超时"));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(
            std::fs::read_dir(&root).expect("remaining files").count(),
            0
        );
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn validation_diagnostics_choose_error_and_redact_bounded_output() {
        let text =
            b"level=info starting\nlevel=error invalid rule token=fixture-secret\nlast info line\n";
        let result = validation_diagnostic(text);
        assert!(result.contains("invalid rule"));
        assert!(!result.contains("fixture-secret"));
        assert!(validation_diagnostic("x".repeat(4096).as_bytes()).len() <= 2048);
        assert!(validation_diagnostic("错".repeat(4096).as_bytes()).len() <= 2048);
    }
    #[test]
    fn cancellation_kills_and_reaps_native_validation_before_cleanup() {
        let root = tempfile::tempdir().unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(80));
                cancel.store(true, std::sync::atomic::Ordering::Release);
            });
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args([
                    "--exact",
                    "runtime::tests::validation_timeout_child_fixture",
                    "--nocapture",
                ])
                .env("MIHOMO_VALIDATION_TIMEOUT_FIXTURE", "1");
            let now = Instant::now();
            let error = run_validation_command_cancellable(
                &mut command,
                root.path(),
                Duration::from_secs(10),
                Some(&cancel),
            )
            .unwrap_err();
            assert!(error.to_string().contains("已取消"));
            assert!(now.elapsed() < Duration::from_secs(2));
        });
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }
}
