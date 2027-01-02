//! Cache of decoded assets, limited by the total size of its values.

use std::collections::HashMap;
use std::hash::Hash;

/// Counted per entry on top of its data, so that empty results are bounded too.
const ENTRY_OVERHEAD: usize = 256;

#[derive(Debug, Clone)]
struct Slot<V> {
    value: V,
    bytes: usize,
    used_at: u64,
    frame: u64,
}

/// Drops the least recently used values first. Values used in the current or
/// the previous frame stay even over the limit, so a screen that needs more is
/// not decoded again every frame. Without [`ByteCache::begin_frame`] calls this
/// is a plain LRU cache.
#[derive(Debug, Clone)]
pub struct ByteCache<K, V> {
    slots: HashMap<K, Slot<V>>,
    limit: usize,
    used: usize,
    tick: u64,
    frame: u64,
}

impl<K: Hash + Eq + Clone, V: Clone> ByteCache<K, V> {
    pub fn new(limit: usize) -> Self {
        Self {
            slots: HashMap::new(),
            limit,
            used: 0,
            tick: 0,
            frame: 0,
        }
    }

    pub fn get(&mut self, key: &K) -> Option<V> {
        self.tick += 1;
        let slot = self.slots.get_mut(key)?;
        slot.used_at = self.tick;
        slot.frame = self.frame;
        Some(slot.value.clone())
    }

    pub fn insert(&mut self, key: K, value: V, bytes: usize) {
        self.tick += 1;
        let slot = Slot {
            value,
            bytes: bytes.saturating_add(ENTRY_OVERHEAD),
            used_at: self.tick,
            frame: self.frame,
        };
        let newest = slot.used_at;
        self.used = self.used.saturating_add(slot.bytes);
        if let Some(old) = self.slots.insert(key, slot) {
            self.used -= old.bytes;
        }
        // The value just stored stays.
        self.trim(Some(newest));
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
        self.trim(None);
    }

    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.trim(None);
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.used = 0;
    }

    pub fn used_bytes(&self) -> usize {
        self.used
    }

    pub fn contains(&self, key: &K) -> bool {
        self.slots.contains_key(key)
    }

    fn trim(&mut self, keep: Option<u64>) {
        while self.used > self.limit {
            let oldest = self
                .slots
                .iter()
                .filter(|(_, slot)| Some(slot.used_at) != keep)
                .filter(|(_, slot)| self.frame == 0 || slot.frame + 1 < self.frame)
                .min_by_key(|(_, slot)| slot.used_at)
                .map(|(key, _)| key.clone());
            let Some(slot) = oldest.and_then(|key| self.slots.remove(&key)) else {
                break;
            };
            self.used -= slot.bytes;
        }
    }
}
