/*CPU zone profiler: zero overhead when DebugMode is OFF; records stats and Top-20 summaries when ON.*/

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub const ON: bool = false;

#[inline(always)]
pub fn connected() -> bool
{
    crate::System::DebugMode::is_enabled()
}

pub fn wait_for_profiler() {}

#[inline(always)]
pub fn fine() -> bool
{
    false
}

pub struct Location
{
    pub name: &'static str,
}

const SAMPLE_CAP: usize = 64;

struct ZoneStats
{
    calls: u64,
    total_us: u64,
    max_us: u64,
    samples: [u64; SAMPLE_CAP],
    sample_len: usize,
    sample_idx: usize,
}

impl ZoneStats
{
    fn new() -> Self
    {
        Self {
            calls: 0,
            total_us: 0,
            max_us: 0,
            samples: [0; SAMPLE_CAP],
            sample_len: 0,
            sample_idx: 0,
        }
    }

    fn record(&mut self, us: u64)
    {
        self.calls += 1;
        self.total_us += us;
        if us > self.max_us
        {
            self.max_us = us;
        }
        self.samples[self.sample_idx] = us;
        self.sample_idx = (self.sample_idx + 1) % SAMPLE_CAP;
        if self.sample_len < SAMPLE_CAP
        {
            self.sample_len += 1;
        }
    }

    fn p95_ms(&self) -> f64
    {
        if self.sample_len == 0
        {
            return 0.0;
        }
        let mut buf = [0u64; SAMPLE_CAP];
        buf[..self.sample_len].copy_from_slice(&self.samples[..self.sample_len]);
        buf[..self.sample_len].sort_unstable();
        let idx = ((self.sample_len * 95) / 100).min(self.sample_len - 1);
        buf[idx] as f64 / 1000.0
    }
}

static ZONE_TABLE: OnceLock<Mutex<HashMap<&'static str, ZoneStats>>> = OnceLock::new();

fn zone_table() -> &'static Mutex<HashMap<&'static str, ZoneStats>>
{
    ZONE_TABLE.get_or_init(|| Mutex::new(HashMap::with_capacity(128)))
}

#[cold]
#[inline(never)]
fn record_zone_elapsed(name: &'static str, start: Instant)
{
    let us = start.elapsed().as_micros() as u64;
    if us >= 2_000 && name != "idle" && name != "wait: the card (a fence)"
    {
        crate::System::DebugMode::record_slow_zone(name, us as f64 / 1000.0);
    }
    if let Ok(mut map) = zone_table().try_lock()
    {
        map.entry(name).or_insert_with(ZoneStats::new).record(us);
    }
}

/*Flush Top-20 slowest zones to zones_summary.log (called every 5s and on shutdown).*/
pub fn flush_zones_summary(final_dump: bool)
{
    if !crate::System::DebugMode::is_enabled()
    {
        return;
    }
    let Some(table) = ZONE_TABLE.get() else
    {
        return;
    };
    let map = table.lock().unwrap_or_else(|e| e.into_inner());
    if map.is_empty()
    {
        return;
    }
    let mut rows: Vec<(&'static str, u64, f64, f64, f64, f64)> = map
        .iter()
        .map(|(&name, s)| {
            let total_ms = s.total_us as f64 / 1000.0;
            let avg_ms = if s.calls > 0 { total_ms / s.calls as f64 } else { 0.0 };
            let p95_ms = s.p95_ms();
            let max_ms = s.max_us as f64 / 1000.0;
            (name, s.calls, total_ms, avg_ms, p95_ms, max_ms)
        })
        .collect();
    drop(map);

    rows.sort_by(|a, b| b.2.total_cmp(&a.2));
    rows.truncate(20);

    let header = if final_dump
    {
        "=== FINAL TOP 20 SLOWEST CPU ZONES ==="
    }
    else
    {
        "=== TOP 20 SLOWEST CPU ZONES (5s SNAPSHOT) ==="
    };
    let mut out = String::with_capacity(1024);
    out.push_str(header);
    out.push('\n');
    out.push_str("  zone                                     calls    total_ms     avg_ms     p95_ms     max_ms\n");
    for (name, calls, total_ms, avg_ms, p95_ms, max_ms) in rows
    {
        out.push_str(&format!(
            "  {name:<40} {calls:>8} {total_ms:>10.2} {avg_ms:>10.3} {p95_ms:>10.3} {max_ms:>10.3}\n"
        ));
    }
    crate::System::DebugMode::write_zones_summary(out);
}

#[must_use = "a zone ends when it is dropped"]
pub struct Zone
{
    name: &'static str,
    start: Option<Instant>,
}

impl Drop for Zone
{
    #[inline(always)]
    fn drop(&mut self)
    {
        if let Some(start) = self.start
        {
            record_zone_elapsed(self.name, start);
        }
    }
}

impl Zone
{
    #[inline(always)]
    pub fn off() -> Zone
    {
        Zone {
            name: "",
            start: None,
        }
    }

    #[inline(always)]
    pub fn begin(name: &'static str) -> Zone
    {
        if crate::System::DebugMode::is_enabled()
        {
            Zone {
                name,
                start: Some(Instant::now()),
            }
        }
        else
        {
            Zone::off()
        }
    }

    #[inline(always)]
    pub fn at(location: &'static Location) -> Zone
    {
        Zone::begin(location.name)
    }

    #[inline(always)]
    pub fn named(name: &str) -> Zone
    {
        let _ = name;
        Zone::off()
    }

    #[inline(always)]
    pub fn fine_at(location: &'static Location) -> Zone
    {
        if fine()
        {
            Zone::at(location)
        }
        else
        {
            Zone::off()
        }
    }

    #[inline(always)]
    pub fn on(&self) -> bool
    {
        self.start.is_some()
    }

    #[inline(always)]
    pub fn text(&self, text: std::fmt::Arguments<'_>)
    {
        let _ = text;
    }

    #[inline(always)]
    pub fn value(&self, value: u64)
    {
        let _ = value;
    }
}

#[doc(hidden)]
#[inline(always)]
pub fn __unused(_: std::fmt::Arguments<'_>) {}

#[macro_export]
macro_rules! location {
    ($name:literal) => {{
        static LOC: $crate::Profiling::Location = $crate::Profiling::Location { name: $name };
        &LOC
    }};
}

#[macro_export]
macro_rules! zone {
    ($name:literal) => {
        $crate::Profiling::Zone::begin($name)
    };
    ($name:literal, $($text:tt)+) => {{
        if false {
            $crate::Profiling::__unused(format_args!($($text)+));
        }
        $crate::Profiling::Zone::begin($name)
    }};
}

#[macro_export]
macro_rules! zone_fine {
    ($($any:tt)+) => {
        $crate::Profiling::zone!($($any)+)
    };
}

#[inline(always)]
pub fn frame_mark() {}

#[macro_export]
macro_rules! frame_mark_named {
    ($name:literal) => {};
}

#[macro_export]
macro_rules! plot {
    ($name:literal, $value:expr) => {
        if false {
            let _ = $value;
        }
    };
}

#[macro_export]
macro_rules! message {
    ($($text:tt)+) => {
        if false {
            $crate::Profiling::__unused(format_args!($($text)+));
        }
    };
}

#[inline(always)]
pub fn thread_name(name: &str)
{
    let _ = name;
}

#[inline(always)]
pub fn title_thread_name(name: &str)
{
    let _ = name;
}

pub struct CardRow {}

impl CardRow
{
    pub fn new(name: &str, now: i64, tick_ns: f32) -> Option<CardRow>
    {
        let _ = (name, now, tick_ns);
        None
    }

    #[inline(always)]
    pub fn sync(&self, now: i64)
    {
        let _ = now;
    }

    #[inline(always)]
    pub fn begin(&self, name: &str, at: i64)
    {
        let _ = (name, at);
    }

    #[inline(always)]
    pub fn end(&self, at: i64)
    {
        let _ = at;
    }
}

#[allow(unused_imports)]
pub use crate::{frame_mark_named, location, message, plot, zone, zone_fine};
