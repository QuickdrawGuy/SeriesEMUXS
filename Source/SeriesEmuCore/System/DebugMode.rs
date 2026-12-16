/*Toggleable Debug & Diagnostics Mode with zero runtime overhead when disabled.*/

use std::collections::{HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::System::LaunchOptions::{self, LaunchOption};

static ENABLED: AtomicBool = AtomicBool::new(false);
static GBV_ENABLED: AtomicBool = AtomicBool::new(false);

const CHANNEL_CAPACITY: usize = 4096;
const RING_EVENTS_MAX: usize = 50;
const STUTTER_WINDOW: usize = 60;
const STUTTER_ABS_MS: f64 = 33.3;
const STUTTER_REL_MULT: f64 = 2.0;

#[inline(always)]
pub fn is_enabled() -> bool
{
    ENABLED.load(Ordering::Relaxed)
}

#[inline(always)]
pub fn gpu_validation_enabled() -> bool
{
    GBV_ENABLED.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LogFile
{
    SystemInfo,
    Session,
    D3d12,
    PerfCsv,
    Stutters,
    VramCsv,
    ZonesSummary,
}

#[derive(Clone, Copy, Default)]
pub struct VramSample
{
    pub dedicated_vram_mb: f64,
    pub vram_budget_mb: f64,
    pub shared_vram_mb: f64,
    pub process_ram_mb: f64,
    pub process_commit_mb: f64,
    pub streamed_tex_mb: f64,
    pub single_heaps_mb: f64,
    pub pool_heap_mb: f64,
    pub kept_mips_mb: f64,
    pub kept_dropped_count: u64,
    pub uma_windows: u64,
    pub uma_mapped_mb: f64,
}

enum WriterMsg
{
    Line(LogFile, String),
    Flush(mpsc::Sender<()>),
    Shutdown(mpsc::Sender<()>),
}

struct WriterState
{
    tx: SyncSender<WriterMsg>,
    dir: PathBuf,
    start: Instant,
}

static WRITER: OnceLock<WriterState> = OnceLock::new();
static RING_EVENTS: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static DEDUP_COUNTS: OnceLock<Mutex<HashMap<(LogFile, u64), (u64, String)>>> = OnceLock::new();
static VRAM_SAMPLER: OnceLock<fn() -> VramSample> = OnceLock::new();
static LAST_VRAM_SUMMARY: OnceLock<Mutex<String>> = OnceLock::new();

/*Per-frame atomic counters; only mutated when is_enabled() is true.*/
static FRAME_INDEX: AtomicU64 = AtomicU64::new(0);
static DRAW_CALLS: AtomicU64 = AtomicU64::new(0);
static DISPATCH_CALLS: AtomicU64 = AtomicU64::new(0);
static GLOBAL_BARRIERS: AtomicU64 = AtomicU64::new(0);
static TEX_BARRIERS: AtomicU64 = AtomicU64::new(0);
static DISCARD_BARRIERS: AtomicU64 = AtomicU64::new(0);
static CPU_RECORD_US: AtomicU64 = AtomicU64::new(0);
static CPU_SUBMIT_US: AtomicU64 = AtomicU64::new(0);
static FENCE_WAIT_US: AtomicU64 = AtomicU64::new(0);
static PSO_WAITS: AtomicU64 = AtomicU64::new(0);
static PSO_WAIT_US: AtomicU64 = AtomicU64::new(0);
static PSO_DROPPED: AtomicU64 = AtomicU64::new(0);
static ACTIVE_WORKERS: AtomicU32 = AtomicU32::new(0);
static FRAME_HEAP_ALLOCS: AtomicU64 = AtomicU64::new(0);
static FRAME_HEAP_BYTES: AtomicU64 = AtomicU64::new(0);
static FRAME_STORE_TRIMS: AtomicU64 = AtomicU64::new(0);
static FRAME_CUT_LISTS: AtomicU64 = AtomicU64::new(0);

/*Visual-bug sampled diagnostic counters (flushed every 5s).*/
static POOL_ALIAS_OK: AtomicU64 = AtomicU64::new(0);
static POOL_ALIAS_SKIP: AtomicU64 = AtomicU64::new(0);
static POOL_ALIAS_RTDS_SKIP: AtomicU64 = AtomicU64::new(0);
static VISUAL_DISCARDS: AtomicU64 = AtomicU64::new(0);
static MIP_DROPS: AtomicU64 = AtomicU64::new(0);
static MIP_SWAPS: AtomicU64 = AtomicU64::new(0);
static RT_TLAS_BARRIERS: AtomicU64 = AtomicU64::new(0);
static RT_SCRATCH_BARRIERS: AtomicU64 = AtomicU64::new(0);

struct FrameScratch
{
    rolling_ms: VecDeque<f64>,
    rolling_sum: f64,
    last_present: Option<Instant>,
    stalled_psos: Vec<(String, u64, bool)>,
    slow_zones: Vec<(&'static str, f64)>,
}

impl FrameScratch
{
    fn new() -> Self
    {
        Self {
            rolling_ms: VecDeque::with_capacity(STUTTER_WINDOW + 1),
            rolling_sum: 0.0,
            last_present: None,
            stalled_psos: Vec::new(),
            slow_zones: Vec::new(),
        }
    }
}

static FRAME_SCRATCH: OnceLock<Mutex<FrameScratch>> = OnceLock::new();

fn scratch() -> &'static Mutex<FrameScratch>
{
    FRAME_SCRATCH.get_or_init(|| Mutex::new(FrameScratch::new()))
}

fn dedup_map() -> &'static Mutex<HashMap<(LogFile, u64), (u64, String)>>
{
    DEDUP_COUNTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn elapsed_ms() -> u64
{
    WRITER
        .get()
        .map_or(0, |w| w.start.elapsed().as_millis() as u64)
}

fn fnv1a_64(bytes: &[u8]) -> u64
{
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes
    {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/*Initialize Debug & Diagnostics Mode if enabled via LaunchOptions.*/
pub fn init()
{
    let on = LaunchOptions::Get(LaunchOption::DebugMode)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    if !on
    {
        return;
    }
    let gbv = LaunchOptions::Get(LaunchOption::GpuBasedValidation)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));

    let Some(logs_root) = crate::System::AppPaths::LogsDir() else
    {
        return;
    };
    let stamp = crate::System::Logging::StampNow().replace('-', "_");
    let dir = logs_root.join(format!("debug_{stamp}"));
    if std::fs::create_dir_all(&dir).is_err()
    {
        return;
    }

    let (tx, rx) = mpsc::sync_channel::<WriterMsg>(CHANNEL_CAPACITY);
    let start = Instant::now();
    let thread_dir = dir.clone();

    let _ = std::thread::Builder::new()
        .name("SeriesEmu-debug-log".to_owned())
        .spawn(move || writer_thread(thread_dir, start, rx));

    let _ = WRITER.set(WriterState {
        tx,
        dir: dir.clone(),
        start,
    });
    GBV_ENABLED.store(gbv, Ordering::Relaxed);
    ENABLED.store(true, Ordering::Release);

    write_initial_system_info(gbv);
    install_panic_hook();
    log_session("INFO", &format!("Debug & Diagnostics Mode initialized at {}", dir.display()));
}

/*Find the most recent debug_YYYYMMDD_HHMMSS folder under AppPaths::LogsDir().*/
pub fn latest_debug_dir() -> Option<PathBuf>
{
    let logs = crate::System::AppPaths::LogsDir()?;
    let entries = std::fs::read_dir(&logs).ok()?;
    let mut best: Option<(String, PathBuf)> = None;
    for entry in entries.flatten()
    {
        let path = entry.path();
        if !path.is_dir()
        {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else
        {
            continue;
        };
        if !name.starts_with("debug_")
        {
            continue;
        }
        let owned = name.to_owned();
        if best.as_ref().is_none_or(|(b, _)| owned > *b)
        {
            best = Some((owned, path));
        }
    }
    best.map(|(_, p)| p)
}

pub fn session_dir() -> Option<PathBuf>
{
    WRITER.get().map(|w| w.dir.clone())
}

pub fn register_vram_sampler(sampler: fn() -> VramSample)
{
    let _ = VRAM_SAMPLER.set(sampler);
}

#[inline(always)]
fn send_line(file: LogFile, line: String)
{
    if let Some(w) = WRITER.get()
    {
        let _ = w.tx.try_send(WriterMsg::Line(file, line));
    }
}

pub fn append_system_info(text: &str)
{
    if !is_enabled()
    {
        return;
    }
    send_line(LogFile::SystemInfo, text.to_owned());
}

pub fn record_event(msg: String)
{
    if !is_enabled()
    {
        return;
    }
    let mut ring = RING_EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    if ring.len() >= RING_EVENTS_MAX
    {
        ring.pop_front();
    }
    ring.push_back(format!("[{:>8} ms] {msg}", elapsed_ms()));
}

pub fn log_session(level: &str, msg: &str)
{
    if !is_enabled()
    {
        return;
    }
    let line = format!("[{:>8} ms] [{level}] {msg}", elapsed_ms());
    record_event(format!("[{level}] {msg}"));
    send_line(LogFile::Session, line);
}

pub fn log_dedup(file: LogFile, key: u64, make_msg: impl FnOnce() -> String)
{
    if !is_enabled()
    {
        return;
    }
    let mut map = dedup_map().lock().unwrap_or_else(|e| e.into_inner());
    let entry = map.entry((file, key)).or_insert_with(|| (0, make_msg()));
    entry.0 += 1;
    let count = entry.0;
    if count == 1
    {
        let line = format!("[{:>8} ms] {}", elapsed_ms(), entry.1);
        if file == LogFile::Session
        {
            record_event(entry.1.clone());
        }
        send_line(file, line);
    }
    else if count == 10 || count == 100 || count % 1000 == 0
    {
        let line = format!("[{:>8} ms] [x{count} repeats] {}", elapsed_ms(), entry.1);
        send_line(file, line);
    }
}

pub fn log_d3d12(id: i32, severity: i32, text: &str)
{
    if !is_enabled()
    {
        return;
    }
    let sev_name = match severity
    {
        0 => "CORRUPTION",
        1 => "ERROR",
        2 => "WARNING",
        3 => "INFO",
        _ => "MESSAGE",
    };
    let key = fnv1a_64(text.as_bytes()) ^ ((id as u64) << 32) ^ (severity as u64);
    log_dedup(LogFile::D3d12, key, || {
        format!("[{sev_name}] [ID={id}] {text}")
    });
}

pub fn log_dred_report(report: &str)
{
    if !is_enabled()
    {
        return;
    }
    let line = format!("[{:>8} ms] [DRED] {report}", elapsed_ms());
    send_line(LogFile::D3d12, line.clone());
    send_line(LogFile::Session, line);
    flush();
}

pub fn log_shader_failure(stage: &str, hash_or_id: &str, reason: &str)
{
    if !is_enabled()
    {
        return;
    }
    let key = fnv1a_64(hash_or_id.as_bytes()) ^ fnv1a_64(reason.as_bytes());
    log_dedup(LogFile::Session, key, || {
        format!("[SHADER_FAIL] stage={stage} id={hash_or_id} reason={reason}")
    });
}

pub fn log_pso_failure(label: &str, reason: &str)
{
    if !is_enabled()
    {
        return;
    }
    let key = fnv1a_64(label.as_bytes()) ^ fnv1a_64(reason.as_bytes());
    log_dedup(LogFile::Session, key, || {
        format!("[PSO_FAIL] {label}: {reason}")
    });
}

pub fn log_hle_stub(name: &str, addr: u64)
{
    if !is_enabled()
    {
        return;
    }
    let key = fnv1a_64(name.as_bytes()) ^ addr;
    log_dedup(LogFile::Session, key, || {
        format!("[HLE_STUB] {name} @ {addr:#x}")
    });
}

pub fn log_storage_error(context: &str, detail: &str)
{
    if !is_enabled()
    {
        return;
    }
    let key = fnv1a_64(context.as_bytes()) ^ fnv1a_64(detail.as_bytes());
    log_dedup(LogFile::Session, key, || {
        format!("[STORAGE_ERR] {context}: {detail}")
    });
}

pub fn write_zones_summary(summary: String)
{
    if !is_enabled()
    {
        return;
    }
    send_line(LogFile::ZonesSummary, summary);
}

/*Per-frame atomic counter hooks (inline no-ops when DebugMode is OFF).*/
#[inline(always)]
pub fn record_draw()
{
    if is_enabled()
    {
        DRAW_CALLS.fetch_add(1, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_dispatch()
{
    if is_enabled()
    {
        DISPATCH_CALLS.fetch_add(1, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_global_barrier()
{
    if is_enabled()
    {
        GLOBAL_BARRIERS.fetch_add(1, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_tex_barrier(count: u64)
{
    if is_enabled()
    {
        TEX_BARRIERS.fetch_add(count, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_discard_barrier()
{
    if is_enabled()
    {
        DISCARD_BARRIERS.fetch_add(1, Ordering::Relaxed);
        VISUAL_DISCARDS.fetch_add(1, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_cpu_record_us(us: u64)
{
    if is_enabled()
    {
        CPU_RECORD_US.fetch_add(us, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_cpu_submit_us(us: u64)
{
    if is_enabled()
    {
        CPU_SUBMIT_US.fetch_add(us, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_fence_wait_us(us: u64)
{
    if is_enabled()
    {
        FENCE_WAIT_US.fetch_add(us, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn set_active_workers(count: u32)
{
    if is_enabled()
    {
        ACTIVE_WORKERS.store(count, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_heap_alloc(bytes: u64)
{
    if is_enabled()
    {
        FRAME_HEAP_ALLOCS.fetch_add(1, Ordering::Relaxed);
        FRAME_HEAP_BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_store_trim(evicted: u64)
{
    if is_enabled()
    {
        FRAME_STORE_TRIMS.fetch_add(evicted.max(1), Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_cut_list()
{
    if is_enabled()
    {
        FRAME_CUT_LISTS.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn record_pso_wait(label: &str, wait_us: u64, dropped: bool)
{
    if !is_enabled()
    {
        return;
    }
    PSO_WAITS.fetch_add(1, Ordering::Relaxed);
    PSO_WAIT_US.fetch_add(wait_us, Ordering::Relaxed);
    if dropped
    {
        PSO_DROPPED.fetch_add(1, Ordering::Relaxed);
    }
    if let Ok(mut s) = scratch().try_lock()
        && s.stalled_psos.len() < 32
    {
        s.stalled_psos.push((label.to_owned(), wait_us, dropped));
    }
}

pub fn record_slow_zone(name: &'static str, ms: f64)
{
    if !is_enabled()
    {
        return;
    }
    if let Ok(mut s) = scratch().try_lock()
        && s.slow_zones.len() < 32
    {
        s.slow_zones.push((name, ms));
    }
}

/*Visual-bug sampled counters.*/
#[inline(always)]
pub fn record_pool_alias(aliased: bool, rt_or_ds_blocked: bool)
{
    if !is_enabled()
    {
        return;
    }
    if aliased
    {
        POOL_ALIAS_OK.fetch_add(1, Ordering::Relaxed);
    }
    else if rt_or_ds_blocked
    {
        POOL_ALIAS_RTDS_SKIP.fetch_add(1, Ordering::Relaxed);
    }
    else
    {
        POOL_ALIAS_SKIP.fetch_add(1, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_mip_drop()
{
    if is_enabled()
    {
        MIP_DROPS.fetch_add(1, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_mip_swap()
{
    if is_enabled()
    {
        MIP_SWAPS.fetch_add(1, Ordering::Relaxed);
    }
}

#[inline(always)]
pub fn record_rt_barrier(tlas: bool, scratch_reuse: bool)
{
    if !is_enabled()
    {
        return;
    }
    if tlas
    {
        RT_TLAS_BARRIERS.fetch_add(1, Ordering::Relaxed);
    }
    if scratch_reuse
    {
        RT_SCRATCH_BARRIERS.fetch_add(1, Ordering::Relaxed);
    }
}

/*Called once per presented frame to emit perf.csv and check stutter triggers.*/
pub fn on_frame_present(gpu_busy_pct: Option<f32>)
{
    if !is_enabled()
    {
        return;
    }
    let now = Instant::now();
    let frame = FRAME_INDEX.fetch_add(1, Ordering::Relaxed) + 1;
    let ts_ms = elapsed_ms();

    let draws = DRAW_CALLS.swap(0, Ordering::Relaxed);
    let dispatches = DISPATCH_CALLS.swap(0, Ordering::Relaxed);
    let global_b = GLOBAL_BARRIERS.swap(0, Ordering::Relaxed);
    let tex_b = TEX_BARRIERS.swap(0, Ordering::Relaxed);
    let discard_b = DISCARD_BARRIERS.swap(0, Ordering::Relaxed);
    let cpu_rec_ms = CPU_RECORD_US.swap(0, Ordering::Relaxed) as f64 / 1000.0;
    let cpu_sub_ms = CPU_SUBMIT_US.swap(0, Ordering::Relaxed) as f64 / 1000.0;
    let fence_ms = FENCE_WAIT_US.swap(0, Ordering::Relaxed) as f64 / 1000.0;
    let pso_waits = PSO_WAITS.swap(0, Ordering::Relaxed);
    let pso_wait_ms = PSO_WAIT_US.swap(0, Ordering::Relaxed) as f64 / 1000.0;
    let pso_dropped = PSO_DROPPED.swap(0, Ordering::Relaxed);
    let workers = ACTIVE_WORKERS.load(Ordering::Relaxed);
    let heap_allocs = FRAME_HEAP_ALLOCS.swap(0, Ordering::Relaxed);
    let heap_bytes = FRAME_HEAP_BYTES.swap(0, Ordering::Relaxed);
    let store_trims = FRAME_STORE_TRIMS.swap(0, Ordering::Relaxed);
    let cut_lists = FRAME_CUT_LISTS.swap(0, Ordering::Relaxed);

    let mut s = scratch().lock().unwrap_or_else(|e| e.into_inner());
    let frametime_ms = match s.last_present.replace(now)
    {
        Some(prev) => now.duration_since(prev).as_secs_f64() * 1000.0,
        None => 16.67,
    };
    let gpu_time_ms = gpu_busy_pct.map_or(0.0, |b| frametime_ms * (f64::from(b) / 100.0));

    let rolling_avg = if s.rolling_ms.is_empty()
    {
        frametime_ms
    }
    else
    {
        s.rolling_sum / s.rolling_ms.len() as f64
    };
    let is_stutter = frame > 5
        && (frametime_ms > STUTTER_ABS_MS
            || (s.rolling_ms.len() >= 10 && frametime_ms > rolling_avg * STUTTER_REL_MULT));

    if is_stutter
    {
        let mut snap = String::with_capacity(512);
        snap.push_str(&format!(
            "=== STUTTER frame={frame} ts={ts_ms}ms frametime={frametime_ms:.2}ms (rolling_avg={rolling_avg:.2}ms) ===\n"
        ));
        snap.push_str(&format!(
            "  breakdown: cpu_record={cpu_rec_ms:.2}ms cpu_submit={cpu_sub_ms:.2}ms fence_wait={fence_ms:.2}ms pso_wait={pso_wait_ms:.2}ms gpu_est={gpu_time_ms:.2}ms\n"
        ));
        snap.push_str(&format!(
            "  counts: draws={draws} dispatches={dispatches} global_barriers={global_b} tex_barriers={tex_b} discard_barriers={discard_b} pso_waits={pso_waits} pso_dropped={pso_dropped} workers={workers}\n"
        ));
        if heap_allocs > 0 || store_trims > 0 || cut_lists > 0
        {
            snap.push_str(&format!(
                "  events: heap_allocs={heap_allocs} ({:.2} MB) store_trims={store_trims} cut_lists={cut_lists}\n",
                heap_bytes as f64 / (1024.0 * 1024.0)
            ));
        }
        if !s.stalled_psos.is_empty()
        {
            snap.push_str("  stalled_psos:\n");
            for (lbl, us, dropped) in &s.stalled_psos
            {
                snap.push_str(&format!(
                    "    - {lbl}: {:.2}ms (dropped={dropped})\n",
                    *us as f64 / 1000.0
                ));
            }
        }
        if !s.slow_zones.is_empty()
        {
            snap.push_str("  slow_zones (>2.0ms):\n");
            for (name, ms) in &s.slow_zones
            {
                snap.push_str(&format!("    - {name}: {ms:.2}ms\n"));
            }
        }
        send_line(LogFile::Stutters, snap);
    }

    s.stalled_psos.clear();
    s.slow_zones.clear();

    if s.rolling_ms.len() >= STUTTER_WINDOW
        && let Some(old) = s.rolling_ms.pop_front()
    {
        s.rolling_sum -= old;
    }
    s.rolling_ms.push_back(frametime_ms);
    s.rolling_sum += frametime_ms;
    drop(s);

    let row = format!(
        "{frame},{ts_ms},{frametime_ms:.3},{cpu_rec_ms:.3},{cpu_sub_ms:.3},{fence_ms:.3},{gpu_time_ms:.3},{draws},{dispatches},{global_b},{tex_b},{discard_b},{pso_waits},{pso_wait_ms:.3},{pso_dropped},{workers}"
    );
    send_line(LogFile::PerfCsv, row);
}

/*Force-flush all buffered debug files (called on crash, panic, or exit).*/
pub fn flush()
{
    if !is_enabled()
    {
        return;
    }
    if let Some(w) = WRITER.get()
    {
        let (ack_tx, ack_rx) = mpsc::channel();
        if w.tx.send(WriterMsg::Flush(ack_tx)).is_ok()
        {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

pub fn shutdown()
{
    if !is_enabled()
    {
        return;
    }
    crate::Profiling::flush_zones_summary(true);
    flush_visual_summary();
    flush_dedup_summary();
    if let Some(w) = WRITER.get()
    {
        let (ack_tx, ack_rx) = mpsc::channel();
        if w.tx.send(WriterMsg::Shutdown(ack_tx)).is_ok()
        {
            let _ = ack_rx.recv_timeout(Duration::from_secs(2));
        }
    }
    ENABLED.store(false, Ordering::Release);
}

fn flush_visual_summary()
{
    let alias_ok = POOL_ALIAS_OK.swap(0, Ordering::Relaxed);
    let alias_skip = POOL_ALIAS_SKIP.swap(0, Ordering::Relaxed);
    let alias_rtds = POOL_ALIAS_RTDS_SKIP.swap(0, Ordering::Relaxed);
    let discards = VISUAL_DISCARDS.swap(0, Ordering::Relaxed);
    let mip_drops = MIP_DROPS.swap(0, Ordering::Relaxed);
    let mip_swaps = MIP_SWAPS.swap(0, Ordering::Relaxed);
    let rt_tlas = RT_TLAS_BARRIERS.swap(0, Ordering::Relaxed);
    let rt_scratch = RT_SCRATCH_BARRIERS.swap(0, Ordering::Relaxed);
    if (alias_ok | alias_skip | alias_rtds | discards | mip_drops | mip_swaps | rt_tlas | rt_scratch) == 0
    {
        return;
    }
    log_session(
        "VISUAL",
        &format!(
            "5s summary: pool_alias(ok={alias_ok}, skip={alias_skip}, rtds_blocked={alias_rtds}) discard_barriers={discards} mips(drops={mip_drops}, swaps={mip_swaps}) rt_barriers(tlas={rt_tlas}, scratch={rt_scratch})"
        ),
    );
}

fn flush_dedup_summary()
{
    let map = dedup_map().lock().unwrap_or_else(|e| e.into_inner());
    for ((file, _), (count, msg)) in map.iter()
    {
        if *count > 1
        {
            send_line(*file, format!("[SUMMARY] [total={count}] {msg}"));
        }
    }
}

fn write_initial_system_info(gbv: bool)
{
    let mut info = String::with_capacity(1024);
    info.push_str("=== SeriesEmu Debug & Diagnostics System Info ===\n");
    info.push_str(&format!("Timestamp (UTC): {}\n", crate::System::Logging::StampNow()));
    info.push_str(&format!(
        "Logical CPUs: {}\n",
        std::thread::available_parallelism().map_or(0, |n| n.get())
    ));
    let (total_ram_mb, avail_ram_mb) = query_system_ram_mb();
    info.push_str(&format!(
        "System RAM: {total_ram_mb:.0} MB total, {avail_ram_mb:.0} MB available\n"
    ));
    info.push_str(&format!("GPU-Based Validation: {gbv}\n"));
    info.push_str("Active Launch Options:\n");
    for (k, v) in LaunchOptions::Snapshot()
    {
        info.push_str(&format!("  {k} = {v}\n"));
    }
    send_line(LogFile::SystemInfo, info);
}

fn query_system_ram_mb() -> (f64, f64)
{
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut ms = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    // SAFETY: `dwLength` is initialized to the exact struct size.
    if unsafe { GlobalMemoryStatusEx(&mut ms) } != 0
    {
        let mb = 1024.0 * 1024.0;
        (ms.ullTotalPhys as f64 / mb, ms.ullAvailPhys as f64 / mb)
    }
    else
    {
        (0.0, 0.0)
    }
}

pub fn query_process_ram_mb() -> (f64, f64)
{
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut pmc = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    // SAFETY: `pmc.cb` is set to the exact struct size for the current process.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) } != 0
    {
        let mb = 1024.0 * 1024.0;
        (pmc.WorkingSetSize as f64 / mb, pmc.PagefileUsage as f64 / mb)
    }
    else
    {
        (0.0, 0.0)
    }
}

fn install_panic_hook()
{
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if is_enabled()
        {
            let thread = std::thread::current();
            let tname = thread.name().unwrap_or("<unnamed>");
            let payload = if let Some(s) = info.payload().downcast_ref::<&str>()
            {
                (*s).to_owned()
            }
            else if let Some(s) = info.payload().downcast_ref::<String>()
            {
                s.clone()
            }
            else
            {
                "<non-string panic payload>".to_owned()
            };
            let loc = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "<unknown>".to_owned());
            let bt = std::backtrace::Backtrace::force_capture();
            let frame = FRAME_INDEX.load(Ordering::Relaxed);
            let vram = LAST_VRAM_SUMMARY
                .get()
                .and_then(|m| m.try_lock().ok().map(|g| g.clone()))
                .unwrap_or_else(|| "unavailable".to_owned());

            let mut dump = String::with_capacity(2048);
            dump.push_str(&format!(
                "\n================ PANIC DETECTED ================\n\
                 Thread: {tname}\n\
                 Location: {loc}\n\
                 Frame: {frame}\n\
                 VRAM/RAM: {vram}\n\
                 Payload: {payload}\n\
                 Backtrace:\n{bt}\n\
                 Last {RING_EVENTS_MAX} Events:\n"
            ));
            if let Ok(ring) = RING_EVENTS.try_lock()
            {
                for ev in ring.iter()
                {
                    dump.push_str("  ");
                    dump.push_str(ev);
                    dump.push('\n');
                }
            }
            dump.push_str("================================================\n");
            send_line(LogFile::Session, dump);
            flush();
        }
        prev(info);
    }));
}

struct OpenFiles
{
    system_info: Option<BufWriter<File>>,
    session: Option<BufWriter<File>>,
    d3d12: Option<BufWriter<File>>,
    perf_csv: Option<BufWriter<File>>,
    stutters: Option<BufWriter<File>>,
    vram_csv: Option<BufWriter<File>>,
    zones_summary: Option<BufWriter<File>>,
}

impl OpenFiles
{
    fn create(dir: &PathBuf) -> Self
    {
        let open = |name: &str| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(name))
                .ok()
                .map(BufWriter::new)
        };
        let mut files = Self {
            system_info: open("system_info.txt"),
            session: open("session.log"),
            d3d12: open("d3d12_debug.log"),
            perf_csv: open("perf.csv"),
            stutters: open("stutters.log"),
            vram_csv: open("vram.csv"),
            zones_summary: open("zones_summary.log"),
        };
        if let Some(f) = files.perf_csv.as_mut()
        {
            let _ = writeln!(
                f,
                "frame,timestamp_ms,frametime_ms,cpu_record_ms,cpu_submit_ms,fence_wait_ms,gpu_time_ms,draw_calls,dispatch_calls,global_barriers,tex_barriers,discard_barriers,pso_waits,pso_wait_ms,pso_dropped,active_workers"
            );
        }
        if let Some(f) = files.vram_csv.as_mut()
        {
            let _ = writeln!(
                f,
                "timestamp_s,dedicated_vram_mb,vram_budget_mb,shared_vram_mb,process_ram_mb,process_commit_mb,streamed_tex_mb,single_heaps_mb,pool_heap_mb,kept_mips_mb,kept_dropped_count,uma_windows,uma_mapped_mb"
            );
        }
        files.flush_all();
        files
    }

    fn write_line(&mut self, which: LogFile, text: &str)
    {
        let target = match which
        {
            LogFile::SystemInfo => &mut self.system_info,
            LogFile::Session => &mut self.session,
            LogFile::D3d12 => &mut self.d3d12,
            LogFile::PerfCsv => &mut self.perf_csv,
            LogFile::Stutters => &mut self.stutters,
            LogFile::VramCsv => &mut self.vram_csv,
            LogFile::ZonesSummary => &mut self.zones_summary,
        };
        if let Some(w) = target.as_mut()
        {
            let _ = writeln!(w, "{text}");
        }
    }

    fn flush_all(&mut self)
    {
        for opt in [
            &mut self.system_info,
            &mut self.session,
            &mut self.d3d12,
            &mut self.perf_csv,
            &mut self.stutters,
            &mut self.vram_csv,
            &mut self.zones_summary,
        ]
        {
            if let Some(w) = opt.as_mut()
            {
                let _ = w.flush();
            }
        }
    }
}

fn writer_thread(dir: PathBuf, start: Instant, rx: mpsc::Receiver<WriterMsg>)
{
    /*Lower thread priority so diagnostic I/O never competes with render threads.*/
    // SAFETY: setting priority on our own current thread handle.
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }

    let mut files = OpenFiles::create(&dir);
    let mut last_vram_tick = Instant::now();
    let mut last_5s_tick = Instant::now();
    let mut baseline_shared_mb: Option<f64> = None;

    loop
    {
        match rx.recv_timeout(Duration::from_millis(250))
        {
            Ok(WriterMsg::Line(which, line)) =>
            {
                files.write_line(which, &line);
            }
            Ok(WriterMsg::Flush(ack)) =>
            {
                files.flush_all();
                let _ = ack.send(());
            }
            Ok(WriterMsg::Shutdown(ack)) =>
            {
                files.flush_all();
                let _ = ack.send(());
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) =>
            {
                files.flush_all();
                break;
            }
        }

        let now = Instant::now();
        if now.duration_since(last_vram_tick) >= Duration::from_secs(1)
        {
            last_vram_tick = now;
            if let Some(sampler) = VRAM_SAMPLER.get()
            {
                let s = sampler();
                let ts_s = start.elapsed().as_secs();
                let row = format!(
                    "{ts_s},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{},{},{:.1}",
                    s.dedicated_vram_mb,
                    s.vram_budget_mb,
                    s.shared_vram_mb,
                    s.process_ram_mb,
                    s.process_commit_mb,
                    s.streamed_tex_mb,
                    s.single_heaps_mb,
                    s.pool_heap_mb,
                    s.kept_mips_mb,
                    s.kept_dropped_count,
                    s.uma_windows,
                    s.uma_mapped_mb
                );
                files.write_line(LogFile::VramCsv, &row);

                let summary = format!(
                    "ded={:.1}/{:.1}MB shared={:.1}MB ram={:.1}MB commit={:.1}MB",
                    s.dedicated_vram_mb,
                    s.vram_budget_mb,
                    s.shared_vram_mb,
                    s.process_ram_mb,
                    s.process_commit_mb
                );
                let slot = LAST_VRAM_SUMMARY.get_or_init(|| Mutex::new(String::new()));
                if let Ok(mut g) = slot.try_lock()
                {
                    *g = summary;
                }

                let base = *baseline_shared_mb.get_or_insert(s.shared_vram_mb);
                if s.vram_budget_mb > 0.0 && s.dedicated_vram_mb > s.vram_budget_mb * 0.90
                {
                    let warn = format!(
                        "[{:>8} ms] [VRAM_WARN] Dedicated VRAM {:.1} MB exceeds 90% of DXGI budget ({:.1} MB)",
                        start.elapsed().as_millis(),
                        s.dedicated_vram_mb,
                        s.vram_budget_mb
                    );
                    files.write_line(LogFile::Session, &warn);
                }
                if s.shared_vram_mb > base + 128.0
                {
                    let warn = format!(
                        "[{:>8} ms] [VRAM_WARN] Shared GPU Memory grew by {:.1} MB (current={:.1} MB, baseline={:.1} MB)",
                        start.elapsed().as_millis(),
                        s.shared_vram_mb - base,
                        s.shared_vram_mb,
                        base
                    );
                    files.write_line(LogFile::Session, &warn);
                }
            }
            files.flush_all();
        }

        if now.duration_since(last_5s_tick) >= Duration::from_secs(5)
        {
            last_5s_tick = now;
            crate::Profiling::flush_zones_summary(false);
            flush_visual_summary();
            files.flush_all();
        }
    }
}

#[cfg(test)]
mod Tests
{
    use super::*;

    #[test]
    fn DisabledByDefaultIsZeroOverhead()
    {
        assert!(!is_enabled());
        assert!(!gpu_validation_enabled());
        record_draw();
        record_dispatch();
        record_global_barrier();
        record_tex_barrier(4);
        record_discard_barrier();
        assert_eq!(DRAW_CALLS.load(Ordering::Relaxed), 0);
        assert_eq!(DISPATCH_CALLS.load(Ordering::Relaxed), 0);
        assert_eq!(GLOBAL_BARRIERS.load(Ordering::Relaxed), 0);
        assert_eq!(TEX_BARRIERS.load(Ordering::Relaxed), 0);
        assert_eq!(DISCARD_BARRIERS.load(Ordering::Relaxed), 0);
    }
}
