use super::*;

use std::mem::MaybeUninit;

/// Stack-backed overlay buffer that avoids per-frame heap allocations for typical
/// multi-plane presents while spilling to a `Vec` if more than `N` overlays appear.
enum OverlayBuf<T, const N: usize> {
    Inline {
        data: [MaybeUninit<T>; N],
        len: usize,
    },
    Heap(Vec<T>),
}

impl<T, const N: usize> OverlayBuf<T, N> {
    #[inline]
    fn new() -> Self {
        Self::Inline {
            data: [const { MaybeUninit::uninit() }; N],
            len: 0,
        }
    }

    #[inline]
    fn push(&mut self, value: T) {
        match self {
            Self::Inline { data, len } if *len < N => {
                data[*len].write(value);
                *len += 1;
            }
            Self::Inline { data, len } => {
                let mut vec = Vec::with_capacity(N.saturating_mul(2).max(1));
                let count = *len;
                *len = 0;
                for slot in &mut data[..count] {
                    // SAFETY: `data[..count]` were initialized before `*len` was cleared.
                    vec.push(unsafe { slot.assume_init_read() });
                }
                vec.push(value);
                *self = Self::Heap(vec);
            }
            Self::Heap(vec) => vec.push(value),
        }
    }

    #[inline]
    fn as_slice(&self) -> &[T] {
        match self {
            Self::Inline { data, len } => {
                // SAFETY: `data[..*len]` are initialized and `MaybeUninit<T>` has identical layout to `T`.
                unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<T>(), *len) }
            }
            Self::Heap(vec) => vec.as_slice(),
        }
    }
}

impl<T, const N: usize> Drop for OverlayBuf<T, N> {
    #[inline]
    fn drop(&mut self) {
        if let Self::Inline { data, len } = self {
            let count = *len;
            *len = 0;
            for slot in &mut data[..count] {
                // SAFETY: `data[..count]` were initialized and have not yet been dropped.
                unsafe { slot.assume_init_drop() };
            }
        }
    }
}

pub(in crate::Graphics::Commands::Queue) fn present_now(resources: &[This]) -> HRESULT {
    if crate::Graphics::Host::late() {
        release_held(false, Releaser::Present);
    }
    release_held(true, Releaser::Present);

    let frame = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
    crate::Graphics::Capture::frame_drew(frame, crate::Graphics::Draw::drawn());

    if let Some(&primary) = resources.first()
        && !primary.is_null()
        && let Some(host) = crate::Graphics::Host::host()
        && let Some((texture, _)) = crate::Graphics::Resource::host_side(primary)
    {
        let mut overlays = OverlayBuf::<_, 4>::new();
        for &overlay in &resources[1..] {
            if !overlay.is_null()
                && let Some(copy) = crate::Graphics::Resource::host_copy(overlay)
            {
                overlays.push(copy);
            }
        }

        let reflex = crate::Graphics::Reflex::present_begin();
        let _ = host.present(&texture, overlays.as_slice(), frame);
        crate::Graphics::Reflex::present_end(reflex);
    }

    if let Some(hook) = ON_PRESENT.get() {
        hook();
    }

    crate::Profiling::frame_mark();
    S_OK
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn suspend(_: This) -> HRESULT {
    crate::Graphics::Host::settle_for_suspend();
    S_OK
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn resume(_: This) -> HRESULT {
    S_OK
}

pub(in crate::Graphics::Commands::Queue) extern "system" fn desc(this: This, out: *mut QueueDesc) {
    if !out.is_null() {
        // SAFETY: `out` is verified non-null and sized for `QueueDesc` by the COM contract.
        unsafe { out.write(queue(this).desc) };
    }
}

pub(in crate::Graphics::Commands::Queue) const METHODS: [(usize, *const ()); 16] = [
    (0, query as *const ()),
    (2, release as *const ()),
    (7, ComObjects::parent_device as *const ()),
    (10, execute as *const ()),
    (11, marker as *const ()),
    (12, marker as *const ()),
    (13, marker as *const ()),
    (14, signal as *const ()),
    (15, wait as *const ()),
    (16, timestamp_frequency as *const ()),
    (21, suspend as *const ()),
    (22, resume as *const ()),
    (26, desc as *const ()),
    (30, present as *const ()),
    (33, execute_x as *const ()),
    (32, signal2_x as *const ()),
];

pub(in crate::Graphics::Commands::Queue) const fn newer_slot(slot: usize) -> usize {
    if slot >= 14 { slot + 2 } else { slot }
}

pub(in crate::Graphics::Commands::Queue) const fn queue_table(newer: bool) -> [*const (); 38] {
    let mut table = ComObjects::d3d12_object(ComObjects::missing_table::<QUEUE, 38>());
    let mut idx = 0;
    while idx < METHODS.len() {
        let (slot, method) = METHODS[idx];
        table[if newer { newer_slot(slot) } else { slot }] = method;
        idx += 1;
    }
    table
}

pub(in crate::Graphics::Commands::Queue) static FUNCTIONS: Table<38> = Table(queue_table(false));

pub(in crate::Graphics::Commands::Queue) static NEWER_FUNCTIONS: Table<38> =
    Table(queue_table(true));