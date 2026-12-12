use super::*;

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{MutexGuard, OnceLock};

/// Stack-backed interval buffer that avoids heap allocation for small batches.
enum SpanBuf<const N: usize> {
    Inline {
        data: [(usize, usize); N],
        len: usize,
    },
    Heap(Vec<(usize, usize)>),
}

impl<const N: usize> SpanBuf<N> {
    #[inline]
    fn new() -> Self {
        Self::Inline {
            data: [(0, 0); N],
            len: 0,
        }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        match self {
            Self::Inline { len, .. } => *len == 0,
            Self::Heap(v) => v.is_empty(),
        }
    }

    #[inline]
    fn as_slice(&self) -> &[(usize, usize)] {
        match self {
            Self::Inline { data, len } => &data[..*len],
            Self::Heap(v) => v.as_slice(),
        }
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [(usize, usize)] {
        match self {
            Self::Inline { data, len } => &mut data[..*len],
            Self::Heap(v) => v.as_mut_slice(),
        }
    }

    #[inline]
    fn push(&mut self, span: (usize, usize)) {
        match self {
            Self::Inline { data, len } if *len < N => {
                data[*len] = span;
                *len += 1;
            }
            Self::Inline { data, len } => {
                let mut vec = Vec::with_capacity(N * 2);
                vec.extend_from_slice(&data[..*len]);
                vec.push(span);
                *self = Self::Heap(vec);
            }
            Self::Heap(v) => v.push(span),
        }
    }

    #[inline]
    fn push_coalesced(&mut self, start: usize, end: usize) {
        if let Some((_, prev_end)) = self.as_mut_slice().last_mut()
            && *prev_end == start
        {
            *prev_end = end;
            return;
        }
        self.push((start, end));
    }
}

/// Retires occupied dynamic descriptor slots across `ranges` in three phases so `next`
/// is never held while locking `kept`, and no slot is made reusable before its payload
/// has been extracted.
#[allow(clippy::too_many_arguments)]
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::Graphics::Resources::Descriptor::Host) fn release_dynamic_batch<T>(
    next: &Mutex<(u32, Slots)>,
    free: &AtomicU32,
    too_long: &AtomicU32,
    dynamic_base: u32,
    dynamic: u32,
    kept: &[Mutex<Option<T>>],
    ranges: impl IntoIterator<Item = (u32, u32)>,
) -> Vec<T> {
    let mut pending = SpanBuf::<16>::new();
    for (base_slot, count) in ranges {
        let Some(rel) = base_slot.checked_sub(dynamic_base) else {
            continue;
        };
        let lo = rel as usize;
        let hi = rel.saturating_add(count).min(dynamic) as usize;
        if lo < hi {
            pending.push((lo, hi));
        }
    }
    if pending.is_empty() {
        return Vec::new();
    }

    let pending_slice = pending.as_mut_slice();
    if pending_slice.len() > 1 {
        pending_slice.sort_unstable_by_key(|&(lo, _)| lo);
    }

    let mut active_runs = SpanBuf::<16>::new();
    let mut active_total = 0usize;
    {
        let alloc = next.lock().unwrap_or_else(|e| e.into_inner());
        let bitmap = &alloc.1;
        let mut cursor = 0usize;

        for &(lo, hi) in pending.as_slice() {
            if hi > bitmap.len() {
                continue;
            }
            let mut pos = lo.max(cursor);
            if pos >= hi {
                continue;
            }
            while pos < hi {
                while pos < hi && !bitmap.get(pos) {
                    pos += 1;
                }
                let run_lo = pos;
                while pos < hi && bitmap.get(pos) {
                    pos += 1;
                }
                if run_lo < pos {
                    active_runs.push_coalesced(run_lo, pos);
                    active_total += pos - run_lo;
                }
            }
            cursor = hi;
        }
    }

    if active_total == 0 {
        return Vec::new();
    }

    let mut retired = Vec::with_capacity(active_total);
    let base = dynamic_base as usize;
    for &(lo, hi) in active_runs.as_slice() {
        if let Some(entries) = kept.get(base + lo..base + hi) {
            for entry in entries {
                if let Some(value) = entry.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    retired.push(value);
                }
            }
        }
    }

    {
        let mut alloc = next.lock().unwrap_or_else(|e| e.into_inner());
        let mut reclaimed = 0u32;
        for &(lo, hi) in active_runs.as_slice() {
            reclaimed += alloc.1.clear(lo, hi);
        }
        if reclaimed > 0 {
            free.fetch_add(reclaimed, Relaxed);
            if too_long.load(Relaxed) != u32::MAX {
                too_long.store(u32::MAX, Relaxed);
            }
        }
    }

    retired
}

// ============================================================================
// Striped View-Record Locking
// ============================================================================

/// Reports whether per-stripe locking is active for the descriptor record table.
#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) fn view_stripes() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(init_view_stripes)
}

#[cold]
#[inline(never)]
fn init_view_stripes() -> bool {
    let enabled = !Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(
        |v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"),
    );
    tracing::info!(enabled, "striped view-record locking initialized");
    enabled
}

/// Number of independent lock buckets partitioning the record table (must be a power of two).
pub(in crate::Graphics::Resources::Descriptor::Host) const STRIPES: usize = 64;

/// Cache-line padded mutex to isolate adjacent lock stripes from false sharing.
#[repr(align(64))]
pub(in crate::Graphics::Resources::Descriptor::Host) struct Stripe(
    pub(in crate::Graphics::Resources::Descriptor::Host) Mutex<()>,
);

/// Descriptor record keys synchronized via a fixed array of striped mutexes.
pub(in crate::Graphics::Resources::Descriptor::Host) struct Striped {
    pub(in crate::Graphics::Resources::Descriptor::Host) locks: Box<[Stripe]>,
    pub(in crate::Graphics::Resources::Descriptor::Host) keys: Box<[AtomicU64]>,
}

impl Striped {
    pub(in crate::Graphics::Resources::Descriptor::Host) fn new(count: usize) -> Box<Self> {
        let locks: Box<[Stripe]> =
            Box::new(std::array::from_fn::<_, STRIPES, _>(|_| Stripe(Mutex::new(()))));
        let keys: Box<[AtomicU64]> = (0..count).map(|_| AtomicU64::new(0)).collect();
        Box::new(Self { locks, keys })
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn stripe(&self, index: u32) -> &Mutex<()> {
        &self.locks[(index as usize) & (STRIPES - 1)].0
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn lock(
        &self,
        index: u32,
    ) -> StripeGuard<'_> {
        StripeGuard {
            _guard: self.stripe(index).lock().unwrap_or_else(|e| e.into_inner()),
            table: self,
        }
    }

    /// Reads the key at `index` under its corresponding stripe lock.
    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn key(&self, index: u32) -> Option<u64> {
        let slot = self.keys.get(index as usize)?;
        let _guard = self.stripe(index).lock().unwrap_or_else(|e| e.into_inner());
        Some(slot.load(Relaxed))
    }
}

/// Active lock token granting synchronized access to slots mapped to one stripe.
pub(in crate::Graphics::Resources::Descriptor::Host) struct StripeGuard<'a> {
    pub(in crate::Graphics::Resources::Descriptor::Host) _guard: MutexGuard<'a, ()>,
    pub(in crate::Graphics::Resources::Descriptor::Host) table: &'a Striped,
}

/// Unified accessor over either a table-wide lock or a single-slot stripe lock.
pub(in crate::Graphics::Resources::Descriptor::Host) enum Made<'a> {
    Whole(MutexGuard<'a, Vec<u64>>),
    Striped(StripeGuard<'a>),
}

impl Made<'_> {
    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn get(&self, i: usize) -> u64 {
        match self {
            Self::Whole(table) => table[i],
            Self::Striped(stripe) => stripe.table.keys[i].load(Relaxed),
        }
    }

    #[inline(always)]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn set(&mut self, i: usize, key: u64) {
        match self {
            Self::Whole(table) => table[i] = key,
            Self::Striped(stripe) => stripe.table.keys[i].store(key, Relaxed),
        }
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn take(&mut self, i: usize) -> Option<u64> {
        match self {
            Self::Whole(table) => table.get_mut(i).map(std::mem::take),
            Self::Striped(stripe) => stripe.table.keys.get(i).map(|slot| {
                let prev = slot.load(Relaxed);
                if prev != 0 {
                    slot.store(0, Relaxed);
                }
                prev
            }),
        }
    }
}

// ============================================================================
// Shadow Stride & Buffer-Membership Mirror
// ============================================================================

/// Reports whether shadow tracking for descriptor strides and buffer membership is active.
#[inline(always)]
pub(in crate::Graphics::Resources::Descriptor::Host) fn view_mirror() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(init_view_mirror)
}

#[cold]
#[inline(never)]
fn init_view_mirror() -> bool {
    let enabled = !Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(
        |v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"),
    );
    tracing::info!(enabled, "descriptor stride and buffer mirror initialized");
    enabled
}

/// Lock-free shadow state tracking last-written stride words and a bitset of buffer slots.
pub(in crate::Graphics::Resources::Descriptor::Host) struct Mirror {
    pub(in crate::Graphics::Resources::Descriptor::Host) strides: Box<[AtomicU32]>,
    pub(in crate::Graphics::Resources::Descriptor::Host) buffers: Box<[AtomicU64]>,
}

impl Mirror {
    pub(in crate::Graphics::Resources::Descriptor::Host) fn new(slots: usize) -> Box<Self> {
        let strides: Box<[AtomicU32]> = (0..slots).map(|_| AtomicU32::new(0)).collect();
        let buffers: Box<[AtomicU64]> = (0..slots.div_ceil(64))
            .map(|_| AtomicU64::new(0))
            .collect();
        Box::new(Self { strides, buffers })
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn stride_changes(
        &self,
        index: u32,
        value: u32,
    ) -> bool {
        let Some(entry) = self.strides.get(index as usize) else {
            return true;
        };
        if entry.load(Relaxed) == value {
            return false;
        }
        entry.store(value, Relaxed);
        true
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn is_buffer(&self, index: u32) -> bool {
        let bit = 1u64 << (index & 63);
        self.buffers
            .get((index as usize) >> 6)
            .is_none_or(|word| (word.load(Relaxed) & bit) != 0)
    }

    #[inline]
    pub(in crate::Graphics::Resources::Descriptor::Host) fn set_buffer(&self, index: u32, on: bool) {
        let Some(word) = self.buffers.get((index as usize) >> 6) else {
            return;
        };
        let bit = 1u64 << (index & 63);
        let cur = word.load(Relaxed);
        if on {
            if (cur & bit) == 0 {
                word.fetch_or(bit, Relaxed);
            }
        } else if (cur & bit) != 0 {
            word.fetch_and(!bit, Relaxed);
        }
    }
}
