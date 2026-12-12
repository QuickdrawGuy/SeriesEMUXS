use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

type MakeKey = (u64, u64, usize, bool);

const SHARDS: usize = 64;
const MAX_NESTED_DEPTH: usize = 8;
const WAIT_TIMEOUT: Duration = Duration::from_millis(200);


#[derive(Default)]
struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.wrapping_mul(0x517cc1b727220a95).wrapping_add(b as u64);
        }
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0 ^ i).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.write_u64(i as u64);
    }
}

type FastHashMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;


struct Slot {
    done: AtomicBool,
    cvar: Condvar,
}

impl Slot {
    fn new() -> Self {
        Self {
            done: AtomicBool::new(false),
            cvar: Condvar::new(),
        }
    }
}


#[repr(align(64))]
struct Shard {
    map: Mutex<FastHashMap<MakeKey, Arc<Slot>>>,
}

fn shards() -> &'static [Shard; SHARDS] {
    static TABLE: OnceLock<[Shard; SHARDS]> = OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|_| Shard {
            map: Mutex::new(FastHashMap::default()),
        })
    })
}

#[inline]
fn shard_for(key: &MakeKey) -> &'static Shard {

    let mut h = key.0 ^ key.1.rotate_left(17) ^ (key.2 as u64).rotate_left(33) ^ (key.3 as u64);
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51afd7ed558ccd);
    h ^= h >> 33;
    &shards()[(h as usize) & (SHARDS - 1)]
}

struct LocalStack {
    keys: Cell<[MakeKey; MAX_NESTED_DEPTH]>,
    len: Cell<usize>,
}

impl LocalStack {
    const fn new() -> Self {
        Self {
            keys: Cell::new([(0, 0, 0, false); MAX_NESTED_DEPTH]),
            len: Cell::new(0),
        }
    }

    #[inline]
    fn contains(&self, key: &MakeKey) -> bool {
        let len = self.len.get();
        if len == 0 {
            return false;
        }
        let arr = self.keys.get();
        arr[..len].contains(key)
    }

    #[inline]
    fn push(&self, key: MakeKey) -> bool {
        let len = self.len.get();
        if len >= MAX_NESTED_DEPTH {
            return false;
        }
        let mut arr = self.keys.get();
        arr[len] = key;
        self.keys.set(arr);
        self.len.set(len + 1);
        true
    }

    #[inline]
    fn pop(&self, key: &MakeKey) {
        let len = self.len.get();
        if len == 0 {
            return;
        }
        let mut arr = self.keys.get();
        if let Some(pos) = arr[..len].iter().rposition(|k| k == key) {
            arr.copy_within(pos + 1..len, pos);
            self.keys.set(arr);
            self.len.set(len - 1);
        }
    }
}

thread_local! {
    static MINE: LocalStack = const { LocalStack::new() };
}


#[inline]
pub(crate) fn on() -> bool {

    static STATE: AtomicU8 = AtomicU8::new(0);
    match STATE.load(Ordering::Relaxed) {
        2 => true,
        1 => false,
        _ => init_on(&STATE),
    }
}

#[cold]
fn init_on(state: &AtomicU8) -> bool {
    
    let enabled = std::env::var("ONE_MAKER")
        .map(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
        .unwrap_or(true);
    tracing::info!(on = enabled, "perf switch: one maker (one maker per new host copy)");
    state.store(if enabled { 2 } else { 1 }, Ordering::Relaxed);
    enabled
}

// --- 6. Guard & Public API ---
pub(crate) struct MakerGuard {
    key: MakeKey,
    slot: Arc<Slot>,
}

impl Drop for MakerGuard {
    fn drop(&mut self) {
        let shard = shard_for(&self.key);
        {
            let mut map = shard.map.lock().unwrap_or_else(|e| e.into_inner());
            // Only remove if this slot is still the active one in the map
            if let Some(current) = map.get(&self.key) {
                if Arc::ptr_eq(current, &self.slot) {
                    map.remove(&self.key);
                }
            }
            self.slot.done.store(true, Ordering::Release);
        }
        
        self.slot.cvar.notify_all();
        let _ = MINE.try_with(|s| s.pop(&self.key));
    }
}

pub(crate) enum Turn {
    Make(Option<MakerGuard>),
    Waited,
}

pub(crate) fn turn(start: u64, end: u64, object: usize, in_class: bool) -> Turn {
    if !on() {
        return Turn::Make(None);
    }

    let key = (start, end, object, in_class);

  
    if MINE.try_with(|s| s.contains(&key)).unwrap_or(true) {
        return Turn::Make(None);
    }

    let shard = shard_for(&key);
    let mut map = shard.map.lock().unwrap_or_else(|e| e.into_inner());

    if let Some(existing_slot) = map.get(&key).cloned() {
      
        let deadline = Instant::now() + WAIT_TIMEOUT;
        while !existing_slot.done.load(Ordering::Acquire) {
            let now = Instant::now();
            if now >= deadline {
                
                let new_slot = Arc::new(Slot::new());
                map.insert(key, Arc::clone(&new_slot));
                drop(map);
                if MINE.try_with(|s| s.push(key)).unwrap_or(false) {
                    return Turn::Make(Some(MakerGuard { key, slot: new_slot }));
                }
                return Turn::Make(None);
            }
            map = existing_slot
                .cvar
                .wait_timeout(map, deadline - now)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        return Turn::Waited;
    }

   
    let slot = Arc::new(Slot::new());
    map.insert(key, Arc::clone(&slot));
    drop(map);

    if MINE.try_with(|s| s.push(key)).unwrap_or(false) {
        Turn::Make(Some(MakerGuard { key, slot }))
    } else {
        // If nested depth > MAX_NESTED_DEPTH, clean up immediately and let it run unguarded
        let mut map = shard.map.lock().unwrap_or_else(|e| e.into_inner());
        if map.get(&key).is_some_and(|s| Arc::ptr_eq(s, &slot)) {
            map.remove(&key);
        }
        slot.done.store(true, Ordering::Release);
        slot.cvar.notify_all();
        Turn::Make(None)
    }
}