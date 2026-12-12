use super::*;

pub(in crate::Runtime::Profile) fn report_main(tid: u32) {
    let Some(tot) = MAIN_TOTALS.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    if tot.samples == 0 {
        return;
    }
    let all = tot.samples;
    tracing::info!(
        "profile: MAIN thread [{tid}] {all} samples: {}",
        (0..KINDS)
            .map(|k| format!("{} {:.1}%", KIND_NAMES[k], pct(tot.kinds[k], all)))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let mut v: Vec<_> = tot.entries.iter().collect();
    v.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    tracing::info!(
        "profile: MAIN calls from the title into the emulator/system (inclusive % of main thread, of it waiting): {}",
        v.iter()
            .take(25)
            .map(|(f, (c, w))| format!("{:.1}% (wait {:.1}%) {f}", pct(*c, all), pct(*w, all)))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    let mut v: Vec<_> = tot.inclusive.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1));
    tracing::info!(
        "profile: MAIN emulator functions, inclusive (on the stack): {}",
        v.iter()
            .take(40)
            .map(|(f, c)| format!("{:.1}% {f}", pct(**c, all)))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    let mut v: Vec<_> = tot.inclusive_wait.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1));
    tracing::info!(
        "profile: MAIN emulator functions on the stack while it waits: {}",
        v.iter()
            .take(40)
            .map(|(f, c)| format!("{:.1}% {f}", pct(**c, all)))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    tracing::info!(
        "profile: MAIN emulator functions, self: {}",
        top_fns(&tot.leaf, all, 30)
    );
    let mut v: Vec<_> = tot.sys_via_emu.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1));
    tracing::info!(
        "profile: MAIN system/driver code reached through the emulator: {}",
        v.iter()
            .take(15)
            .map(|(f, c)| format!("{:.1}% {f}", pct(**c, all)))
            .collect::<Vec<_>>()
            .join(" | ")
    );
}

// ---------------------------------------------------------------- processors

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(in crate::Runtime::Profile) struct LpTimes {
    pub(in crate::Runtime::Profile) idle: i64,
    pub(in crate::Runtime::Profile) kernel: i64,
    pub(in crate::Runtime::Profile) user: i64,
    pub(in crate::Runtime::Profile) dpc: i64,
    pub(in crate::Runtime::Profile) interrupt: i64,
    pub(in crate::Runtime::Profile) interrupts: u32,
    pub(in crate::Runtime::Profile) _pad: u32,
}

pub(in crate::Runtime::Profile) fn lp_times() -> Vec<LpTimes> {
    type Query = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;
    let Some(f) = crate::Runtime::Host::function("ntdll.dll", "NtQuerySystemInformation") else {
        return Vec::new();
    };
    // SAFETY: ntdll exports it with this signature.
    let q: Query = unsafe { std::mem::transmute::<usize, Query>(f) };
    let mut v = vec![LpTimes::default(); 256];
    let mut got = 0u32;
    // SAFETY: SystemProcessorPerformanceInformation into a big enough buffer.
    let st = unsafe {
        q(
            8,
            v.as_mut_ptr().cast(),
            (v.len() * size_of::<LpTimes>()) as u32,
            &mut got,
        )
    };
    if st < 0 {
        return Vec::new();
    }
    v.truncate(got as usize / size_of::<LpTimes>());
    v
}

// ---------------------------------------------------------------- GPU engines

/// Windows' "GPU Engine" counters: how busy each engine type was, for this
/// process and for all processes.
pub(in crate::Runtime::Profile) struct GpuCounters {
    pub(in crate::Runtime::Profile) query: isize,
    pub(in crate::Runtime::Profile) ours: isize,
    pub(in crate::Runtime::Profile) all: isize,
}

pub(in crate::Runtime::Profile) fn gpu_counters() -> Option<GpuCounters> {
    use windows_sys::Win32::System::Performance::{PdhAddEnglishCounterW, PdhCollectQueryData, PdhOpenQueryW};
    let pid = unsafe { GetCurrentProcessId() };
    let mut q = 0isize;
    // SAFETY: plain PDH calls with out pointers.
    unsafe {
        if PdhOpenQueryW(std::ptr::null(), 0, &mut q as *mut isize as _) != 0 {
            return None;
        }
        let wide = |s: String| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let ours_path = wide(format!("\\GPU Engine(pid_{pid}_*)\\Utilization Percentage"));
        let all_path = wide("\\GPU Engine(*)\\Utilization Percentage".into());
        let (mut ours, mut all) = (0isize, 0isize);
        if PdhAddEnglishCounterW(q as _, ours_path.as_ptr(), 0, &mut ours as *mut isize as _) != 0 {
            return None;
        }
        PdhAddEnglishCounterW(q as _, all_path.as_ptr(), 0, &mut all as *mut isize as _);
        PdhCollectQueryData(q as _);
        Some(GpuCounters { query: q, ours, all })
    }
}

/// Engine type -> the busiest engine of that type, in %.
pub(in crate::Runtime::Profile) fn gpu_read(counter: isize) -> Vec<(String, f64)> {
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA, PdhGetFormattedCounterArrayW,
    };
    if counter == 0 {
        return Vec::new();
    }
    let (mut size, mut count) = (0u32, 0u32);
    // SAFETY: the size query first, then a buffer of that size.
    unsafe {
        let st = PdhGetFormattedCounterArrayW(counter as _, PDH_FMT_DOUBLE, &mut size, &mut count, std::ptr::null_mut());
        if st != PDH_MORE_DATA || size == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let items = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        if PdhGetFormattedCounterArrayW(counter as _, PDH_FMT_DOUBLE, &mut size, &mut count, items) != 0 {
            return Vec::new();
        }
        // Per (process, engine) instance summed, then the busiest per type.
        let mut per_engine: HashMap<String, f64> = HashMap::new();
        for i in 0..count as usize {
            let it = &*items.add(i);
            if it.FmtValue.CStatus != 0 || it.szName.is_null() {
                continue;
            }
            let mut n = 0;
            while *it.szName.add(n) != 0 {
                n += 1;
            }
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.szName, n));
            // pid_X_luid_..._phys_0_eng_N_engtype_T
            let engine = name
                .find("_luid_")
                .map(|at| name[at..].to_string())
                .unwrap_or(name.clone());
            *per_engine.entry(engine).or_default() += it.FmtValue.Anonymous.doubleValue;
        }
        let mut per_type: HashMap<String, f64> = HashMap::new();
        for (engine, v) in per_engine {
            let t = engine
                .rsplit("engtype_")
                .next()
                .unwrap_or("?")
                .to_string();
            let e = per_type.entry(t).or_default();
            *e = e.max(v);
        }
        let mut v: Vec<_> = per_type.into_iter().filter(|x| x.1 >= 0.5).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v
    }
}

pub(in crate::Runtime::Profile) fn gpu_report(g: &GpuCounters) {
    use windows_sys::Win32::System::Performance::PdhCollectQueryData;
    // SAFETY: our query.
    unsafe { PdhCollectQueryData(g.query as _) };
    let fmt = |v: Vec<(String, f64)>| {
        v.iter()
            .map(|(t, x)| format!("{t} {x:.0}%"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    tracing::info!(
        "profile: GPU engines busy (busiest engine of each type, over the last 5 s): this process: {}; all processes: {}",
        fmt(gpu_read(g.ours)),
        fmt(gpu_read(g.all))
    );
}

// ---------------------------------------------------------------- the loop

pub(in crate::Runtime::Profile) fn run(title_base: usize) {
    let me = unsafe { GetCurrentThreadId() };
    let tname: Vec<u16> = "SeriesEmu profile\0".encode_utf16().collect();
    // SAFETY: names our own thread.
    unsafe { SetThreadDescription(GetCurrentThread(), tname.as_ptr()) };
    init_symbols();
    // SAFETY: a plain high-resolution timer.
    let timer = unsafe {
        CreateWaitableTimerExW(
            std::ptr::null(),
            std::ptr::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS,
        )
    };
    let mut threads: Vec<Th> = Vec::new();
    refresh(&mut threads, me);
    let mut namer = Namer {
        modules: modules(title_base as u64),
        cache: HashMap::new(),
        title_base: title_base as u64,
    };
    let cpu_sets = crate::Runtime::Modules::Placement::query_system_cpu_sets();
    let mut lps_before = lp_times();
    let gpu = gpu_counters();
    let mut ctx: Box<CONTEXT> = Box::new(unsafe { std::mem::zeroed() });
    let mut samples: Vec<(u32, u64)> = Vec::with_capacity(1 << 20);
    let mut stack = vec![0u64; STACK_QWORDS].into_boxed_slice();
    let mut main_tid = 0u32;
    let mut emu_range = namer.range(Kind::Emu);
    let mut title_range = namer.range(Kind::Title);
    let mut since = Instant::now();
    let mut last_refresh = Instant::now();
    let mut ticks = 0u64;
    let exc_before = || {
        [&EXC_ACCESS, &EXC_ILLEGAL, &EXC_PRIV, &EXC_GUARD, &EXC_OTHER].map(|c| c.load(Relaxed))
    };
    let mut exc0 = exc_before();
    loop {
        if timer.is_null() {
            std::thread::sleep(Duration::from_millis(2));
        } else {
            let due: i64 = -TICK_100NS;
            // SAFETY: our timer; relative due time.
            unsafe {
                SetWaitableTimer(timer, &due, 0, None, std::ptr::null(), 0);
                WaitForSingleObject(timer, INFINITE);
            }
        }
        ticks += 1;
        for (i, t) in threads.iter().enumerate() {
            // The followed thread is sampled whether busy or waiting: where
            // it waits is what is asked.
            if !t.sampled && !t.title && t.tid != main_tid {
                continue;
            }
            // Nothing allocates or locks between suspend and resume.
            // SAFETY: our handle; the thread is resumed right after.
            unsafe {
                if SuspendThread(t.handle) == u32::MAX {
                    continue;
                }
                ctx.ContextFlags = CONTEXT_CONTROL_AMD64;
                let ok = GetThreadContext(t.handle, &mut *ctx) != 0;
                let mut got = 0usize;
                if ok && t.tid == main_tid {
                    // A plain copy of the stack above rsp (fails safely
                    // past its end), read while the thread is stopped.
                    let mut want = STACK_QWORDS * 8;
                    while want >= 512 {
                        if ReadProcessMemory(
                            GetCurrentProcess(),
                            ctx.Rsp as *const c_void,
                            stack.as_mut_ptr().cast(),
                            want,
                            &mut got,
                        ) != 0
                        {
                            break;
                        }
                        got = 0;
                        want /= 4;
                    }
                }
                ResumeThread(t.handle);
                if ok {
                    samples.push((i as u32, ctx.Rip));
                    if t.tid == main_tid {
                        let chain = chain(&stack[..got / 8], emu_range, title_range);
                        MAIN.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push((ctx.Rip, chain));
                    }
                }
            }
        }
        if last_refresh.elapsed() >= Duration::from_secs(1) {
            last_refresh = Instant::now();
            // Busy test from CPU time, then pick up new threads.
            let mut busiest = (0u64, 0u32);
            for t in threads.iter_mut() {
                if let Some((u, k)) = thread_times(t.handle) {
                    let busy = (u - t.user_1s.min(u)) + (k - t.kernel_1s.min(k));
                    (t.user_1s, t.kernel_1s) = (u, k);
                    t.sampled = busy as f64 / 10_000.0 >= BUSY_PERCENT * 10.0;
                    if t.title && busy > busiest.0 {
                        busiest = (busy, t.tid);
                    }
                }
            }
            // The title's main thread as the join hook learned it; else
            // the busiest title thread.
            // profile submit=1`: the call chains are the submit
            // thread's instead (it carries every frame's sends).
            // (The thread that spent the most time in submissions, by the
            // last frame report; else the submit thread.)
            let submit = match crate::Graphics::SubmitZones::BUSIEST_TID.load(Relaxed) {
                0 => crate::Graphics::Queue::SUBMIT_TID.load(Relaxed),
                busiest => busiest,
            };
            let known = crate::Runtime::JoinWake::main_tid();
            if profile_submit() && submit != 0 {
                main_tid = submit;
            } else if known != 0 {
                main_tid = known;
            } else if busiest.1 != 0 {
                main_tid = busiest.1;
            }
            emu_range = namer.range(Kind::Emu);
            title_range = namer.range(Kind::Title);
            // Indices into `threads` change on refresh: name samples first.
            tally(&mut threads, &mut samples, &mut namer);
            tally_main(&mut namer);
            MAIN_TID.store(u64::from(main_tid), Relaxed);
            refresh(&mut threads, me);
        }
        if since.elapsed() >= REPORT_EVERY {
            tally(&mut threads, &mut samples, &mut namer);
            tally_main(&mut namer);
            report_main(MAIN_TID.load(Relaxed) as u32);
            if let Some(g) = &gpu {
                gpu_report(g);
            }
            let secs = since.elapsed().as_secs_f64();
            since = Instant::now();
            let lps_now = lp_times();
            let exc1 = exc_before();
            report(
                &mut threads,
                &mut namer,
                secs,
                ticks,
                &cpu_sets,
                &lps_before,
                &lps_now,
                exc0,
                exc1,
            );
            lps_before = lps_now;
            exc0 = exc1;
            ticks = 0;
            namer.modules = modules(namer.title_base);
        }
    }
}

#[derive(Default)]
pub(in crate::Runtime::Profile) struct Totals {
    // function -> (samples, line -> samples), title threads and others
    pub(in crate::Runtime::Profile) emu_title: HashMap<String, (u64, HashMap<String, u64>)>,
    pub(in crate::Runtime::Profile) emu_other: HashMap<String, (u64, HashMap<String, u64>)>,
    pub(in crate::Runtime::Profile) sys_title: HashMap<String, u64>,
    pub(in crate::Runtime::Profile) title_spots: HashMap<u64, u64>,
}

pub(in crate::Runtime::Profile) static TOTALS: std::sync::Mutex<Option<Totals>> = std::sync::Mutex::new(None);

pub(in crate::Runtime::Profile) fn tally(threads: &mut [Th], samples: &mut Vec<(u32, u64)>, namer: &mut Namer) {
    let mut g = TOTALS.lock().unwrap_or_else(|e| e.into_inner());
    let tot = g.get_or_insert_with(Totals::default);
    for &(i, rip) in samples.iter() {
        let Some(t) = threads.get_mut(i as usize) else {
            continue;
        };
        let n = namer.name(rip);
        t.counts[n.kind as usize] += 1;
        match n.kind {
            Kind::Emu => {
                let map = if t.title { &mut tot.emu_title } else { &mut tot.emu_other };
                let e = map.entry(n.func).or_default();
                e.0 += 1;
                if !n.line.is_empty() {
                    *e.1.entry(n.line).or_default() += 1;
                }
            }
            Kind::System | Kind::Driver if t.title => {
                *tot.sys_title.entry(n.func).or_default() += 1;
            }
            Kind::Title if t.title => {
                *tot.title_spots.entry(rip & !0x3f).or_default() += 1;
            }
            _ => {}
        }
    }
    samples.clear();
}

pub(in crate::Runtime::Profile) fn pct(a: u64, b: u64) -> f64 {
    if b == 0 { 0.0 } else { a as f64 * 100.0 / b as f64 }
}

pub(in crate::Runtime::Profile) fn top_fns(map: &HashMap<String, (u64, HashMap<String, u64>)>, all: u64, n: usize) -> String {
    let mut v: Vec<_> = map.iter().collect();
    v.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    v.iter()
        .take(n)
        .map(|(f, (c, lines))| {
            let line = lines
                .iter()
                .max_by_key(|(_, c)| **c)
                .map(|(l, _)| format!(" @{l}"))
                .unwrap_or_default();
            format!("{:.1}% {f}{line}", pct(*c, all))
        })
        .collect::<Vec<_>>()
        .join(" | ")
}
