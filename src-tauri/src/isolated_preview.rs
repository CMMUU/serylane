//! Dedicated preview store. No Tauri boot, service control, updater or startup hooks.
pub use crate::gpui_host::live_protocol::{Action, Frame, Row, State, LIMIT};
use crate::{
    config::inspect_profile,
    error::{AppError, AppResult},
    gpui_host::movement,
    models::ProfileSource,
    storage::AppStorage,
    subscription::{validate_subscription_url, SubscriptionFetcher},
};
use uuid::Uuid;

pub struct Library {
    db: AppStorage,
    runtime: tokio::runtime::Runtime,
    _lock: std::fs::File,
}

impl Library {
    pub fn open(base: &std::path::Path) -> Option<Self> {
        let root = base.join("com.cmmuu.serylane.gpui.preview");
        if root.is_symlink() {
            return None;
        }
        let db = AppStorage::from_root(root.clone()).ok()?;
        let path = root.join(".preview-session");
        if path.is_symlink() {
            return None;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            // Windows cannot lock an append-only handle. Never truncate a
            // session file while another instance may own the lock.
            .read(true)
            .write(true)
            .truncate(false)
            .open(path)
            .ok()?;
        file.try_lock()
            .map_err(|e| {
                #[cfg(test)]
                eprintln!("isolated preview session lock: {e}");
                #[cfg(not(test))]
                let _ = e;
            })
            .ok()?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        Some(Self {
            db,
            runtime,
            _lock: file,
        })
    }

    fn state(&self) -> AppResult<State> {
        let active = self.db.state()?;
        let mut rows = Vec::new();
        for p in self.db.list_profiles_in_display_order()? {
            if !matches!(p.source, ProfileSource::RemoteSubscription { .. }) {
                continue;
            }
            let revision = p
                .active_revision_id
                .map(|id| self.db.load_revision(p.id, id))
                .transpose()?;
            let nodes = p
                .active_revision_id
                .and_then(|id| self.db.load_revision_source(p.id, id).ok())
                .and_then(|s| inspect_profile(&s).ok())
                .map(|s| s.node_count);
            let remaining = revision
                .as_ref()
                .and_then(|v| v.subscription.as_ref())
                .and_then(|m| m.usage.as_ref())
                .and_then(|u| {
                    Some(
                        u.total_bytes?
                            .saturating_sub(u.upload_bytes?.saturating_add(u.download_bytes?)),
                    )
                });
            rows.push(Row {
                id: p.id,
                name: p.display_name,
                revision: p.active_revision_id,
                updated: p.updated_at.timestamp_micros(),
                nodes,
                remaining,
                fetched: revision.map(|v| {
                    v.fetched_at
                        .with_timezone(&chrono::Local)
                        .format("%m-%d %H:%M")
                        .to_string()
                }),
                ai: false,
            });
        }
        Ok(State {
            rows,
            active: active.active_profile_id,
            revision: active.active_revision_id,
            mode: Uuid::nil(),
        })
    }

    fn download(&self, source: &str, existing: Option<Uuid>) -> AppResult<()> {
        let parsed = validate_subscription_url(source)?;
        let host = parsed
            .host_str()
            .ok_or_else(|| AppError::InvalidInput("host".into()))?;
        let fetched = self.runtime.block_on(async {
            SubscriptionFetcher::with_running_proxy(None)?
                .fetch(source, "", None, None)
                .await
        })?;
        let yaml = fetched
            .content
            .ok_or_else(|| AppError::Subscription("empty".into()))?;
        inspect_profile(&yaml).map_err(AppError::Config)?;
        let id = match existing {
            Some(id) => id,
            None => {
                self.db
                    .create_profile(
                        host.to_owned(),
                        ProfileSource::RemoteSubscription {
                            url: source.into(),
                            user_agent: String::new(),
                        },
                    )?
                    .id
            }
        };
        let revision = self.db.save_revision(
            id,
            &yaml,
            &yaml,
            Some(fetched.metadata),
            Default::default(),
            Default::default(),
        )?;
        if self.db.state()?.active_profile_id == Some(id) {
            self.db
                .activate_revision_with_config(id, revision.id, &yaml)?;
        } else {
            self.db.update_profile_revision(id, revision.id)?;
        }
        Ok(())
    }

    fn operate(&self, state: &State, op: Action, import: Option<String>) -> Option<&'static str> {
        if let Some(raw) = import {
            let source = raw.trim();
            if !matches!(op, Action::Read) || source.len() > 8192 || !source.starts_with("https://")
            {
                return None;
            }
            let old = self.db.list_profiles().ok()?.into_iter().find(
                |p| matches!(&p.source,ProfileSource::RemoteSubscription{url,..} if url==source),
            );
            self.download(source, old.map(|p| p.id)).ok()?;
            return Some("已导入独立预览库");
        }
        match op {
            Action::Read => Some("已读取独立预览库"),
            Action::Move { id, anchor } => {
                self.db
                    .reorder_profile_display(&movement(state, id, anchor)?)
                    .ok()?;
                Some("顺序已保存")
            }
            Action::Activate(id) => {
                let rev = state.rows.iter().find(|r| r.id == id)?.revision?;
                let yaml = self.db.load_revision_source(id, rev).ok()?;
                self.db.activate_revision_with_config(id, rev, &yaml).ok()?;
                Some("已在独立预览库中选用")
            }
            Action::Refresh(id) => {
                let ProfileSource::RemoteSubscription { url, .. } =
                    self.db.load_profile(id).ok()?.source
                else {
                    return None;
                };
                self.download(&url, Some(id)).ok()?;
                Some("已刷新订阅")
            }
            Action::Test { .. } => None,
        }
    }

    pub fn read(&self) -> Option<Frame> {
        Some(Frame {
            state: self.state().ok()?,
            notice: String::new(),
            test: None,
            testing: false,
        })
    }

    pub fn apply(&self, previous: &State, op: Action, import: Option<String>) -> Option<Frame> {
        let latest = self.state().ok()?;
        let notice = if latest != *previous {
            "列表已变化，请重试"
        } else {
            self.operate(&latest, op, import)
                .unwrap_or("操作未完成，请检查订阅地址、网络与文件权限")
        };
        let mut frame = self.read()?;
        frame.notice = notice.into();
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loopback_refresh_preserves_identity() {
        use std::io::{Read, Write};
        let base = tempfile::tempdir().unwrap();
        let db = Library::open(base.path()).unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            for n in [1, 2] {
                let (mut socket, _) = server.accept().unwrap();
                let _ = socket.read(&mut [0u8; 4096]);
                let body=format!("proxies:\n  - {{name: node{n}, type: socks5, server: 127.0.0.1, port: 65530}}\nrules: []\n");
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/yaml\r\nSubscription-Userinfo: upload=1; download={n}; total=100\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }
        });
        db.download(&format!("http://{addr}/test"), None).unwrap();
        let first = db.state().unwrap();
        let id = first.rows[0].id;
        assert_eq!(first.rows[0].remaining, Some(98));
        let next = db.apply(&first, Action::Refresh(id), None).unwrap();
        assert_eq!(next.state.rows[0].id, id);
        assert_eq!(next.state.rows[0].remaining, Some(97));
        assert_ne!(next.state.rows[0].revision, first.rows[0].revision);
        worker.join().unwrap();
    }

    #[test]
    fn separate_store_reopens() {
        let base = tempfile::tempdir().unwrap();
        let db = Library::open(base.path()).unwrap();
        assert!(Library::open(base.path()).is_none());
        let session = base
            .path()
            .join("com.cmmuu.serylane.gpui.preview/.preview-session");
        assert!(session.is_file());
        let yaml = "proxies: []\nrules: []\n";
        for name in ["one", "two"] {
            let id = db
                .db
                .create_profile(
                    name.into(),
                    ProfileSource::RemoteSubscription {
                        url: "https://example.invalid".into(),
                        user_agent: String::new(),
                    },
                )
                .unwrap()
                .id;
            let rev = db
                .db
                .save_revision(id, yaml, yaml, None, Default::default(), Default::default())
                .unwrap();
            db.db.update_profile_revision(id, rev.id).unwrap();
        }
        let state = db.state().unwrap();
        let first = state.rows[0].id;
        let last = state.rows[1].id;
        let moved = db
            .apply(
                &state,
                Action::Move {
                    id: first,
                    anchor: last,
                },
                None,
            )
            .unwrap();
        assert_eq!(moved.state.rows[0].id, last);
        assert!(db
            .apply(&state, Action::Activate(first), None)
            .unwrap()
            .state
            .active
            .is_none());
        db.apply(&moved.state, Action::Activate(last), None)
            .unwrap();
        drop(db);
        std::fs::write(&session, b"preserve").unwrap();
        let reopened = Library::open(base.path()).unwrap().state().unwrap();
        assert_eq!(std::fs::read(session).unwrap(), b"preserve");
        assert_eq!(reopened.active, Some(last));
        assert_eq!(reopened.rows[0].id, last);
        assert!(!base.path().join("com.cmmuu.mihomodesktop").exists());
    }
}
