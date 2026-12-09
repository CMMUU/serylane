use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::Command;
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyProtocolState {
    pub enabled: bool,
    pub server: String,
    pub port: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacServiceProxyState {
    pub service: String,
    pub http: ProxyProtocolState,
    pub https: ProxyProtocolState,
    pub socks: ProxyProtocolState,
    pub bypass_domains: Vec<String>,
    // Older leases predate these observations. An enabled live PAC or
    // discovery flag must still prevent a legacy lease from authorizing a write.
    #[serde(default)]
    pub pac_enabled: bool,
    #[serde(default)]
    pub auto_discovery_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "platform", rename_all = "snake_case")]
pub enum SystemProxySnapshot {
    Macos {
        services: Vec<MacServiceProxyState>,
    },
    Linux {
        values: BTreeMap<String, String>,
    },
    Windows {
        proxy_enable: u32,
        proxy_server: Option<String>,
        proxy_override: Option<String>,
        auto_config_url: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemProxyStatus {
    pub active: bool,
    pub snapshot_path: Option<String>,
    pub platform: String,
}

/// A read-only baseline for automatic recovery. Unlike an explicit Start click,
/// recovery may not take over another client's proxy or a newly chosen PAC.
pub(crate) struct ResumeProxyGuard {
    baseline: SystemProxySnapshot,
}

pub(crate) fn prepare_automatic_proxy_resume(app: &AppHandle) -> AppResult<ResumeProxyGuard> {
    let baseline = capture_system_proxy()?;
    #[cfg(windows)]
    let owned = {
        let path = snapshot_path(app)?;
        if path.exists() {
            let saved: WindowsProxyLease = serde_json::from_slice(&fs::read(&path)?)
                .map_err(|error| AppError::Platform(error.to_string()))?;
            let port = crate::storage::AppStorage::from_app(app)?
                .settings()?
                .mixed_port;
            // Ownership and availability must describe the same observation.
            // status(app) would capture again and can refer to a different client.
            saved.owns(&baseline, port)
        } else {
            false
        }
    };
    #[cfg(not(windows))]
    let owned = {
        let _ = app;
        // Non-Windows legacy snapshots do not track ownership. A snapshot file
        // alone is not sufficient authority to overwrite an active proxy.
        false
    };
    if !resume_proxy_available(&baseline, owned) {
        return Err(AppError::startup(
            crate::error::StartupReason::ProxyChanged,
            "系统代理或 PAC 已由其他配置占用，自动恢复不会覆盖它",
            None,
        ));
    }
    Ok(ResumeProxyGuard { baseline })
}

fn mac_automatic_proxy_enabled(snapshot: &SystemProxySnapshot) -> bool {
    matches!(snapshot, SystemProxySnapshot::Macos { services }
        if services.iter().any(|service| service.pac_enabled || service.auto_discovery_enabled))
}

#[cfg(target_os = "macos")]
pub(crate) fn release_crashed_system_proxy(app: &AppHandle, port: u16) -> AppResult<()> {
    let path = snapshot_path(app)?;
    let saved: SystemProxySnapshot =
        serde_json::from_slice(&fs::read(&path)?).map_err(|e| AppError::Platform(e.to_string()))?;
    let current = capture_system_proxy()?;
    if mac_automatic_proxy_enabled(&current)
        || !proxy_matches_port(&current, port)
        || !legacy_snapshot_owned(&saved, &current, port)
    {
        // Another client took over. Retire only our saved snapshot: a later
        // normal quit must not restore it over that client's live settings.
        fs::remove_file(&path)?;
        return Err(AppError::Conflict("系统代理已变化，保留当前设置".into()));
    }
    restore_if_unchanged(&current, capture_system_proxy, || restore_snapshot(&saved))?;
    fs::remove_file(path)?;
    Ok(())
}

pub(crate) fn enable_automatic_system_proxy(
    app: &AppHandle,
    port: u16,
    guard: &ResumeProxyGuard,
) -> AppResult<SystemProxyStatus> {
    // Re-read immediately before applying, after the asynchronous core and
    // connectivity checks. If ownership changed meanwhile, leave it untouched.
    let current = prepare_automatic_proxy_resume(app)?;
    if current.baseline != guard.baseline {
        return Err(AppError::startup(
            crate::error::StartupReason::ProxyChanged,
            "启动检查期间系统代理设置已变化，已取消自动接管",
            None,
        ));
    }
    let mut mutation_started = false;
    let result =
        enable_system_proxy_guarded(app, port, Some(&guard.baseline), &mut mutation_started);
    if result.is_err() && mutation_started {
        // A baseline refusal performed no write and must never restore a stale
        // snapshot over the client whose new configuration caused that refusal.
        let _ = restore_system_proxy(app);
    }
    result
}

fn resume_proxy_available(snapshot: &SystemProxySnapshot, owned: bool) -> bool {
    if owned {
        return true;
    }
    match snapshot {
        SystemProxySnapshot::Windows {
            proxy_enable,
            auto_config_url,
            ..
        } => {
            *proxy_enable == 0
                && auto_config_url
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty())
        }
        SystemProxySnapshot::Macos { services } => {
            !mac_automatic_proxy_enabled(snapshot)
                && services.iter().all(|service| {
                    !service.http.enabled && !service.https.enabled && !service.socks.enabled
                })
        }
        SystemProxySnapshot::Linux { values } => values
            .get("org.gnome.system.proxy|mode")
            .is_some_and(|mode| mode.trim().trim_matches('\'') == "none"),
    }
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, PartialEq, Eq)]
struct MacNetworkServiceEntry {
    service: String,
    device: String,
    enabled: bool,
}

pub fn enable_system_proxy(
    app: &AppHandle,
    port: u16,
    mutation_started: &mut bool,
) -> AppResult<SystemProxyStatus> {
    enable_system_proxy_guarded(app, port, None, mutation_started)
}

fn check_resume_baseline(
    current: &SystemProxySnapshot,
    expected: Option<&SystemProxySnapshot>,
) -> AppResult<()> {
    if expected.is_some_and(|value| current != value) {
        return Err(AppError::startup(
            crate::error::StartupReason::ProxyChanged,
            "接入前系统代理设置已变化，已取消自动接管",
            None,
        ));
    }
    Ok(())
}

fn enable_system_proxy_guarded(
    app: &AppHandle,
    port: u16,
    expected: Option<&SystemProxySnapshot>,
    mutation_started: &mut bool,
) -> AppResult<SystemProxyStatus> {
    #[cfg(windows)]
    {
        let path = snapshot_path(app)?;
        let current = capture_system_proxy()?;
        // Compare the exact capture used to construct the new lease. Do not
        // validate one observation and then unconditionally accept a newer one.
        check_resume_baseline(&current, expected)?;
        let original = if path.exists() {
            let saved: WindowsProxyLease = serde_json::from_slice(&fs::read(&path)?)
                .map_err(|error| AppError::Platform(error.to_string()))?;
            if saved.owns(&current, port) {
                saved.original().clone()
            } else {
                current.clone()
            }
        } else {
            current.clone()
        };
        let applied = windows_applied_proxy(&current, port);
        // Save both sides before changing the registry, including interrupted writes.
        let mut lease = WindowsProxyLease::Tracked {
            original,
            before: Some(current),
            applied: applied.clone(),
            committed: false,
        };
        write_snapshot(&path, &lease)?;
        *mutation_started = true;
        restore_snapshot(&applied)?;
        if let WindowsProxyLease::Tracked { committed, .. } = &mut lease {
            *committed = true;
        }
        write_snapshot(&path, &lease)?;
        Ok(status(app))
    }
    #[cfg(not(windows))]
    {
        let snapshot_path = snapshot_path(app)?;
        #[cfg(target_os = "macos")]
        if expected.is_none() {
            if let Some(runtime) = app.try_state::<crate::runtime::MihomoRuntime>() {
                if runtime.device_config().is_some() {
                    let (service, original) =
                        crate::tun_service::proxy_preferences::capture_primary_proxy()
                            .map_err(AppError::Platform)?;
                    if !snapshot_path.exists() {
                        write_snapshot(
                            &snapshot_path,
                            &SystemProxySnapshot::Macos {
                                services: vec![original],
                            },
                        )?;
                    }
                    *mutation_started = true;
                    runtime.set_device_proxy(Some((port, &service)))?;
                    return Ok(status(app));
                }
            }
        }
        if expected.is_some() || !snapshot_path.exists() {
            let snapshot = capture_system_proxy()?;
            check_resume_baseline(&snapshot, expected)?;
            write_snapshot(&snapshot_path, &snapshot)?;
        }
        *mutation_started = true;
        apply_system_proxy(port)?;
        Ok(status(app))
    }
}

pub fn verify_system_proxy(port: u16) -> AppResult<()> {
    verify_system_proxy_inner(port)
}

pub(crate) fn verify_system_proxy_for_app(_app: &AppHandle, port: u16) -> AppResult<()> {
    #[cfg(target_os = "macos")]
    if _app
        .try_state::<crate::runtime::MihomoRuntime>()
        .is_some_and(|runtime| runtime.device_proxy_owned())
    {
        return if crate::tun_service::proxy_preferences::loopback_is_active(port) {
            Ok(())
        } else {
            Err(AppError::Platform("macOS 未应用当前系统代理".into()))
        };
    }
    verify_system_proxy(port)
}

/// Deletion must not overwrite an external proxy change using a legacy Unix
/// snapshot. Windows already has a tracked, field-aware restoration lease.
pub(crate) fn verify_profile_deletion_cleanup(app: &AppHandle) -> AppResult<()> {
    #[cfg(not(windows))]
    {
        let path = snapshot_path(app)?;
        if path.exists() {
            let saved: SystemProxySnapshot = serde_json::from_slice(&fs::read(path)?)
                .map_err(|e| AppError::Platform(e.to_string()))?;
            let current = capture_system_proxy()?;
            let port = crate::storage::AppStorage::from_app(app)?
                .settings()?
                .mixed_port;
            if !legacy_snapshot_owned(&saved, &current, port) {
                return Err(AppError::Conflict("系统代理已被其他设置修改，当前配置尚未删除。请先核对系统代理，避免覆盖其他应用的设置。".into()));
            }
        }
    }
    #[cfg(windows)]
    let _ = app;
    Ok(())
}

#[cfg(any(not(windows), test))]
fn legacy_snapshot_owned(
    saved: &SystemProxySnapshot,
    current: &SystemProxySnapshot,
    port: u16,
) -> bool {
    if saved == current {
        return true;
    } // A previous Stop already restored it.
    let mut expected = saved.clone();
    match &mut expected {
        SystemProxySnapshot::Macos { services } => {
            for service in services {
                let applied = ProxyProtocolState {
                    enabled: true,
                    server: "127.0.0.1".into(),
                    port,
                };
                service.http = applied.clone();
                service.https = applied.clone();
                service.socks = applied;
                for required in ["localhost", "127.0.0.1", "::1", "*.local"] {
                    if !service.bypass_domains.iter().any(|v| v == required) {
                        service.bypass_domains.push(required.into());
                    }
                }
            }
        }
        SystemProxySnapshot::Linux { values } => {
            values.insert("org.gnome.system.proxy|mode".into(), "'manual'".into());
            values.insert(
                "org.gnome.system.proxy|ignore-hosts".into(),
                "['localhost', '127.0.0.0/8', '::1']".into(),
            );
            for protocol in ["http", "https", "socks"] {
                values.insert(
                    format!("org.gnome.system.proxy.{protocol}|host"),
                    "'127.0.0.1'".into(),
                );
                values.insert(
                    format!("org.gnome.system.proxy.{protocol}|port"),
                    port.to_string(),
                );
            }
        }
        SystemProxySnapshot::Windows { .. } => return false,
    }
    &expected == current
}

#[cfg(any(not(windows), test))]
fn legacy_restore_required(
    saved: &SystemProxySnapshot,
    current: &SystemProxySnapshot,
    port: u16,
) -> AppResult<bool> {
    if current == saved {
        return Ok(false);
    }
    if mac_automatic_proxy_enabled(current) || !legacy_snapshot_owned(saved, current, port) {
        return Err(AppError::Conflict(
            "系统代理已被其他设置修改，已保留当前设置。".into(),
        ));
    }
    Ok(true)
}

#[cfg(any(not(windows), test))]
fn restore_if_unchanged(
    baseline: &SystemProxySnapshot,
    recapture: impl FnOnce() -> AppResult<SystemProxySnapshot>,
    write: impl FnOnce() -> AppResult<()>,
) -> AppResult<()> {
    check_resume_baseline(&recapture()?, Some(baseline))?;
    write()
}

pub(crate) fn ownership_fingerprint(app: &AppHandle) -> AppResult<String> {
    use sha2::{Digest, Sha256};
    let path = snapshot_path(app)?;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let _deadline = CommandDeadline::new(std::time::Duration::from_secs(3));
    let mut digest = Sha256::new();
    let current = capture_system_proxy()?;
    digest.update(serde_json::to_vec(&current).map_err(|e| AppError::Platform(e.to_string()))?);
    match fs::read(path) {
        Ok(saved) => digest.update(saved),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(format!("{:x}", digest.finalize()))
}

/// True confirms the expected settings; false records a different live state.
/// None means there was no lease or the post-write observation was unavailable.
pub fn restore_system_proxy(app: &AppHandle) -> AppResult<Option<bool>> {
    restore_system_proxy_tracked(app, &mut false)
}

pub(crate) fn restore_system_proxy_tracked(
    app: &AppHandle,
    mutation_started: &mut bool,
) -> AppResult<Option<bool>> {
    let path = snapshot_path(app)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    #[cfg(not(windows))]
    let restored = {
        let snapshot: SystemProxySnapshot = serde_json::from_slice(&fs::read(&path)?)
            .map_err(|error| AppError::Platform(error.to_string()))?;
        #[cfg(target_os = "macos")]
        let restored = app
            .try_state::<crate::runtime::MihomoRuntime>()
            .is_some_and(|runtime| {
                runtime.device_proxy_owned() && runtime.set_device_proxy(None).is_ok()
            });
        #[cfg(not(target_os = "macos"))]
        let restored = false;
        if restored {
            *mutation_started = true;
            observe_restoration(&snapshot)
        } else {
            let current = capture_system_proxy()?;
            let port = crate::storage::AppStorage::from_app(app)?
                .settings()?
                .mixed_port;
            if legacy_restore_required(&snapshot, &current, port)? {
                restore_if_unchanged(&current, capture_system_proxy, || {
                    *mutation_started = true;
                    restore_snapshot(&snapshot)
                })?;
                observe_restoration(&snapshot)
            } else {
                Some(true) // The initial capture already matched the saved settings.
            }
        }
    };
    #[cfg(windows)]
    let restored = {
        let saved: WindowsProxyLease = serde_json::from_slice(&fs::read(&path)?)
            .map_err(|error| AppError::Platform(error.to_string()))?;
        let current = capture_system_proxy()?;
        let port = crate::storage::AppStorage::from_app(app)?
            .settings()?
            .mixed_port;
        if let Some(original) = saved.restoration(&current, port) {
            // Recovery itself can be interrupted. Persist its transition before
            // the first write so a later launch can finish either direction.
            let restoring = WindowsProxyLease::Tracked {
                original: original.clone(),
                before: Some(current),
                applied: original.clone(),
                committed: false,
            };
            write_snapshot(&path, &restoring)?;
            *mutation_started = true;
            restore_snapshot(&original)?;
            observe_restoration(&original)
        } else {
            // A different owner may have taken over. Retire the lease and
            // tell the caller whether the original state was already present.
            Some(&current == saved.original())
        }
    };
    fs::remove_file(path)?;
    *mutation_started = true;
    Ok(restored)
}

fn observe_restoration(expected: &SystemProxySnapshot) -> Option<bool> {
    let current = capture_system_proxy().ok()?;
    Some(restored_proxy_matches(expected, &current))
}

fn restored_proxy_matches(expected: &SystemProxySnapshot, current: &SystemProxySnapshot) -> bool {
    if let (
        SystemProxySnapshot::Macos { services },
        SystemProxySnapshot::Macos { services: live },
    ) = (expected, current)
    {
        // A helper lease may cover only the primary service. networksetup
        // retains an inert endpoint when disabling an originally empty proxy.
        return !services.is_empty()
            && services.iter().all(|saved| {
                live.iter().any(|now| {
                    saved.service == now.service
                        && saved.pac_enabled == now.pac_enabled
                        && saved.auto_discovery_enabled == now.auto_discovery_enabled
                        && saved.bypass_domains == now.bypass_domains
                        && [
                            (&saved.http, &now.http),
                            (&saved.https, &now.https),
                            (&saved.socks, &now.socks),
                        ]
                        .into_iter()
                        .all(|(a, b)| {
                            a == b
                                || (!a.enabled
                                    && !b.enabled
                                    && (a.server.is_empty() || a.port == 0))
                        })
                })
            });
    }
    expected == current
}

pub fn status(app: &AppHandle) -> SystemProxyStatus {
    checked_status(app).unwrap_or_else(|_| SystemProxyStatus {
        active: false,
        snapshot_path: snapshot_path(app).ok().map(|p| p.display().to_string()),
        platform: std::env::consts::OS.to_string(),
    })
}

/// UI callers receive an error, never a fabricated "proxy off" snapshot.
/// Ownership checks still read the OS directly, with no cached authorization.
pub fn checked_status(app: &AppHandle) -> AppResult<SystemProxyStatus> {
    let path = snapshot_path(app)?;
    #[cfg(target_os = "macos")]
    if path.exists()
        && app
            .try_state::<crate::runtime::MihomoRuntime>()
            .is_some_and(|runtime| runtime.device_proxy_owned())
    {
        let port = crate::storage::AppStorage::from_app(app)?
            .settings()?
            .mixed_port;
        return Ok(SystemProxyStatus {
            active: crate::tun_service::proxy_preferences::loopback_is_active(port),
            snapshot_path: Some(path.display().to_string()),
            platform: std::env::consts::OS.to_string(),
        });
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let _deadline = CommandDeadline::new(std::time::Duration::from_secs(2));
    let active = if !path.exists() {
        false
    } else {
        let port = crate::storage::AppStorage::from_app(app)?
            .settings()?
            .mixed_port;
        let current = capture_system_proxy()?;
        #[cfg(windows)]
        {
            let saved: WindowsProxyLease = serde_json::from_slice(&fs::read(&path)?)
                .map_err(|e| AppError::Platform(e.to_string()))?;
            saved.owns(&current, port)
        }
        #[cfg(not(windows))]
        {
            proxy_matches_port(&current, port)
        }
    };
    Ok(SystemProxyStatus {
        active,
        snapshot_path: path.exists().then(|| path.display().to_string()),
        platform: std::env::consts::OS.to_string(),
    })
}

fn snapshot_path(app: &AppHandle) -> AppResult<PathBuf> {
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|error| AppError::Io(error.to_string()))?
        .join("runtime");
    fs::create_dir_all(&directory)?;
    Ok(directory.join("system-proxy-snapshot.json"))
}

fn write_snapshot(path: &Path, snapshot: &impl Serialize) -> AppResult<()> {
    let bytes = serde_json::to_vec_pretty(snapshot)
        .map_err(|error| AppError::Platform(error.to_string()))?;
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(any(windows, test))]
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum WindowsProxyLease {
    Tracked {
        original: SystemProxySnapshot,
        #[serde(default)]
        before: Option<SystemProxySnapshot>,
        applied: SystemProxySnapshot,
        #[serde(default)]
        committed: bool,
    },
    // Read snapshots written by 0.4.0 without losing recovery support.
    Legacy(SystemProxySnapshot),
}

#[cfg(any(windows, test))]
impl WindowsProxyLease {
    fn original(&self) -> &SystemProxySnapshot {
        match self {
            Self::Tracked { original, .. } | Self::Legacy(original) => original,
        }
    }

    fn owns(&self, current: &SystemProxySnapshot, port: u16) -> bool {
        match self {
            Self::Tracked {
                original,
                before,
                applied,
                committed,
            } => {
                if *committed {
                    windows_same_route(current, applied)
                } else {
                    windows_transition_matches(
                        current,
                        before.as_ref().unwrap_or(original),
                        applied,
                    )
                }
            }
            Self::Legacy(original) => {
                // Older builds did not clear PAC. A newly selected PAC is a
                // different owner even when the manual proxy entry is unchanged.
                windows_endpoint_owned(current, port)
                    && matches!((current, original),
                        (SystemProxySnapshot::Windows { auto_config_url: current, .. },
                         SystemProxySnapshot::Windows { auto_config_url: original, .. }) if current == original)
            }
        }
    }

    fn restoration(&self, current: &SystemProxySnapshot, port: u16) -> Option<SystemProxySnapshot> {
        if !self.owns(current, port) {
            return None;
        }
        let mut restored = self.original().clone();
        if let (
            Self::Tracked {
                applied:
                    SystemProxySnapshot::Windows {
                        proxy_override: applied,
                        ..
                    },
                committed: true,
                ..
            },
            SystemProxySnapshot::Windows {
                proxy_override: current,
                ..
            },
            SystemProxySnapshot::Windows {
                proxy_override: restored,
                ..
            },
        ) = (self, current, &mut restored)
        {
            if current != applied {
                *restored = current.clone();
            }
        }
        Some(restored)
    }
}

#[cfg(any(windows, test))]
fn windows_proxy_server(port: u16) -> String {
    // A single HTTP CONNECT endpoint works for HTTPS too. Some clients treat
    // WinINET's protocol-map syntax as one URI and silently fall back to DIRECT.
    format!("127.0.0.1:{port}")
}

#[cfg(any(windows, test))]
fn windows_endpoint_owned(current: &SystemProxySnapshot, port: u16) -> bool {
    matches!(current, SystemProxySnapshot::Windows { proxy_enable: 1, proxy_server: Some(server), .. }
        if server == &windows_proxy_server(port)
            || server == &format!("http=127.0.0.1:{port};https=127.0.0.1:{port};socks=127.0.0.1:{port}")
            || server == &format!("http=127.0.0.1:{port};https=127.0.0.1:{port}"))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyCompatibility {
    pub supported: bool,
    pub system_configured: bool,
    pub compatible: bool,
    pub expected_proxy: String,
    pub resolved_http: Option<String>,
    pub resolved_https: Option<String>,
    pub detail: String,
}

/// Read-only: feed the current Windows proxy address to the real HTTP parser.
/// Do not enable hyper-util's system feature just for diagnostics: Cargo feature
/// unification would silently change the routing of unrelated reqwest clients.
/// This validates the address format, not any other process's effective route.
pub fn proxy_compatibility(port: u16) -> AppResult<ProxyCompatibility> {
    let expected_proxy = format!("http://127.0.0.1:{port}");
    #[cfg(windows)]
    {
        use hyper_util::client::proxy::matcher::Matcher;
        let current = capture_system_proxy()?;
        let system_configured =
            windows_same_route(&current, &windows_applied_proxy(&current, port));
        let server = match &current {
            SystemProxySnapshot::Windows {
                proxy_enable: 1,
                proxy_server: Some(server),
                ..
            } => server.as_str(),
            _ => "",
        };
        let matcher = Matcher::builder().http(server).https(server).build();
        let resolve = |target: &str| {
            let uri = target.parse().ok()?;
            let proxy = matcher.intercept(&uri)?;
            let parsed = url::Url::parse(&proxy.uri().to_string()).ok()?;
            // Never expose proxy credentials, paths or query strings to the UI.
            Some(format!(
                "{}://{}:{}",
                parsed.scheme(),
                parsed.host_str()?,
                parsed.port_or_known_default()?
            ))
        };
        let resolved_http = resolve("http://chatgpt.com/");
        let resolved_https = resolve("https://chatgpt.com/backend-api/codex/responses");
        let compatible = system_configured
            && resolved_http.as_deref() == Some(expected_proxy.as_str())
            && resolved_https.as_deref() == Some(expected_proxy.as_str());
        let detail = if compatible {
            "Windows 代理地址通过 HTTP/HTTPS 格式校验。目标应用仍可能受环境变量或内部代理设置影响；WebSocket 和长连接需实际验证。"
        } else if !system_configured {
            "系统代理未使用 Serylane 的兼容格式，或已由其他程序接管。此检查不会更改设置。"
        } else {
            "Windows 代理地址未通过 HTTP/HTTPS 格式校验；此检查不会修改系统设置。"
        };
        Ok(ProxyCompatibility {
            supported: true,
            system_configured,
            compatible,
            expected_proxy,
            resolved_http,
            resolved_https,
            detail: detail.into(),
        })
    }
    #[cfg(not(windows))]
    Ok(ProxyCompatibility {
        supported: false,
        system_configured: false,
        compatible: false,
        expected_proxy,
        resolved_http: None,
        resolved_https: None,
        detail: "此兼容性检查目前针对 Windows 系统代理。".into(),
    })
}

#[cfg(any(windows, test))]
fn windows_applied_proxy(current: &SystemProxySnapshot, port: u16) -> SystemProxySnapshot {
    let existing = match current {
        SystemProxySnapshot::Windows { proxy_override, .. } => {
            proxy_override.as_deref().unwrap_or("")
        }
        _ => "",
    };
    let mut bypass: Vec<&str> = existing
        .split(';')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect();
    for required in ["<local>", "localhost", "127.*", "[::1]"] {
        if !bypass
            .iter()
            .any(|value| value.eq_ignore_ascii_case(required))
        {
            bypass.push(required);
        }
    }
    SystemProxySnapshot::Windows {
        proxy_enable: 1,
        proxy_server: Some(windows_proxy_server(port)),
        proxy_override: Some(bypass.join(";")),
        auto_config_url: None,
    }
}

#[cfg(any(windows, test))]
fn windows_same_route(left: &SystemProxySnapshot, right: &SystemProxySnapshot) -> bool {
    matches!((left, right), (
        SystemProxySnapshot::Windows { proxy_enable: le, proxy_server: ls, auto_config_url: la, .. },
        SystemProxySnapshot::Windows { proxy_enable: re, proxy_server: rs, auto_config_url: ra, .. }
    ) if le == re && ls == rs && la == ra)
}

#[cfg(any(windows, test))]
fn windows_transition_matches(
    current: &SystemProxySnapshot,
    original: &SystemProxySnapshot,
    applied: &SystemProxySnapshot,
) -> bool {
    matches!((current, original, applied), (
        SystemProxySnapshot::Windows { proxy_enable: ce, proxy_server: cs, proxy_override: cb, auto_config_url: ca },
        SystemProxySnapshot::Windows { proxy_enable: oe, proxy_server: os, proxy_override: ob, auto_config_url: oa },
        SystemProxySnapshot::Windows { proxy_enable: ae, proxy_server: as_, proxy_override: ab, auto_config_url: aa }
    ) if (ce == oe || ce == ae) && (cs == os || cs == as_) && (cb == ob || cb == ab) && (ca == oa || ca == aa))
}

#[cfg(target_os = "macos")]
fn capture_system_proxy() -> AppResult<SystemProxySnapshot> {
    let services = mac_active_physical_network_services()?
        .into_iter()
        .map(|service| {
            Ok(MacServiceProxyState {
                http: mac_get_proxy(&service, "-getwebproxy")?,
                https: mac_get_proxy(&service, "-getsecurewebproxy")?,
                socks: mac_get_proxy(&service, "-getsocksfirewallproxy")?,
                bypass_domains: mac_get_bypass(&service)?,
                pac_enabled: mac_proxy_flag(&service, "-getautoproxyurl", "Enabled")?,
                auto_discovery_enabled: mac_proxy_flag(
                    &service,
                    "-getproxyautodiscovery",
                    "Auto Proxy Discovery",
                )?,
                service,
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    Ok(SystemProxySnapshot::Macos { services })
}

#[cfg(target_os = "macos")]
fn apply_system_proxy(port: u16) -> AppResult<()> {
    let services = mac_active_physical_network_services()?;
    if services.is_empty() {
        return Err(AppError::Platform(
            "没有检测到可设置代理的活动物理网络服务".to_string(),
        ));
    }
    for service in services {
        for command in [
            "-setwebproxy",
            "-setsecurewebproxy",
            "-setsocksfirewallproxy",
        ] {
            run_command(
                "networksetup",
                &[command, &service, "127.0.0.1", &port.to_string()],
            )?;
        }
        for command in [
            "-setwebproxystate",
            "-setsecurewebproxystate",
            "-setsocksfirewallproxystate",
        ] {
            run_command("networksetup", &[command, &service, "on"])?;
        }
        let mut bypass = mac_get_bypass(&service)?;
        for required in ["localhost", "127.0.0.1", "::1", "*.local"] {
            if !bypass.iter().any(|value| value == required) {
                bypass.push(required.to_string());
            }
        }
        let mut args = vec!["-setproxybypassdomains", service.as_str()];
        args.extend(bypass.iter().map(String::as_str));
        run_command("networksetup", &args)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn verify_system_proxy_inner(port: u16) -> AppResult<()> {
    let services = mac_active_physical_network_services()?;
    if services.is_empty() {
        return Err(AppError::Platform(
            "没有检测到可验证的活动物理网络服务".to_string(),
        ));
    }
    for service in services {
        for command in [
            "-getwebproxy",
            "-getsecurewebproxy",
            "-getsocksfirewallproxy",
        ] {
            let state = mac_get_proxy(&service, command)?;
            if !state.enabled || state.server != "127.0.0.1" || state.port != port {
                return Err(AppError::Platform(format!(
                    "网络服务 {service} 的系统代理未正确应用"
                )));
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn restore_snapshot(snapshot: &SystemProxySnapshot) -> AppResult<()> {
    let SystemProxySnapshot::Macos { services } = snapshot else {
        return Err(AppError::Platform("系统代理快照平台不匹配".to_string()));
    };
    for service in services {
        mac_set_proxy(
            &service.service,
            "-setwebproxy",
            "-setwebproxystate",
            &service.http,
        )?;
        mac_set_proxy(
            &service.service,
            "-setsecurewebproxy",
            "-setsecurewebproxystate",
            &service.https,
        )?;
        mac_set_proxy(
            &service.service,
            "-setsocksfirewallproxy",
            "-setsocksfirewallproxystate",
            &service.socks,
        )?;
        if service.bypass_domains.is_empty() {
            run_command(
                "networksetup",
                &["-setproxybypassdomains", &service.service, "Empty"],
            )?;
        } else {
            let mut args = vec!["-setproxybypassdomains", service.service.as_str()];
            args.extend(service.bypass_domains.iter().map(String::as_str));
            run_command("networksetup", &args)?;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn mac_active_physical_network_services() -> AppResult<Vec<String>> {
    let output = run_command("networksetup", &["-listnetworkserviceorder"])?;
    let physical = parse_mac_network_service_order(&output)
        .into_iter()
        .filter(|entry| entry.enabled && !entry.device.is_empty())
        .collect::<Vec<_>>();
    let default_route_device = run_command("route", &["-n", "get", "default"])
        .ok()
        .and_then(|output| parse_mac_default_route_device(&output));
    if let Some(device) = default_route_device {
        let routed = physical
            .iter()
            .filter(|entry| entry.device == device)
            .map(|entry| entry.service.clone())
            .collect::<Vec<_>>();
        if !routed.is_empty() {
            return Ok(routed);
        }
    }
    let mut active = Vec::new();
    for entry in &physical {
        let info = run_command("networksetup", &["-getinfo", &entry.service])?;
        if mac_service_has_address(&info) {
            active.push(entry.service.clone());
        }
    }
    if active.is_empty() {
        Ok(physical.into_iter().map(|entry| entry.service).collect())
    } else {
        Ok(active)
    }
}

#[cfg(target_os = "macos")]
fn parse_mac_default_route_device(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim() == "interface")
            .then(|| value.trim().to_string())
            .filter(|value| !value.is_empty())
    })
}

#[cfg(target_os = "macos")]
fn parse_mac_network_service_order(output: &str) -> Vec<MacNetworkServiceEntry> {
    let mut result = Vec::new();
    let mut pending: Option<(String, bool)> = None;
    for line in output.lines().map(str::trim) {
        if line.starts_with('(') && !line.starts_with("(Hardware Port:") {
            let Some((_, service)) = line.split_once(')') else {
                continue;
            };
            let service = service.trim();
            let enabled = !service.starts_with('*');
            pending = Some((service.trim_start_matches('*').trim().to_string(), enabled));
            continue;
        }
        if !line.starts_with("(Hardware Port:") {
            continue;
        }
        let Some((service, enabled)) = pending.take() else {
            continue;
        };
        let device = line
            .split_once(", Device:")
            .map(|(_, value)| value.trim().trim_end_matches(')').trim().to_string())
            .unwrap_or_default();
        result.push(MacNetworkServiceEntry {
            service,
            device,
            enabled,
        });
    }
    result
}

#[cfg(target_os = "macos")]
fn mac_service_has_address(output: &str) -> bool {
    output.lines().any(|line| {
        let Some((key, value)) = line.split_once(':') else {
            return false;
        };
        let value = value.trim();
        match key.trim() {
            "IP address" => {
                !value.is_empty()
                    && !value.eq_ignore_ascii_case("none")
                    && !value.starts_with("169.254.")
            }
            "IPv6 IP address" => {
                !value.is_empty()
                    && !value.eq_ignore_ascii_case("none")
                    && !value.to_ascii_lowercase().starts_with("fe80:")
            }
            _ => false,
        }
    })
}

#[cfg(target_os = "macos")]
fn mac_get_proxy(service: &str, command: &str) -> AppResult<ProxyProtocolState> {
    let output = run_command("networksetup", &[command, service])?;
    Ok(parse_mac_proxy(&output))
}

#[cfg(target_os = "macos")]
fn mac_proxy_flag(service: &str, command: &str, key: &str) -> AppResult<bool> {
    let output = run_command("networksetup", &[command, service])?;
    // The PAC query also prints the URL. Retain only the named boolean.
    output
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find_map(|(name, value)| {
            if !name.trim().eq_ignore_ascii_case(key) {
                return None;
            }
            match value.trim().to_ascii_lowercase().as_str() {
                "yes" | "on" => Some(true),
                "no" | "off" => Some(false),
                _ => None,
            }
        })
        .ok_or_else(|| AppError::Platform("无法核对 macOS 自动代理状态".into()))
}

#[cfg(target_os = "macos")]
fn parse_mac_proxy(output: &str) -> ProxyProtocolState {
    let mut state = ProxyProtocolState::default();
    for line in output.lines() {
        let (key, value) = line.split_once(':').unwrap_or((line, ""));
        match key.trim() {
            "Enabled" => state.enabled = value.trim().eq_ignore_ascii_case("yes"),
            "Server" => state.server = value.trim().to_string(),
            "Port" => state.port = value.trim().parse().unwrap_or(0),
            _ => {}
        }
    }
    state
}

#[cfg(target_os = "macos")]
fn mac_get_bypass(service: &str) -> AppResult<Vec<String>> {
    let output = run_command("networksetup", &["-getproxybypassdomains", service])?;
    if output.contains("There aren't any") {
        return Ok(Vec::new());
    }
    Ok(output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

#[cfg(target_os = "macos")]
fn mac_set_proxy(
    service: &str,
    set_command: &str,
    state_command: &str,
    state: &ProxyProtocolState,
) -> AppResult<()> {
    if !state.server.is_empty() && state.port > 0 {
        run_command(
            "networksetup",
            &[set_command, service, &state.server, &state.port.to_string()],
        )?;
    }
    run_command(
        "networksetup",
        &[
            state_command,
            service,
            if state.enabled { "on" } else { "off" },
        ],
    )?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn capture_system_proxy() -> AppResult<SystemProxySnapshot> {
    let mut values = BTreeMap::new();
    for (schema, key) in linux_proxy_keys() {
        let value = run_command("gsettings", &["get", schema, key])?;
        values.insert(format!("{schema}|{key}"), value.trim().to_string());
    }
    Ok(SystemProxySnapshot::Linux { values })
}

#[cfg(target_os = "linux")]
fn apply_system_proxy(port: u16) -> AppResult<()> {
    linux_set("org.gnome.system.proxy", "mode", "'manual'")?;
    linux_set("org.gnome.system.proxy.http", "host", "'127.0.0.1'")?;
    linux_set("org.gnome.system.proxy.http", "port", &port.to_string())?;
    linux_set("org.gnome.system.proxy.https", "host", "'127.0.0.1'")?;
    linux_set("org.gnome.system.proxy.https", "port", &port.to_string())?;
    linux_set("org.gnome.system.proxy.socks", "host", "'127.0.0.1'")?;
    linux_set("org.gnome.system.proxy.socks", "port", &port.to_string())?;
    linux_set(
        "org.gnome.system.proxy",
        "ignore-hosts",
        "['localhost', '127.0.0.0/8', '::1']",
    )
}

#[cfg(target_os = "linux")]
fn verify_system_proxy_inner(port: u16) -> AppResult<()> {
    let mode = run_command("gsettings", &["get", "org.gnome.system.proxy", "mode"])?;
    let http = run_command("gsettings", &["get", "org.gnome.system.proxy.http", "port"])?;
    let https = run_command(
        "gsettings",
        &["get", "org.gnome.system.proxy.https", "port"],
    )?;
    let socks = run_command(
        "gsettings",
        &["get", "org.gnome.system.proxy.socks", "port"],
    )?;
    if !mode.contains("manual")
        || http.trim() != port.to_string()
        || https.trim() != port.to_string()
        || socks.trim() != port.to_string()
    {
        return Err(AppError::Platform("GNOME 系统代理未正确应用".to_string()));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn restore_snapshot(snapshot: &SystemProxySnapshot) -> AppResult<()> {
    let SystemProxySnapshot::Linux { values } = snapshot else {
        return Err(AppError::Platform("系统代理快照平台不匹配".to_string()));
    };
    for (compound, value) in values {
        let (schema, key) = compound
            .split_once('|')
            .ok_or_else(|| AppError::Platform("无效 Linux 代理快照".to_string()))?;
        linux_set(schema, key, value)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn linux_proxy_keys() -> Vec<(&'static str, &'static str)> {
    vec![
        ("org.gnome.system.proxy", "mode"),
        ("org.gnome.system.proxy", "ignore-hosts"),
        ("org.gnome.system.proxy.http", "host"),
        ("org.gnome.system.proxy.http", "port"),
        ("org.gnome.system.proxy.https", "host"),
        ("org.gnome.system.proxy.https", "port"),
        ("org.gnome.system.proxy.socks", "host"),
        ("org.gnome.system.proxy.socks", "port"),
    ]
}

#[cfg(target_os = "linux")]
fn linux_set(schema: &str, key: &str, value: &str) -> AppResult<()> {
    run_command("gsettings", &["set", schema, key, value]).map(|_| ())
}

#[cfg(windows)]
fn capture_system_proxy() -> AppResult<SystemProxySnapshot> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
        .map_err(|error| AppError::Platform(error.to_string()))?;
    Ok(SystemProxySnapshot::Windows {
        proxy_enable: key.get_value("ProxyEnable").unwrap_or(0),
        proxy_server: key.get_value("ProxyServer").ok(),
        proxy_override: key.get_value("ProxyOverride").ok(),
        auto_config_url: key.get_value("AutoConfigURL").ok(),
    })
}

#[cfg(windows)]
fn verify_system_proxy_inner(port: u16) -> AppResult<()> {
    let current = capture_system_proxy()?;
    if !windows_same_route(&current, &windows_applied_proxy(&current, port)) {
        return Err(AppError::Platform("Windows 系统代理未正确应用".to_string()));
    }
    Ok(())
}

#[cfg(windows)]
fn restore_snapshot(snapshot: &SystemProxySnapshot) -> AppResult<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let SystemProxySnapshot::Windows {
        proxy_enable,
        proxy_server,
        proxy_override,
        auto_config_url,
    } = snapshot
    else {
        return Err(AppError::Platform("系统代理快照平台不匹配".to_string()));
    };
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings",
            winreg::enums::KEY_SET_VALUE,
        )
        .map_err(|error| AppError::Platform(error.to_string()))?;
    windows_restore_string(&key, "ProxyServer", proxy_server.as_deref())?;
    windows_restore_string(&key, "ProxyOverride", proxy_override.as_deref())?;
    windows_restore_string(&key, "AutoConfigURL", auto_config_url.as_deref())?;
    key.set_value("ProxyEnable", proxy_enable)
        .map_err(|error| AppError::Platform(error.to_string()))?;
    windows_refresh_proxy()
}

#[cfg(windows)]
fn windows_restore_string(key: &winreg::RegKey, name: &str, value: Option<&str>) -> AppResult<()> {
    match value {
        Some(value) => key
            .set_value(name, &value)
            .map_err(|error| AppError::Platform(error.to_string())),
        None => match key.delete_value(name) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(AppError::Platform(error.to_string())),
        },
    }
}

#[cfg(windows)]
fn windows_refresh_proxy() -> AppResult<()> {
    use windows_sys::Win32::Networking::WinInet::{
        InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
    };
    unsafe {
        let changed = InternetSetOptionW(
            std::ptr::null_mut(),
            INTERNET_OPTION_SETTINGS_CHANGED,
            std::ptr::null_mut(),
            0,
        );
        let refreshed = InternetSetOptionW(
            std::ptr::null_mut(),
            INTERNET_OPTION_REFRESH,
            std::ptr::null_mut(),
            0,
        );
        if changed == 0 || refreshed == 0 {
            return Err(AppError::Platform(
                std::io::Error::last_os_error().to_string(),
            ));
        }
    }
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
thread_local! {
    static COMMAND_DEADLINE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
struct CommandDeadline(Option<std::time::Instant>);
#[cfg(any(target_os = "macos", target_os = "linux"))]
impl CommandDeadline {
    fn new(budget: std::time::Duration) -> Self {
        Self(COMMAND_DEADLINE.with(|d| d.replace(Some(std::time::Instant::now() + budget))))
    }
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
impl Drop for CommandDeadline {
    fn drop(&mut self) {
        COMMAND_DEADLINE.with(|d| d.set(self.0));
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn run_command(program: &str, args: &[&str]) -> AppResult<String> {
    use std::io::{Read, Seek};
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let deadline = COMMAND_DEADLINE
        .with(|d| d.get())
        .unwrap_or_else(|| Instant::now() + Duration::from_secs(10));
    if Instant::now() >= deadline {
        return Err(AppError::Platform("系统状态读取超时，请稍后刷新".into()));
    }
    // Files avoid pipe deadlock, including when an OS tool leaves a descendant
    // holding stdout. Output returned to callers is capped and never logged.
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()
        .map_err(|e| AppError::Platform(format!("{program}: {e}")))?;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::Platform(match result {
                    Err(error) => format!("{program}: {error}"),
                    _ => "系统命令超时，已停止等待；请刷新核对当前状态".into(),
                }));
            }
        }
    };
    stdout.rewind()?;
    stderr.rewind()?;
    let mut output = String::new();
    if status.success() {
        stdout.take(65536).read_to_string(&mut output)?;
    } else {
        stderr.take(4096).read_to_string(&mut output)?;
        return Err(AppError::Platform(format!("{program} {}", output.trim())));
    }
    Ok(output)
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod command_deadline_tests {
    use super::*;
    #[test]
    fn command_timeout_kills_and_reaps_child() {
        let _deadline = CommandDeadline::new(std::time::Duration::from_millis(40));
        let start = std::time::Instant::now();
        assert!(run_command("/bin/sleep", &["5"]).is_err());
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }
    #[test]
    fn deadline_restored_and_success_output_preserved() {
        {
            let _deadline = CommandDeadline::new(std::time::Duration::ZERO);
            assert!(run_command("/bin/echo", &["fixture"]).is_err());
        }
        assert_eq!(run_command("/bin/echo", &["fixture"]).unwrap(), "fixture\n");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{
        mac_service_has_address, parse_mac_default_route_device, parse_mac_network_service_order,
        parse_mac_proxy,
    };

    #[test]
    fn parses_networksetup_proxy_state() {
        let state = parse_mac_proxy("Enabled: Yes\nServer: 127.0.0.1\nPort: 7895\n");
        assert!(state.enabled);
        assert_eq!(state.server, "127.0.0.1");
        assert_eq!(state.port, 7895);
    }

    #[test]
    fn identifies_physical_and_virtual_network_services() {
        let entries = parse_mac_network_service_order(
            "An asterisk (*) denotes that a network service is disabled.\n\
             (1) Wi-Fi\n\
             (Hardware Port: Wi-Fi, Device: en0)\n\n\
             (2) Shadowrocket\n\
             (Hardware Port: com.example.vpn, Device: )\n\n\
             (3) *Thunderbolt Bridge\n\
             (Hardware Port: Thunderbolt Bridge, Device: bridge0)\n",
        );
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].service, "Wi-Fi");
        assert_eq!(entries[0].device, "en0");
        assert!(entries[0].enabled);
        assert!(entries[1].device.is_empty());
        assert!(!entries[2].enabled);
    }

    #[test]
    fn detects_configured_network_addresses() {
        assert!(mac_service_has_address(
            "IP address: 192.168.1.10\nIPv6 IP address: none\n"
        ));
        assert!(!mac_service_has_address(
            "IPv6 IP address: none\nRouter: none\n"
        ));
        assert!(!mac_service_has_address(
            "IP address: none\nIPv6 IP address: fe80::1234\n"
        ));
    }

    #[test]
    fn parses_default_route_interface() {
        let output = "   route to: default\ninterface: en0\n      flags: <UP,GATEWAY>\n";
        assert_eq!(
            parse_mac_default_route_device(output).as_deref(),
            Some("en0")
        );
    }
}

/// Roll back exactly this operation's OS state and ownership file, including
/// persistence failures. Never expose snapshots or their possible credentials.
pub(crate) fn proxy_transaction<T>(
    app: &AppHandle,
    change: impl FnOnce(&mut bool) -> AppResult<T>,
) -> AppResult<T> {
    let before = capture_system_proxy()?;
    let path = snapshot_path(app)?;
    let lease = if path.exists() {
        Some(fs::read(&path)?)
    } else {
        None
    };
    complete_proxy_transaction(change, || {
        restore_snapshot(&before)?;
        if capture_system_proxy()? != before {
            return Err(AppError::Platform(
                "恢复后读回的系统代理设置与原状态不一致".into(),
            ));
        }
        if let Some(bytes) = lease {
            crate::storage::write_private_atomic(&path, &bytes)
        } else if path.exists() {
            fs::remove_file(&path).map_err(AppError::from)
        } else {
            Ok(())
        }
    })
}
fn complete_proxy_transaction<T>(
    change: impl FnOnce(&mut bool) -> AppResult<T>,
    restore: impl FnOnce() -> AppResult<()>,
) -> AppResult<T> {
    let mut mutation_started = false;
    let result = change(&mut mutation_started);
    if !mutation_started {
        return result;
    }
    result.map_err(|error| {
        AppError::startup(
            crate::error::StartupReason::ProxyApply,
            error,
            Some(restore().is_ok()),
        )
    })
}

#[cfg(any(not(windows), test))]
fn proxy_matches_port(snapshot: &SystemProxySnapshot, port: u16) -> bool {
    match snapshot {
        SystemProxySnapshot::Macos { services } => {
            !services.is_empty()
                && services.iter().all(|service| {
                    [&service.http, &service.https, &service.socks]
                        .iter()
                        .all(|p| p.enabled && p.server == "127.0.0.1" && p.port == port)
                })
        }
        SystemProxySnapshot::Linux { values } => {
            values
                .get("org.gnome.system.proxy|mode")
                .is_some_and(|v| v.trim().trim_matches('\'') == "manual")
                && ["http", "https", "socks"].iter().all(|p| {
                    values
                        .get(&format!("org.gnome.system.proxy.{p}|host"))
                        .is_some_and(|v| v.trim().trim_matches('\'') == "127.0.0.1")
                        && values
                            .get(&format!("org.gnome.system.proxy.{p}|port"))
                            .is_some_and(|v| v.trim() == port.to_string())
                })
        }
        SystemProxySnapshot::Windows { .. } => false,
    }
}

#[cfg(test)]
mod windows_proxy_tests {
    use super::*;

    #[test]
    fn automatic_resume_never_takes_over_external_proxy_or_pac() {
        let mut current = original();
        assert!(!resume_proxy_available(&current, false));
        if let SystemProxySnapshot::Windows {
            proxy_enable,
            auto_config_url,
            ..
        } = &mut current
        {
            *proxy_enable = 0;
            *auto_config_url = None;
        }
        assert!(resume_proxy_available(&current, false));
        if let SystemProxySnapshot::Windows {
            auto_config_url, ..
        } = &mut current
        {
            *auto_config_url = Some("https://company.example.invalid/proxy.pac".into());
        }
        assert!(!resume_proxy_available(&current, false));
        assert!(resume_proxy_available(
            &windows_applied_proxy(&original(), 7890),
            true
        ));
        assert!(!resume_proxy_available(
            &windows_applied_proxy(&original(), 7890),
            false
        ));
    }

    #[test]
    fn actual_lease_capture_rejects_changes_after_initial_baseline_check() {
        let baseline = SystemProxySnapshot::Windows {
            proxy_enable: 0,
            proxy_server: None,
            proxy_override: None,
            auto_config_url: None,
        };
        assert!(check_resume_baseline(&baseline, Some(&baseline)).is_ok());
        // A later capture is the one used to create a lease; an earlier match
        // must not authorize this newly observed external proxy.
        assert!(check_resume_baseline(&original(), Some(&baseline)).is_err());
        assert!(check_resume_baseline(&original(), None).is_ok());
    }

    #[test]
    fn automatic_resume_requires_inactive_non_windows_proxy() {
        let mut service = MacServiceProxyState::default();
        assert!(resume_proxy_available(
            &SystemProxySnapshot::Macos {
                services: vec![service.clone()]
            },
            false
        ));
        service.https.enabled = true;
        assert!(!resume_proxy_available(
            &SystemProxySnapshot::Macos {
                services: vec![service]
            },
            false
        ));
        for (mode, allowed) in [("'none'", true), ("'manual'", false), ("'auto'", false)] {
            assert_eq!(
                resume_proxy_available(
                    &SystemProxySnapshot::Linux {
                        values: BTreeMap::from([(
                            "org.gnome.system.proxy|mode".into(),
                            mode.into()
                        )]),
                    },
                    false
                ),
                allowed
            );
        }
        assert!(!resume_proxy_available(
            &SystemProxySnapshot::Linux {
                values: BTreeMap::new()
            },
            false
        ));
    }

    fn original() -> SystemProxySnapshot {
        SystemProxySnapshot::Windows {
            proxy_enable: 1,
            proxy_server: Some("127.0.0.1:7897".into()),
            proxy_override: Some("*.company.test;<local>".into()),
            auto_config_url: Some("https://example.test/proxy.pac".into()),
        }
    }

    fn lease(committed: bool) -> WindowsProxyLease {
        let original = original();
        let applied = windows_applied_proxy(&original, 7890);
        WindowsProxyLease::Tracked {
            before: Some(original.clone()),
            original,
            applied,
            committed,
        }
    }

    #[test]
    fn compatible_format_and_legacy_leases_restore_original_owner() {
        assert_eq!(windows_proxy_server(7890), "127.0.0.1:7890");
        for server in [
            "http=127.0.0.1:7890;https=127.0.0.1:7890;socks=127.0.0.1:7890",
            "http=127.0.0.1:7890;https=127.0.0.1:7890",
        ] {
            let mut old_current = original();
            if let SystemProxySnapshot::Windows { proxy_server, .. } = &mut old_current {
                *proxy_server = Some(server.into());
            }
            let legacy = WindowsProxyLease::Legacy(original());
            assert_eq!(legacy.restoration(&old_current, 7890), Some(original()));
            assert!(!legacy.owns(&old_current, 789));
            let tracked = WindowsProxyLease::Tracked {
                original: original(),
                before: Some(original()),
                applied: old_current.clone(),
                committed: true,
            };
            assert!(tracked.owns(&old_current, 7890));
            let upgraded = windows_applied_proxy(&old_current, 7890);
            let migrated = WindowsProxyLease::Tracked {
                original: tracked.original().clone(),
                before: Some(old_current),
                applied: upgraded.clone(),
                committed: true,
            };
            assert_eq!(migrated.restoration(&upgraded, 7890), Some(original()));
            assert!(migrated.restoration(&original(), 7890).is_none());
        }
    }

    #[cfg(windows)]
    #[test]
    fn network_library_recognizes_new_format_without_registry_mutation() {
        use hyper_util::client::proxy::matcher::Matcher;
        let destination = "https://chatgpt.com/backend-api/codex/responses"
            .parse()
            .unwrap();
        let value = windows_proxy_server(7890);
        let matcher = Matcher::builder().http(&value).https(&value).build();
        assert_eq!(
            matcher.intercept(&destination).unwrap().uri().to_string(),
            "http://127.0.0.1:7890/"
        );
        let old = "http=127.0.0.1:7890;https=127.0.0.1:7890;socks=127.0.0.1:7890";
        assert!(Matcher::builder()
            .https(old)
            .build()
            .intercept(&destination)
            .is_none());
    }

    #[test]
    fn takeover_preserves_bypass_and_temporarily_clears_pac() {
        let applied = windows_applied_proxy(&original(), 7890);
        if let SystemProxySnapshot::Windows {
            proxy_override,
            auto_config_url,
            ..
        } = &applied
        {
            assert_eq!(
                proxy_override.as_deref(),
                Some("*.company.test;<local>;localhost;127.*;[::1]")
            );
            assert!(auto_config_url.is_none());
        }
        assert_eq!(lease(true).restoration(&applied, 7890), Some(original()));
    }

    #[test]
    fn stopping_does_not_overwrite_another_proxy_client() {
        assert!(lease(true).restoration(&original(), 7890).is_none());
        let different_port = windows_applied_proxy(&original(), 7890);
        assert!(!windows_endpoint_owned(&different_port, 789));
        let mut disabled = windows_applied_proxy(&original(), 7890);
        if let SystemProxySnapshot::Windows { proxy_enable, .. } = &mut disabled {
            *proxy_enable = 0;
        }
        assert!(lease(true).restoration(&disabled, 7890).is_none());
    }

    #[test]
    fn interrupted_write_can_restore_and_bypass_edits_are_preserved() {
        let mut partial = original();
        if let SystemProxySnapshot::Windows { proxy_server, .. } = &mut partial {
            *proxy_server = Some(windows_proxy_server(7890));
        }
        assert_eq!(lease(false).restoration(&partial, 7890), Some(original()));
        let mut edited = windows_applied_proxy(&original(), 7890);
        if let SystemProxySnapshot::Windows { proxy_override, .. } = &mut edited {
            *proxy_override = Some("*.new.test".into());
        }
        let restored = lease(true).restoration(&edited, 7890).unwrap();
        assert!(windows_same_route(&restored, &original()));
        if let SystemProxySnapshot::Windows { proxy_override, .. } = restored {
            assert_eq!(proxy_override.as_deref(), Some("*.new.test"));
        }
    }

    #[test]
    fn reads_legacy_snapshot_but_does_not_restore_over_new_pac() {
        let saved: WindowsProxyLease =
            serde_json::from_str(&serde_json::to_string(&original()).unwrap()).unwrap();
        let mut current = original();
        if let SystemProxySnapshot::Windows { proxy_server, .. } = &mut current {
            *proxy_server = Some(windows_proxy_server(7890));
        }
        assert!(saved.owns(&current, 7890));
        if let SystemProxySnapshot::Windows {
            auto_config_url, ..
        } = &mut current
        {
            *auto_config_url = Some("https://new.test/proxy.pac".into());
        }
        assert!(!saved.owns(&current, 7890));
        let tracked = serde_json::to_vec(&lease(true)).unwrap();
        assert!(matches!(
            serde_json::from_slice::<WindowsProxyLease>(&tracked).unwrap(),
            WindowsProxyLease::Tracked {
                committed: true,
                ..
            }
        ));
    }

    #[test]
    fn interrupted_restoration_remains_retryable_at_each_write() {
        let target = original();
        let applied = windows_applied_proxy(&target, 7890);
        let restoring = WindowsProxyLease::Tracked {
            original: target.clone(),
            before: Some(applied.clone()),
            applied: target.clone(),
            committed: false,
        };
        let mut partial = applied;
        assert_eq!(restoring.restoration(&partial, 7890), Some(target.clone()));
        if let SystemProxySnapshot::Windows { proxy_server, .. } = &mut partial {
            *proxy_server = Some("127.0.0.1:7897".into());
        }
        assert_eq!(restoring.restoration(&partial, 7890), Some(target.clone()));
        if let SystemProxySnapshot::Windows { proxy_override, .. } = &mut partial {
            *proxy_override = Some("*.company.test;<local>".into());
        }
        assert_eq!(restoring.restoration(&partial, 7890), Some(target.clone()));
        if let SystemProxySnapshot::Windows {
            auto_config_url, ..
        } = &mut partial
        {
            *auto_config_url = Some("https://example.test/proxy.pac".into());
        }
        assert_eq!(restoring.restoration(&partial, 7890), Some(target));
    }

    #[test]
    fn failed_port_change_recovers_from_the_actual_previous_endpoint() {
        let original = original();
        let before = windows_applied_proxy(&original, 7890);
        let applied = windows_applied_proxy(&before, 7891);
        let saved = WindowsProxyLease::Tracked {
            original: original.clone(),
            before: Some(before.clone()),
            applied,
            committed: false,
        };
        assert_eq!(saved.restoration(&before, 7891), Some(original));
    }
}

#[cfg(test)]
mod local_proxy_transaction_tests {
    use super::*;
    #[test]
    fn successful_changes_do_not_run_rollback() {
        assert_eq!(
            complete_proxy_transaction(|_| Ok(42), || panic!("unexpected rollback")).unwrap(),
            42
        );
    }
    #[test]
    fn failed_setting_or_persistence_rolls_back_and_reports_the_actual_outcome() {
        for restore_ok in [true, false] {
            let called = std::cell::Cell::new(0);
            let error = complete_proxy_transaction::<()>(
                |started| {
                    *started = true;
                    Err(AppError::Io("fixture save error".into()))
                },
                || {
                    called.set(called.get() + 1);
                    if restore_ok {
                        Ok(())
                    } else {
                        Err(AppError::Io("fixture restore error".into()))
                    }
                },
            )
            .unwrap_err();
            assert_eq!(called.get(), 1);
            assert!(
                matches!(error, AppError::Startup { restored: Some(ok), .. } if ok == restore_ok)
            );
        }
    }
    #[test]
    fn snapshot_file_alone_is_not_proxy_enablement_evidence() {
        let proxy = ProxyProtocolState {
            enabled: true,
            server: "127.0.0.1".into(),
            port: 7895,
        };
        let mut service = MacServiceProxyState {
            service: "fixture".into(),
            http: proxy.clone(),
            https: proxy.clone(),
            socks: proxy,
            ..Default::default()
        };
        assert!(proxy_matches_port(
            &SystemProxySnapshot::Macos {
                services: vec![service.clone()]
            },
            7895
        ));
        service.https.port = 7999;
        assert!(!proxy_matches_port(
            &SystemProxySnapshot::Macos {
                services: vec![service]
            },
            7895
        ));
        assert!(!proxy_matches_port(
            &SystemProxySnapshot::Macos { services: vec![] },
            7895
        ));
    }
}

#[cfg(test)]
mod profile_delete_ownership_tests {
    use super::*;
    fn mac_proxy_snapshots() -> (SystemProxySnapshot, SystemProxySnapshot) {
        let original = SystemProxySnapshot::Macos {
            services: vec![MacServiceProxyState {
                service: "Wi-Fi".into(),
                ..Default::default()
            }],
        };
        let mut current = original.clone();
        if let SystemProxySnapshot::Macos { services } = &mut current {
            let p = ProxyProtocolState {
                enabled: true,
                server: "127.0.0.1".into(),
                port: 7890,
            };
            services[0].http = p.clone();
            services[0].https = p.clone();
            services[0].socks = p;
            services[0].bypass_domains = ["localhost", "127.0.0.1", "::1", "*.local"]
                .map(String::from)
                .to_vec();
        }
        (original, current)
    }

    #[test]
    fn mac_restoration_readback_accepts_only_the_expected_active_settings() {
        let (saved, mut current) = mac_proxy_snapshots();
        assert!(!restored_proxy_matches(&saved, &current));
        let SystemProxySnapshot::Macos { services } = &mut current else {
            unreachable!()
        };
        let service = &mut services[0];
        service.bypass_domains.clear();
        for protocol in [&mut service.http, &mut service.https, &mut service.socks] {
            protocol.enabled = false;
        }
        assert!(restored_proxy_matches(&saved, &current)); // disabled endpoints may retain their address
        let SystemProxySnapshot::Macos { services } = &mut current else {
            unreachable!()
        };
        services[0].pac_enabled = true;
        assert!(!restored_proxy_matches(&saved, &current));
    }

    #[test]
    fn pac_or_discovery_change_at_final_recheck_performs_no_write() {
        use std::cell::Cell;
        let (original, baseline) = mac_proxy_snapshots();
        for (pac, discovery) in [(true, false), (false, true), (false, false)] {
            let mut latest = baseline.clone();
            let SystemProxySnapshot::Macos { services } = &mut latest else {
                unreachable!()
            };
            services[0].pac_enabled = pac;
            services[0].auto_discovery_enabled = discovery;
            let writes = Cell::new(0);
            let result = complete_proxy_transaction(
                |started| {
                    assert!(legacy_restore_required(&original, &baseline, 7890)?);
                    restore_if_unchanged(
                        &baseline,
                        || Ok(latest),
                        || {
                            *started = true;
                            writes.set(writes.get() + 1);
                            Ok(())
                        },
                    )
                },
                || panic!("a refused pre-write check must not roll back"),
            );
            assert_eq!(result.is_ok(), !pac && !discovery);
            assert_eq!(writes.get(), usize::from(!pac && !discovery));
        }
    }

    #[test]
    fn old_mac_lease_is_readable_and_never_authorizes_an_enabled_pac() {
        let (original, mut current) = mac_proxy_snapshots();
        let mut legacy = serde_json::to_value(&original).unwrap();
        let service = legacy["services"][0].as_object_mut().unwrap();
        assert!(service.remove("pacEnabled").is_some());
        assert!(service.remove("autoDiscoveryEnabled").is_some());
        let saved = serde_json::from_value(legacy).unwrap();
        assert!(legacy_restore_required(&saved, &current, 7890).unwrap());
        let SystemProxySnapshot::Macos { services } = &mut current else {
            unreachable!()
        };
        services[0].pac_enabled = true;
        assert!(legacy_restore_required(&saved, &current, 7890).is_err());
    }

    #[test]
    fn deletion_does_not_overwrite_new_proxy_or_bypass_settings() {
        let (original, mut current) = mac_proxy_snapshots();
        assert!(!legacy_restore_required(&original, &original, 7890).unwrap());
        assert!(legacy_restore_required(&original, &current, 7890).unwrap());
        assert!(!legacy_snapshot_owned(&original, &current, 7891));
        if let SystemProxySnapshot::Macos { services } = &mut current {
            services[0].bypass_domains.push("user-added.invalid".into());
        }
        assert!(legacy_restore_required(&original, &current, 7890).is_err());
        let original = SystemProxySnapshot::Linux {
            values: BTreeMap::new(),
        };
        let mut values = BTreeMap::new();
        values.insert("org.gnome.system.proxy|mode".into(), "'manual'".into());
        values.insert(
            "org.gnome.system.proxy|ignore-hosts".into(),
            "['localhost', '127.0.0.0/8', '::1']".into(),
        );
        for protocol in ["http", "https", "socks"] {
            values.insert(
                format!("org.gnome.system.proxy.{protocol}|host"),
                "'127.0.0.1'".into(),
            );
            values.insert(
                format!("org.gnome.system.proxy.{protocol}|port"),
                "7890".into(),
            );
        }
        assert!(legacy_snapshot_owned(
            &original,
            &SystemProxySnapshot::Linux {
                values: values.clone()
            },
            7890
        ));
        values.insert("org.gnome.system.proxy|mode".into(), "'auto'".into());
        assert!(!legacy_snapshot_owned(
            &original,
            &SystemProxySnapshot::Linux { values },
            7890
        ));
    }
}
