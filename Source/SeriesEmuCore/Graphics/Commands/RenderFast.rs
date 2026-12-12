//! Draw-state descriptor table caching.

pub(crate) use table_cache::{Cached, Fast, heap_table, heap_table_fill};

/// Draw-state fast-path cache for resolved descriptor table GPU addresses.
pub(crate) mod table_cache {
    use std::cell::Cell;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    /// Reports whether descriptor table caching is active.
    #[inline(always)]
    pub(crate) fn on() -> bool {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        *ENABLED.get_or_init(init_flag)
    }

    #[cold]
    #[inline(never)]
    fn init_flag() -> bool {
        let enabled = !Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(
            |v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"),
        );
        tracing::info!(enabled, "descriptor table fast-path initialized");
        enabled
    }

    /// Decision returned by [`heap_table`] before performing a full table resolution.
    #[derive(Clone, Copy)]
    pub(crate) enum Fast {
        /// Perform a full lookup; carries any cached GPU address for post-lookup verification.
        Ask(Option<u64>),
        /// Cache hit verified; use this GPU address directly.
        Answer(u64),
    }

    /// Per-slot cached binding record: `(list_id, [heap_0, heap_1], resolved_gpu_addr)`.
    pub(crate) type Cached = (u64, [usize; 2], u64);

    static MISMATCH_COUNT: AtomicU64 = AtomicU64::new(0);

    thread_local! {
        static AUDIT_TICK: Cell<u8> = const { Cell::new(0) };
    }

    /// Checks whether `cached` matches the current `(id, heaps)` binding.
    /// Periodically forces a full lookup (1 in 256 hits) to audit cache coherence.
    #[inline(always)]
    pub(crate) fn heap_table(cached: &Cached, id: u64, heaps: [usize; 2]) -> Fast {
        if !on() {
            return Fast::Ask(None);
        }

        let diff = (cached.0 ^ id)
            | ((cached.1[0] ^ heaps[0]) as u64)
            | ((cached.1[1] ^ heaps[1]) as u64);

        if diff == 0 && cached.2 != 0 {
            let audit_due = AUDIT_TICK.with(|tick| {
                let next = tick.get().wrapping_add(1);
                tick.set(next);
                next == 0
            });
            if !audit_due {
                return Fast::Answer(cached.2);
            }
            return Fast::Ask(Some(cached.2));
        }

        Fast::Ask(None)
    }

    /// Records the resolved `gpu` address into `slot` and logs an error if a sampled
    /// cache hit diverged from the authoritative lookup.
    #[inline(always)]
    pub(crate) fn heap_table_fill(
        slot: &mut Cached,
        fast: Fast,
        id: u64,
        heaps: [usize; 2],
        gpu: u64,
    ) {
        let Fast::Ask(expected) = fast else { return };
        if !on() {
            return;
        }
        if let Some(prev_gpu) = expected
            && prev_gpu != gpu
        {
            log_coherence_mismatch(id, prev_gpu, gpu);
        }
        *slot = (id, heaps, gpu);
    }

    #[cold]
    #[inline(never)]
    fn log_coherence_mismatch(id: u64, expected_gpu: u64, actual_gpu: u64) {
        if MISMATCH_COUNT.fetch_add(1, Relaxed) < 8 {
            tracing::error!(
                id,
                cached_addr = format_args!("{expected_gpu:#x}"),
                resolved_addr = format_args!("{actual_gpu:#x}"),
                "descriptor table cache coherence failure: cached address does not match lookup"
            );
        }
    }
}
