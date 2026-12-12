use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, Once};

use windows::Win32::Graphics::Direct3D12::*;

pub(crate) const DIRECT: usize = 0;
pub(crate) const COPY: usize = 1;
const KINDS: [D3D12_COMMAND_LIST_TYPE; 2] =
    [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COPY];

struct Pooled {
    allocator: ID3D12CommandAllocator,
    kind: usize,
    state: Mutex<State>,
}

// SAFETY: D3D12 allocators may be used from any thread; every use of this

unsafe impl Send for Pooled {}
// SAFETY: as above.
unsafe impl Sync for Pooled {}

#[derive(Default)]
struct State {
    leases: u32,

    recording: bool,

    taken: bool,

    frame: u64,
}

impl Drop for Pooled {
    fn drop(&mut self) {
        COUNTS[ALIVE].fetch_sub(1, Relaxed);
    }
}

pub(crate) struct Lease {
    pooled: Arc<Pooled>,

    recording: AtomicBool,
}

impl Lease {
    pub(crate) fn closed(&self) {
        if self.recording.swap(false, Relaxed) {
            lock(&self.pooled).recording = false;
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = lock(&self.pooled);
        if *self.recording.get_mut() {
            state.recording = false;
        }
        state.leases -= 1;
        if state.leases == 0 && !state.taken {
            drop(state);
            free(self.pooled.clone());
        }
    }
}

fn lock(pooled: &Pooled) -> std::sync::MutexGuard<'_, State> {
    pooled.state.lock().unwrap_or_else(|e| e.into_inner())
}

static FREE: Mutex<[Vec<Arc<Pooled>>; 2]> = Mutex::new([Vec::new(), Vec::new()]);

static TO_RESET: (Mutex<[Vec<Arc<Pooled>>; 2]>, Condvar) =
    (Mutex::new([Vec::new(), Vec::new()]), Condvar::new());
static RESET_STARTED: Once = Once::new();

fn reset_one(pooled: &Pooled) {
    // SAFETY: every list recorded from it since its reset gave its lease

    if let Err(e) = unsafe { pooled.allocator.Reset() } {
        crate::Graphics::Host::fail(format_args!("a command allocator did not reset ({e})"));
    }
    COUNTS[RESET].fetch_add(1, Relaxed);
}

fn ensure_reset_worker() {
    RESET_STARTED.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("SeriesEmu-alloc-reset".into())
            .spawn(|| {
                let (lock, cv) = &TO_RESET;
                loop {
                    let batches = {
                        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while q[DIRECT].is_empty() && q[COPY].is_empty() {
                            q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                        [std::mem::take(&mut q[DIRECT]), std::mem::take(&mut q[COPY])]
                    };
                    let _zone = crate::Profiling::zone!("allocators: background reset");
                    let mut ready: [Vec<Arc<Pooled>>; 2] = [Vec::new(), Vec::new()];
                    for (kind, batch) in batches.into_iter().enumerate() {
                        ready[kind].reserve(batch.len());
                        for pooled in batch {
                            reset_one(&pooled);
                            ready[kind].push(pooled);
                        }
                    }
                    const MAX_IDLE_DIRECT: usize = 12;
                    const MAX_IDLE_COPY: usize = 6;
                    let mut free = FREE.lock().unwrap_or_else(|e| e.into_inner());
                    free[DIRECT].extend(ready[DIRECT].drain(..));
                    if free[DIRECT].len() > MAX_IDLE_DIRECT {
                        free[DIRECT].truncate(MAX_IDLE_DIRECT);
                    }
                    free[COPY].extend(ready[COPY].drain(..));
                    if free[COPY].len() > MAX_IDLE_COPY {
                        free[COPY].truncate(MAX_IDLE_COPY);
                    }
                }
            });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "allocators: could not start SeriesEmu-alloc-reset thread");
        }
    });
}

fn free(pooled: Arc<Pooled>) {
    ensure_reset_worker();
    let kind = pooled.kind;
    let (lock, cv) = &TO_RESET;
    lock.lock().unwrap_or_else(|e| e.into_inner())[kind].push(pooled);
    cv.notify_one();
}

struct Taken {
    frame: u64,
    by_kind: [Vec<Arc<Pooled>>; 2],
}

impl Taken {
    fn let_go(&mut self) {
        for kind in &mut self.by_kind {
            for pooled in kind.drain(..) {
                let mut state = lock(&pooled);
                state.taken = false;
                if state.leases == 0 {
                    drop(state);
                    free(pooled);
                }
            }
        }
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.let_go();
    }
}

thread_local! {
    static TAKEN: RefCell<Taken> = const { RefCell::new(Taken { frame: 0, by_kind: [Vec::new(), Vec::new()] }) };
}

fn open_with<T>(
    kind: usize,
    with: impl FnOnce(&ID3D12CommandAllocator) -> windows::core::Result<T>,
) -> windows::core::Result<(Lease, T)> {
    let frame = crate::Graphics::Queue::presented();
    let pooled = TAKEN
        .try_with(|taken| -> windows::core::Result<Arc<Pooled>> {
            let mut taken = taken.borrow_mut();
            if taken.frame != frame {
                taken.let_go();
                taken.frame = frame;
            }
            let found = taken.by_kind[kind]
                .iter()
                .find(|p| claim(p, frame))
                .cloned();
            match found {
                Some(p) => Ok(p),
                None => {
                    let p = take(kind, true)?;
                    claim(&p, frame);
                    taken.by_kind[kind].push(p.clone());
                    Ok(p)
                }
            }
        })
        .unwrap_or_else(|_| {
            let p = take(kind, false)?;
            claim(&p, frame);
            Ok(p)
        })?;
    let lease = Lease {
        pooled,
        recording: AtomicBool::new(true),
    };
    COUNTS[LISTS].fetch_add(1, Relaxed);
    let made = with(&lease.pooled.allocator)?;
    Ok((lease, made))
}

fn claim(pooled: &Pooled, frame: u64) -> bool {
    let mut state = lock(pooled);
    if state.recording {
        return false;
    }
    state.recording = true;
    state.leases += 1;
    if state.frame != frame {
        state.frame = frame;
        COUNTS[USED].fetch_add(1, Relaxed);
    }
    true
}

fn take(kind: usize, taken: bool) -> windows::core::Result<Arc<Pooled>> {
    let kept = FREE.lock().unwrap_or_else(|e| e.into_inner())[kind].pop();
    let pooled = match kept {
        Some(p) => p,
        None => {
            let pending = TO_RESET.0.lock().unwrap_or_else(|e| e.into_inner())[kind].pop();
            if let Some(p) = pending {
                reset_one(&p);
                p
            } else {
                let Some(host) = crate::Graphics::Host::host() else {
                    return Err(windows::core::Error::empty());
                };
                crate::Graphics::Made::at(
                    if kind == COPY {
                        "copy command allocator"
                    } else {
                        "command allocator"
                    },
                    0,
                );
                // SAFETY: plain object creation.
                let allocator: ID3D12CommandAllocator =
                    unsafe { host.device.CreateCommandAllocator(KINDS[kind]) }?;
                COUNTS[ALIVE].fetch_add(1, Relaxed);
                Arc::new(Pooled {
                    allocator,
                    kind,
                    state: Mutex::default(),
                })
            }
        }
    };
    lock(&pooled).taken = taken;
    Ok(pooled)
}

pub(crate) fn open(kind: usize, list: &ID3D12GraphicsCommandList) -> windows::core::Result<Lease> {
    // SAFETY: a closed list of ours, onto an allocator of its type no other

    open_with(kind, |allocator| unsafe { list.Reset(allocator, None) }).map(|(lease, ())| lease)
}

pub(crate) fn create(
    kind: usize,
    device: &ID3D12Device,
) -> windows::core::Result<(Lease, ID3D12GraphicsCommandList)> {
    // SAFETY: plain object creation, on an allocator of its type no other

    open_with(kind, |allocator| unsafe {
        device.CreateCommandList(0, KINDS[kind], allocator, None)
    })
}

pub(crate) fn closed_list(
    kind: usize,
    device: &ID3D12Device,
) -> windows::core::Result<ID3D12GraphicsCommandList> {
    use windows::core::Interface;
    // SAFETY: plain object creation.
    unsafe {
        device.cast::<ID3D12Device4>()?.CreateCommandList1(
            0,
            KINDS[kind],
            D3D12_COMMAND_LIST_FLAG_NONE,
        )
    }
}

const USED: usize = 0;
const RESET: usize = 1;
const LISTS: usize = 2;
const SKIPPED: usize = 3;
const ALIVE: usize = 4;

static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

pub(crate) fn skipped() {
    COUNTS[SKIPPED].fetch_add(1, Relaxed);
}



pub(crate) fn log(frames: f64) {
    let [used, reset, lists, skipped] =
        [USED, RESET, LISTS, SKIPPED].map(|i| COUNTS[i].swap(0, Relaxed));
    let free = FREE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(Vec::len)
        .sum::<usize>();
    let untouched = "";
    tracing::debug!(
        "command allocators a frame: {:.1} recorded into, {:.1} lists opened on them ({:.1} an allocator), {:.1} reset; \
         {} alive, {free} of them reset and free; host lists not sent as they held nothing {:.1}{untouched}",
        used as f64 / frames,
        lists as f64 / frames,
        lists as f64 / used.max(1) as f64,
        reset as f64 / frames,
        COUNTS[ALIVE].load(Relaxed),
        skipped as f64 / frames,
    );
}
