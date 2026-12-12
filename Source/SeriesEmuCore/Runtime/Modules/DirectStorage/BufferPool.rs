use super::*;

const ONE_MIB: usize = 1 << 20;
const SPARE_MAX: usize = 16 << 20;
const IDLE_DRAIN: Duration = Duration::from_secs(30);

fn configured_budget() -> usize {
    static BUDGET: OnceLock<usize> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let env = Ok::<String, std::env::VarError>("32".to_owned())
            .or_else(|_| Ok::<String, std::env::VarError>("32".to_owned()))
            .ok();
        let mb = match env.as_deref().and_then(|s| s.trim().parse::<usize>().ok()) {
            Some(0) => return 0,
            Some(v) => v.clamp(8, 256),
            None => {
                if is_low_ram_host() {
                    48
                } else {
                    64
                }
            }
        };
        tracing::debug!(budget_mb = mb, "dstorage: scratch buffer pool budget");
        mb << 20
    })
}

fn pressure_limits() -> (usize, usize) {
    let base = configured_budget();
    if base == 0 {
        return (0, 0);
    }
    let avail = avail_phys_bytes();
    if avail < (1 << 30) {
        (base.min(24 << 20), 4 << 20)
    } else if avail < (2 << 30) {
        (base.min(32 << 20), 8 << 20)
    } else {
        (base, SPARE_MAX)
    }
}

#[inline]
fn round_cap(needed: usize) -> usize {
    if needed == 0 {
        0
    } else if needed >= ONE_MIB {
        needed.next_multiple_of(ONE_MIB)
    } else {
        needed.next_power_of_two().max(4096)
    }
}

struct Pool {
    spares: Vec<Vec<u8>>,
    bytes: usize,
    last_used: Option<Instant>,
}

impl Pool {
    const fn new() -> Self {
        Self {
            spares: Vec::new(),
            bytes: 0,
            last_used: None,
        }
    }

    fn trim(&mut self, budget: usize, max_single: usize) {
        if budget == 0 {
            self.spares.clear();
            self.bytes = 0;
            return;
        }
        let mut i = 0;
        while i < self.spares.len() {
            if self.spares[i].capacity() > max_single {
                let v = self.spares.swap_remove(i);
                self.bytes = self.bytes.saturating_sub(v.capacity());
            } else {
                i += 1;
            }
        }
        while self.bytes > budget {
            let Some(v) = self.spares.pop() else {
                self.bytes = 0;
                break;
            };
            self.bytes = self.bytes.saturating_sub(v.capacity());
        }
    }
}

static POOL: Mutex<Pool> = Mutex::new(Pool::new());

pub(super) struct PooledBuf {
    buf: Vec<u8>,
    used: usize,
}

impl PooledBuf {
    pub(super) fn take(needed: usize) -> Self {
        let (budget, max_single) = pressure_limits();
        if budget > 0 && needed > 0 && needed <= max_single {
            let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
            pool.trim(budget, max_single);
            pool.last_used = Some(Instant::now());
            let max_fit = needed.saturating_mul(2).max(ONE_MIB);
            let best = pool
                .spares
                .iter()
                .enumerate()
                .filter(|(_, v)| v.capacity() >= needed && v.capacity() <= max_fit)
                .min_by_key(|(_, v)| v.capacity())
                .map(|(i, _)| i);
            if let Some(idx) = best {
                let mut buf = pool.spares.swap_remove(idx);
                pool.bytes = pool.bytes.saturating_sub(buf.capacity());
                drop(pool);

                if buf.len() < needed {
                    buf.resize(needed, 0);
                }
                return Self { buf, used: needed };
            }
        }
        let alloc = if budget > 0 && needed <= max_single {
            round_cap(needed)
        } else {
            needed
        };
        let buf = if alloc == needed {
            vec![0u8; needed]
        } else {
            let mut v = Vec::with_capacity(alloc);
            v.resize(needed, 0);
            v
        };
        Self { buf, used: needed }
    }

    #[inline]
    pub(super) fn truncate(&mut self, len: usize) {
        self.used = self.used.min(len);
    }
}

impl Deref for PooledBuf {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        &self.buf[..self.used]
    }
}

impl DerefMut for PooledBuf {
    #[inline]
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.buf[..self.used]
    }
}

impl Drop for PooledBuf {
    fn drop(&mut self) {
        let buf = std::mem::take(&mut self.buf);
        let cap = buf.capacity();
        if cap == 0 {
            return;
        }
        let (budget, max_single) = pressure_limits();
        if budget == 0 || cap > max_single {
            return;
        }
        let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        pool.trim(budget, max_single);
        pool.last_used = Some(Instant::now());
        if pool.bytes + cap <= budget {
            pool.bytes += cap;
            pool.spares.push(buf);
        }
    }
}

pub(super) fn drain_idle() {
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
    if !pool.spares.is_empty() && pool.last_used.is_none_or(|t| t.elapsed() >= IDLE_DRAIN) {
        pool.spares.clear();
        pool.bytes = 0;
    }
}
