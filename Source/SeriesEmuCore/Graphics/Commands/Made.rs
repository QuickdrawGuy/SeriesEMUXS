use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::panic::Location;
use std::sync::Mutex;

type Site = (&'static str, &'static Location<'static>);

/// Mixes the few words of a call site far faster than SipHash; the map is internal
/// accounting nothing outside reads.
#[derive(Default)]
struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0 ^ value).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.write_u64(u64::from(value));
    }
}

type MadeMap = HashMap<Site, (u64, u64), BuildHasherDefault<FastHasher>>;

static MADE: Mutex<Option<MadeMap>> = Mutex::new(None);

#[track_caller]
pub(crate) fn at(what: &'static str, bytes: u64) {
    let site = (what, Location::caller());
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    let entry = made
        .get_or_insert_with(MadeMap::default)
        .entry(site)
        .or_default();
    entry.0 += 1;
    entry.1 += bytes;
}

pub(crate) fn log(frames: f64) {
    let made = MADE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .unwrap_or_default();
    let mut sites: Vec<(Site, (u64, u64))> = made.into_iter().collect();
    sites.sort_by_key(|&(_, (n, _))| std::cmp::Reverse(n));
    let all: u64 = sites.iter().map(|s| s.1.0).sum();
    let bytes: u64 = sites.iter().map(|s| s.1.1).sum();
    let short = |l: &Location| {
        let file = l
            .file()
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("?")
            .to_owned();
        format!("{file}:{}", l.line())
    };
    let said: Vec<String> = sites
        .iter()
        .take(16)
        .map(|((what, at), (n, b))| {
            format!(
                "{what} at {} {:.2} ({:.0} KiB each)",
                short(at),
                *n as f64 / frames,
                *b as f64 / (*n).max(1) as f64 / 1024.0
            )
        })
        .collect();
    let [placed, given, lost, heaps, released] = crate::Graphics::Heaps::counts();
    tracing::debug!(
        "host objects made a frame: {:.1} ({:.2} MB) at {} places: {}; buffers placed in heaps of ours since the start: \
         {placed} ({given} given back, {lost} whose piece is lost), in {heaps} heaps ({released} released since the start)",
        all as f64 / frames,
        bytes as f64 / frames / 1e6,
        sites.len(),
        said.join(", ")
    );
}
