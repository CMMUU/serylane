//! Dedicated preview store. No Tauri boot, service control, updater or startup hooks.
pub use crate::gpui_host::live_protocol::{Action, Frame, Row, State, TestTarget, LIMIT};
use crate::{
    config::inspect_profile,
    error::{AppError, AppResult},
    gpui_host::movement,
    models::ProfileSource,
    storage::AppStorage,
    subscription::{validate_subscription_url, SubscriptionFetcher},
};
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::HashMap};
use uuid::Uuid;

/// Window-local counters for the opt-in graph. This never starts a service, reads
/// a profile or returns device names, peers, addresses, or packet contents.
pub struct TrafficSampler {
    counters: sysinfo::Networks,
    previous: std::time::Instant,
}

impl TrafficSampler {
    pub fn begin() -> Self {
        Self {
            counters: sysinfo::Networks::new_with_refreshed_list(),
            previous: std::time::Instant::now(),
        }
    }

    /// Download and upload, bytes / second. Exclude sleep and stalled intervals.
    pub fn measure(&mut self) -> Option<(u64, u64)> {
        use crate::traffic_monitor::{aggregate_network_deltas, rate_per_second};
        self.counters.refresh(true);
        let now = std::time::Instant::now();
        let elapsed = now.duration_since(self.previous).as_secs_f64();
        self.previous = now;
        if !(0.5..=2.1).contains(&elapsed) {
            return None;
        }
        let (sent, received, names) = aggregate_network_deltas(&self.counters);
        if names.is_empty() {
            return None;
        }
        Some((
            rate_per_second(received, elapsed),
            rate_per_second(sent, elapsed),
        ))
    }
}

// One worker owns the preview library. Cache counts, never YAML, URLs, credentials or
// permission decisions. Each refresh fingerprints the bytes actually read, even if a
// file was replaced in place without updating its revision metadata.
const NODE_CACHE_LIMIT: usize = 2048;
type Counts = HashMap<[u8; 32], usize>;

pub struct Library {
    db: AppStorage,
    runtime: tokio::runtime::Runtime,
    counts: RefCell<Counts>,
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
            counts: RefCell::default(),
        })
    }

    fn state(&self) -> AppResult<State> {
        let active = self.db.state()?;
        let mut rows = Vec::new();
        let mut counts = self.counts.borrow_mut();
        let mut next = Counts::new();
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
                .and_then(|source| {
                    let key: [u8; 32] = Sha256::digest(source.as_bytes()).into();
                    let n = next
                        .get(&key)
                        .or_else(|| counts.get(&key))
                        .copied()
                        .or_else(|| {
                            inspect_profile(&source)
                                .ok()
                                .map(|summary| summary.node_count)
                        })?;
                    if next.len() < NODE_CACHE_LIMIT {
                        next.insert(key, n);
                    }
                    Some(n)
                });
            let usage = revision
                .as_ref()
                .and_then(|v| v.subscription.as_ref())
                .and_then(|m| m.usage.as_ref());
            let total = usage.and_then(|u| u.total_bytes);
            let remaining = usage.and_then(|u| {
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
                total,
                fetched: revision.map(|v| {
                    v.fetched_at
                        .with_timezone(&chrono::Local)
                        .format("%m-%d %H:%M")
                        .to_string()
                }),
                ai: false,
            });
        }
        // Retire changed, missing and unparseable sources at the snapshot boundary.
        *counts = next;
        Ok(State {
            rows,
            active: active.active_profile_id,
            revision: active.active_revision_id,
            mode: Uuid::nil(),
            test_target: TestTarget::Unavailable,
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
        let mut frame = self.read()?;
        if frame.state != *previous {
            frame.notice = "列表已变化，请重试".into();
            return Some(frame);
        }
        // Clipboard imports use Read + a private payload. They ARE writes: always
        // reload after a mutation, including a failure with a partial result.
        let writes = !matches!(op, Action::Read) || import.is_some();
        let notice = self
            .operate(&frame.state, op, import)
            .unwrap_or("操作未完成，请检查订阅地址、网络与文件权限");
        if writes {
            frame = self.read()?;
        }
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
        assert_eq!(first.rows[0].total, Some(100));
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

    #[test]
    fn count_cache_observes_replaced_files_and_stale_writes() {
        let base = tempfile::tempdir().unwrap();
        let db = Library::open(base.path()).unwrap();
        let id = db
            .db
            .create_profile(
                "sample".into(),
                ProfileSource::RemoteSubscription {
                    url: "https://example.invalid".into(),
                    user_agent: String::new(),
                },
            )
            .unwrap()
            .id;
        let yaml = "proxies: []\nrules: []\n";
        let rev = db
            .db
            .save_revision(id, yaml, yaml, None, Default::default(), Default::default())
            .unwrap();
        db.db.update_profile_revision(id, rev.id).unwrap();
        let path = base
            .path()
            .join("com.cmmuu.serylane.gpui.preview/profiles")
            .join(id.to_string())
            .join("revisions")
            .join(rev.id.to_string())
            .join("source.yaml");

        let first = db.state().unwrap();
        assert_eq!(first.rows[0].nodes, Some(0));
        assert_eq!(db.counts.borrow().len(), 1);
        assert_eq!(db.apply(&first, Action::Read, None).unwrap().state, first);
        std::fs::write(&path, "proxies:\n  - {name: sample, type: socks5, server: 127.0.0.1, port: 65530}\nrules: []\n").unwrap();
        let stale = db.apply(&first, Action::Activate(id), None).unwrap();
        assert_eq!(stale.notice, "列表已变化，请重试");
        assert_eq!(stale.state.active, None);
        assert_eq!(stale.state.rows[0].nodes, Some(1));
        assert_eq!(db.counts.borrow().len(), 1);
        std::fs::write(&path, "proxies: [").unwrap();
        assert_eq!(db.state().unwrap().rows[0].nodes, None);
        assert!(db.counts.borrow().is_empty());
        std::fs::write(&path, yaml).unwrap();
        assert_eq!(db.state().unwrap(), first);
        std::fs::remove_file(path).unwrap();
        assert_eq!(db.state().unwrap().rows[0].nodes, None);
        assert!(db.counts.borrow().is_empty());
    }

    // Opt-in deterministic load fixture: no host, real subscription, network or system proxy.
    #[test]
    #[ignore = "isolated preview disk benchmark; run explicitly in an optimized test build"]
    fn measure_preview_library_reads() {
        let base = tempfile::tempdir().unwrap();
        let db = Library::open(base.path()).unwrap();
        for i in 0..100 {
            let profile = db
                .db
                .create_profile(
                    format!("Atlas {i:03}"),
                    ProfileSource::RemoteSubscription {
                        url: format!("https://example.invalid/{i}"),
                        user_agent: String::new(),
                    },
                )
                .unwrap();
            let nodes = (0..64)
                .map(|j| {
                    format!(
                "  - {{name: node-{i}-{j}, type: socks5, server: 127.0.0.1, port: 65530}}\n"
            )
                })
                .collect::<String>();
            let yaml = format!("proxies:\n{nodes}rules: []\n");
            let rev = db
                .db
                .save_revision(
                    profile.id,
                    &yaml,
                    &yaml,
                    None,
                    Default::default(),
                    Default::default(),
                )
                .unwrap();
            db.db.update_profile_revision(profile.id, rev.id).unwrap();
        }
        drop(db);
        let db = Library::open(base.path()).unwrap();
        let start = std::time::Instant::now();
        let state = db.read().unwrap().state;
        let first = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(state.rows.len(), 100);
        assert!(state.rows.iter().all(|row| row.nodes == Some(64)));
        let mut time = vec![];
        for _ in 0..20 {
            let start = std::time::Instant::now();
            let after = db.apply(&state, Action::Read, None).unwrap();
            time.push(start.elapsed().as_secs_f64() * 1000.);
            assert_eq!(after.state, state);
        }
        time.sort_by(f64::total_cmp);
        println!(
            "library_ms rows=100 nodes_each=64 first={first:.2} p50={:.2} p95={:.2} max={:.2}",
            time[9], time[18], time[19]
        );
    }
}
