//! Per-workspace reading receipts. A bounded, ordered worker coalesces writes;
//! source/scroll callbacks only update Cells, and app teardown flushes the writer.
use crate::sync::Cache;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub type Positions = BTreeMap<String, Position>;
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub document: Option<String>,
    pub source_key: String,
    pub reader: [f32; 2],
    pub list: [f32; 2],
}
impl Position {
    pub fn valid(&self) -> bool {
        self.document
            .as_ref()
            .is_none_or(|id| !id.is_empty() && id.len() <= 128)
            && self.source_key.len() <= 1024
            && self
                .reader
                .into_iter()
                .chain(self.list)
                .all(|v| v.is_finite() && (0.0..=10_000_000.0).contains(&v))
    }
}
pub fn scope(workspace: Option<&str>) -> String {
    workspace.unwrap_or("*").to_owned()
}
pub(crate) struct ReadingState {
    pub positions: Positions,
    pub pending: Option<Position>,
    pub pending_list: Option<[f32; 2]>,
    pub writer: Option<Writer>,
    pub user_changed: bool,
    pub next_save: Instant,
}
impl Default for ReadingState {
    fn default() -> Self {
        Self {
            positions: Positions::new(),
            pending: None,
            pending_list: None,
            writer: None,
            user_changed: false,
            next_save: Instant::now() + Duration::from_millis(500),
        }
    }
}
struct Shared {
    pending: Mutex<Positions>,
    error: Mutex<Option<String>>,
}
pub struct Writer {
    signal: Option<SyncSender<()>>,
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}
impl Writer {
    pub fn start(cache: Cache, epoch: Arc<AtomicU64>, generation: u64) -> Self {
        let (signal, receiver) = mpsc::sync_channel(1);
        let shared = Arc::new(Shared {
            pending: Mutex::new(Positions::new()),
            error: Mutex::new(None),
        });
        let work = shared.clone();
        let worker = thread::Builder::new().name("savit-reading-position".into()).spawn(move || {
            let flush = || {
                let positions = std::mem::take(&mut *work.pending.lock().unwrap());
                if positions.is_empty() { return; }
                if cache.access(&|| epoch.load(Ordering::SeqCst) == generation, |s| s.save_reading_positions(&positions)).is_err() {
                    let mut pending = work.pending.lock().unwrap();
                    for (scope, position) in positions { pending.entry(scope).or_insert(position); }
                    *work.error.lock().unwrap() = Some("Your reading position couldn’t be saved. Your sources are still available.".into());
                }
            };
            while receiver.recv().is_ok() { flush(); }
            flush();
        }).ok();
        if worker.is_none() {
            *shared.error.lock().unwrap() =
                Some("Reading-position saving is unavailable for this session.".into());
        }
        Self {
            signal: Some(signal),
            shared,
            worker,
        }
    }
    pub fn save(&self, scope: String, position: Position) {
        self.shared.pending.lock().unwrap().insert(scope, position);
        if let Some(signal) = &self.signal {
            let _ = signal.try_send(());
        }
    }
    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().unwrap().take()
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        drop(self.signal.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn writer_flushes_the_latest_receipt_on_quit_and_rejects_cancelled_accounts() {
        let root = tempfile::tempdir().unwrap();
        let cache = Cache {
            api: "https://test.convex.site".into(),
            user: "owner".into(),
            root: Some(root.path().into()),
        };
        let epoch = Arc::new(AtomicU64::new(0));
        let writer = Writer::start(cache.clone(), epoch.clone(), 0);
        for y in 0..100 {
            writer.save(
                "work".into(),
                Position {
                    document: Some("doc".into()),
                    reader: [0.0, y as f32],
                    ..Default::default()
                },
            );
        }
        drop(writer);
        let saved = cache
            .access(&|| true, |s| s.load_reading_positions())
            .unwrap()
            .unwrap();
        assert_eq!(saved["work"].reader[1], 99.0);
        epoch.store(1, Ordering::SeqCst);
        let writer = Writer::start(cache.clone(), epoch, 0);
        writer.save("work".into(), Position::default());
        drop(writer);
        assert_eq!(
            cache
                .access(&|| true, |s| s.load_reading_positions())
                .unwrap()
                .unwrap(),
            saved
        );
        assert!(
            !Position {
                reader: [f32::NAN, 0.0],
                ..Default::default()
            }
            .valid()
        );
    }
}
