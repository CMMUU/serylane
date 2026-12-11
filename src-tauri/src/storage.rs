use crate::error::{AppError, AppResult};
use crate::models::{
    AppSettings, ConfigRevision, OpenAiPolicy, PersistentAppState, ProfileRecord, ProfileSource,
    SubscriptionMetadata, SubscriptionStatus, SubscriptionUsage, ValidationReport,
    CURRENT_SCHEMA_VERSION,
};
use crate::user_rules::UserRulesDocument;
use chrono::Utc;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serylane_profile_order::{
    CatalogRow, Group, MoveRequest, OrderError, OrderGuard, ProfileOrderStore, Receipt,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

// Quota observations may finish outside the configuration permit. Coordinate
// their final write with deletion so a late response cannot recreate a directory.
static OBSERVATION_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
const INSTALL_LANGUAGE_FILE: &str = "install-language";
#[derive(Serialize, Deserialize)]
struct ProfileDeletion {
    profile_id: Uuid,
    was_active: bool,
}

#[derive(Debug, Clone)]
pub struct AppStorage {
    root: PathBuf,
}

impl AppStorage {
    pub(crate) fn app_log_path(&self) -> PathBuf {
        self.root.join("app-log-v1.json")
    }
    pub(crate) fn routing_dir(&self) -> PathBuf {
        self.root.join("local-routing")
    }

    pub fn from_app(app: &AppHandle) -> AppResult<Self> {
        let root = app
            .path()
            .app_data_dir()
            .map_err(|error| AppError::Io(error.to_string()))?;
        Self::from_root(root)
    }

    pub fn from_root(root: PathBuf) -> AppResult<Self> {
        fs::create_dir_all(&root)?;
        set_private_directory_permissions(&root)?;
        let storage = Self {
            root: root.canonicalize()?,
        };
        storage.ensure_layout()?;
        Ok(storage)
    }

    pub fn settings(&self) -> AppResult<AppSettings> {
        let path = self.root.join("settings.json");
        if !path.exists() {
            let mut settings = AppSettings::default();
            let handoff = self.root.join(INSTALL_LANGUAGE_FILE);
            let mut preference = String::new();
            let has_install_language = fs::File::open(&handoff)
                .and_then(|file| file.take(32).read_to_string(&mut preference))
                .is_ok()
                && crate::i18n::valid_preference(&preference);
            if has_install_language {
                settings.locale = preference;
            }
            settings.language_selection_pending = !has_install_language;
            self.save_settings(&settings)?;
            let _ = fs::remove_file(handoff);
            settings.user_rules = self.user_rules()?.rules;
            settings.domain_routing = crate::domain_routing::Document::read(self)?;
            return Ok(settings);
        }
        let mut settings: AppSettings = read_json(&path)?;
        if settings.schema_version < CURRENT_SCHEMA_VERSION {
            settings.schema_version = CURRENT_SCHEMA_VERSION;
            self.save_settings(&settings)?;
        }
        settings.user_rules = self.user_rules()?.rules;
        settings.domain_routing = crate::domain_routing::Document::read(self)?;
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> AppResult<()> {
        write_json_atomic(&self.root.join("settings.json"), settings)
    }

    pub(crate) fn save_locale_preference(&self, locale: String) -> AppResult<AppSettings> {
        let mut settings = self.settings()?;
        if settings.locale != locale || settings.language_selection_pending {
            settings.locale = locale;
            settings.language_selection_pending = false;
            self.save_settings(&settings)?;
        }
        Ok(settings)
    }

    pub fn programs(&self) -> AppResult<crate::program_proxy::ProgramDocument> {
        let path = self.root.join("proxy-programs.json");
        if !path.exists() {
            return Ok(crate::program_proxy::ProgramDocument::default());
        }
        if fs::metadata(&path)?.len() > 4 * 1024 * 1024 {
            return Err(AppError::Io("程序代理清单超过大小限制".into()));
        }
        let document: crate::program_proxy::ProgramDocument = read_json(&path)?;
        document.validate()?;
        Ok(document)
    }

    pub fn save_programs(&self, document: &crate::program_proxy::ProgramDocument) -> AppResult<()> {
        let mut document = document.clone();
        document.schema_version = 3;
        document.validate()?;
        if serde_json::to_vec_pretty(&document)
            .map_err(|error| AppError::Io(error.to_string()))?
            .len()
            > 4 * 1024 * 1024
        {
            return Err(AppError::Io("程序代理清单超过大小限制".into()));
        }
        let path = self.root.join("proxy-programs.json");
        if path.exists() {
            let old = self.programs()?;
            if old.schema_version < 3 {
                // Preserve the exact old bytes before the first v3 write. A
                // failed backup aborts migration; an existing backup is retained.
                let backup = self.root.join(format!(
                    "proxy-programs.v{}.backup.json",
                    old.schema_version
                ));
                if !backup.exists() {
                    let bytes = fs::read(&path)?;
                    let mut file = tempfile::Builder::new()
                        .prefix(".programs-backup-")
                        .tempfile_in(&self.root)?;
                    file.write_all(&bytes)?;
                    file.as_file().sync_all()?;
                    set_private_file_permissions(file.path())?;
                    file.persist_noclobber(&backup)
                        .map_err(|e| AppError::Io(e.to_string()))?;
                }
            }
        }
        write_json_atomic(&path, &document)
    }

    pub fn user_rules(&self) -> AppResult<UserRulesDocument> {
        let path = self.root.join("user-rules.json");
        if !path.exists() {
            return Ok(UserRulesDocument::default());
        }
        if fs::metadata(&path)?.len() > 16 * 1024 * 1024 {
            return Err(AppError::Io("用户规则存储超过大小限制".to_string()));
        }
        let document: UserRulesDocument = read_json(&path)?;
        document.validate_storage()?;
        Ok(document)
    }

    pub fn save_user_rules(&self, document: &UserRulesDocument) -> AppResult<()> {
        document.validate_storage()?;
        if serde_json::to_vec_pretty(document)
            .map_err(|error| AppError::Io(error.to_string()))?
            .len()
            > 16 * 1024 * 1024
        {
            return Err(AppError::Io("用户规则及历史总大小超过 16 MiB".to_string()));
        }
        write_json_atomic(&self.root.join("user-rules.json"), document)
    }

    pub fn state(&self) -> AppResult<PersistentAppState> {
        let path = self.root.join("state.json");
        if !path.exists() {
            return Ok(PersistentAppState {
                schema_version: CURRENT_SCHEMA_VERSION,
                clean_shutdown: true,
                ..Default::default()
            });
        }
        read_json(&path)
    }

    pub fn save_state(&self, state: &PersistentAppState) -> AppResult<()> {
        write_json_atomic(&self.root.join("state.json"), state)
    }

    pub fn list_profiles(&self) -> AppResult<Vec<ProfileRecord>> {
        let mut profiles: Vec<ProfileRecord> = Vec::new();
        for entry in fs::read_dir(self.root.join("profiles"))? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let metadata = entry.path().join("metadata.json");
            if metadata.exists() {
                profiles.push(read_json(&metadata)?);
            }
        }
        profiles.sort_by_key(|profile| std::cmp::Reverse(profile.updated_at));
        Ok(profiles)
    }

    /// Presentation applies a separate ordering. Import deduplication and
    /// background observers still use the unchanged legacy list above.
    pub fn list_profiles_in_display_order(&self) -> AppResult<Vec<ProfileRecord>> {
        let mut profiles = self.profile_order_catalog()?;
        let rows = profile_order_rows(&profiles);
        // Keep existing read surfaces available if the optional sidecar is
        // corrupt or inaccessible. Reorder independently rejects that file
        // and never replaces or repairs it implicitly.
        let Ok(store) = ProfileOrderStore::open(&self.root) else {
            return Ok(profiles);
        };
        let Ok(snapshot) = store.snapshot(&rows) else {
            return Ok(profiles);
        };
        if snapshot.manual {
            let positions = snapshot
                .ordered_ids
                .into_iter()
                .enumerate()
                .map(|(index, id)| (id, index))
                .collect::<HashMap<_, _>>();
            profiles.sort_by_key(|profile| positions.get(&profile.id).copied().unwrap_or(usize::MAX));
        }
        Ok(profiles)
    }

    pub fn reorder_profile_display(&self, request: &MoveRequest) -> AppResult<Receipt> {
        let store = ProfileOrderStore::open(&self.root).map_err(profile_order_error)?;
        let mut guard = store.try_lock().map_err(profile_order_error)?;
        let rows = profile_order_rows(&self.profile_order_catalog()?);
        guard.reorder(&rows, request).map_err(profile_order_error)
    }

    fn profile_order_catalog(&self) -> AppResult<Vec<ProfileRecord>> {
        let mut profiles = self.list_profiles()?;
        profiles.sort_by(|left, right| {
            right.updated_at.cmp(&left.updated_at).then_with(|| left.id.cmp(&right.id))
        });
        Ok(profiles)
    }

    pub fn create_profile(
        &self,
        display_name: String,
        source: ProfileSource,
    ) -> AppResult<ProfileRecord> {
        let display_name = display_name.trim();
        if display_name.is_empty() {
            return Err(AppError::InvalidInput("配置名称为空".to_string()));
        }
        let profile = ProfileRecord::new(display_name.chars().take(128).collect(), source);
        let directory = self.profile_dir(profile.id);
        let revisions = directory.join("revisions");
        let order = ProfileOrderStore::open(&self.root).map_err(profile_order_error)?;
        let _membership = lock_profile_membership(&order)?;
        fs::create_dir_all(&revisions)?;
        set_private_directory_permissions(&directory)?;
        set_private_directory_permissions(&revisions)?;
        self.write_profile_metadata(&profile)?;
        Ok(profile)
    }

    pub fn load_profile(&self, profile_id: Uuid) -> AppResult<ProfileRecord> {
        let path = self.profile_dir(profile_id).join("metadata.json");
        if !path.exists() {
            return Err(AppError::NotFound(format!("profile {profile_id}")));
        }
        let mut profile: ProfileRecord = read_json(&path)?;
        profile.openai_policy.runtime_costs = self.openai_costs(profile_id)?;
        profile.openai_policy.runtime_manual_node = self.openai_manual_node(profile_id)?;
        Ok(profile)
    }

    pub fn save_profile(&self, profile: &ProfileRecord) -> AppResult<()> {
        let order = ProfileOrderStore::open(&self.root).map_err(profile_order_error)?;
        let _membership = lock_profile_membership(&order)?;
        self.write_profile_metadata(profile)
    }

    fn write_profile_metadata(&self, profile: &ProfileRecord) -> AppResult<()> {
        write_json_atomic(&self.profile_dir(profile.id).join("metadata.json"), profile)
    }

    // User intent is separate from generated/immutable policy revisions. A
    // subscription refresh must not silently turn a manual choice back to auto.
    pub fn openai_manual_node(&self, profile_id: Uuid) -> AppResult<Option<String>> {
        let path = self.profile_dir(profile_id).join("openai-selection.json");
        if !path.exists() {
            return Ok(None);
        }
        if fs::metadata(&path)?.len() > 4096 {
            return Err(AppError::Io("OpenAI 手动选择记录超过大小限制".into()));
        }
        read_json(&path)
    }

    pub fn openai_costs(&self, profile_id: Uuid) -> AppResult<crate::openai_cost::CostPreferences> {
        let path = self.profile_dir(profile_id).join("openai-costs.json");
        if !path.exists() {
            return Ok(Default::default());
        }
        if fs::metadata(&path)?.len() > 1024 * 1024 {
            return Err(AppError::Io("节点成本清单过大".into()));
        }
        let prefs: crate::openai_cost::CostPreferences = read_json(&path)?;
        prefs.validate()?;
        Ok(prefs)
    }
    pub fn save_openai_costs(
        &self,
        profile_id: Uuid,
        prefs: &crate::openai_cost::CostPreferences,
    ) -> AppResult<()> {
        self.load_profile(profile_id)?;
        prefs.validate()?;
        write_json_atomic(
            &self.profile_dir(profile_id).join("openai-costs.json"),
            prefs,
        )
    }

    pub fn save_openai_manual_node(&self, profile_id: Uuid, node: Option<&str>) -> AppResult<()> {
        self.load_profile(profile_id)?;
        if node.is_some_and(|name| {
            name.is_empty() || name.len() > 2048 || name.chars().any(char::is_control)
        }) {
            return Err(AppError::InvalidInput("节点名称无效".into()));
        }
        write_json_atomic(
            &self.profile_dir(profile_id).join("openai-selection.json"),
            &node,
        )
    }

    pub fn subscription_status(&self, profile_id: Uuid) -> Option<SubscriptionStatus> {
        let path = self
            .profile_dir(profile_id)
            .join("subscription-status.json");
        // Observations are optional cache data. A missing/corrupt cache must not
        // prevent listing, selecting, or recovering the actual subscription.
        if fs::metadata(&path).ok()?.len() > 16 * 1024 {
            return None;
        }
        read_json(&path).ok()
    }

    pub fn record_subscription_check(
        &self,
        profile_id: Uuid,
        usage: Option<&SubscriptionUsage>,
        error: Option<&AppError>,
    ) -> AppResult<()> {
        self.record_subscription_check_since(profile_id, usage, error, Utc::now())
    }

    pub fn record_subscription_check_since(
        &self,
        profile_id: Uuid,
        usage: Option<&SubscriptionUsage>,
        error: Option<&AppError>,
        request_started: chrono::DateTime<Utc>,
    ) -> AppResult<()> {
        self.record_subscription_observation(
            profile_id,
            usage,
            error,
            request_started,
            crate::models::SubscriptionObservationKind::Config,
            None,
        )
    }

    pub fn record_subscription_observation(
        &self,
        profile_id: Uuid,
        usage: Option<&SubscriptionUsage>,
        error: Option<&AppError>,
        request_started: chrono::DateTime<Utc>,
        kind: crate::models::SubscriptionObservationKind,
        task: Option<&crate::subscription_task::Snapshot>,
    ) -> AppResult<()> {
        let _permit = OBSERVATION_WRITE
            .lock()
            .map_err(|_| AppError::Io("订阅检查记录暂时无法保存".into()))?;
        let profile = self.load_profile(profile_id)?;
        if profile
            .subscription_source_updated_at
            .is_some_and(|changed| request_started < changed)
        {
            return Ok(());
        }
        let mut status = self.subscription_status(profile_id).unwrap_or_default();
        let latest_legacy = status.request_started_at.or(status.checked_at);
        // An old error has unknown provenance. A quota success is not evidence
        // that its configuration refresh succeeded; retain it until a config check.
        if status.config.is_none() && status.quota.is_none() {
            status.legacy_last_error = status.legacy_last_error.or(status.last_error.clone());
        }
        if matches!(kind, crate::models::SubscriptionObservationKind::Config) {
            status.legacy_last_error = None;
        }
        let observation = match kind {
            crate::models::SubscriptionObservationKind::Config => &mut status.config,
            crate::models::SubscriptionObservationKind::Quota => &mut status.quota,
        };
        if observation
            .as_ref()
            .and_then(|o| o.request_started_at.or(o.checked_at))
            .is_some_and(|started| started > request_started)
        {
            return Ok(());
        }
        let now = Utc::now();
        let current = observation.get_or_insert_with(Default::default);
        current.checked_at = Some(now);
        current.request_started_at = Some(request_started);
        current.last_error = error.map(crate::subscription::safe_subscription_error);
        if error.is_none() {
            current.last_success_at = Some(now);
        }
        current.path = task.map(|s| s.path.to_string());
        current.attempts = task.map_or(0, |s| s.attempt);
        current.elapsed_ms = task.map_or(0, |s| s.elapsed_ms);
        current.failure_phase =
            error.and_then(|_| task.map(|s| format!("{:?}", s.failure_phase.unwrap_or(s.phase))));
        // Independent history is retained even if the other channel started later.
        // Legacy summary and shared usage still reject late writes.
        if latest_legacy.is_none_or(|started| started <= request_started) {
            status.checked_at = Some(now);
            status.request_started_at = Some(request_started);
            status.last_error = error.map(crate::subscription::safe_subscription_error);
            if error.is_none() {
                if let Some(usage) = usage {
                    status.usage = Some(usage.clone());
                    status.usage_updated_at = Some(now);
                }
            }
        }
        // Separate from immutable revisions, active selection and runtime YAML:
        // refreshing a quota must never restart/hot-reload an existing stream.
        write_json_atomic(
            &self
                .profile_dir(profile_id)
                .join("subscription-status.json"),
            &status,
        )
    }

    pub fn delete_profile(&self, profile_id: Uuid) -> AppResult<()> {
        let _observation = OBSERVATION_WRITE
            .lock()
            .map_err(|_| AppError::Io("订阅记录锁已损坏".into()))?;
        let order = ProfileOrderStore::open(&self.root).map_err(profile_order_error)?;
        let _membership = lock_profile_membership(&order)?;
        let state = self.state()?;
        if state.active_profile_id == Some(profile_id) {
            return Err(AppError::Conflict("正在使用的配置不能删除".to_string()));
        }
        let directory = self.profile_dir(profile_id);
        if !directory.exists() {
            return Err(AppError::NotFound(format!("profile {profile_id}")));
        }
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    /// Caller owns the configuration permit and has stopped an active runtime.
    /// Keep recoverable bytes until state/settings/YAML have committed. An
    /// interrupted transaction is completed on next startup before session restore.
    pub fn delete_profile_transaction(&self, profile_id: Uuid) -> AppResult<()> {
        let _observation = OBSERVATION_WRITE
            .lock()
            .map_err(|_| AppError::Io("订阅记录锁已损坏".into()))?;
        let order = ProfileOrderStore::open(&self.root).map_err(profile_order_error)?;
        let _membership = lock_profile_membership(&order)?;
        self.load_profile(profile_id)?;
        let old_state = self.state()?;
        if old_state.active_profile_id == Some(profile_id) && old_state.desired_running {
            return Err(AppError::Conflict(
                "请先停止当前代理，再删除正在使用的配置。".into(),
            ));
        }
        let old_settings = self.settings()?;
        let old_yaml = self.active_runtime_config()?;
        let journal = self.root.join("profile-deletion.json");
        if journal.exists() {
            return Err(AppError::Conflict(
                "上次删除尚未清理完成，请重启应用后重试。".into(),
            ));
        }
        write_json_atomic(
            &journal,
            &ProfileDeletion {
                profile_id,
                was_active: old_state.active_profile_id == Some(profile_id),
            },
        )?;
        let result = self
            .commit_profile_deletion(profile_id, old_state.active_profile_id == Some(profile_id));
        if let Err(error) = result {
            // No irrecoverable removal occurs before the commit point.
            let rollback = (|| -> AppResult<()> {
                let staged = self.root.join(format!(".deleted-profile-{profile_id}"));
                if staged.exists() {
                    fs::rename(staged, self.profile_dir(profile_id))?;
                }
                self.save_settings(&old_settings)?;
                self.restore_active_runtime_config(old_yaml.as_deref())?;
                self.save_state(&old_state)?;
                fs::remove_file(&journal)?;
                Ok(())
            })();
            return match rollback {
                Ok(()) => Err(error),
                Err(_) => Err(AppError::Io(
                    "删除尚未完成，记录已保留；请重启应用完成恢复后重试。".into(),
                )),
            };
        }
        self.finish_profile_deletion(profile_id)
    }

    fn commit_profile_deletion(&self, profile_id: Uuid, was_active: bool) -> AppResult<()> {
        let mut state = self.state()?;
        if state.active_profile_id == Some(profile_id) {
            state.active_profile_id = None;
            state.active_revision_id = None;
            state.desired_running = false;
            state.updated_at = Some(Utc::now());
            self.save_state(&state)?;
        }
        // Recovery may find state already cleared but active.yaml not yet removed.
        // Never clear a newly selected, unrelated profile after a cleanup failure.
        if was_active && state.active_profile_id.is_none() {
            self.restore_active_runtime_config(None)?;
        }
        let mut settings = self.settings()?;
        if settings
            .manual_outbound
            .as_ref()
            .is_some_and(|selection| selection.profile_id == profile_id)
        {
            settings.manual_outbound = None;
            self.save_settings(&settings)?;
        }
        let directory = self.profile_dir(profile_id);
        let staged = self.root.join(format!(".deleted-profile-{profile_id}"));
        if directory.exists() {
            fs::rename(directory, staged)?;
        }
        Ok(())
    }

    fn finish_profile_deletion(&self, profile_id: Uuid) -> AppResult<()> {
        let staged = self.root.join(format!(".deleted-profile-{profile_id}"));
        if staged.exists() {
            fs::remove_dir_all(staged)?;
        }
        let journal = self.root.join("profile-deletion.json");
        if journal.exists() {
            fs::remove_file(journal)?;
        }
        Ok(())
    }

    /// Invoke only once during startup, before background tasks and auto-resume.
    pub fn recover_profile_deletion(&self) -> AppResult<()> {
        let _observation = OBSERVATION_WRITE
            .lock()
            .map_err(|_| AppError::Io("订阅记录锁已损坏".into()))?;
        let journal = self.root.join("profile-deletion.json");
        if !journal.exists() {
            return Ok(());
        }
        let order = ProfileOrderStore::open(&self.root).map_err(profile_order_error)?;
        let _membership = lock_profile_membership(&order)?;
        let deletion: ProfileDeletion = read_json(&journal)?;
        self.commit_profile_deletion(deletion.profile_id, deletion.was_active)?;
        self.finish_profile_deletion(deletion.profile_id)
    }

    pub fn save_revision(
        &self,
        profile_id: Uuid,
        source: &str,
        effective: &str,
        subscription: Option<SubscriptionMetadata>,
        validation: ValidationReport,
        openai_policy: OpenAiPolicy,
    ) -> AppResult<ConfigRevision> {
        let _profile = self.load_profile(profile_id)?;
        let revision = ConfigRevision {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: Uuid::new_v4(),
            profile_id,
            source_sha256: digest(source.as_bytes()),
            effective_sha256: digest(effective.as_bytes()),
            fetched_at: Utc::now(),
            subscription,
            validation,
            openai_policy,
        };
        let directory = self.revision_dir(profile_id, revision.id);
        fs::create_dir_all(&directory)?;
        set_private_directory_permissions(&directory)?;
        write_private_atomic(&directory.join("source.yaml"), source.as_bytes())?;
        write_private_atomic(&directory.join("effective.yaml"), effective.as_bytes())?;
        write_json_atomic(&directory.join("validation.json"), &revision)?;
        Ok(revision)
    }

    pub fn list_revisions(&self, profile_id: Uuid) -> AppResult<Vec<ConfigRevision>> {
        let revisions_dir = self.profile_dir(profile_id).join("revisions");
        if !revisions_dir.exists() {
            return Ok(Vec::new());
        }
        let mut revisions: Vec<ConfigRevision> = Vec::new();
        for entry in fs::read_dir(revisions_dir)? {
            let path = entry?.path().join("validation.json");
            if path.exists() {
                revisions.push(read_json(&path)?);
            }
        }
        revisions.sort_by_key(|revision| std::cmp::Reverse(revision.fetched_at));
        Ok(revisions)
    }

    pub fn load_revision_source(&self, profile_id: Uuid, revision_id: Uuid) -> AppResult<String> {
        self.read_revision_file(profile_id, revision_id, "source.yaml")
    }

    pub fn load_revision(&self, profile_id: Uuid, revision_id: Uuid) -> AppResult<ConfigRevision> {
        let path = self
            .revision_dir(profile_id, revision_id)
            .join("validation.json");
        if !path.exists() {
            return Err(AppError::NotFound(format!(
                "revision {revision_id} for profile {profile_id}"
            )));
        }
        let mut revision: ConfigRevision = read_json(&path)?;
        revision.openai_policy.runtime_costs = self.openai_costs(profile_id)?;
        revision.openai_policy.runtime_manual_node = self.openai_manual_node(profile_id)?;
        Ok(revision)
    }

    pub fn load_revision_effective(
        &self,
        profile_id: Uuid,
        revision_id: Uuid,
    ) -> AppResult<String> {
        self.read_revision_file(profile_id, revision_id, "effective.yaml")
    }

    #[cfg(test)]
    pub fn activate_revision(
        &self,
        profile_id: Uuid,
        revision_id: Uuid,
    ) -> AppResult<ProfileRecord> {
        self.select_revision(profile_id, revision_id, true, None)
    }

    pub fn activate_revision_with_config(
        &self,
        profile_id: Uuid,
        revision_id: Uuid,
        effective: &str,
    ) -> AppResult<ProfileRecord> {
        self.select_revision(profile_id, revision_id, true, Some(effective))
    }

    pub fn update_profile_revision(
        &self,
        profile_id: Uuid,
        revision_id: Uuid,
    ) -> AppResult<ProfileRecord> {
        self.select_revision(profile_id, revision_id, false, None)
    }

    fn select_revision(
        &self,
        profile_id: Uuid,
        revision_id: Uuid,
        activate_app: bool,
        effective_override: Option<&str>,
    ) -> AppResult<ProfileRecord> {
        let effective = match effective_override {
            Some(value) => value.to_string(),
            None => self.load_revision_effective(profile_id, revision_id)?,
        };
        let revision = self.load_revision(profile_id, revision_id)?;
        let mut profile = self.load_profile(profile_id)?;
        if profile.active_revision_id != Some(revision_id) {
            profile.last_known_good_revision_id = profile.active_revision_id;
            profile.active_revision_id = Some(revision_id);
            profile.updated_at = Utc::now();
        }
        profile.schema_version = CURRENT_SCHEMA_VERSION;
        profile.openai_policy = revision.openai_policy;
        self.save_profile(&profile)?;
        if !activate_app {
            return Ok(profile);
        }
        write_private_atomic(
            &self.root.join("runtime").join("active.yaml"),
            effective.as_bytes(),
        )?;

        let mut state = self.state()?;
        state.schema_version = CURRENT_SCHEMA_VERSION;
        state.active_profile_id = Some(profile_id);
        state.active_revision_id = Some(revision_id);
        state.updated_at = Some(Utc::now());
        self.save_state(&state)?;
        Ok(profile)
    }

    pub fn active_runtime_config(&self) -> AppResult<Option<String>> {
        let path = self.root.join("runtime").join("active.yaml");
        if path.exists() {
            Ok(Some(fs::read_to_string(path)?))
        } else {
            Ok(None)
        }
    }

    pub fn restore_active_runtime_config(&self, config: Option<&str>) -> AppResult<()> {
        let path = self.root.join("runtime").join("active.yaml");
        match config {
            Some(config) => write_private_atomic(&path, config.as_bytes()),
            None if path.exists() => fs::remove_file(path).map_err(AppError::from),
            None => Ok(()),
        }
    }

    #[cfg(test)]
    pub fn rollback_profile(&self, profile_id: Uuid) -> AppResult<ProfileRecord> {
        let profile = self.load_profile(profile_id)?;
        let revision_id = profile
            .last_known_good_revision_id
            .ok_or_else(|| AppError::Conflict("没有可回滚的稳定版本".to_string()))?;
        self.activate_revision(profile_id, revision_id)
    }

    #[cfg(test)]
    pub fn active_effective_config(&self) -> AppResult<String> {
        let path = self.root.join("runtime").join("active.yaml");
        if !path.exists() {
            return Err(AppError::NotFound("active configuration".to_string()));
        }
        fs::read_to_string(path).map_err(AppError::from)
    }

    pub fn mark_clean_shutdown(&self, clean: bool) -> AppResult<()> {
        let mut state = self.state()?;
        state.clean_shutdown = clean;
        state.updated_at = Some(Utc::now());
        self.save_state(&state)
    }

    pub fn set_desired_running(&self, desired: bool) -> AppResult<()> {
        let mut state = self.state()?;
        state.desired_running = desired;
        state.updated_at = Some(Utc::now());
        self.save_state(&state)
    }

    fn ensure_layout(&self) -> AppResult<()> {
        for directory in ["profiles", "runtime", "logs", "diagnostics"] {
            let path = self.root.join(directory);
            fs::create_dir_all(&path)?;
            set_private_directory_permissions(&path)?;
        }
        let permission_marker = self.root.join(".permissions-v1");
        if !permission_marker.exists() {
            secure_existing_tree(&self.root)?;
            write_private_atomic(&permission_marker, b"ok\n")?;
        }
        Ok(())
    }

    fn profile_dir(&self, profile_id: Uuid) -> PathBuf {
        self.root.join("profiles").join(profile_id.to_string())
    }

    fn revision_dir(&self, profile_id: Uuid, revision_id: Uuid) -> PathBuf {
        self.profile_dir(profile_id)
            .join("revisions")
            .join(revision_id.to_string())
    }

    fn read_revision_file(
        &self,
        profile_id: Uuid,
        revision_id: Uuid,
        filename: &str,
    ) -> AppResult<String> {
        let path = self.revision_dir(profile_id, revision_id).join(filename);
        if !path.exists() {
            return Err(AppError::NotFound(format!(
                "revision {revision_id} for profile {profile_id}"
            )));
        }
        fs::read_to_string(path).map_err(AppError::from)
    }
}

fn profile_order_rows(profiles: &[ProfileRecord]) -> Vec<CatalogRow> {
    profiles
        .iter()
        .map(|profile| CatalogRow {
            id: profile.id,
            group: if matches!(profile.source, ProfileSource::RemoteSubscription { .. }) {
                Group::Remote
            } else {
                Group::Local
            },
            created: (profile.created_at.timestamp(), profile.created_at.timestamp_subsec_nanos()),
        })
        .collect()
}

fn lock_profile_membership(store: &ProfileOrderStore) -> AppResult<OrderGuard<'_>> {
    // Older app operations should not fail on normal short sorting writes.
    // Wait only on the filesystem worker, never across network or native calls.
    let deadline = Instant::now() + Duration::from_millis(250);
    loop {
        match store.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(OrderError::Busy) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(profile_order_error(error)),
        }
    }
}

fn profile_order_error(error: OrderError) -> AppError {
    match error {
        OrderError::Busy | OrderError::Stale => {
            AppError::Conflict("配置顺序已变化或正在保存，请刷新列表后重试".into())
        }
        OrderError::InvalidRequest => AppError::InvalidInput("不能移动到不同类型的配置或无效位置".into()),
        OrderError::InvalidDocument => AppError::Io("已有配置顺序记录无效，未覆盖原记录".into()),
        OrderError::InvalidCatalog | OrderError::Io(_) => AppError::Io("无法读取或保存配置顺序".into()),
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn read_json<T: DeserializeOwned>(path: &Path) -> AppResult<T> {
    let content = fs::read(path)?;
    serde_json::from_slice(&content).map_err(|error| AppError::Io(error.to_string()))
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> AppResult<()> {
    let content =
        serde_json::to_vec_pretty(value).map_err(|error| AppError::Io(error.to_string()))?;
    write_private_atomic(path, &content)
}

pub(crate) fn write_private_atomic(path: &Path, bytes: &[u8]) -> AppResult<()> {
    let parent = path
        .parent()
        .ok_or_else(|| AppError::Io("文件没有父目录".to_string()))?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        Uuid::new_v4()
    ));
    let backup = parent.join(format!(
        ".{}.backup",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    {
        let mut file = fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    set_private_file_permissions(&temp)?;
    if path.exists() {
        if backup.exists() {
            fs::remove_file(&backup)?;
        }
        fs::rename(path, &backup)?;
    }
    if let Err(error) = fs::rename(&temp, path) {
        if backup.exists() {
            let _ = fs::rename(&backup, path);
        }
        return Err(AppError::Io(error.to_string()));
    }
    if backup.exists() {
        fs::remove_file(backup)?;
    }
    Ok(())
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

fn set_private_directory_permissions(path: &Path) -> AppResult<()> {
    #[cfg(not(unix))]
    let _ = path;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn secure_existing_tree(path: &Path) -> AppResult<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    if metadata.is_dir() {
        set_private_directory_permissions(path)?;
        for entry in fs::read_dir(path)? {
            secure_existing_tree(&entry?.path())?;
        }
    } else if metadata.is_file() {
        set_private_file_permissions(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    fn profile_order_fixture(storage: &AppStorage, name: &str, updated: i64, remote: bool) -> Uuid {
        let source = if remote {
            ProfileSource::RemoteSubscription {
                url: format!("https://{name}.example.invalid/profile"),
                user_agent: "synthetic-only".into(),
            }
        } else {
            ProfileSource::Inline { label: name.into() }
        };
        let mut profile = storage.create_profile(name.into(), source).unwrap();
        profile.updated_at = chrono::DateTime::from_timestamp(updated, 0).unwrap();
        storage.save_profile(&profile).unwrap();
        profile.id
    }

    #[test]
    fn profile_order_persists_display_only_and_preserves_non_display_order() {
        let dir = tempfile::tempdir().unwrap();
        let storage = AppStorage::from_root(dir.path().into()).unwrap();
        let a = profile_order_fixture(&storage, "a", 30, true);
        let x = profile_order_fixture(&storage, "x", 20, false);
        let b = profile_order_fixture(&storage, "b", 10, true);
        let protected = [
            ("state.json", b"fixture-state".as_slice()),
            ("settings.json", b"fixture-settings".as_slice()),
            ("runtime/active.yaml", b"fixture-runtime".as_slice()),
        ];
        for (path, bytes) in protected {
            fs::write(dir.path().join(path), bytes).unwrap();
        }
        let fixed = storage.profile_dir(a).join("openai-selection.json");
        fs::write(&fixed, b"fixture-fixed-node").unwrap();
        let metadata = storage.profile_dir(a).join("metadata.json");
        let metadata_before = fs::read(&metadata).unwrap();
        let request = serylane_profile_order::MoveRequest {
            move_id: b,
            anchor_id: a,
            placement: serylane_profile_order::Placement::Before,
            group: serylane_profile_order::Group::Remote,
            expected_visible_ids: vec![a, b],
        };
        let result = storage.reorder_profile_display(&request).unwrap();
        assert!(result.changed);
        assert_eq!(result.ordered_ids, [b, x, a]);
        let reopened = AppStorage::from_root(dir.path().into()).unwrap();
        let ids = |records: Vec<ProfileRecord>| records.into_iter().map(|record| record.id).collect::<Vec<_>>();
        assert_eq!(ids(reopened.list_profiles_in_display_order().unwrap()), [b, x, a]);
        assert_eq!(ids(reopened.list_profiles().unwrap()), [a, x, b]);
        for (path, bytes) in protected {
            assert_eq!(fs::read(dir.path().join(path)).unwrap(), bytes);
        }
        assert_eq!(fs::read(metadata).unwrap(), metadata_before);
        assert_eq!(fs::read(fixed).unwrap(), b"fixture-fixed-node");
    }

    #[test]
    fn profile_order_rejects_stale_membership_and_does_not_replace_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let storage = AppStorage::from_root(dir.path().into()).unwrap();
        let a = profile_order_fixture(&storage, "a", 30, true);
        let b = profile_order_fixture(&storage, "b", 10, true);
        let request = serylane_profile_order::MoveRequest {
            move_id: b,
            anchor_id: a,
            placement: serylane_profile_order::Placement::Before,
            group: serylane_profile_order::Group::Remote,
            expected_visible_ids: vec![a, b],
        };
        storage.delete_profile(a).unwrap();
        assert!(matches!(storage.reorder_profile_display(&request), Err(AppError::Conflict(_))));
        let sidecar = dir.path().join(serylane_profile_order::ORDER_FILE);
        assert!(!sidecar.exists());
        fs::write(&sidecar, b"invalid fixture data").unwrap();
        assert_eq!(storage.list_profiles_in_display_order().unwrap()[0].id, b);
        assert!(matches!(storage.reorder_profile_display(&request), Err(AppError::Io(_))));
        assert_eq!(fs::read(sidecar).unwrap(), b"invalid fixture data");
    }
    #[test]
    fn a_new_profile_prompts_until_the_system_preference_is_confirmed() {
        let directory = tempfile::tempdir().unwrap();
        let storage = AppStorage::from_root(directory.path().to_path_buf()).unwrap();
        for _ in 0..2 {
            let settings = storage.settings().unwrap();
            assert_eq!(settings.locale, "system");
            assert!(settings.language_selection_pending);
        }
        let saved = storage.save_locale_preference("system".to_owned()).unwrap();
        assert!(!saved.language_selection_pending);
        assert!(!storage.settings().unwrap().language_selection_pending);
    }

    #[test]
    fn an_installer_choice_is_used_only_when_creating_user_settings() {
        for preference in ["ja", "system"] {
            let directory = tempfile::tempdir().unwrap();
            let storage = AppStorage::from_root(directory.path().to_path_buf()).unwrap();
            let handoff = directory.path().join(super::INSTALL_LANGUAGE_FILE);
            fs::write(&handoff, preference).unwrap();
            let settings = storage.settings().unwrap();
            assert_eq!(settings.locale, preference);
            assert!(!settings.language_selection_pending);
            assert!(!handoff.exists());

            fs::write(&handoff, "ar").unwrap();
            assert_eq!(storage.settings().unwrap().locale, preference);
        }
    }

    #[test]
    fn an_invalid_install_language_leaves_first_run_pending() {
        let directory = tempfile::tempdir().unwrap();
        let storage = AppStorage::from_root(directory.path().to_path_buf()).unwrap();
        let handoff = directory.path().join(super::INSTALL_LANGUAGE_FILE);
        fs::write(&handoff, "invalid").unwrap();
        let settings = storage.settings().unwrap();
        assert_eq!(settings.locale, "system");
        assert!(settings.language_selection_pending);
        assert!(!handoff.exists());
    }

    #[test]
    fn existing_settings_without_the_new_field_do_not_show_the_prompt() {
        let directory = tempfile::tempdir().unwrap();
        let storage = AppStorage::from_root(directory.path().to_path_buf()).unwrap();
        let mut legacy = serde_json::to_value(crate::models::AppSettings::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("languageSelectionPending");
        legacy.as_object_mut().unwrap().remove("locale");
        fs::write(
            directory.path().join("settings.json"),
            serde_json::to_vec(&legacy).unwrap(),
        )
        .unwrap();
        let settings = storage.settings().unwrap();
        assert_eq!(settings.locale, "zh-CN");
        assert!(!settings.language_selection_pending);
    }

    #[test]
    fn changing_language_persists_only_locale_in_the_settings_document() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        let storage = super::AppStorage::from_root(root.clone()).unwrap();
        let mut settings = storage.settings().unwrap();
        settings.locale = "zh-CN".to_owned();
        settings.language_selection_pending = false;
        settings.mixed_port = 18188;
        settings.theme = "dark".to_owned();
        settings.controller_secret = "fixture-secret".to_owned();
        storage.save_settings(&settings).unwrap();
        let mut expected = serde_json::to_value(&settings).unwrap();
        expected["locale"] = "ar".into();
        let saved = storage.save_locale_preference("ar".to_owned()).unwrap();
        assert_eq!(serde_json::to_value(saved).unwrap(), expected);
        let reopened = super::AppStorage::from_root(root)
            .unwrap()
            .settings()
            .unwrap();
        assert_eq!(serde_json::to_value(reopened).unwrap(), expected);
    }

    use super::AppStorage;
    use crate::error::AppError;
    use crate::models::{OpenAiPolicy, ProfileRecord, ProfileSource, SubscriptionUsage, ValidationReport};
    use std::fs;
    use uuid::Uuid;

    fn temp_root() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("routedeck-storage-{}", Uuid::new_v4()))
    }

    #[test]
    fn old_ambiguous_failure_is_not_cleared_by_first_new_quota_success() {
        use crate::models::SubscriptionObservationKind::{Config, Quota};
        let dir = tempfile::tempdir().unwrap();
        let storage = AppStorage::from_root(dir.path().to_path_buf()).unwrap();
        let p = storage
            .create_profile(
                "old".into(),
                ProfileSource::RemoteSubscription {
                    url: "https://example.invalid/sub".into(),
                    user_agent: "clash.meta".into(),
                },
            )
            .unwrap();
        std::fs::write(
            storage.profile_dir(p.id).join("subscription-status.json"),
            r#"{"lastError":"旧版请求超时"}"#,
        )
        .unwrap();
        let t = chrono::Utc::now();
        storage
            .record_subscription_observation(p.id, None, None, t, Quota, None)
            .unwrap();
        let s = storage.subscription_status(p.id).unwrap();
        assert!(s.config.is_none());
        assert_eq!(s.legacy_last_error.as_deref(), Some("旧版请求超时"));
        storage
            .record_subscription_observation(
                p.id,
                None,
                None,
                t + chrono::Duration::seconds(1),
                Config,
                None,
            )
            .unwrap();
        assert!(storage
            .subscription_status(p.id)
            .unwrap()
            .legacy_last_error
            .is_none());
    }
    #[test]
    fn independent_config_quota_observations_survive_restart_and_cross_channel_late_results() {
        use crate::models::SubscriptionObservationKind::{Config, Quota};
        let dir = tempfile::tempdir().unwrap();
        let storage = AppStorage::from_root(dir.path().to_path_buf()).unwrap();
        let profile = storage
            .create_profile(
                "fixture".into(),
                ProfileSource::RemoteSubscription {
                    url: "https://example.invalid/sub".into(),
                    user_agent: "clash.meta".into(),
                },
            )
            .unwrap();
        let t = chrono::Utc::now();
        let timeout = AppError::Subscription("订阅请求超时".into());
        storage
            .record_subscription_observation(profile.id, None, Some(&timeout), t, Config, None)
            .unwrap();
        storage
            .record_subscription_observation(
                profile.id,
                None,
                None,
                t + chrono::Duration::seconds(1),
                Quota,
                None,
            )
            .unwrap();
        let s = storage.subscription_status(profile.id).unwrap();
        assert!(s.config.unwrap().last_error.is_some());
        assert!(s.quota.unwrap().last_error.is_none());
        // A late config response can update config history, but not newer quota/legacy usage.
        storage
            .record_subscription_observation(
                profile.id,
                None,
                None,
                t + chrono::Duration::milliseconds(500),
                Config,
                None,
            )
            .unwrap();
        storage
            .record_subscription_observation(profile.id, None, Some(&timeout), t, Config, None)
            .unwrap();
        let reopened = AppStorage::from_root(dir.path().to_path_buf()).unwrap();
        let s = reopened.subscription_status(profile.id).unwrap();
        assert!(s.config.unwrap().last_error.is_none());
        assert!(s.quota.unwrap().last_error.is_none());
        assert_eq!(s.request_started_at, Some(t + chrono::Duration::seconds(1)));
        let legacy: crate::models::SubscriptionStatus =
            serde_json::from_str(r#"{"lastError":"old timeout","checkedAt":null}"#).unwrap();
        assert!(legacy.config.is_none() && legacy.quota.is_none());
        assert_eq!(legacy.last_error.as_deref(), Some("old timeout"));
    }
    #[test]
    fn cleanup_preserves_running_intent_but_explicit_stop_clears_it() {
        let directory = tempfile::tempdir().expect("isolated storage");
        let storage = AppStorage::from_root(directory.path().join("session")).unwrap();
        let profile_id = Uuid::new_v4();
        let revision_id = Uuid::new_v4();
        let mut state = storage.state().unwrap();
        assert!(!state.desired_running);
        state.active_profile_id = Some(profile_id);
        state.active_revision_id = Some(revision_id);
        storage.save_state(&state).unwrap();
        storage.set_desired_running(true).unwrap();
        storage.mark_clean_shutdown(true).unwrap();
        let reopened = AppStorage::from_root(directory.path().join("session")).unwrap();
        assert!(reopened.state().unwrap().desired_running);
        reopened.mark_clean_shutdown(false).unwrap();
        assert!(reopened.state().unwrap().desired_running);
        reopened.set_desired_running(false).unwrap();
        reopened.mark_clean_shutdown(true).unwrap();
        let stopped = reopened.state().unwrap();
        assert!(!stopped.desired_running);
        assert_eq!(stopped.active_profile_id, Some(profile_id));
        assert_eq!(stopped.active_revision_id, Some(revision_id));
        assert!(!reopened.settings().unwrap().launch_at_login);
    }

    #[test]
    fn subscription_observations_preserve_quota_on_missing_headers_and_failure() {
        let root = temp_root();
        let storage = AppStorage::from_root(root.clone()).expect("storage");
        let profile = storage
            .create_profile(
                "quota fixture".into(),
                ProfileSource::RemoteSubscription {
                    url: "https://subscription.example.invalid/config?token=secret".into(),
                    user_agent: "clash.meta".into(),
                },
            )
            .expect("profile");
        let revision = storage
            .save_revision(
                profile.id,
                "proxies: []",
                "proxies: []",
                None,
                ValidationReport::default(),
                OpenAiPolicy::default(),
            )
            .expect("revision");
        storage
            .activate_revision(profile.id, revision.id)
            .expect("activate fixture only");
        let revision_path = storage
            .revision_dir(profile.id, revision.id)
            .join("validation.json");
        let profile_path = storage.profile_dir(profile.id).join("metadata.json");
        let original_revision = fs::read(&revision_path).expect("revision bytes");
        let original_profile = fs::read(&profile_path).expect("profile bytes");
        let original_runtime = storage.active_runtime_config().expect("runtime");
        assert!(storage.subscription_status(profile.id).is_none());
        let usage = SubscriptionUsage {
            upload_bytes: Some(0),
            download_bytes: Some(200),
            total_bytes: Some(1000),
            expires_at: None,
        };
        storage
            .record_subscription_check(profile.id, Some(&usage), None)
            .expect("initial usage");
        let initial = storage.subscription_status(profile.id).expect("status");
        assert_eq!(initial.usage, Some(usage.clone()));
        assert!(initial.last_error.is_none());
        storage
            .record_subscription_check(profile.id, None, None)
            .expect("200/304 without header");
        let unchanged = storage
            .subscription_status(profile.id)
            .expect("unchanged status");
        assert_eq!(unchanged.usage, initial.usage);
        assert_eq!(unchanged.usage_updated_at, initial.usage_updated_at);
        assert!(unchanged.checked_at >= initial.checked_at);
        let failure =
            AppError::Subscription("HTTP 403 https://private.example/sub?token=hidden".into());
        storage
            .record_subscription_check(profile.id, None, Some(&failure))
            .expect("failure status");
        // Late quota responses must not overwrite a newer manual observation.
        storage
            .record_subscription_check_since(
                profile.id,
                Some(&SubscriptionUsage {
                    total_bytes: Some(999),
                    ..Default::default()
                }),
                None,
                chrono::Utc::now() - chrono::Duration::minutes(1),
            )
            .unwrap();
        let failed = storage.subscription_status(profile.id).expect("failure");
        assert!(failed
            .last_error
            .as_ref()
            .expect("error")
            .contains("HTTP 403"));
        assert_eq!(failed.usage, initial.usage);
        assert_eq!(failed.usage_updated_at, initial.usage_updated_at);
        let serialized = fs::read_to_string(
            storage
                .profile_dir(profile.id)
                .join("subscription-status.json"),
        )
        .expect("cache");
        assert!(!serialized.contains("private.example"));
        assert!(!serialized.contains("token="));
        storage
            .record_subscription_check(profile.id, None, None)
            .expect("successful check clears failure");
        assert!(storage
            .subscription_status(profile.id)
            .expect("recovered")
            .last_error
            .is_none());
        assert_eq!(
            fs::read(revision_path).expect("unchanged revision"),
            original_revision
        );
        assert_eq!(
            fs::read(profile_path).expect("unchanged profile"),
            original_profile
        );
        assert_eq!(
            storage.list_revisions(profile.id).expect("versions").len(),
            1
        );
        assert_eq!(
            storage.active_runtime_config().expect("unchanged runtime"),
            original_runtime
        );
        fs::remove_dir_all(root).expect("cleanup fixture");
    }

    #[test]
    fn damaged_optional_observation_does_not_hide_subscriptions() {
        let root = temp_root();
        let storage = AppStorage::from_root(root.clone()).expect("storage");
        let profile = storage
            .create_profile(
                "fixture".into(),
                ProfileSource::Inline {
                    label: "fixture".into(),
                },
            )
            .expect("profile");
        let path = storage
            .profile_dir(profile.id)
            .join("subscription-status.json");
        fs::write(&path, b"not JSON").expect("corrupt optional cache");
        assert!(storage.subscription_status(profile.id).is_none());
        assert_eq!(
            storage.list_profiles().expect("profiles available").len(),
            1
        );
        fs::write(&path, b"{}").expect("old optional data");
        let old = storage
            .subscription_status(profile.id)
            .expect("default fields");
        assert!(old.checked_at.is_none() && old.usage.is_none() && old.last_error.is_none());
        fs::write(&path, vec![b' '; 16 * 1024 + 1]).expect("oversized cache");
        assert!(storage.subscription_status(profile.id).is_none());
        fs::remove_dir_all(root).expect("cleanup fixture");
    }

    #[test]
    fn stores_versions_and_rolls_back() {
        let root = temp_root();
        let storage = AppStorage::from_root(root.clone()).expect("storage");
        let profile = storage
            .create_profile(
                "测试配置".to_string(),
                ProfileSource::Inline {
                    label: "fixture".to_string(),
                },
            )
            .expect("create");
        let first = storage
            .save_revision(
                profile.id,
                "source: one",
                "effective: one",
                None,
                ValidationReport {
                    valid: true,
                    ..Default::default()
                },
                Default::default(),
            )
            .expect("first revision");
        storage
            .activate_revision(profile.id, first.id)
            .expect("activate first");
        let second = storage
            .save_revision(
                profile.id,
                "source: two",
                "effective: two",
                None,
                ValidationReport {
                    valid: true,
                    ..Default::default()
                },
                OpenAiPolicy {
                    enabled: true,
                    ..Default::default()
                },
            )
            .expect("second revision");
        storage
            .activate_revision(profile.id, second.id)
            .expect("activate second");
        storage.rollback_profile(profile.id).expect("rollback");
        assert_eq!(
            storage.active_effective_config().expect("active"),
            "effective: one"
        );
        assert!(
            !storage
                .load_profile(profile.id)
                .expect("profile")
                .openai_policy
                .enabled
        );

        let backup = storage
            .create_profile(
                "备用订阅".to_string(),
                ProfileSource::Inline {
                    label: "backup".to_string(),
                },
            )
            .expect("create backup");
        let backup_revision = storage
            .save_revision(
                backup.id,
                "source: backup",
                "effective: backup",
                None,
                ValidationReport {
                    valid: true,
                    ..Default::default()
                },
                OpenAiPolicy {
                    enabled: true,
                    auto_maintain: true,
                    ..Default::default()
                },
            )
            .expect("backup revision");
        storage
            .update_profile_revision(backup.id, backup_revision.id)
            .expect("update backup revision");
        assert_eq!(
            storage.state().expect("state").active_profile_id,
            Some(profile.id)
        );
        assert_eq!(
            storage.active_effective_config().expect("active"),
            "effective: one"
        );
        assert_eq!(
            storage
                .load_profile(backup.id)
                .expect("backup profile")
                .active_revision_id,
            Some(backup_revision.id)
        );
        assert!(
            storage
                .load_profile(backup.id)
                .expect("backup profile")
                .openai_policy
                .enabled
        );
        let _ = fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod deletion_tests {
    use super::*;
    fn profile(storage: &AppStorage, label: &str) -> (Uuid, Uuid) {
        let p = storage
            .create_profile(
                label.into(),
                ProfileSource::Inline {
                    label: label.into(),
                },
            )
            .unwrap();
        let r = storage
            .save_revision(
                p.id,
                "rules: ['MATCH,DIRECT']",
                "rules: ['MATCH,DIRECT']",
                None,
                ValidationReport {
                    valid: true,
                    ..Default::default()
                },
                OpenAiPolicy::default(),
            )
            .unwrap();
        storage.update_profile_revision(p.id, r.id).unwrap();
        (p.id, r.id)
    }
    #[test]
    fn deleting_active_last_profile_clears_selection_yaml_and_resume_but_not_routing_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let s = AppStorage::from_root(dir.path().into()).unwrap();
        let (id, rev) = profile(&s, "last");
        s.activate_revision(id, rev).unwrap();
        fs::create_dir_all(s.routing_dir()).unwrap();
        fs::write(s.routing_dir().join("sentinel"), "independent").unwrap();
        s.delete_profile_transaction(id).unwrap();
        let state = s.state().unwrap();
        assert!(state.active_profile_id.is_none());
        assert!(state.active_revision_id.is_none());
        assert!(!state.desired_running);
        assert!(s.list_profiles().unwrap().is_empty());
        assert!(s.active_runtime_config().unwrap().is_none());
        assert_eq!(
            fs::read_to_string(s.routing_dir().join("sentinel")).unwrap(),
            "independent"
        );
        assert!(s.record_subscription_check(id, None, None).is_err());
        assert!(!s.profile_dir(id).exists());
        // Re-adding is normal, but never revives an old UUID or starts networking.
        let (new, _) = profile(&s, "again");
        assert_ne!(new, id);
        assert!(s.state().unwrap().active_profile_id.is_none());
    }
    #[test]
    fn inactive_deletion_preserves_other_active_local_yaml_and_running_intent() {
        let dir = tempfile::tempdir().unwrap();
        let s = AppStorage::from_root(dir.path().into()).unwrap();
        let (local, rev) = profile(&s, "local");
        let (remote, _) = profile(&s, "remote");
        s.activate_revision(local, rev).unwrap();
        s.set_desired_running(true).unwrap();
        let yaml = s.active_runtime_config().unwrap();
        s.delete_profile_transaction(remote).unwrap();
        assert_eq!(s.state().unwrap().active_profile_id, Some(local));
        assert!(s.state().unwrap().desired_running);
        assert_eq!(s.active_runtime_config().unwrap(), yaml);
        assert!(s.delete_profile_transaction(local).is_err());
    }
    #[test]
    fn interrupted_delete_recovery_is_idempotent_and_precedes_resume() {
        for stage in 0..3 {
            let dir = tempfile::tempdir().unwrap();
            let s = AppStorage::from_root(dir.path().into()).unwrap();
            let (id, rev) = profile(&s, "interrupted");
            s.activate_revision(id, rev).unwrap();
            write_json_atomic(
                &s.root.join("profile-deletion.json"),
                &ProfileDeletion {
                    profile_id: id,
                    was_active: true,
                },
            )
            .unwrap();
            if stage == 1 {
                fs::rename(
                    s.profile_dir(id),
                    s.root.join(format!(".deleted-profile-{id}")),
                )
                .unwrap();
            }
            if stage == 2 {
                let mut state = s.state().unwrap();
                state.active_profile_id = None;
                state.active_revision_id = None;
                s.save_state(&state).unwrap();
                assert!(s.active_runtime_config().unwrap().is_some());
            }
            let reopened = AppStorage::from_root(dir.path().into()).unwrap();
            reopened.recover_profile_deletion().unwrap();
            reopened.recover_profile_deletion().unwrap();
            assert!(reopened.list_profiles().unwrap().is_empty());
            assert!(reopened.state().unwrap().active_profile_id.is_none());
            assert!(reopened.active_runtime_config().unwrap().is_none());
            assert!(!reopened.state().unwrap().desired_running);
        }
    }
    #[test]
    fn failed_state_commit_keeps_profile_bytes_and_recoverable_journal() {
        let dir = tempfile::tempdir().unwrap();
        let s = AppStorage::from_root(dir.path().into()).unwrap();
        let (id, rev) = profile(&s, "failed");
        s.activate_revision(id, rev).unwrap();
        fs::create_dir(s.root.join(".state.json.backup")).unwrap();
        assert!(s.delete_profile_transaction(id).is_err());
        assert!(s.load_profile(id).is_ok());
        assert!(s.root.join("profile-deletion.json").exists());
        fs::remove_dir(s.root.join(".state.json.backup")).unwrap();
        s.recover_profile_deletion().unwrap();
        assert!(s.list_profiles().unwrap().is_empty());
    }
}
