use crate::Profiling::Zone;
use std::cell::RefCell;

#[derive(Clone, Copy)]
pub(crate) enum Place {
    Lock,

    Plan,

    Blocked,

    Sweep,

    Begin,

    AskOnce,

    Steps,

    Preludes,

    Flush,

    Snapshots,
    #[allow(dead_code)]
    PiecesSend,
    TextureSend,
    SmallSend,
    CardBefore,

    Execute,

    After,

    Sync,

    Queue,

    Join,

    Most,

    Land,

    Release,

    Present,

    Signal,

    Wait,

    FrameWait,
}

impl Place {
    /// One slot per place in the per-submission timing table ([`cpu_report`]).
    const COUNT: usize = 32;

    fn slot(self) -> usize {
        use Place::*;
        match self {
            Lock => 0,
            Plan => 1,
            Blocked => 2,
            Sweep => 3,
            Begin => 4,
            AskOnce => 5,
            Steps => 6,
            Preludes => 7,
            Flush => 8,
            Snapshots => 9,
            PiecesSend => 10,
            TextureSend => 11,
            SmallSend => 12,
            CardBefore => 13,
            Execute => 14,
            After => 15,
            Sync => 16,
            Queue => 17,
            Join => 18,
            Most => 19,
            Land => 20,
            Release => 21,
            Present => 22,
            Signal => 23,
            Wait => 24,
            FrameWait => 25,
        }
    }

    fn name(self) -> &'static str {
        use Place::*;
        match self {
            Lock => "lock",
            Plan => "plan",
            Blocked => "blocked",
            Sweep => "sweep",
            Begin => "begin",
            AskOnce => "ask_once",
            Steps => "steps/copies",
            Preludes => "preludes",
            Flush => "flush",
            Snapshots => "snapshots",
            PiecesSend => "pieces_send",
            TextureSend => "texture_send",
            SmallSend => "small_send",
            CardBefore => "card_before",
            Execute => "execute",
            After => "after",
            Sync => "sync",
            Queue => "app queue",
            Join => "join",
            Most => "most",
            Land => "land",
            Release => "release",
            Present => "present",
            Signal => "signal",
            Wait => "wait",
            FrameWait => "frame_wait",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Landings,

    Lock,

    Host,
}

thread_local! {

    static STAGE: RefCell<Option<Zone>> = const { RefCell::new(None) };

    /// The submission phase this thread is in and since when (always on:
    /// two clock reads a phase, [`report`]).
    static TIMED: std::cell::Cell<Option<(usize, std::time::Instant)>> =
        const { std::cell::Cell::new(None) };
}

/// Time spent in each phase of a submission, every submission, in ns.
static PHASE_NS: [std::sync::atomic::AtomicU64; Place::COUNT] =
    [const { std::sync::atomic::AtomicU64::new(0) }; Place::COUNT];
static SUBMISSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

const PLACES: [Place; 26] = {
    use Place::*;
    [
        Lock, Plan, Blocked, Sweep, Begin, AskOnce, Steps, Preludes, Flush, Snapshots,
        PiecesSend, TextureSend, SmallSend, CardBefore, Execute, After, Sync, Queue, Join, Most,
        Land, Release, Present, Signal, Wait, FrameWait,
    ]
};

fn timed_switch(next: Option<usize>) {
    let now = std::time::Instant::now();
    if let Some((slot, since)) = TIMED.replace(next.map(|n| (n, now))) {
        let ns = u64::try_from(now.duration_since(since).as_nanos()).unwrap_or(u64::MAX);
        PHASE_NS[slot].fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Parts of the two heaviest phases (texture_send, small_send), timed on their
/// own so the report says which of their steps the time goes to.
pub(crate) const PARTS: [&str; 10] = [
    "tex.mips",
    "tex.drain",
    "tex.due",
    "tex.linger",
    "small.pieces",
    "small.owned",
    "small.heap",
    "small.copy",
    "small.readback",
    "small.signal",
];
static PART_NS: [std::sync::atomic::AtomicU64; PARTS.len()] =
    [const { std::sync::atomic::AtomicU64::new(0) }; PARTS.len()];
static PART_N: [std::sync::atomic::AtomicU64; PARTS.len()] =
    [const { std::sync::atomic::AtomicU64::new(0) }; PARTS.len()];

#[must_use]
pub(crate) struct Part(usize, std::time::Instant);

pub(crate) fn part(i: usize) -> Part {
    Part(i, std::time::Instant::now())
}

impl Drop for Part {
    fn drop(&mut self) {
        let ns = u64::try_from(self.1.elapsed().as_nanos()).unwrap_or(u64::MAX);
        PART_NS[self.0].fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
        PART_N[self.0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Where a submission's time went, per frame, the heaviest phases first.
pub(crate) fn report(frames: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    if frames <= 0.0 {
        return;
    }
    let submissions = SUBMISSIONS.swap(0, Relaxed);
    let mut by: Vec<(f64, &'static str)> = PLACES
        .iter()
        .map(|p| (PHASE_NS[p.slot()].swap(0, Relaxed) as f64 / 1e6 / frames, p.name()))
        .filter(|(ms, _)| *ms >= 0.01)
        .collect();
    by.sort_by(|a, b| b.0.total_cmp(&a.0));
    let total: f64 = by.iter().map(|b| b.0).sum();
    tracing::info!(
        "submissions: {:.1} a frame, {total:.2} ms a frame inside them: {}",
        submissions as f64 / frames,
        by.iter()
            .map(|(ms, name)| format!("{name} {ms:.2}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let parts: Vec<String> = PARTS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let ms = PART_NS[i].swap(0, Relaxed) as f64 / 1e6 / frames;
            let n = PART_N[i].swap(0, Relaxed) as f64 / frames;
            (ms, n, name)
        })
        .filter(|(ms, ..)| *ms >= 0.01)
        .map(|(ms, n, name)| format!("{name} {ms:.2} ({n:.0}x)"))
        .collect();
    tracing::info!(
        "submissions a frame by how they went: {}",
        crate::Graphics::Queue::async_report(frames)
    );
    tracing::info!(
        "submissions, their sends' parts in ms a frame: {}; driver calls inside them {:.2} ms ({:.0}x); by thread {}",
        parts.join(", "),
        HOST_NS.swap(0, Relaxed) as f64 / 1e6 / frames,
        HOST_N.swap(0, Relaxed) as f64 / frames,
        {
            let mut by = BY_THREAD.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&(tid, _)) = by.iter().max_by_key(|(_, ns)| *ns) {
                BUSIEST_TID.store(tid, Relaxed);
            }
            let mut ms: Vec<f64> = by.iter().map(|(_, ns)| *ns as f64 / 1e6 / frames).collect();
            by.clear();
            ms.sort_by(|a, b| b.total_cmp(a));
            ms.iter().map(|m| format!("{m:.1}")).collect::<Vec<_>>().join("/")
        },
    );
}

fn of(place: Place) -> Zone {
    use crate::Profiling::location as at;
    if !crate::Profiling::connected() {
        return Zone::off();
    }
    Zone::at(match place {
        Place::Lock => at!("submit: the submission lock"),
        Place::Plan => at!("submit: plan_card_order"),
        Place::Blocked => at!("submit: late_blocked"),
        Place::Sweep => at!("submit: sweep"),
        Place::Begin => at!("submit: make_waiting"),
        Place::AskOnce => at!("submit: the write-watch asking"),
        Place::Steps => at!("submit: steps (copies, refreshes, fills)"),
        Place::Preludes => at!("submit: preludes"),
        Place::Flush => at!("submit: flushes"),
        Place::Snapshots => at!("submit: snapshots"),
        Place::PiecesSend => at!("submit: pieces_send"),
        Place::TextureSend => at!("submit: texture_send"),
        Place::SmallSend => at!("submit: small_send"),
        Place::CardBefore => at!("submit: card_before"),
        Place::Execute => at!("submit: execute and signal"),
        Place::After => at!("submit: after the send"),
        Place::Sync => at!("submit: waited-for submission"),
        Place::Queue => at!("app ExecuteCommandLists"),
        Place::Join => at!("execute_late: join the line"),
        Place::Most => at!("execute_late: the wait under flight list cap"),
        Place::Land => at!("land: lists reset"),
        Place::Release => at!("release_held"),
        Place::Present => at!("app present"),
        Place::Signal => at!("app queue Signal"),
        Place::Wait => at!("app queue Wait"),
        Place::FrameWait => at!("frame event wait"),
    })
}

#[must_use]
pub(crate) struct Opened {
    zone: Option<Zone>,
    outer: Option<Zone>,
    timed: bool,
}

pub(crate) fn enter(place: Place) -> Opened {
    if !crate::Profiling::ON {
        return Opened {
            zone: None,
            outer: None,
            timed: false,
        };
    }
    let zone = of(place);
    let outer = STAGE.with(|s| s.take());
    Opened {
        zone: Some(zone),
        outer,
        timed: false,
    }
}

pub(crate) fn submission() -> Opened {
    SUBMISSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let timed = TIMED.get().is_none();
    if timed {
        timed_switch(Some(Place::Lock.slot()));
        BEGAN.set(Some(std::time::Instant::now()));
    }
    if !crate::Profiling::ON {
        return Opened {
            zone: None,
            outer: None,
            timed,
        };
    }
    let zone = crate::Profiling::zone!("submission");
    let outer = STAGE.with(|s| s.replace(Some(of(Place::Lock))));
    Opened {
        zone: Some(zone),
        outer,
        timed,
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        if self.timed {
            timed_switch(None);
            if let Some(began) = BEGAN.take() {
                let ns = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
                // SAFETY: a plain query.
                let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
                let mut by = BY_THREAD.lock().unwrap_or_else(|e| e.into_inner());
                match by.iter_mut().find(|(t, _)| *t == id) {
                    Some(slot) => slot.1 += ns,
                    None => by.push((id, ns)),
                }
            }
        }
        if !crate::Profiling::ON {
            return;
        }

        drop(STAGE.with(|s| s.take()));
        drop(self.zone.take());
        let outer = self.outer.take();
        STAGE.with(|s| *s.borrow_mut() = outer);
    }
}

pub(crate) fn to(place: Place) {
    if TIMED.get().is_some() {
        timed_switch(Some(place.slot()));
    }
    if !crate::Profiling::ON {
        return;
    }
    drop(STAGE.with(|s| s.take()));
    let next = of(place);
    STAGE.with(|s| *s.borrow_mut() = Some(next));
}

pub(crate) fn within(kind: Kind) -> Zone {
    use crate::Profiling::location as at;
    if !crate::Profiling::connected() {
        return Zone::off();
    }
    Zone::at(match kind {
        Kind::Landings => at!("wait: landings or the card"),
        Kind::Lock => at!("wait: the submission lock"),
        Kind::Host => at!("host call"),
    })
}

pub(crate) fn host<R>(f: impl FnOnce() -> R) -> R {
    let _host = within(Kind::Host);
    // Inside a submission: how much of its time is the driver's (list
    // closes, executions, signals), apart from ours.
    if TIMED.get().is_none() {
        return f();
    }
    let began = std::time::Instant::now();
    let out = f();
    let ns = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    HOST_NS.fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
    HOST_N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    out
}

/// Submission time by the thread that ran it, to tell whether one thread
/// carries them all (and so sets the pace).
static BY_THREAD: std::sync::Mutex<Vec<(u32, u64)>> = std::sync::Mutex::new(Vec::new());

/// The thread that spent the most time in submissions over the last report
/// (profile submit follows it).
pub(crate) static BUSIEST_TID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

thread_local! {
    static BEGAN: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

static HOST_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static HOST_N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
