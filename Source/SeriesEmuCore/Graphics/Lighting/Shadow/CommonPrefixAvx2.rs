use super::*;

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(in crate::Graphics::Lighting::Shadow) unsafe fn common_prefix_avx2(a: &[u8], b: &[u8]) -> usize {
    use std::arch::x86_64::{
        __m256i, _mm256_and_si256, _mm256_cmpeq_epi8, _mm256_loadu_si256, _mm256_movemask_epi8,
    };
    let n = a.len().min(b.len());
    let (pa, pb) = (a.as_ptr(), b.as_ptr());
    let mut at = 0usize;
    while at + 128 <= n {
        // SAFETY: `at + 128 <= n <= a.len().min(b.len())`.
        let all_eq = unsafe {
            let c0 = _mm256_cmpeq_epi8(
                _mm256_loadu_si256(pa.add(at).cast::<__m256i>()),
                _mm256_loadu_si256(pb.add(at).cast::<__m256i>()),
            );
            let c1 = _mm256_cmpeq_epi8(
                _mm256_loadu_si256(pa.add(at + 32).cast::<__m256i>()),
                _mm256_loadu_si256(pb.add(at + 32).cast::<__m256i>()),
            );
            let c2 = _mm256_cmpeq_epi8(
                _mm256_loadu_si256(pa.add(at + 64).cast::<__m256i>()),
                _mm256_loadu_si256(pb.add(at + 64).cast::<__m256i>()),
            );
            let c3 = _mm256_cmpeq_epi8(
                _mm256_loadu_si256(pa.add(at + 96).cast::<__m256i>()),
                _mm256_loadu_si256(pb.add(at + 96).cast::<__m256i>()),
            );
            let combined = _mm256_and_si256(_mm256_and_si256(c0, c1), _mm256_and_si256(c2, c3));
            _mm256_movemask_epi8(combined) as u32
        };
        if all_eq != u32::MAX {
            break;
        }
        at += 128;
    }
    while at + 32 <= n {
        // SAFETY: `at + 32 <= n` and AVX2 is enabled.
        let eq_mask = unsafe { equal_mask_avx2(pa, pb, at) };
        if eq_mask != u32::MAX {
            return at + (!eq_mask).trailing_zeros() as usize;
        }
        at += 32;
    }
    while at < n && a[at] == b[at] {
        at += 1;
    }
    at
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(in crate::Graphics::Lighting::Shadow) unsafe fn differing_prefix_avx2(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let (pa, pb) = (a.as_ptr(), b.as_ptr());
    let mut at = 0usize;
    while at + 32 <= n {
        // SAFETY: `at + 32 <= n` and AVX2 is enabled.
        let eq_mask = unsafe { equal_mask_avx2(pa, pb, at) };
        if eq_mask != 0 {
            return at + eq_mask.trailing_zeros() as usize;
        }
        at += 32;
    }
    while at < n && a[at] != b[at] {
        at += 1;
    }
    at
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub(in crate::Graphics::Lighting::Shadow) unsafe fn changed_runs_avx2(now: &[u8], was: &[u8]) -> Vec<(usize, usize)> {
    let n = now.len().min(was.len());
    let mut runs = Vec::new();
    let mut i = 0usize;
    while i < n {
        // SAFETY: AVX2 is enabled on this function.
        i += unsafe { common_prefix_avx2(&now[i..n], &was[i..n]) };
        if i >= n {
            break;
        }
        let first = i;
        // SAFETY: AVX2 is enabled on this function.
        i += unsafe { differing_prefix_avx2(&now[i..n], &was[i..n]) };
        runs.push((first, i - first));
    }
    runs
}

pub(crate) static LIVE: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Lighting::Shadow) static OWNED_LIVE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

#[allow(dead_code)]
pub(crate) fn owned_copies() -> [u64; 3] {
    std::array::from_fn(|i| OWNED_LIVE[i].load(Ordering::Relaxed))
}

pub(in crate::Graphics::Lighting::Shadow) static TAKEN_LIVE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[allow(dead_code)]
pub(crate) fn taken_copies() -> [u64; 2] {
    std::array::from_fn(|i| TAKEN_LIVE[i].load(Ordering::Relaxed))
}

pub(in crate::Graphics::Lighting::Shadow) static UPLOADED_LIVE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[allow(dead_code)]
pub(crate) fn uploaded_copies() -> [u64; 2] {
    std::array::from_fn(|i| UPLOADED_LIVE[i].load(Ordering::Relaxed))
}

impl Drop for Shadow {
    fn drop(&mut self) {
        if self.pieces {
            return;
        }
        LIVE[0].fetch_sub(1, Ordering::Relaxed);
        LIVE[1].fetch_sub(self.len, Ordering::Relaxed);
        let window = self.window;
        if self.mapped {
            MAPPED[0].fetch_sub(self.len, Ordering::Relaxed);
        }
        if let Some((_, bytes, dedicated)) = self.uma.take() {
            crate::Graphics::Uma::release(bytes, dedicated);
        } else if self.uploaded.is_some() {
            UPLOADED_LIVE[0].fetch_sub(1, Ordering::Relaxed);
            UPLOADED_LIVE[1].fetch_sub(self.len.next_multiple_of(1 << 16), Ordering::Relaxed);
        } else if self.fed {
        } else if self.owned {
            OWNED_LIVE[0].fetch_sub(1, Ordering::Relaxed);
            OWNED_LIVE[1].fetch_sub(self.len.next_multiple_of(1 << 16), Ordering::Relaxed);
            if window {
                OWNED_LIVE[2].fetch_sub(1, Ordering::Relaxed);
            }
            if self.taken {
                TAKEN_LIVE[0].fetch_sub(1, Ordering::Relaxed);
                TAKEN_LIVE[1].fetch_sub(self.len.next_multiple_of(1 << 16), Ordering::Relaxed);
            }
        } else if self.card.is_none()
            && !window
            && !self.mapped
            && self.len.next_multiple_of(1 << 16) < CARD_LEAST
        {
            SMALL[0].fetch_sub(1, Ordering::Relaxed);
        }
        if let Some(card) = &mut self.card {
            CARD_BYTES[0].fetch_sub(card.size, Ordering::Relaxed);
            if card
                .before
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
            {
                CARD_BYTES[1].fetch_sub(card_hash_bytes(card.size), Ordering::Relaxed);
            }
        }
    }
}

pub(in crate::Graphics::Lighting::Shadow) fn pieces_of(start: usize, from: usize, to: usize) -> std::ops::Range<usize> {
    let first = start / PIECE;
    (start + from) / PIECE - first..(start + to - 1) / PIECE - first + 1
}

pub(in crate::Graphics::Lighting::Shadow) fn piece_at(start: usize, len: usize, piece: usize) -> (usize, usize) {
    let first = start / PIECE;
    let lo = ((first + piece) * PIECE).saturating_sub(start);
    let hi = ((first + piece + 1) * PIECE - start).min(len);
    (lo, hi)
}

pub(in crate::Graphics::Lighting::Shadow) static LET_GO: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(in crate::Graphics::Lighting::Shadow) fn eviction_cap_for(avail_phys: Option<u64>) -> usize {
    const MAX_EVICTIONS_PER_SWEEP: usize = 128;
    const MAX_EVICTIONS_LOW_RAM: usize = 256;
    const LOW_AVAIL_RAM: u64 = 6 << 30;
    if avail_phys.is_some_and(|b| b < LOW_AVAIL_RAM) {
        MAX_EVICTIONS_LOW_RAM
    } else {
        MAX_EVICTIONS_PER_SWEEP
    }
}

pub(crate) fn let_go_idle() {
    let _zone = crate::Profiling::zone!("shadow: let_go_idle");
    const IDLE_FRAMES: u64 = 4;
    let gone: Vec<Arc<Shadow>> = {
        let mut map = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
        if map.is_empty() {
            return;
        }
        let avail_ram = crate::Graphics::Host::available_physical_ram();
        let idle_ms = crate::Graphics::Host::ram_idle_ms(avail_ram);
        let max_evictions = eviction_cap_for(avail_ram);
        let idle: Vec<(u64, u64)> = map
            .iter()
            .filter(|(_, s)| {
                !s.owned
                    && Arc::strong_count(s) == 1
                    && crate::Graphics::Host::long_ago(
                        s.used.load(Ordering::Relaxed),
                        idle_ms,
                        IDLE_FRAMES,
                    )
                    && crate::Graphics::Host::references(&s.buffer) == 1
            })
            .take(max_evictions)
            .map(|(key, _)| *key)
            .collect();
        idle.into_iter()
            .filter_map(|key| map.remove(&key))
            .collect()
    };
    if !gone.is_empty() {
        let (went, bytes) = (gone.len(), gone.iter().map(|s| s.len).sum::<u64>());
        crate::Graphics::Host::trail(|| {
            format!(
                "sweep: {went} host copies of windows of title memory let go ({} KiB), held by no list and no slot",
                bytes >> 10
            )
        });
    }
    for shadow in gone {
        LET_GO[0].fetch_add(1, Ordering::Relaxed);
        LET_GO[1].fetch_add(shadow.len, Ordering::Relaxed);

        crate::Graphics::Host::retire(shadow);
    }
}

// SAFETY: D3D12 resources are free-threaded; `data` is a persistent mapping

unsafe impl Send for Shadow {}

// SAFETY: as above.
unsafe impl Sync for Shadow {}
