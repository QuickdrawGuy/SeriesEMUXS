use super::*;

pub(in crate::Runtime::Modules::DirectStorage) struct Lanes {
    pub(in crate::Runtime::Modules::DirectStorage) lanes: HashMap<u64, Lane>,
    pub(in crate::Runtime::Modules::DirectStorage) destinations: Destinations::Destinations,
    pub(in crate::Runtime::Modules::DirectStorage) next_id: u64,

    pub(in crate::Runtime::Modules::DirectStorage) next_seq: u64,

    pub(in crate::Runtime::Modules::DirectStorage) staged: u64,
    pub(in crate::Runtime::Modules::DirectStorage) staging: u64,

    pub(in crate::Runtime::Modules::DirectStorage) starved: bool,

    pub(in crate::Runtime::Modules::DirectStorage) finished_waiters: usize,

    pub(in crate::Runtime::Modules::DirectStorage) idle_workers: usize,

    pub(in crate::Runtime::Modules::DirectStorage) clock: [u64; 3],
    pub(in crate::Runtime::Modules::DirectStorage) now: u64,
    pub(in crate::Runtime::Modules::DirectStorage) lane_now: [u64; 3],

    pub(in crate::Runtime::Modules::DirectStorage) lpt: bool,
}

pub(in crate::Runtime::Modules::DirectStorage) struct Lane {
    pub(in crate::Runtime::Modules::DirectStorage) class: usize,
    pub(in crate::Runtime::Modules::DirectStorage) capacity: usize,

    pub(in crate::Runtime::Modules::DirectStorage) clock: u64,

    pub(in crate::Runtime::Modules::DirectStorage) unsubmitted: Vec<Command>,

    pub(in crate::Runtime::Modules::DirectStorage) reads: VecDeque<(u64, Request, Stamp, Option<Destination>)>,
    pub(in crate::Runtime::Modules::DirectStorage) statuses: VecDeque<(u64, Status)>,

    pub(in crate::Runtime::Modules::DirectStorage) running: BTreeMap<u64, Option<(usize, usize)>>,
    pub(in crate::Runtime::Modules::DirectStorage) failures: BTreeMap<u64, HRESULT>,
    pub(in crate::Runtime::Modules::DirectStorage) closed: bool,
}

// SAFETY: requests point into title memory and our own objects, which stay

unsafe impl Send for Lane {}

pub(in crate::Runtime::Modules::DirectStorage) struct Job {
    pub(in crate::Runtime::Modules::DirectStorage) lane: u64,
    pub(in crate::Runtime::Modules::DirectStorage) seq: u64,
    pub(in crate::Runtime::Modules::DirectStorage) request: Request,

    pub(in crate::Runtime::Modules::DirectStorage) into: Option<Destination>,
    pub(in crate::Runtime::Modules::DirectStorage) staging: u64,
    pub(in crate::Runtime::Modules::DirectStorage) queued: Stamp,
}

// SAFETY: as for `Lane`.
unsafe impl Send for Job {}

pub(in crate::Runtime::Modules::DirectStorage) fn scheduler() -> Option<&'static Scheduler> {
    static SCHEDULER: OnceLock<Option<Scheduler>> = OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    let scheduler = SCHEDULER
        .get_or_init(|| {
            Some(Scheduler {
                lanes: Mutex::new(Lanes {
                    lanes: HashMap::new(),
                    destinations: Default::default(),
                    next_id: 0,
                    next_seq: 0,
                    staged: 0,
                    staging: staging_override()
                        .unwrap_or_else(|| staging_cap().map_or(STAGING, |c| STAGING.min(c))),
                    starved: false,
                    finished_waiters: 0,
                    idle_workers: 0,
                    clock: [0; 3],
                    now: 0,
                    lane_now: [0; 3],
                    lpt: lpt_batch_sort_enabled(),
                }),
                work: Condvar::new(),
                finished: Condvar::new(),
                workers: AtomicUsize::new(0),
            })
        })
        .as_ref()?;
    STARTED.call_once(|| {
        let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
        // At most half the logical processors: decompression comes in bursts while the world
        // streams, and three quarters of them took the cores the title's own threads run on.
        let default_workers = if is_low_ram_host() {
            (logical / 2).clamp(2, 6)
        } else {
            (logical / 2).clamp(4, 8)
        };
        let workers = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .map(|n| n.clamp(1, 64))
            .unwrap_or(default_workers);
        let priority = Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .map_or(-1, |p| p.clamp(-2, 2));
        let started = (0..workers)
            .filter(|i| {
                std::thread::Builder::new()
                    .name(format!("SeriesEmu-dstorage-{i}"))
                    .spawn(move || work(scheduler, priority))
                    .is_ok()
            })
            .count();
        scheduler.workers.store(started, Ordering::Release);
        tracing::info!(
            workers = started,
            priority,
            low_ram = is_low_ram_host(),
            lpt_sort = lpt_batch_sort_enabled(),
            "dstorage: workers started"
        );
    });
    Some(scheduler)
}

impl Scheduler {
    pub(in crate::Runtime::Modules::DirectStorage) fn lock(&self) -> MutexGuard<'_, Lanes> {
        self.lanes.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(in crate::Runtime::Modules::DirectStorage) fn wake_workers(&self, added: usize, idle: usize) {
        let count = added.min(self.workers.load(Ordering::Acquire)).min(idle);
        for _ in 0..count {
            self.work.notify_one();
        }
    }
}

pub fn use_cache(dir: std::path::PathBuf) {
    Store::open(dir);
}

pub(in crate::Runtime::Modules::DirectStorage) fn work(scheduler: &'static Scheduler, priority: i32) {
    crate::System::Threads::hint_background();
    #[cfg(windows)]
    if priority != 0 {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
        // SAFETY: lowering our own background I/O worker priority so asset

        unsafe { SetThreadPriority(GetCurrentThread(), priority) };
    }
    let mut lanes = scheduler.lock();
    loop {
        let Some(mut job) = lanes.start() else {
            lanes.idle_workers += 1;
            let (guard, timeout) = scheduler
                .work
                .wait_timeout(lanes, Duration::from_secs(30))
                .unwrap_or_else(|e| e.into_inner());
            lanes = guard;
            lanes.idle_workers -= 1;
            if timeout.timed_out() && lanes.staged == 0 {
                drop(lanes);
                BufferPool::drain_idle();
                lanes = scheduler.lock();
            }
            continue;
        };
        drop(lanes);
        Stats::started(job.queued);
        let result = execute(&job.request, job.into.as_ref());

        let staging = if let Some(into) = job.into.take() {
            crate::Graphics::Mips::landed(into, result.is_ok());
            std::mem::take(&mut job.staging)
        } else {
            0
        };
        Stats::finished(&job.request, *result.as_ref().unwrap_or(&Served::Failed));
        lanes = scheduler.lock();
        let wake_staged = staging > 0 && lanes.release_staged(staging);
        lanes.finish(&job, result.map(drop));
        let wake_starved = std::mem::take(&mut lanes.starved);
        let wake_finished = lanes.finished_waiters > 0;
        if wake_staged || wake_starved {
            scheduler.work.notify_all();
        }
        if wake_finished {
            scheduler.finished.notify_all();
        }
    }
}

impl Lanes {
    pub(in crate::Runtime::Modules::DirectStorage) fn start(&mut self) -> Option<Job> {
        let busy = || self.lanes.iter().filter(|(_, l)| !l.reads.is_empty());
        let (_, class) = busy().map(|(_, l)| (self.clock[l.class], l.class)).min()?;
        let (_, _, mut id) = busy()
            .filter(|(_, l)| l.class == class)
            .filter_map(|(&id, l)| Some((l.clock, l.reads.front()?.0, id)))
            .min()?;
        let limit = effective_staging_limit(self.staging);
        let mut staging = staging_bytes(&self.lanes.get(&id)?.reads.front()?.1);
        let mut chosen_class = class;
        if self.staged > 0 && self.staged + staging > limit {
            let bypass = (limit <= (128 << 20))
                .then(|| {
                    self.lanes
                        .iter()
                        .filter_map(|(&cand_id, l)| {
                            let st = staging_bytes(&l.reads.front()?.1);
                            (self.staged + st <= limit).then_some((
                                self.clock[l.class],
                                l.clock,
                                cand_id,
                                l.class,
                                st,
                            ))
                        })
                        .min_by_key(|&(c_clk, l_clk, _, _, _)| (c_clk, l_clk))
                })
                .flatten();
            if let Some((_, _, cand_id, cand_class, cand_staging)) = bypass {
                id = cand_id;
                chosen_class = cand_class;
                staging = cand_staging;
            } else {
                self.starved = true;
                Stats::refused();
                return None;
            }
        }
        let lane = self.lanes.get_mut(&id)?;
        let (seq, request, queued, into) = lane.reads.pop_front()?;
        lane.running.insert(seq, request.address_destination());
        self.staged += staging;
        let size = u64::from(request.destination_size.max(request.source_size)).max(1);
        self.now = self.clock[chosen_class];
        self.clock[chosen_class] += size * COST[chosen_class];
        self.lane_now[chosen_class] = lane.clock;
        lane.clock += size;
        Some(Job {
            lane: id,
            seq,
            request,
            into,
            staging,
            queued,
        })
    }

    pub(in crate::Runtime::Modules::DirectStorage) fn release_staged(&mut self, staging: u64) -> bool {
        if staging == 0 {
            return false;
        }
        self.staged = self.staged.saturating_sub(staging);
        std::mem::take(&mut self.starved)
    }

    pub(in crate::Runtime::Modules::DirectStorage) fn finish(&mut self, job: &Job, result: Result<(), HRESULT>) {
        self.staged = self.staged.saturating_sub(job.staging);
        if let Some(lane) = self.lanes.get_mut(&job.lane) {
            if let Some(dest) = lane.running.remove(&job.seq) {
                self.destinations.remove(dest);
            }
            if let Err(hr) = result {
                lane.failures.insert(job.seq, hr);
            }
            lane.flush();
        }
    }

    pub(in crate::Runtime::Modules::DirectStorage) fn submit(&mut self, id: u64) -> usize {
        let Some(class) = self.lanes.get(&id).map(|l| l.class) else {
            return 0;
        };

        if !self
            .lanes
            .values()
            .any(|l| l.class == class && !l.reads.is_empty())
        {
            self.clock[class] = self.clock[class].max(self.now);
        }
        let Some(lane) = self.lanes.get_mut(&id) else {
            return 0;
        };
        if lane.reads.is_empty() {
            lane.clock = lane.clock.max(self.lane_now[class]);
        }
        let now = Stamp::now();
        let lpt = self.lpt;
        let sort_segment = |reads: &mut VecDeque<(u64, Request, Stamp, Option<Destination>)>,
                            from: usize| {
            if lpt && reads.len() - from > 1 {
                let slice = reads.make_contiguous();
                slice[from..].sort_by_key(|(_, r, _, _)| std::cmp::Reverse(read_cost(r)));
            }
        };
        let next_seq = &mut self.next_seq;
        let before = lane.reads.len();
        let mut from = before;
        for command in lane.unsubmitted.drain(..) {
            let seq = *next_seq;
            *next_seq += 1;
            match command {
                Command::Read(request, into) => lane.reads.push_back((seq, request, now, into)),
                Command::Status(mut status) => {
                    sort_segment(&mut lane.reads, from);
                    from = lane.reads.len();
                    status.submitted = now;
                    lane.statuses.push_back((seq, status));
                }
            }
        }
        sort_segment(&mut lane.reads, from);
        let added = lane.reads.len() - before;
        lane.flush();
        Stats::depth(self.lanes.values().map(|l| l.reads.len()).sum());
        added
    }
}

impl Lane {
    pub(in crate::Runtime::Modules::DirectStorage) fn new(priority: i8, capacity: u16) -> Lane {
        Lane {
            class: priority.clamp(-1, 1).wrapping_add(1) as usize,
            capacity: usize::from(capacity),
            clock: 0,
            unsubmitted: Vec::new(),
            reads: VecDeque::new(),
            statuses: VecDeque::new(),
            running: BTreeMap::new(),
            failures: BTreeMap::new(),
            closed: false,
        }
    }

    pub(in crate::Runtime::Modules::DirectStorage) fn entries(&self) -> usize {
        self.unsubmitted.len() + self.reads.len() + self.statuses.len() + self.running.len()
    }

    pub(in crate::Runtime::Modules::DirectStorage) fn flush(&mut self) {
        while let Some(&(seq, _)) = self.statuses.front() {
            let waiting = self.reads.front().map(|r| r.0);
            if waiting
                .into_iter()
                .chain(self.running.first_key_value().map(|r| *r.0))
                .any(|s| s < seq)
            {
                return;
            }
            let Some((_, status)) = self.statuses.pop_front() else {
                return;
            };
            let later = self.failures.split_off(&seq);
            let first = std::mem::replace(&mut self.failures, later)
                .into_values()
                .next();
            status
                .entry()
                .store(first.unwrap_or(S_OK), Ordering::Release);
            Stats::status_written(status.submitted);
        }
    }
}

pub(in crate::Runtime::Modules::DirectStorage) fn staging_bytes(request: &Request) -> u64 {
    let mut bytes = if request.options & MEMORY_SOURCE == 0 {
        u64::from(request.source_size)
    } else {
        0
    };
    if request.options & ZLIB != 0 && request.options & BCPACK != 0 {
        bytes += u64::from(request.intermediate_size);
    }
    bytes
}

pub(in crate::Runtime::Modules::DirectStorage) fn close_lane(id: u64) {
    let Some(scheduler) = scheduler() else {
        return;
    };
    let mut lanes = scheduler.lock();
    let Lanes {
        lanes: queues,
        destinations,
        ..
    } = &mut *lanes;
    let Some(lane) = queues.get_mut(&id) else {
        return;
    };
    lane.closed = true;
    for command in lane.unsubmitted.drain(..) {
        if let Command::Read(r, _) = command {
            destinations.remove(r.address_destination());
        }
    }
    for (_, r, _, _) in lane.reads.drain(..) {
        destinations.remove(r.address_destination());
    }
    lane.statuses.clear();
    while lanes.lanes.get(&id).is_some_and(|l| !l.running.is_empty()) {
        lanes.finished_waiters += 1;
        lanes = scheduler
            .finished
            .wait(lanes)
            .unwrap_or_else(|e| e.into_inner());
        lanes.finished_waiters -= 1;
    }
    lanes.lanes.remove(&id);
    if lanes.finished_waiters > 0 {
        scheduler.finished.notify_all();
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::Runtime::Modules::DirectStorage) struct Request {
    pub(in crate::Runtime::Modules::DirectStorage) options: u64,

    pub(in crate::Runtime::Modules::DirectStorage) destination: *mut c_void,

    pub(in crate::Runtime::Modules::DirectStorage) _page_offset: u64,
    pub(in crate::Runtime::Modules::DirectStorage) destination_size: u32,

    pub(in crate::Runtime::Modules::DirectStorage) source: *const c_void,
    pub(in crate::Runtime::Modules::DirectStorage) offset: u64,
    pub(in crate::Runtime::Modules::DirectStorage) source_size: u32,

    pub(in crate::Runtime::Modules::DirectStorage) intermediate_size: u32,

    pub(in crate::Runtime::Modules::DirectStorage) tag: u64,
    pub(in crate::Runtime::Modules::DirectStorage) name: *const c_char,
}

impl Request {
    pub(in crate::Runtime::Modules::DirectStorage) fn address_destination(&self) -> Option<(usize, usize)> {
        (self.options & PAGE_DESTINATION == 0)
            .then_some((self.destination as usize, self.destination_size as usize))
    }
}

pub fn destination_in_flight(at: usize, len: usize) -> bool {
    let Some(scheduler) = scheduler() else {
        return false;
    };
    scheduler.lock().destinations.meets(at, len)
}

pub(in crate::Runtime::Modules::DirectStorage) const ZLIB: u64 = 1;

pub(in crate::Runtime::Modules::DirectStorage) const BCPACK: u64 = 0xf << 1;

pub(in crate::Runtime::Modules::DirectStorage) const PAGE_DESTINATION: u64 = 1 << 21;

pub(in crate::Runtime::Modules::DirectStorage) const MEMORY_SOURCE: u64 = 1 << 22;

pub(in crate::Runtime::Modules::DirectStorage) enum Command {
    Read(Request, Option<Destination>),
    Status(Status),
}

pub(in crate::Runtime::Modules::DirectStorage) struct Status {
    pub(in crate::Runtime::Modules::DirectStorage) array: Array,
    pub(in crate::Runtime::Modules::DirectStorage) index: u32,

    pub(in crate::Runtime::Modules::DirectStorage) submitted: Stamp,
}

impl Drop for Status {
    fn drop(&mut self) {
        release(self.array);
    }
}

impl Status {
    pub(in crate::Runtime::Modules::DirectStorage) fn entry(&self) -> &AtomicI32 {
        // SAFETY: we hold a reference; the index was checked when enqueued.
        &unsafe { &*self.array }.state.entries[self.index as usize]
    }
}

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn enqueue_request(this: QueueRef, request: *const Request) {
    // SAFETY: the title passes its request (null tolerated).
    let Some(&request) = (unsafe { request.as_ref() }) else {
        return;
    };
    let into = request
        .address_destination()
        .map(|(at, len)| crate::Graphics::Mips::destination(at, len));
    queue(this, Command::Read(request, into));
}

pub(in crate::Runtime::Modules::DirectStorage) extern "system" fn enqueue_status(this: QueueRef, array: Array, index: u32) {
    // SAFETY: the title passes an array we created (null tolerated).
    let Some(entries) = (unsafe { array.as_ref() }).map(|a| &a.state.entries) else {
        return;
    };
    let Some(entry) = entries.get(index as usize) else {
        tracing::warn!(index, "dstorage: status entry out of range");
        return;
    };
    entry.store(E_PENDING, Ordering::Release);
    add_ref_instance(array);
    queue(
        this,
        Command::Status(Status {
            array,
            index,
            submitted: Stamp::now(),
        }),
    );
}
