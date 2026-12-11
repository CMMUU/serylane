//! File-backed presentation ordering for profile UUIDs, independent of any UI.
//! This store takes a trusted, existing private root. It never discovers app
//! storage, writes membership, or handles settings, YAML or credentials.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
pub use uuid::Uuid;

pub const ORDER_FILE: &str = "profile-order.v1.json";
const LOCK_FILE: &str = ".profile-order.lock";
const SCHEMA_VERSION: u32 = 1;
const MAX_IDS: usize = 10_000;
const MAX_BYTES: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Remote,
    Local,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CatalogRow {
    pub id: Uuid,
    pub group: Group,
    /// UTC Unix seconds and fractional nanoseconds; only used for new members.
    pub created: (i64, u32),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Before,
    After,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveRequest {
    pub move_id: Uuid,
    pub anchor_id: Uuid,
    pub placement: Placement,
    pub group: Group,
    pub expected_visible_ids: Vec<Uuid>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub ordered_ids: Vec<Uuid>,
    pub manual: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Durability {
    DirectorySynced,
    DirectorySyncUnconfirmed,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub changed: bool,
    pub ordered_ids: Vec<Uuid>,
    pub durability: Option<Durability>,
}

#[derive(Debug)]
pub enum OrderError {
    Busy,
    Stale,
    InvalidCatalog,
    InvalidRequest,
    InvalidDocument,
    Io(io::Error),
}

impl fmt::Display for OrderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("profile order is busy"),
            Self::Stale => f.write_str("visible profile order changed"),
            Self::InvalidCatalog => f.write_str("invalid profile catalog"),
            Self::InvalidRequest => f.write_str("invalid profile order request"),
            Self::InvalidDocument => f.write_str("invalid profile order document"),
            Self::Io(error) => write!(f, "profile order I/O failed ({:?})", error.kind()),
        }
    }
}

impl std::error::Error for OrderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Io(error) = self {
            Some(error)
        } else {
            None
        }
    }
}

impl From<io::Error> for OrderError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

type Result<T> = std::result::Result<T, OrderError>;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    schema_version: u32,
    ids: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ProfileOrderStore {
    root: PathBuf,
}

/// The lock file must not be renamed or removed, including during
/// reset/cleanup. The guard explicitly unlocks before closing the handle.
#[derive(Debug)]
pub struct OrderGuard<'a> {
    store: &'a ProfileOrderStore,
    file: File,
}

impl ProfileOrderStore {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().canonicalize()?;
        if !fs::metadata(&root)?.is_dir() {
            return Err(io::Error::from(io::ErrorKind::NotADirectory).into());
        }
        Ok(Self { root })
    }

    /// The catalog argument is already in deterministic legacy display order.
    /// This read does not create an order or lock file.
    pub fn snapshot(&self, catalog: &[CatalogRow]) -> Result<Snapshot> {
        let groups = catalog_groups(catalog)?;
        self.snapshot_inner(catalog, &groups)
    }

    /// Acquire before reading catalog membership for a write. Other mutations
    /// that publish catalog membership use the same lock only for the short
    /// local transaction, not network work.
    pub fn try_lock(&self) -> Result<OrderGuard<'_>> {
        let path = self.root.join(LOCK_FILE);
        regular_or_missing(&path)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(path)?;
        if !file.metadata()?.is_file() {
            return Err(OrderError::InvalidDocument);
        }
        match file.try_lock() {
            Ok(()) => Ok(OrderGuard { store: self, file }),
            Err(TryLockError::WouldBlock) => Err(OrderError::Busy),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    fn snapshot_inner(&self, catalog: &[CatalogRow], groups: &HashMap<Uuid, Group>) -> Result<Snapshot> {
        let Some(saved) = read_order(&self.root.join(ORDER_FILE))? else {
            return Ok(Snapshot {
                ordered_ids: catalog.iter().map(|row| row.id).collect(),
                manual: false,
            });
        };
        let mut kept = HashSet::with_capacity(catalog.len());
        let mut ordered_ids = Vec::with_capacity(catalog.len());
        for id in saved {
            if groups.contains_key(&id) {
                kept.insert(id);
                ordered_ids.push(id);
            }
        }
        let mut unseen = catalog.iter().filter(|row| !kept.contains(&row.id)).collect::<Vec<_>>();
        unseen.sort_unstable_by_key(|row| (row.created, row.id));
        ordered_ids.extend(unseen.into_iter().map(|row| row.id));
        Ok(Snapshot { ordered_ids, manual: true })
    }
}

impl Drop for OrderGuard<'_> {
    fn drop(&mut self) {
        // On Unix a concurrent fork can briefly inherit even a CLOEXEC
        // descriptor until exec. Explicit unlock releases the open-file
        // lock for this guard without waiting for that transient reference.
        let _ = self.file.unlock();
    }
}

impl OrderGuard<'_> {
    pub fn reorder(&mut self, catalog: &[CatalogRow], request: &MoveRequest) -> Result<Receipt> {
        let groups = catalog_groups(catalog)?;
        if !valid_ids(&request.expected_visible_ids)
            || request.move_id.is_nil()
            || request.anchor_id.is_nil()
        {
            return Err(OrderError::InvalidRequest);
        }
        let mut ordered_ids = self.store.snapshot_inner(catalog, &groups)?.ordered_ids;
        let mut visible = ordered_ids
            .iter()
            .copied()
            .filter(|id| groups.get(id) == Some(&request.group))
            .collect::<Vec<_>>();
        if visible != request.expected_visible_ids {
            return Err(OrderError::Stale);
        }

        let Some(source) = visible.iter().position(|id| *id == request.move_id) else {
            return Err(OrderError::InvalidRequest);
        };
        let Some(anchor) = visible.iter().position(|id| *id == request.anchor_id) else {
            return Err(OrderError::InvalidRequest);
        };
        if source == anchor {
            return Ok(Receipt { changed: false, ordered_ids, durability: None });
        }
        // Remove first; adjust the pre-removal anchor so forward and backward
        // moves have the same explicit before/after semantics.
        let moved = visible.remove(source);
        let destination = anchor - ((source < anchor) as usize)
            + ((request.placement == Placement::After) as usize);
        visible.insert(destination, moved);
        if visible == request.expected_visible_ids {
            return Ok(Receipt { changed: false, ordered_ids, durability: None });
        }

        // Rewrite only the slots occupied by the target group. Hidden rows
        // keep their exact positions even if the list has interleaved groups.
        let mut visible = visible.into_iter();
        for id in &mut ordered_ids {
            if groups.get(id) == Some(&request.group) {
                *id = visible.next().expect("group cardinality is unchanged");
            }
        }
        let durability = write_order(&self.store.root, &ordered_ids, || Ok(()), sync_directory)?;
        Ok(Receipt { changed: true, ordered_ids, durability: Some(durability) })
    }
}

fn catalog_groups(catalog: &[CatalogRow]) -> Result<HashMap<Uuid, Group>> {
    if catalog.len() > MAX_IDS {
        return Err(OrderError::InvalidCatalog);
    }
    let mut groups = HashMap::with_capacity(catalog.len());
    for row in catalog {
        if row.id.is_nil()
            || row.created.1 >= 1_000_000_000
            || groups.insert(row.id, row.group).is_some()
        {
            return Err(OrderError::InvalidCatalog);
        }
    }
    Ok(groups)
}

fn valid_ids(ids: &[Uuid]) -> bool {
    if ids.len() > MAX_IDS {
        return false;
    }
    let mut seen = HashSet::with_capacity(ids.len());
    ids.iter().all(|id| !id.is_nil() && seen.insert(*id))
}

/// Preflight fixed filenames within the trusted directory; in particular
/// reject accidental symlinks, directories, devices or pipes.
fn regular_or_missing(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(OrderError::InvalidDocument),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn read_order(path: &Path) -> Result<Option<Vec<Uuid>>> {
    if !regular_or_missing(path)? {
        return Ok(None);
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(OrderError::InvalidDocument);
    }
    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(OrderError::InvalidDocument);
    }
    let document: Document = serde_json::from_slice(&bytes).map_err(|_| OrderError::InvalidDocument)?;
    if document.schema_version != SCHEMA_VERSION || document.ids.len() > MAX_IDS {
        return Err(OrderError::InvalidDocument);
    }
    let mut ids = Vec::with_capacity(document.ids.len());
    for raw in document.ids {
        let id = Uuid::try_parse(&raw).map_err(|_| OrderError::InvalidDocument)?;
        if raw != id.hyphenated().to_string() {
            return Err(OrderError::InvalidDocument);
        }
        ids.push(id);
    }
    if !valid_ids(&ids) {
        return Err(OrderError::InvalidDocument);
    }
    Ok(Some(ids))
}

fn write_order(
    root: &Path,
    ids: &[Uuid],
    before_replace: impl FnOnce() -> io::Result<()>,
    sync_parent: impl FnOnce(&Path) -> bool,
) -> Result<Durability> {
    let document = Document {
        schema_version: SCHEMA_VERSION,
        ids: ids.iter().map(|id| id.hyphenated().to_string()).collect(),
    };
    let bytes = serde_json::to_vec(&document).map_err(|_| OrderError::InvalidDocument)?;
    if bytes.len() + 1 > MAX_BYTES {
        return Err(OrderError::InvalidDocument);
    }
    let mut temp = tempfile::Builder::new().prefix(".profile-order-").tempfile_in(root)?;
    temp.write_all(&bytes)?;
    temp.write_all(b"\n")?;
    temp.as_file().sync_all()?;
    before_replace()?;
    temp.persist(root.join(ORDER_FILE)).map_err(|error| error.error)?;
    // The replacement is visible even if a platform cannot confirm
    // durability of the directory entry. Never report that as a rollback.
    if sync_parent(root) {
        Ok(Durability::DirectorySynced)
    } else {
        Ok(Durability::DirectorySyncUnconfirmed)
    }
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> bool {
    File::open(path).and_then(|directory| directory.sync_all()).is_ok()
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_replace_failure_retains_the_original_bytes_and_cleans_the_temp() {
        let root = tempfile::tempdir().unwrap();
        let original = br#"{"schemaVersion":1,"ids":[]}"#;
        fs::write(root.path().join(ORDER_FILE), original).unwrap();
        let result = write_order(
            root.path(),
            &[Uuid::from_u128(1)],
            || Err(io::Error::other("injected before commit")),
            |_| panic!("directory must not be synced without commit"),
        );
        assert!(matches!(result, Err(OrderError::Io(_))));
        assert_eq!(fs::read(root.path().join(ORDER_FILE)).unwrap(), original);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn directory_sync_failure_is_a_visible_commit_not_a_rollback() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::from_u128(1);
        assert_eq!(
            write_order(root.path(), &[id], || Ok(()), |_| false).unwrap(),
            Durability::DirectorySyncUnconfirmed
        );
        assert_eq!(read_order(&root.path().join(ORDER_FILE)).unwrap(), Some(vec![id]));
    }
}
