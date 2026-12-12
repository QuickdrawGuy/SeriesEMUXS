use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const BANDS: [f64; 6] = [12.0, 20.0, 28.0, 38.0, 55.0, 70.0];

struct Stats {
    since: Instant,
    last: Option<Instant>,
    last_ms: f64,
    bands: [u32; 7],
    sum_ms: f64,
    max_ms: f64,
    n: u32,
    alternations: u32,
}

static STATS: Mutex<Option<Stats>> = Mutex::new(None);

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
            
            .is_ok_and(|v| v.trim() == "1")
    })
}

pub(super) fn begun() {
    if !on() {
        return;
    }
    let now = Instant::now();
    let mut stats = STATS.lock().unwrap_or_else(|e| e.into_inner());
    let s = stats.get_or_insert_with(|| Stats {
        since: now,
        last: None,
        last_ms: 0.0,
        bands: [0; 7],
        sum_ms: 0.0,
        max_ms: 0.0,
        n: 0,
        alternations: 0,
    });
    if let Some(last) = s.last.replace(now) {
        let ms = (now - last).as_secs_f64() * 1e3;
        let band = BANDS
            .iter()
            .position(|&edge| ms < edge)
            .unwrap_or(BANDS.len());
        s.bands[band] += 1;
        s.sum_ms += ms;
        s.max_ms = s.max_ms.max(ms);
        if s.n > 0 && (ms < 20.0 && s.last_ms > 28.0 || ms > 28.0 && s.last_ms < 20.0) {
            s.alternations += 1;
        }
        s.last_ms = ms;
        s.n += 1;
    }
    if now - s.since >= Duration::from_secs(5) && s.n > 0 {
        tracing::info!(
            frames = s.n,
            mean_ms = format_args!("{:.2}", s.sum_ms / f64::from(s.n)),
            max_ms = format_args!("{:.1}", s.max_ms),
            bands = ?s.bands,
            alternations = s.alternations,
            "frame pacing: times between frame beginnings (bands <12, <20, <28, <38, <55, <70, more ms)"
        );
        s.since = now;
        s.bands = [0; 7];
        s.sum_ms = 0.0;
        s.max_ms = 0.0;
        s.n = 0;
        s.alternations = 0;
    }
}
