//! Supervise only a macOS core which finished startup. Manual Stop, another
//! runtime, and shutdown take precedence over even an already queued retry.
use super::*;
use crate::{runtime::MihomoRuntime, tun_service::lifecycle::awake_time};
use chrono::{DateTime, Utc};

const RETRY_SECS: [u64; 3] = [2, 8, 30];
const STABLE: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(super) struct Supervisor {
    epoch: u64,
    attempts: usize,
    run: Option<Armed>,
}
struct Armed {
    started: DateTime<Utc>,
    since: Duration,
    plan: ResumePlan,
}
impl Supervisor {
    fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.attempts = 0;
        self.run = None;
    }
    fn arm(&mut self, run: Armed) {
        self.epoch = self.epoch.wrapping_add(1);
        self.run = Some(run);
    }
    fn ticket(&self) -> Option<(u64, DateTime<Utc>)> {
        self.run.as_ref().map(|r| (self.epoch, r.started))
    }
    fn take(&mut self, epoch: u64, now: Duration) -> Option<ResumePlan> {
        if self.epoch != epoch {
            return None;
        }
        let run = self.run.take()?;
        if now.saturating_sub(run.since) >= STABLE {
            self.attempts = 0;
        }
        Some(run.plan)
    }
    fn next_delay(&mut self, epoch: u64) -> Option<Duration> {
        if self.epoch != epoch {
            return None;
        }
        let delay = *RETRY_SECS.get(self.attempts)?;
        self.attempts += 1;
        Some(Duration::from_secs(delay))
    }
}
impl SessionResumeManager {
    pub(crate) fn renew_crash_budget(&self) {
        if let Ok(mut supervisor) = self.crash.lock() {
            supervisor.attempts = 0;
        }
    }

    pub(crate) fn reset_crash_budget(&self) {
        if let Ok(mut supervisor) = self.crash.lock() {
            supervisor.reset();
        }
    }
}

pub(crate) fn watch_confirmed_run(
    app: &AppHandle,
    runtime: &MihomoRuntime,
    settings: &AppSettings,
) {
    let Some((_, started)) = runtime.running_identity() else {
        return;
    };
    let Ok(persistent) = AppStorage::from_app(app).and_then(|s| s.state()) else {
        return;
    };
    let manager = app.state::<SessionResumeManager>();
    if let Ok(mut supervisor) = manager.crash.lock() {
        supervisor.arm(Armed {
            started,
            since: awake_time(),
            plan: ResumePlan {
                in_session: true,
                generation: 0,
                settings: settings.clone(),
                persistent,
            },
        });
    };
}

pub(crate) fn start_monitor(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let manager = app.state::<SessionResumeManager>();
        let runtime = app.state::<MihomoRuntime>();
        while !manager.is_shutting_down() && crate::lifecycle::PROCESS_LIFECYCLE.admitting() {
            tokio::time::sleep(Duration::from_secs(4)).await;
            let ticket = manager.crash.lock().ok().and_then(|s| s.ticket());
            let Some((epoch, started)) = ticket else {
                continue;
            };
            if !runtime.crashed_run(started) {
                continue;
            }
            // Inspect and release owned system settings off the async executor.
            let handle = app.clone();
            if let Ok(Some(plan)) =
                tauri::async_runtime::spawn_blocking(move || prepare(&handle, epoch, started)).await
            {
                recover(&app, epoch, plan).await;
            }
        }
    });
}

fn prepare(app: &AppHandle, epoch: u64, started: DateTime<Utc>) -> Option<ResumePlan> {
    let manager = app.state::<SessionResumeManager>();
    let runtime = app.state::<MihomoRuntime>();
    let expected = manager.state.lock().ok()?.generation;
    // If a real command owns the slot it decides. Do not consume the ticket.
    let _configuration = crate::user_rules::acquire_configuration(app).ok()?;
    if !runtime.crashed_run(started) {
        return None;
    }
    let mut plan = {
        let mut state = manager.state.lock().ok()?;
        if state.generation != expected
            || manager.is_shutting_down()
            || !crate::lifecycle::PROCESS_LIFECYCLE.admitting()
            || matches!(
                state.status.phase,
                ResumePhase::Pending | ResumePhase::WaitingNetwork | ResumePhase::Restoring
            )
        {
            return None;
        }
        let p = manager.crash.lock().ok()?.take(epoch, awake_time())?;
        state.generation = state.generation.wrapping_add(1);
        state.status = SessionResumeStatus {
            unexpected_exit: true,
            phase: ResumePhase::Pending,
            message: "核心意外退出，正在核对运行设置。".into(),
        };
        p
    };
    plan.generation = expected.wrapping_add(1);
    manager.emit(app);
    let result = manager.while_open(|| {
        if !manager.current(plan.generation) || !runtime.crashed_run(started) {
            return Err(AppError::Conflict("原运行会话已变化".into()));
        }
        let storage = AppStorage::from_app(app)?;
        if !plan.matches(&storage.settings()?, &storage.state()?) {
            return Err(AppError::Conflict("开启意图或配置已变化".into()));
        }
        // Never restore another client's proxy/PAC or stop another lease.
        // Leave the physical interface alone if an external change is observed.
        if plan.settings.network_mode == NetworkMode::SystemProxy {
            crate::platform::release_crashed_system_proxy(app, plan.settings.mixed_port)?;
        }
        runtime.stop(Some(app))?;
        Ok(())
    });
    if let Err(err) = result {
        manager.update(
            app,
            plan.generation,
            ResumePhase::Paused,
            format!("意外退出后未重新启动：{err}。请核对后手动启动。"),
        );
        return None;
    }
    Some(plan)
}

async fn recover(app: &AppHandle, epoch: u64, plan: ResumePlan) {
    let manager = app.state::<SessionResumeManager>();
    while manager.current(plan.generation) {
        let delay = manager
            .crash
            .lock()
            .ok()
            .and_then(|mut s| s.next_delay(epoch));
        let Some(delay) = delay else {
            manager.update(
                app,
                plan.generation,
                ResumePhase::Paused,
                "代理反复意外退出，已用完 3 次自动重试。请查看日志后手动启动。".into(),
            );
            return;
        };
        manager.update(
            app,
            plan.generation,
            ResumePhase::WaitingNetwork,
            format!(
                "代理意外退出，{} 秒后尝试恢复原模式。点击停止可取消。",
                delay.as_secs()
            ),
        );
        tokio::select! { biased;
            _ = manager.cancelled(plan.generation) => return,
            _ = tokio::time::sleep(delay) => {}
        }
        // Permanent errors (including permission and externally owned proxy)
        // pause here; successful starts re-arm without replenishing the budget.
        if !restore_attempt(app, &plan).await {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn arm(s: &mut Supervisor, since: u64) -> u64 {
        s.arm(Armed {
            started: Utc::now(),
            since: Duration::from_secs(since),
            plan: ResumePlan {
                in_session: true,
                generation: 0,
                settings: AppSettings::default(),
                persistent: PersistentAppState::default(),
            },
        });
        s.ticket().unwrap().0
    }

    #[test]
    fn crash_budget_survives_successive_short_runs_and_stops_at_three() {
        let mut s = Supervisor::default();
        for (i, delay) in RETRY_SECS.iter().enumerate() {
            let epoch = arm(&mut s, i as u64);
            assert!(s.take(epoch, Duration::from_secs(12)).is_some());
            assert!(s.take(epoch, Duration::from_secs(12)).is_none());
            assert_eq!(s.next_delay(epoch), Some(Duration::from_secs(*delay)));
        }
        let epoch = arm(&mut s, 14);
        assert!(s.take(epoch, Duration::from_secs(21)).is_some());
        assert_eq!(s.next_delay(epoch), None);
        let epoch = arm(&mut s, 30);
        assert!(s.take(epoch, Duration::from_secs(330)).is_some());
        assert_eq!(s.next_delay(epoch), Some(Duration::from_secs(2)));
        s.reset();
        assert_eq!(s.next_delay(epoch), None);
        assert!(s.ticket().is_none());
    }

    #[test]
    fn stale_run_never_claims_replacement_and_session_does_not_require_login_restore() {
        let mut s = Supervisor::default();
        let old = arm(&mut s, 0);
        let current = arm(&mut s, 1);
        assert!(s.take(old, Duration::from_secs(10)).is_none());
        let plan = s.take(current, Duration::from_secs(10)).unwrap();
        let mut settings = plan.settings.clone();
        settings.restore_last_session = false;
        let mut state = plan.persistent.clone();
        state.desired_running = true;
        assert!(plan.matches(&settings, &state));
        state.desired_running = false;
        assert!(!plan.matches(&settings, &state));
        state.desired_running = true;
        settings.controller_secret.push('x');
        assert!(!plan.matches(&settings, &state));
    }
}
