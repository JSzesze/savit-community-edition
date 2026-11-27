//! Small, volatile reading snapshots. Disk remains the durable cache; these
//! avoid an asynchronous hydration frame when returning to a recent document.
use std::collections::VecDeque;

pub(crate) type Identity = (String, String);
const MAX_ENTRIES: usize = 32;
const MAX_BYTES: usize = 8 * 1024 * 1024;

pub(crate) struct WarmCache<T> {
    entries: VecDeque<(Identity, T, usize)>,
    bytes: usize,
}
impl<T> Default for WarmCache<T> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
        }
    }
}
impl<T> WarmCache<T> {
    pub(crate) fn invalidate(&mut self, document: &str) {
        self.remove_document(document);
    }
    fn remove_document(&mut self, document: &str) -> Option<(Identity, T, usize)> {
        let index = self
            .entries
            .iter()
            .position(|(key, _, _)| key.0 == document)?;
        let entry = self.entries.remove(index)?;
        self.bytes -= entry.2;
        Some(entry)
    }
    pub(crate) fn insert(&mut self, key: Identity, value: T, bytes: usize) {
        self.remove_document(&key.0);
        let bytes = bytes
            .saturating_add(key.0.len())
            .saturating_add(key.1.len());
        if bytes > MAX_BYTES {
            return;
        }
        self.bytes += bytes;
        self.entries.push_back((key, value, bytes));
        while self.entries.len() > MAX_ENTRIES || self.bytes > MAX_BYTES {
            if let Some((_, _, bytes)) = self.entries.pop_front() {
                self.bytes -= bytes;
            }
        }
    }
    /// The active document owns its snapshot. A different source revision also
    /// evicts the obsolete entry, so it can never become visible again later.
    pub(crate) fn take(&mut self, key: &Identity) -> Option<T> {
        self.remove_document(&key.0)
            .and_then(|(old, value, _)| (old == *key).then_some(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(id: usize) -> Identity {
        (id.to_string(), "v1".into())
    }
    #[test]
    fn recent_snapshots_are_bounded_and_old_revisions_are_discarded() {
        let mut cache = WarmCache::default();
        for id in 0..=MAX_ENTRIES {
            cache.insert(key(id), id, 1);
        }
        assert!(cache.take(&key(0)).is_none());
        assert_eq!(cache.take(&key(MAX_ENTRIES)), Some(MAX_ENTRIES));
        assert!(cache.take(&("1".into(), "v2".into())).is_none());
        assert!(cache.take(&key(1)).is_none());
        cache.insert(key(2), 99, 1);
        assert_eq!(cache.take(&key(2)), Some(99));
    }
    #[test]
    fn byte_budget_and_oversized_documents_do_not_grow_the_cache() {
        let mut cache = WarmCache::default();
        cache.insert(key(1), 1, MAX_BYTES / 2);
        cache.insert(key(2), 2, MAX_BYTES / 2);
        assert!(cache.take(&key(1)).is_none());
        assert_eq!(cache.take(&key(2)), Some(2));
        cache.insert(key(3), 3, MAX_BYTES + 1);
        assert!(cache.take(&key(3)).is_none());
        assert_eq!(cache.bytes, 0);
    }
}
