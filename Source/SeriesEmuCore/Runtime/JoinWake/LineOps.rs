use super::*;

pub(in crate::Runtime::JoinWake) fn take() -> [u64; N] {
    [
        C.joins.load(Relaxed),
        C.queued0.load(Relaxed),
        C.queued_any.load(Relaxed),
        C.could_help.load(Relaxed),
        C.wake_calls.load(Relaxed),
        C.woken[0].load(Relaxed),
        C.woken[1].load(Relaxed),
        C.woken_spill.load(Relaxed),
        C.would_wake.load(Relaxed),
        C.under_woke.load(Relaxed),
        C.over_woke.load(Relaxed),
        C.under_not.load(Relaxed),
        C.over_not.load(Relaxed),
        C.ticks.load(Relaxed),
        C.ended.load(Relaxed),
        C.bad_pool.load(Relaxed),
        C.bad_link.load(Relaxed),
        C.nested.load(Relaxed),
        C.before_main.load(Relaxed),
    ]
}

pub(in crate::Runtime::JoinWake) fn line(d: &[u64], when: &str, longest: Option<u64>) {
    let tpms = ticks_ms() as f64;
    let m = mode();
    let mark = MARK_MS.load(Relaxed);
    let wakes = match m {
        Mode::Report => format!("report only: a `1` wake would signal {} workers", d[8]),
        _ => format!(
            "wake calls {}, workers woken {} (pool 0 {}, pool 1 {}, spill to the linked pool {})",
            d[4],
            d[5] + d[6] + d[7],
            d[5],
            d[6],
            d[7]
        ),
    };
    let longest = longest
        .map(|l| format!(", longest {:.1} ms", l as f64 / tpms))
        .unwrap_or_default();
    tracing::info!(
        "join wake (join wake={}, mark {mark} ms){when}: main-thread joins with the graph not done {} (pool 0 had queued jobs at the \
         start in {}, any of pools 0/1 in {}, queued while a worker's flag was clear in {} = a wake could help); {wakes}; joins ended under \
         {mark} ms {} / over {} (with a wake {} / {}, without {} / {}), mean {:.2} ms{longest}; MUST BE ZERO: pool not as made at a join {}, \
         linked pool unknown {}, join opened inside another {}; joins before the main thread was known {}",
        m.text(),
        d[0],
        d[1],
        d[2],
        d[3],
        d[9] + d[11],
        d[10] + d[12],
        d[9],
        d[10],
        d[11],
        d[12],
        if d[14] > 0 {
            d[13] as f64 / d[14] as f64 / tpms
        } else {
            0.0
        },
        d[15],
        d[16],
        d[17],
        d[18],
    );
}

/// The summary since the start; nothing when off.
pub fn at_exit() {
    if !active() {
        return;
    }
    line(
        &take(),
        ": summary at exit (since the start)",
        Some(C.longest.load(Relaxed)),
    );
}


/// `TaskGraph_WaitAndReset` (0x145098940): its entry, hooked.
pub(in crate::Runtime::JoinWake) const WAIT_RESET: usize = 0x0509_8940;

pub(in crate::Runtime::JoinWake) const WAIT_RESET_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x20];

pub(in crate::Runtime::JoinWake) static TPMS: AtomicU64 = AtomicU64::new(1);

pub(in crate::Runtime::JoinWake) fn tsc() -> u64 {
    // SAFETY: RDTSC has no preconditions on x86_64.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// Ticks of [`tsc`] a millisecond (calibrated at install; 1 before).
pub(in crate::Runtime::JoinWake) fn ticks_per_ms() -> u64 {
    TPMS.load(Relaxed)
}

/// The calling thread below normal priority (our report thread).
pub(in crate::Runtime::JoinWake) fn below_normal() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    // SAFETY: the pseudo handle of this thread.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// Our part of a hook body: a panic is said and the default stands for it
/// (the title's code runs on as without the hook).
pub(in crate::Runtime::JoinWake) fn guard<R: Default>(name: &'static str, f: impl FnOnce() -> R) -> R {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => {
            static SAID: AtomicU64 = AtomicU64::new(0);
            if SAID.fetch_add(1, Relaxed) < 4 {
                tracing::error!("{name}: our part panicked; the title's code goes on as without it");
            }
            R::default()
        }
    }
}

/// The entry of `TaskGraph_WaitAndReset` (rcx = the graph).
pub(in crate::Runtime::JoinWake) unsafe extern "C" fn wait_entered(regs: *mut Regs) {
    if !active() {
        return;
    }
    let t = tsc();
    // SAFETY: `callhook`'s saved registers.
    let (graph, ret) = unsafe { ((*regs).rcx, (*regs).ret) };
    if graph == 0 {
        return;
    }
    // SAFETY: the graph the title is about to read +0x48 of; +0xb0 is in
    // the same object (graphs are 0x5b8 bytes and more).
    let (count, nodes) = unsafe {
        (
            ((graph + 0x48) as *const u32).read_volatile(),
            ((graph + 0xb0) as *const u32).read_volatile(),
        )
    };
    let ret_off = ret.wrapping_sub(BASE.load(Relaxed) as u64);
    entered(graph, ret_off, count, nodes, t);
}

/// Places the join wake on the mapped title image at `base` (no title
/// thread runs yet): checks every place byte for byte; refuses (and says
/// so) for an image that is not the known build.
///
/// # Safety
/// `base` is the mapped title image and no title code runs yet.
pub unsafe fn install(base: usize) {
    let wake = requested();
    if wake == Mode::Off {
        return;
    }
    // `tsc` ticks a millisecond.
    let (t0, i0) = (tsc(), std::time::Instant::now());
    std::thread::sleep(Duration::from_millis(20));
    let ms = (i0.elapsed().as_secs_f64() * 1000.0).max(1.0);
    TPMS.store(((tsc() - t0) as f64 / ms).max(1.0) as u64, Relaxed);
    // SAFETY: the caller's promise.
    unsafe {
        verify_pools(base);
        if !setup(base, wake) {
            return;
        }
        if let Err(e) = CallHook::hook_entry(base + WAIT_RESET, &WAIT_RESET_PROLOGUE, wait_entered) {
            ACTIVE.store(false, Relaxed);
            let text = format!(
                "join wake: refused: TaskGraph_WaitAndReset entry not hooked ({e}); the join's end hook stays and counts nothing"
            );
            eprintln!("{text}");
            tracing::warn!("{text}");
        }
    }
}
