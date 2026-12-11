//! Same-process application journal counters. No path, persistence, runtime or transport.
use super::{Area, JOURNAL, Journal, MAX_ENTRIES};
use chrono::Utc;
use std::sync::Arc;

pub(super) struct Owner;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Severity {
    Info = 0,
    Warning = 1,
    Error = 2,
}

impl Severity {
    fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Info),
            1 => Some(Self::Warning),
            2 => Some(Self::Error),
            _ => None,
        }
    }
}

const AREAS: [Area; 9] = [
    Area::App,
    Area::Runtime,
    Area::Network,
    Area::Restore,
    Area::Stability,
    Area::Settings,
    Area::CoreNetwork,
    Area::Routing,
    Area::Subscription,
];

fn area_index(number: u8) -> Option<usize> {
    AREAS.iter().position(|&area| area as u8 == number)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counter {
    pub(crate) groups: u16,
    pub(crate) occurrences: u64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Counters {
    buckets: [[Counter; 3]; AREAS.len()],
}

impl Counters {
    pub(crate) fn get(&self, source: Area, severity: Severity) -> Option<Counter> {
        area_index(source as u8).map(|index| self.buckets[index][severity as usize])
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Error {
    Unavailable,
    InvalidJournal,
    ForeignOwner,
    ForeignReader,
    StaleGeneration,
    Changed,
    GenerationExhausted,
}

type Result<T> = std::result::Result<T, Error>;

// Each reader is tied to both an actual Journal owner and a distinct local consumer.
// Marker identity never encodes app data and is never serializable.
struct ReaderId;

pub(crate) struct Reader {
    owner: Arc<Owner>,
    id: Arc<ReaderId>,
    last_requested: u64,
    pending: Option<u64>,
}

pub(crate) struct Request {
    owner: Arc<Owner>,
    reader: Arc<ReaderId>,
    generation: u64,
}

pub(crate) struct Receipt {
    request: Request,
    result: Result<Counters>,
}

fn current_owner<T>(read: impl FnOnce(&Journal, i64) -> Result<T>) -> Result<T> {
    let owner = JOURNAL
        .get()
        .and_then(|journal| journal.lock().ok())
        .ok_or(Error::Unavailable)?;
    read(&owner, Utc::now().timestamp_millis())
}

impl Reader {
    // Bind only to an already-initialized in-process owner. Never initialize on read.
    pub(crate) fn bind_current() -> Result<Self> {
        current_owner(|owner, _| Ok(Self::bind(owner)))
    }

    fn bind(owner: &Journal) -> Self {
        Self {
            owner: Arc::clone(&owner.diagnostic_owner),
            id: Arc::new(ReaderId),
            last_requested: 0,
            pending: None,
        }
    }

    pub(crate) fn request(&mut self) -> Result<Request> {
        // A superseding attempt invalidates an older receipt even if the counter
        // is exhausted. This number never wraps or survives this reader.
        self.pending = None;
        let generation = self
            .last_requested
            .checked_add(1)
            .ok_or(Error::GenerationExhausted)?;
        self.last_requested = generation;
        self.pending = Some(generation);
        Ok(Request {
            owner: Arc::clone(&self.owner),
            reader: Arc::clone(&self.id),
            generation,
        })
    }

    pub(crate) fn accept(&mut self, receipt: Receipt) -> Result<Counters> {
        current_owner(|owner, now| self.accept_at(owner, receipt, now))
    }

    fn accept_at(&mut self, owner: &Journal, receipt: Receipt, now: i64) -> Result<Counters> {
        if !Arc::ptr_eq(&owner.diagnostic_owner, &self.owner)
            || !Arc::ptr_eq(&receipt.request.owner, &self.owner)
        {
            return Err(Error::ForeignOwner);
        }
        if !Arc::ptr_eq(&receipt.request.reader, &self.id) {
            return Err(Error::ForeignReader);
        }
        if self.pending != Some(receipt.request.generation) {
            return Err(Error::StaleGeneration);
        }
        // Consume an exact receipt once. Re-observe the closed projection under
        // the owner at acceptance: a write or expiry can change visible counts.
        // Changes to free text cannot be inferred through this comparison.
        self.pending = None;
        if project(owner, now) != receipt.result {
            return Err(Error::Changed);
        }
        receipt.result
    }
}

pub(crate) fn capture(request: Request) -> Result<Receipt> {
    current_owner(|owner, now| capture_at(owner, request, now))
}

fn capture_at(owner: &Journal, request: Request, now: i64) -> Result<Receipt> {
    if !Arc::ptr_eq(&owner.diagnostic_owner, &request.owner) {
        return Err(Error::ForeignOwner);
    }
    Ok(Receipt {
        request,
        result: project(owner, now),
    })
}

fn project(owner: &Journal, now: i64) -> Result<Counters> {
    // Preserve unavailability, without retaining its raw error message in the API.
    if owner.storage_error.is_some() {
        return Err(Error::Unavailable);
    }
    let mut result = Counters::default();
    let retained = owner.retained_range(now);
    // Iterating the bounded owner's entries does not read, decode or clone free text.
    for entry in owner
        .entries
        .iter()
        .rev()
        .filter(|entry| retained.contains(&entry.0))
        .take(MAX_ENTRIES)
    {
        let area = area_index(entry.2).ok_or(Error::InvalidJournal)?;
        let severity = Severity::from_code(entry.1).ok_or(Error::InvalidJournal)?;
        if entry.4 == 0 {
            return Err(Error::InvalidJournal);
        }
        let cell = &mut result.buckets[area][severity as usize];
        // At most MAX_ENTRIES groups, each occurrence count at most u32::MAX.
        cell.groups = cell.groups.checked_add(1).ok_or(Error::InvalidJournal)?;
        cell.occurrences += u64::from(entry.4);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_log::{DAY_MS, Entry};
    use std::{fs, path::PathBuf};
    use tempfile::TempDir;

    fn owned() -> (TempDir, PathBuf, Journal) {
        let root = tempfile::tempdir().unwrap();
        let log = root.path().join("app-log-v1.json");
        let owner = Journal::open(log.clone(), 0, 3);
        (root, log, owner)
    }

    fn read(reader: &mut Reader, owner: &Journal, now: i64) -> Result<Counters> {
        let request = reader.request()?;
        let receipt = capture_at(owner, request, now)?;
        reader.accept_at(owner, receipt, now)
    }

    #[test]
    fn actual_owned_journal_counters_leave_bytes_and_metadata_unchanged() {
        let (_root, log, mut owner) = owned();
        owner.record(1, 0, Area::App, "synthetic-expired-sentinel");
        owner.record(
            DAY_MS,
            1,
            Area::Subscription,
            "synthetic-omitted-sentinel-a",
        );
        owner.record(
            DAY_MS + 1,
            1,
            Area::Subscription,
            "synthetic-omitted-sentinel-a",
        );
        owner.record(
            DAY_MS + 2,
            1,
            Area::Subscription,
            "synthetic-omitted-sentinel-b",
        );
        owner.record(
            DAY_MS + 3,
            2,
            Area::CoreNetwork,
            "synthetic-omitted-sentinel-c",
        );
        // Exercise the real record serialization and reopen before previewing.
        let owner = Journal::open(log.clone(), DAY_MS + 3, 3);
        let before = fs::read(&log).unwrap();
        let info = fs::metadata(&log).unwrap();
        let memory_before = serde_json::to_vec(&owner.entries).unwrap();
        assert!(String::from_utf8_lossy(&before).contains("synthetic-omitted-sentinel-c"));

        let mut reader = Reader::bind(&owner);
        let projection = read(&mut reader, &owner, 3 * DAY_MS + 2).unwrap();
        assert_eq!(
            projection.get(Area::Subscription, Severity::Warning),
            Some(Counter {
                groups: 2,
                occurrences: 3
            })
        );
        assert_eq!(
            projection.get(Area::CoreNetwork, Severity::Error),
            Some(Counter {
                groups: 1,
                occurrences: 1
            })
        );
        assert_eq!(
            projection.get(Area::App, Severity::Info),
            Some(Counter::default())
        );
        assert!(!format!("{projection:?}").contains("synthetic"));
        assert_eq!(fs::read(&log).unwrap(), before);
        assert_eq!(
            fs::metadata(&log).unwrap().modified().unwrap(),
            info.modified().unwrap()
        );
        assert_eq!(serde_json::to_vec(&owner.entries).unwrap(), memory_before);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let after = fs::metadata(&log).unwrap();
            assert_eq!(
                (after.ino(), after.mode(), after.ctime(), after.ctime_nsec()),
                (info.ino(), info.mode(), info.ctime(), info.ctime_nsec())
            );
        }
    }

    #[test]
    fn late_or_foreign_receipts_do_not_displace_current_generation() {
        let (_root_a, _log_a, a) = owned();
        let (_root_b, _log_b, b) = owned();
        let mut reader = Reader::bind(&a);
        let mut another_reader = Reader::bind(&a);
        let mut another_owner = Reader::bind(&b);
        let old = capture_at(&a, reader.request().unwrap(), 1).unwrap();

        let _ = another_reader.request().unwrap();
        let _ = another_owner.request().unwrap();
        let foreign_same_owner = capture_at(&a, another_reader.request().unwrap(), 1).unwrap();
        let foreign_owner = capture_at(&b, another_owner.request().unwrap(), 1).unwrap();
        let current = reader.request().unwrap();
        assert_eq!(current.generation, 2);
        assert_eq!(reader.accept_at(&a, old, 1), Err(Error::StaleGeneration));
        assert_eq!(
            reader.accept_at(&a, foreign_same_owner, 1),
            Err(Error::ForeignReader)
        );
        assert_eq!(
            reader.accept_at(&a, foreign_owner, 1),
            Err(Error::ForeignOwner)
        );

        let received = capture_at(&a, current, 1).unwrap();
        assert_eq!(
            reader.accept_at(&a, received, 1).unwrap(),
            Counters::default()
        );
        assert_eq!(reader.pending, None);
        let request = reader.request().unwrap();
        assert!(matches!(
            capture_at(&b, request, 1),
            Err(Error::ForeignOwner)
        ));
    }

    #[test]
    fn reopen_is_a_different_owner_even_at_the_same_owned_path() {
        let (_root, log, mut initial) = owned();
        initial.record(1, 0, Area::App, "synthetic-owned-reopen");
        let mut old_reader = Reader::bind(&initial);
        let receipt = capture_at(&initial, old_reader.request().unwrap(), 1).unwrap();
        let reopened = Journal::open(log, 1, 3);
        assert_eq!(project(&initial, 1), project(&reopened, 1));
        assert_eq!(
            old_reader.accept_at(&reopened, receipt, 1),
            Err(Error::ForeignOwner)
        );
    }

    #[test]
    fn same_generation_rechecks_at_true_record_and_expiry_boundaries() {
        let (_root, log, mut owner) = owned();
        owner.record(1, 1, Area::Runtime, "synthetic-owned-first");
        let mut reader = Reader::bind(&owner);
        let pending = capture_at(&owner, reader.request().unwrap(), 1).unwrap();
        owner.record(2, 1, Area::Runtime, "synthetic-owned-first");
        assert_eq!(reader.accept_at(&owner, pending, 2), Err(Error::Changed));
        assert_eq!(reader.pending, None);

        // A free-text-only change is intentionally not exposed, even as a freshness signal.
        let pending = capture_at(&owner, reader.request().unwrap(), 2).unwrap();
        owner.entries.back_mut().unwrap().3 = "different synthetic private text".into();
        assert!(reader.accept_at(&owner, pending, 2).is_ok());

        let expires_at = 1 + 3 * DAY_MS;
        let pending = capture_at(&owner, reader.request().unwrap(), expires_at).unwrap();
        let bytes = fs::read(&log).unwrap();
        assert_eq!(
            reader.accept_at(&owner, pending, expires_at + 1),
            Err(Error::Changed)
        );
        assert_eq!(fs::read(&log).unwrap(), bytes);
        assert_eq!(
            read(&mut reader, &owner, expires_at + 1).unwrap(),
            Counters::default()
        );
    }

    #[test]
    fn all_categories_remain_distinct_and_group_and_repeat_limits_do_not_wrap() {
        let (_root, _log, mut owner) = owned();
        for area in AREAS {
            for raw_level in 0..=2 {
                let seq = u32::from(raw_level) + 10 * u32::from(area as u8) + 1;
                owner
                    .entries
                    .push_back(Entry(10, raw_level, area as u8, String::new(), seq));
            }
        }
        let summary = read(&mut Reader::bind(&owner), &owner, 10).unwrap();
        for area in AREAS {
            for raw_level in 0..=2 {
                let seq = u32::from(raw_level) + 10 * u32::from(area as u8) + 1;
                assert_eq!(
                    summary.get(area, Severity::from_code(raw_level).unwrap()),
                    Some(Counter {
                        groups: 1,
                        occurrences: u64::from(seq)
                    }),
                );
            }
        }
        owner.entries.clear();
        owner.entries.extend(
            (0..=MAX_ENTRIES)
                .map(|i| Entry(10, 0, 0, String::new(), if i == 0 { 1 } else { u32::MAX })),
        );
        let capped = read(&mut Reader::bind(&owner), &owner, 10).unwrap();
        assert_eq!(
            capped.get(Area::App, Severity::Info),
            Some(Counter {
                groups: MAX_ENTRIES as u16,
                occurrences: MAX_ENTRIES as u64 * u64::from(u32::MAX)
            }),
        );
    }

    #[test]
    fn absent_unavailable_and_invalid_visible_entries_are_distinct() {
        let (_root, log, mut owner) = owned();
        let mut reader = Reader::bind(&owner);
        assert_eq!(read(&mut reader, &owner, 10).unwrap(), Counters::default());
        assert!(!log.exists());
        fs::write(&log, b"not-json: synthetic-diagnostic-sentinel").unwrap();
        let corrupt = Journal::open(log.clone(), 10, 3);
        assert_eq!(
            read(&mut Reader::bind(&corrupt), &corrupt, 10),
            Err(Error::Unavailable)
        );
        assert_eq!(
            fs::read(&log).unwrap(),
            b"not-json: synthetic-diagnostic-sentinel"
        );

        for (level, area, count) in [(9, 0, 1), (0, 9, 1), (0, 0, 0)] {
            owner.entries.clear();
            owner.entries.push_back(Entry(
                10,
                level,
                area,
                "synthetic-unsupported".into(),
                count,
            ));
            assert_eq!(read(&mut reader, &owner, 10), Err(Error::InvalidJournal));
        }
    }

    #[test]
    fn exhausted_attempt_cannot_accept_max_generation_or_wrap() {
        let (_root, _log, owner) = owned();
        let mut reader = Reader::bind(&owner);
        reader.last_requested = u64::MAX - 1;
        let last = capture_at(&owner, reader.request().unwrap(), 1).unwrap();
        assert!(matches!(reader.request(), Err(Error::GenerationExhausted)));
        assert_eq!(
            reader.accept_at(&owner, last, 1),
            Err(Error::StaleGeneration)
        );
        assert!(matches!(reader.request(), Err(Error::GenerationExhausted)));
    }
}
