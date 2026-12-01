//! Startup restoration is a cancellable convenience, not permission to change
//! login registration, elevate Windows, reattach Codex, or launch other apps.
use crate::error::{AppError, AppResult};
use crate::models::{AppSettings, NetworkMode, PersistentAppState, RuntimePhase};
use crate::storage::AppStorage;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Notify;

#[cfg(target_os = "macos")]
mod crash;
#[cfg(target_os = "macos")]
pub(crate) use crash::{start_monitor, watch_confirmed_run};

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResumePhase {
    #[default]
    Idle,
    Pending,
    Restoring,
    WaitingNetwork,
    Restored,
    Paused,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResumeStatus {
    pub unexpected_exit: bool,
    pub phase: ResumePhase,
    pub message: String,
}

#[derive(Default)]
struct ResumeState {
    generation: u64,
    status: SessionResumeStatus,
}

#[derive(Default)]
pub struct SessionResumeManager {
    state: Mutex<ResumeState>,
    changed: Notify,
    shutting_down: AtomicBool,
    // Serialize the short process/proxy transitions against final cleanup. A
    // shutdown must not stop first and then let an in-flight start spawn again.
    runtime_transition: Mutex<()>,
    #[cfg(target_os = "macos")]
    crash: Mutex<crash::Supervisor>,
}

#[derive(Clone)]
struct ResumePlan {
    in_session: bool,
    generation: u64,
    settings: AppSettings,
    persistent: PersistentAppState,
}

impl ResumePlan {
    fn matches(&self, settings: &AppSettings, state: &PersistentAppState) -> bool {
        (self.in_session || settings.restore_last_session)
            && state.desired_running
            && self.persistent.active_profile_id == state.active_profile_id
            && self.persistent.active_revision_id == state.active_revision_id
            && self.settings.network_mode == settings.network_mode
            && self.settings.mixed_port == settings.mixed_port
            && self.settings.controller_port == settings.controller_port
            && self.settings.controller_secret == settings.controller_secret
    }
}

impl SessionResumeManager {
    pub fn snapshot(&self) -> SessionResumeStatus {
        self.state
            .lock()
            .map(|state| state.status.clone())
            .unwrap_or(SessionResumeStatus {
                unexpected_exit: false,
                phase: ResumePhase::Paused,
                message: "无法读取启动恢复状态，请手动启动。".into(),
            })
    }

    fn emit(&self, app: &AppHandle) {
        crate::app_log::record(0, crate::app_log::Area::Restore, &self.snapshot().message);
        let _ = app.emit("session-resume-status", self.snapshot());
    }

    fn prepare(
        &self,
        settings: &AppSettings,
        persistent: &PersistentAppState,
    ) -> Option<ResumePlan> {
        self.prepare_expected(settings, persistent, None)
    }

    fn prepare_expected(
        &self,
        settings: &AppSettings,
        persistent: &PersistentAppState,
        expected_generation: Option<u64>,
    ) -> Option<ResumePlan> {
        let mut state = self.state.lock().ok()?;
        if self.shutting_down.load(Ordering::Acquire)
            || expected_generation.is_some_and(|expected| state.generation != expected)
        {
            return None;
        }
        state.generation = state.generation.wrapping_add(1);
        let (phase, message) = if !settings.restore_last_session {
            (ResumePhase::Idle, "自动恢复已关闭，应用打开后保持停止。")
        } else if !persistent.desired_running {
            (ResumePhase::Idle, "未记录需要恢复的运行状态。")
        } else if persistent.active_profile_id.is_none() || persistent.active_revision_id.is_none()
        {
            (
                ResumePhase::Paused,
                "上次配置不可用，请先选用配置再手动启动。",
            )
        } else {
            (ResumePhase::Pending, "正在准备恢复上次的代理设置。")
        };
        state.status = SessionResumeStatus {
            unexpected_exit: false,
            phase,
            message: message.into(),
        };
        (phase == ResumePhase::Pending).then(|| ResumePlan {
            in_session: false,
            generation: state.generation,
            settings: settings.clone(),
            persistent: persistent.clone(),
        })
    }

    fn current(&self, generation: u64) -> bool {
        !self.shutting_down.load(Ordering::Acquire)
            && self
                .state
                .lock()
                .is_ok_and(|state| state.generation == generation)
    }

    fn update(&self, app: &AppHandle, generation: u64, phase: ResumePhase, message: String) {
        if let Ok(mut state) = self.state.lock() {
            if state.generation != generation || self.shutting_down.load(Ordering::Acquire) {
                return;
            }
            state.status.phase = phase;
            state.status.message = message;
        }
        self.emit(app);
    }

    fn cancel(&self) -> bool {
        let mut was_restoring = false;
        if let Ok(mut state) = self.state.lock() {
            // Pending includes the tiny preflight window that already owns the
            // configuration permit but has not published Restoring yet.
            was_restoring = matches!(
                state.status.phase,
                ResumePhase::Pending | ResumePhase::Restoring | ResumePhase::WaitingNetwork
            );
            state.generation = state.generation.wrapping_add(1);
            state.status = SessionResumeStatus {
                unexpected_exit: false,
                phase: ResumePhase::Idle,
                message: "当前运行状态由手动操作控制。".into(),
            };
        }
        self.changed.notify_waiters();
        was_restoring
    }

    pub fn cancel_pending(&self, app: &AppHandle) -> bool {
        let result = self.cancel();
        self.emit(app);
        result
    }

    async fn cancelled(&self, generation: u64) {
        loop {
            let notification = self.changed.notified();
            tokio::pin!(notification);
            // Register before reading generation, including cancellation between
            // this read and await; a missed notification must not enable proxy.
            notification.as_mut().enable();
            if !self.current(generation) {
                return;
            }
            notification.await;
        }
    }

    pub fn while_open<T>(&self, operation: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
        let _guard = self
            .runtime_transition
            .lock()
            .map_err(|_| AppError::Runtime("运行状态锁不可用".into()))?;
        if self.shutting_down.load(Ordering::Acquire)
            || !crate::lifecycle::PROCESS_LIFECYCLE.admitting()
        {
            return Err(AppError::Conflict(
                "应用正在退出，未执行启动或代理切换".into(),
            ));
        }
        operation()
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::Acquire)
    }

    pub fn begin_shutdown(&self) -> bool {
        if self.shutting_down.swap(true, Ordering::AcqRel) {
            return false;
        }
        self.cancel();
        true
    }

    #[cfg(any(windows, test))]
    pub fn cleanup_transition_until(
        &self,
        deadline: std::time::Instant,
        operation: impl FnOnce(),
    ) -> bool {
        loop {
            let guard = match self.runtime_transition.try_lock() {
                Ok(guard) => Some(guard),
                Err(std::sync::TryLockError::Poisoned(error)) => Some(error.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => None,
            };
            if std::time::Instant::now() >= deadline {
                return false;
            }
            if let Some(_guard) = guard {
                operation();
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn cleanup_transition(&self, operation: impl FnOnce()) {
        // Even a poisoned lock must not prevent best-effort shutdown cleanup.
        let _guard = self
            .runtime_transition
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        operation();
    }

    #[cfg(target_os = "macos")]
    pub fn reserve_deferred_bootstrap(
        &self,
        app: &AppHandle,
        settings: &AppSettings,
        persistent: &PersistentAppState,
    ) -> Option<u64> {
        let plan = self.prepare(settings, persistent);
        self.emit(app);
        plan.map(|plan| plan.generation)
    }

    #[cfg(target_os = "macos")]
    pub fn bootstrap_reserved(
        &self,
        app: &AppHandle,
        generation: u64,
        settings: &AppSettings,
        persistent: &PersistentAppState,
    ) {
        // Check the reservation under the same state lock as preparing the new
        // plan. A manual Stop during service recovery permanently cancels it.
        let plan = self.prepare_expected(settings, persistent, Some(generation));
        self.emit(app);
        if let Some(plan) = plan {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { restore(app, plan).await });
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn bootstrap(
        &self,
        app: &AppHandle,
        settings: &AppSettings,
        persistent: &PersistentAppState,
    ) {
        let plan = self.prepare(settings, persistent);
        self.emit(app);
        if let Some(plan) = plan {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { restore(app, plan).await });
        }
    }
}

/// Manual actions invalidate queued work before taking the shared permit. When
/// restoration already owns it, cancellation interrupts awaited network checks
/// and releases the permit before the manual command starts/stops the core.
pub async fn acquire_manual_configuration(
    app: &AppHandle,
) -> AppResult<crate::user_rules::ConfigurationMutationPermit> {
    let restoring = app.state::<SessionResumeManager>().cancel_pending(app);
    wait_for_manual_configuration(restoring, || crate::user_rules::acquire_configuration(app)).await
}

#[cfg(target_os = "macos")]
pub(crate) async fn acquire_mode_configuration(
    app: &AppHandle,
) -> AppResult<crate::user_rules::ConfigurationMutationPermit> {
    let restoring = app.state::<SessionResumeManager>().cancel_pending(app);
    if restoring {
        return wait_for_manual_configuration(true, || {
            crate::user_rules::acquire_configuration(app)
        })
        .await;
    }
    // A finished action's diagnostic readback briefly shares this lock.
    // Bound the wait so a real concurrent write still returns a conflict.
    let deadline = tokio::time::Instant::now() + Duration::from_millis(150);
    loop {
        match crate::user_rules::acquire_configuration(app) {
            Ok(permit) => return Ok(permit),
            Err(error) if tokio::time::Instant::now() >= deadline => return Err(error),
            Err(_) => tokio::time::sleep(Duration::from_millis(15)).await,
        }
    }
}

// Privileged TUN preparation may still include two bounded validation passes.
// Keep enough margin for their cancellation boundary without blocking the UI.
const MANUAL_WAIT_ATTEMPTS: usize = 1_400;

async fn wait_for_manual_configuration<T>(
    restoring: bool,
    mut acquire: impl FnMut() -> AppResult<T>,
) -> AppResult<T> {
    for attempt in 0..MANUAL_WAIT_ATTEMPTS {
        match acquire() {
            Ok(permit) => return Ok(permit),
            Err(_) if restoring && attempt + 1 < MANUAL_WAIT_ATTEMPTS => {
                tokio::time::sleep(Duration::from_millis(50)).await
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!()
}

async fn restore(app: AppHandle, plan: ResumePlan) {
    let manager = app.state::<SessionResumeManager>();
    let mut attempt = 0_usize;
    // A slow login network is not a user Stop. Keep the saved intent and retry
    // at most once per minute after the initial backoff; cancellation wins.
    loop {
        let delay = restore_delay(attempt);
        if attempt > 0 {
            manager.update(
                &app,
                plan.generation,
                ResumePhase::WaitingNetwork,
                format!("网络暂未就绪，{delay} 秒后继续恢复；保留上次模式，点击停止可取消。"),
            );
        }
        tokio::select! {
            biased;
            _ = manager.cancelled(plan.generation) => return,
            _ = tokio::time::sleep(Duration::from_secs(delay)) => {}
        }
        if !restore_attempt(&app, &plan).await {
            return;
        }
        attempt = attempt.saturating_add(1);
    }
}

fn restore_delay(attempt: usize) -> u64 {
    const DELAYS: [u64; 5] = [1, 5, 15, 30, 60];
    DELAYS[attempt.min(DELAYS.len() - 1)]
}

fn retry_restore(error: &crate::error::AppErrorDto) -> bool {
    error.code == "NETWORK_CHECK_FAILED" && error.retryable
}

async fn restore_attempt(app: &AppHandle, plan: &ResumePlan) -> bool {
    let manager = app.state::<SessionResumeManager>();
    if plan.settings.network_mode == NetworkMode::Tun {
        manager.update(
            app,
            plan.generation,
            ResumePhase::Restoring,
            "正在等待系统辅助服务启动；不会后台请求额外权限。".into(),
        );
        let readiness = tokio::select! {
            biased;
            _ = manager.cancelled(plan.generation) => return false,
            result = wait_for_tun_readiness(|| async {
                tauri::async_runtime::spawn_blocking(crate::tun_service::status).await
                    .map_err(|_| AppError::Platform("辅助服务状态读取未完成，请稍后核对".into()))
            }, Duration::from_secs(10)) => result,
        };
        if let Err(error) = readiness {
            manager.update(
                app,
                plan.generation,
                ResumePhase::Paused,
                format!(
                    "自动恢复已暂停：{}。原模式已保留，请处理后手动启动。",
                    error
                ),
            );
            return false;
        }
    }
    let result = restore_preflight(app, plan);
    let (settings, proxy_guard, _configuration) = match result {
        Ok(value) => value,
        Err(error) => {
            manager.update(
                app,
                plan.generation,
                ResumePhase::Paused,
                format!(
                    "自动恢复已暂停：{}。请检查后手动启动。",
                    error.user_message().title
                ),
            );
            return false;
        }
    };
    if !manager.current(plan.generation) {
        return false;
    }
    manager.update(
        app,
        plan.generation,
        ResumePhase::Restoring,
        "正在恢复上次的代理设置。".into(),
    );
    let runtime = app.state::<crate::runtime::MihomoRuntime>();
    let result = tokio::select! {
        biased;
        _ = manager.cancelled(plan.generation) => {
            // This restore owns the configuration permit, so no subsequent
            // manual start can have created the process being cleaned up here.
            manager.cleanup_transition(|| {
                let _ = crate::platform::restore_system_proxy(app);
                let _ = runtime.stop(Some(app));
            });
            return false;
        }
        result = crate::start_runtime_for_settings(app, &runtime, &settings, proxy_guard.as_ref()) => result,
    };
    match result {
        Ok(()) if manager.current(plan.generation) => {
            #[cfg(target_os = "macos")]
            if runtime.running_identity().is_none() {
                // Release the startup state so the armed crash supervisor can
                // claim this run; do not announce a restoration that just died.
                manager.update(
                    app,
                    plan.generation,
                    ResumePhase::Idle,
                    "核心意外退出，正在核对运行设置。".into(),
                );
                return false;
            }
            // Already true; intentionally do not rewrite a possibly newer
            // manual stop intent from a late startup task.
            manager.update(
                app,
                plan.generation,
                ResumePhase::Restored,
                "已恢复上次的代理设置，网络检查单独显示。".into(),
            );
        }
        Ok(()) => manager.cleanup_transition(|| {
            let _ = crate::platform::restore_system_proxy(app);
            let _ = runtime.stop(Some(app));
        }),
        Err(error) if manager.current(plan.generation) && retry_restore(&error) => {
            // finish_runtime_start has already stopped the failed owned core.
            // It has not enabled System Proxy on a failed connectivity report.
            crate::app_log::record(
                1,
                crate::app_log::Area::Restore,
                "临时联网预检失败，保留开启意图并等待网络恢复；未变更运行模式",
            );
            return true;
        }
        Err(error) => manager.update(
            app,
            plan.generation,
            ResumePhase::Paused,
            format!(
                "自动恢复已暂停：{}；未自动降级模式，请检查后手动启动。",
                error.user_message.title
            ),
        ),
    }
    false
}

// Only Checking is transient. Approval, incompatible versions and failures
// pause with their own explanation; no install/repair/elevation is attempted.
async fn wait_for_tun_readiness<F, Fut>(read: F, budget: Duration) -> AppResult<()>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = AppResult<crate::tun_service::TunHelperStatus>>,
{
    let status = settled_helper_status(read, budget).await?;
    if status.ready() {
        Ok(())
    } else {
        Err(AppError::Platform(status.message))
    }
}

#[cfg(target_os = "macos")]
pub(crate) async fn mode_helper_status() -> AppResult<crate::tun_service::TunHelperStatus> {
    settled_helper_status(
        || async {
            tauri::async_runtime::spawn_blocking(crate::tun_service::status)
                .await
                .map_err(|_| AppError::Platform("辅助服务状态读取未完成，请稍后核对".into()))
        },
        Duration::from_secs(8),
    )
    .await
}

async fn settled_helper_status<F, Fut>(
    mut read: F,
    budget: Duration,
) -> AppResult<crate::tun_service::TunHelperStatus>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = AppResult<crate::tun_service::TunHelperStatus>>,
{
    let deadline = tokio::time::Instant::now() + budget;
    loop {
        let status = tokio::time::timeout_at(deadline, read())
            .await
            .map_err(|_| {
                AppError::Platform("等待辅助服务启动超时，请在设置中核对服务状态".into())
            })??;
        match status.state {
            crate::tun_service::TunHelperState::Checking => {
                tokio::time::timeout_at(deadline, tokio::time::sleep(Duration::from_millis(200)))
                    .await
                    .map_err(|_| AppError::Platform("辅助服务仍在初始化，请稍后手动启动".into()))?;
            }
            _ => return Ok(status),
        }
    }
}

type ResumePreflight = (
    AppSettings,
    Option<crate::platform::ResumeProxyGuard>,
    crate::user_rules::ConfigurationMutationPermit,
);

fn restore_preflight(app: &AppHandle, plan: &ResumePlan) -> AppResult<ResumePreflight> {
    let configuration = crate::user_rules::acquire_configuration(app)?;
    let storage = AppStorage::from_app(app)?;
    let settings = storage.settings()?;
    if !plan.matches(&settings, &storage.state()?) {
        return Err(AppError::Conflict("启动前设置或配置已变化".into()));
    }
    if app
        .state::<crate::runtime::MihomoRuntime>()
        .status(Some(app))
        .phase
        == RuntimePhase::Running
    {
        return Err(AppError::Conflict("已有运行中的核心，未重复启动".into()));
    }
    let proxy = (settings.network_mode == NetworkMode::SystemProxy)
        .then(|| crate::platform::prepare_automatic_proxy_resume(app))
        .transpose()?;
    Ok((settings, proxy, configuration))
}

#[tauri::command]
pub fn get_session_resume_status(state: State<'_, SessionResumeManager>) -> SessionResumeStatus {
    state.snapshot()
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn helper_status(
        state: crate::tun_service::TunHelperState,
    ) -> crate::tun_service::TunHelperStatus {
        crate::tun_service::TunHelperStatus {
            state,
            message: "fixture service status".into(),
            ..crate::tun_service::TunHelperStatus::unsupported("fixture")
        }
    }

    #[tokio::test]
    async fn explicit_mode_preflight_preserves_actionable_terminal_states() {
        use crate::tun_service::TunHelperState::*;
        for terminal in [Ready, RequiresApproval, NeedsRepair, InvalidInstallation] {
            let mut observed = [Checking, terminal].into_iter();
            let settled = settled_helper_status(
                || std::future::ready(Ok(helper_status(observed.next().expect("no extra probes")))),
                Duration::from_secs(2),
            )
            .await
            .unwrap();
            assert_eq!(settled.state, terminal);
            assert!(observed.next().is_none());
        }
    }

    #[tokio::test]
    async fn helper_initialization_has_a_budget_and_only_waits_for_checking() {
        use crate::tun_service::TunHelperState::*;
        let mut calls = 0;
        wait_for_tun_readiness(
            || {
                calls += 1;
                std::future::ready(Ok(helper_status(if calls == 1 { Checking } else { Ready })))
            },
            Duration::from_secs(1),
        )
        .await
        .unwrap();
        assert_eq!(calls, 2);
        for state in [
            RequiresApproval,
            Unreachable,
            Outdated,
            NotInstalled,
            Unsupported,
        ] {
            let mut calls = 0;
            let result = wait_for_tun_readiness(
                || {
                    calls += 1;
                    std::future::ready(Ok(helper_status(state)))
                },
                Duration::from_secs(1),
            )
            .await;
            assert!(result.is_err());
            assert_eq!(calls, 1, "non-transient state must not auto-repair or poll");
        }
        assert!(wait_for_tun_readiness(
            || std::future::ready(Ok(helper_status(Checking))),
            Duration::from_millis(1)
        )
        .await
        .is_err());
    }

    #[test]
    fn shutdown_cleanup_deadline_does_not_wait_for_busy_transition() {
        let manager = SessionResumeManager::default();
        let _guard = manager.runtime_transition.lock().unwrap();
        let start = std::time::Instant::now();
        assert!(
            !manager.cleanup_transition_until(start + Duration::from_millis(20), || panic!(
                "busy cleanup ran"
            ))
        );
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn stopping_during_deferred_service_recovery_cannot_be_undone_by_late_bootstrap() {
        let manager = SessionResumeManager::default();
        let settings = AppSettings::default();
        let persistent = state();
        let pending = manager.prepare(&settings, &persistent).unwrap();
        assert!(manager.cancel());
        assert!(manager
            .prepare_expected(&settings, &persistent, Some(pending.generation))
            .is_none());
        assert_eq!(manager.snapshot().phase, ResumePhase::Idle);
        let fresh = manager.prepare(&settings, &persistent).unwrap();
        assert!(manager
            .prepare_expected(&settings, &persistent, Some(fresh.generation))
            .is_some());
    }

    #[test]
    fn login_retry_waits_for_transient_network_without_a_busy_loop() {
        let transient = AppError::NetworkPreflight {
            message: "fixture".into(),
            retryable: true,
        }
        .dto();
        assert!(retry_restore(&transient));
        assert_eq!(
            (0..7).map(restore_delay).collect::<Vec<_>>(),
            [1, 5, 15, 30, 60, 60, 60]
        );
        assert_eq!(restore_delay(usize::MAX), 60);
        for error in [
            AppError::NetworkPreflight {
                message: "TLS".into(),
                retryable: false,
            },
            AppError::Runtime("binary missing".into()),
            AppError::Platform("not authorized".into()),
            AppError::Conflict("new owner".into()),
        ] {
            assert!(!retry_restore(&error.dto()));
        }
    }

    fn state() -> PersistentAppState {
        PersistentAppState {
            desired_running: true,
            active_profile_id: Some(Uuid::new_v4()),
            active_revision_id: Some(Uuid::new_v4()),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn waiting_for_network_is_cancelled_without_waiting_for_the_next_retry() {
        let manager = SessionResumeManager::default();
        let plan = manager.prepare(&AppSettings::default(), &state()).unwrap();
        manager.state.lock().unwrap().status.phase = ResumePhase::WaitingNetwork;
        assert!(manager.cancel());
        tokio::time::timeout(
            Duration::from_millis(100),
            manager.cancelled(plan.generation),
        )
        .await
        .expect("manual Stop interrupts the waiting generation");
        assert!(!manager.current(plan.generation));
        assert_eq!(manager.snapshot().phase, ResumePhase::Idle);
    }

    #[test]
    fn stopped_and_legacy_state_never_queue_start() {
        let manager = SessionResumeManager::default();
        let legacy: PersistentAppState = serde_json::from_str(r#"{"schemaVersion":4,"activeProfileId":null,"activeRevisionId":null,"systemProxySnapshotPresent":false,"cleanShutdown":false,"updatedAt":null}"#).unwrap();
        assert!(!legacy.desired_running);
        assert!(manager.prepare(&AppSettings::default(), &legacy).is_none());
        assert_eq!(manager.snapshot().phase, ResumePhase::Idle);
        let stopped = PersistentAppState {
            desired_running: false,
            ..state()
        };
        assert!(manager.prepare(&AppSettings::default(), &stopped).is_none());
    }

    #[test]
    fn explicit_setting_controls_restore_not_login_registration() {
        let manager = SessionResumeManager::default();
        let settings = AppSettings::default();
        assert!(!settings.launch_at_login);
        assert!(settings.restore_last_session);
        let plan = manager.prepare(&settings, &state()).unwrap();
        assert!(!plan.settings.launch_at_login);
        let disabled = AppSettings {
            restore_last_session: false,
            ..settings
        };
        assert!(manager.prepare(&disabled, &state()).is_none());
    }

    #[test]
    fn preserves_each_mode_and_pauses_when_inputs_change() {
        for mode in [
            NetworkMode::Manual,
            NetworkMode::SystemProxy,
            NetworkMode::Tun,
        ] {
            let settings = AppSettings {
                network_mode: mode,
                ..Default::default()
            };
            let persistent = state();
            let manager = SessionResumeManager::default();
            let plan = manager.prepare(&settings, &persistent).unwrap();
            assert_eq!(plan.settings.network_mode, mode);
            assert!(plan.matches(&settings, &persistent));
            let stopped = PersistentAppState {
                desired_running: false,
                ..persistent.clone()
            };
            assert!(!plan.matches(&settings, &stopped));
            let new_profile = PersistentAppState {
                active_profile_id: Some(Uuid::new_v4()),
                ..persistent.clone()
            };
            assert!(!plan.matches(&settings, &new_profile));
            let changed = AppSettings {
                mixed_port: settings.mixed_port + 1,
                ..settings.clone()
            };
            assert!(!plan.matches(&changed, &persistent));
        }
    }

    #[tokio::test]
    async fn manual_action_cancels_queued_and_running_generation() {
        let manager = SessionResumeManager::default();
        let plan = manager.prepare(&AppSettings::default(), &state()).unwrap();
        assert!(manager.current(plan.generation));
        manager.cancel();
        assert!(!manager.current(plan.generation));
        tokio::time::timeout(
            Duration::from_millis(50),
            manager.cancelled(plan.generation),
        )
        .await
        .unwrap();
        assert_eq!(manager.snapshot().phase, ResumePhase::Idle);
    }

    #[tokio::test]
    async fn pending_preflight_permit_is_waited_out_before_manual_stop() {
        let manager = SessionResumeManager::default();
        let plan = manager.prepare(&AppSettings::default(), &state()).unwrap();
        // Preflight acquired its permit while the published phase is Pending.
        let should_wait = manager.cancel();
        assert!(should_wait);
        let mut attempts = 0;
        let acquired = wait_for_manual_configuration(should_wait, || {
            attempts += 1;
            if attempts < 3 {
                Err(AppError::Conflict(
                    "synthetic preflight still owns permit".into(),
                ))
            } else {
                Ok("manual stop permit")
            }
        })
        .await
        .unwrap();
        assert_eq!(acquired, "manual stop permit");
        assert_eq!(attempts, 3);
        assert!(!manager.current(plan.generation));
    }

    #[tokio::test]
    async fn unrelated_configuration_conflicts_do_not_wait_or_claim_stop_succeeded() {
        let mut attempts = 0;
        let result: AppResult<()> = wait_for_manual_configuration(false, || {
            attempts += 1;
            Err(AppError::Conflict("synthetic profile save".into()))
        })
        .await;
        assert!(result.is_err());
        assert_eq!(attempts, 1);
    }

    #[test]
    fn concurrent_shutdown_cannot_overwrite_an_accepted_stop_intent() {
        use std::sync::{mpsc, Arc};
        let temporary = tempfile::tempdir().unwrap();
        let storage = AppStorage::from_root(temporary.path().join("state")).unwrap();
        storage.set_desired_running(true).unwrap();
        let manager = Arc::new(SessionResumeManager::default());
        let (stop_started, started) = mpsc::channel();
        let (release_stop, stop_released) = mpsc::channel();
        let stop_manager = manager.clone();
        let stop_storage = storage.clone();
        let stopping = std::thread::spawn(move || {
            stop_manager
                .while_open(|| {
                    stop_storage.set_desired_running(false)?;
                    stop_started.send(()).unwrap();
                    stop_released.recv().unwrap();
                    stop_storage.mark_clean_shutdown(true)
                })
                .unwrap();
        });
        started.recv().unwrap();
        let (cleanup_started, cleaning) = mpsc::channel();
        let cleanup_manager = manager.clone();
        let cleanup_storage = storage.clone();
        let shutting_down = std::thread::spawn(move || {
            assert!(cleanup_manager.begin_shutdown());
            cleanup_started.send(()).unwrap();
            cleanup_manager
                .cleanup_transition(|| cleanup_storage.mark_clean_shutdown(true).unwrap());
        });
        cleaning.recv().unwrap();
        release_stop.send(()).unwrap();
        stopping.join().unwrap();
        shutting_down.join().unwrap();
        let saved = storage.state().unwrap();
        assert!(!saved.desired_running);
        assert!(saved.clean_shutdown);
    }

    #[test]
    fn cleanup_is_idempotent_and_prevents_late_starts() {
        let manager = SessionResumeManager::default();
        let persistent = state();
        let plan = manager
            .prepare(&AppSettings::default(), &persistent)
            .unwrap();
        assert!(manager.begin_shutdown());
        assert!(!manager.begin_shutdown());
        assert!(!manager.current(plan.generation));
        assert!(manager.while_open(|| Ok(())).is_err());
        assert!(manager
            .prepare(&AppSettings::default(), &persistent)
            .is_none());
        assert!(persistent.desired_running);
    }

    #[test]
    fn missing_configuration_pauses_without_guessing_a_subscription() {
        let manager = SessionResumeManager::default();
        let missing = PersistentAppState {
            active_revision_id: None,
            ..state()
        };
        assert!(manager.prepare(&AppSettings::default(), &missing).is_none());
        assert_eq!(manager.snapshot().phase, ResumePhase::Paused);
    }
}
