use super::*;

pub const PAGE: usize = 64 << 10;

pub(in crate::Graphics::MemoryManagement::Pager) const SLOT: usize = 4 << 10;

pub(in crate::Graphics::MemoryManagement::Pager) const BIG: u64 = 61442;

pub(in crate::Graphics::MemoryManagement::Pager) const MAX_ORDER: usize = 20;

#[derive(Clone, Copy, Debug)]
pub struct Title {
    pub lock: usize,
    pub lock_fn: usize,
    pub unlock_fn: usize,

    pub used: usize,
    pub budget: usize,
    pub starved: usize,
    pub peak: usize,

    pub categories: usize,
}

pub(in crate::Graphics::MemoryManagement::Pager) const CATEGORIES: usize = 10;

pub(in crate::Graphics::MemoryManagement::Pager) static TITLE: OnceLock<Title> = OnceLock::new();

pub(in crate::Graphics::MemoryManagement::Pager) static ASKED: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::MemoryManagement::Pager) static IN_FLIGHT: OnceLock<fn(usize, usize) -> bool> = OnceLock::new();

pub(in crate::Graphics::MemoryManagement::Pager) static ARENA: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

pub(in crate::Graphics::MemoryManagement::Pager) static RESERVED: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn meets_window(at: u64, len: u64) -> bool {
    let (base, size) = (ARENA[0].load(Relaxed) as u64, RESERVED.load(Relaxed) as u64);
    size != 0 && at < base + size && base < at.saturating_add(len.max(1))
}

pub(crate) fn in_arena(at: usize, len: usize) -> bool {
    let (base, size) = (ARENA[0].load(Relaxed), ARENA[1].load(Relaxed));
    size != 0 && at >= base && at.checked_add(len).is_some_and(|end| end <= base + size)
}

pub fn install(title: Title, in_flight: fn(usize, usize) -> bool, budget: Option<u64>) {
    let _ = TITLE.set(title);
    let _ = IN_FLIGHT.set(in_flight);
    ASKED.store(budget.unwrap_or(0), Relaxed);
}

/// The card's own memory in bytes: the host's adapter when it is made, else
/// the high-performance adapter DXGI ranks first (0 when unknown).
pub(in crate::Graphics::MemoryManagement::Pager) fn card_bytes() -> u64 {
    if let Some(mb) = crate::Graphics::Host::host().and_then(|h| h.dedicated_vram_mb()) {
        return mb << 20;
    }
    crate::Graphics::Dxgi::ranked_hardware_adapters()
        .first()
        .map_or(0, |a| a.dedicated_bytes)
}

pub(in crate::Graphics::MemoryManagement::Pager) fn frame_generation_on() -> bool {
    if crate::Graphics::DlssFrameGen::asked() > 0 {
        return true;
    }
    crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::FrameGeneration).is_ok_and(|v| {
        let v = v.trim().to_ascii_lowercase();
        v.starts_with(|c: char| c.is_ascii_digit() && c != '0' && c != '1')
    })
}

/// stream auto (on by default, `0` off): with no `--stream-budget`,
/// a card under 10 GB has the title's streamed pool held to a share of its
/// memory, so the pool, our own copies and (with frame generation) its
/// pictures fit beside each other instead of pushing textures out of the card
/// and back every few frames. Of the card's memory: 2/5 with frame
/// generation, 12/25 without on a card of 7 GB and up, 1/3 below (1/4 with
/// frame generation). Only ever lowers the title's own budget.
pub(in crate::Graphics::MemoryManagement::Pager) fn auto_budget(card: u64, frame_gen: bool) -> u64 {
    const SMALL_CARD: u64 = 10 << 30;
    const EIGHT_GB_CLASS: u64 = 7 << 30;
    if card == 0 || card >= SMALL_CARD {
        return 0;
    }
    let (num, den) = match (card >= EIGHT_GB_CLASS, frame_gen) {
        (true, true) => (2, 5),
        (true, false) => (12, 25),
        (false, true) => (1, 4),
        (false, false) => (1, 3),
    };
    (card / den * num) & !0xFFFF
}

pub(in crate::Graphics::MemoryManagement::Pager) fn lower_budget() {
    let mut asked = ASKED.load(Relaxed) & !0xFFFF;
    let mut why = "--stream-budget";
    if asked == 0 && Err::<String, std::env::VarError>(std::env::VarError::NotPresent).map_or(true, |v| v.trim() != "0") {
        let card = card_bytes();
        let frame_gen = frame_generation_on();
        asked = auto_budget(card, frame_gen);
        why = "auto for this card's memory, stream auto=0 keeps the title's";
        if asked != 0 {
            tracing::info!(
                card_mb = card >> 20,
                frame_gen,
                budget_mb = asked >> 20,
                "streamed memory: a budget for a card under 10 GB"
            );
        }
    }
    if asked == 0 {
        return;
    }
    let t = title();
    // SAFETY: app pool budget, eight bytes in its mapped image.
    let own = unsafe { (t.budget as *const u64).read_volatile() };
    if own == 0 || asked >= own {
        tracing::warn!(
            asked_mb = asked >> 20,
            title_mb = own >> 20,
            why,
            "streamed memory: the budget asked for is not below the title's, which stays"
        );
        return;
    }
    let mut categories = [[0u64; 2]; CATEGORIES];
    for (i, c) in categories.iter_mut().enumerate() {
        let at = (t.categories + i * 8) as *mut u64;
        // SAFETY: app ten budgets, eight bytes each, in its mapped

        unsafe {
            c[0] = at.read_volatile();
            c[1] = ((u128::from(c[0]) * u128::from(asked) / u128::from(own)) as u64) & !0xFFFF;
            at.write_volatile(c[1]);
        }
    }
    // SAFETY: app pool budget, as above.
    unsafe { (t.budget as *mut u64).write_volatile(asked) };
    let mb = |i: usize| {
        categories
            .iter()
            .map(|c| format!("{:.1}", c[i] as f64 / 1048576.0))
            .collect::<Vec<_>>()
            .join(", ")
    };
    tracing::info!(
        "streamed memory: app pool budget lowered from {} MB to {} MB ({why}), its category budgets from {} MB to {} MB",
        own >> 20,
        asked >> 20,
        mb(0),
        mb(1)
    );
}

pub fn open(base: usize, len: usize) {
    let pages = (len / PAGE) as u32;
    RESERVED.store(len, Relaxed);
    ARENA[0].store(base, Relaxed);
    ARENA[1].store(pages as usize * PAGE, Relaxed);
    *state() = Some(State::new(base, pages));
    lower_budget();
    tracing::debug!(
        base = format_args!("{base:#x}"),
        len = format_args!("{:#x}", pages as usize * PAGE),
        "streamed memory: runtime allocator serves the pager's hand-outs from this arena (both of the pager's \
         windows)"
    );

    crate::Graphics::RayTracing::window_opened(base as u64, len as u64);
}

pub fn not_reserved(len: usize) {
    tracing::error!(
        len = format_args!("{len:#x}"),
        "streamed memory: the arena could not be reserved; the pager's windows stay unset"
    );
}

pub(in crate::Graphics::MemoryManagement::Pager) fn title() -> &'static Title {
    TITLE
        .get()
        .expect("the allocator is installed before the title runs")
}

pub(in crate::Graphics::MemoryManagement::Pager) struct Locked(pub(in crate::Graphics::MemoryManagement::Pager) &'static Title);

impl Locked {
    pub(in crate::Graphics::MemoryManagement::Pager) fn take() -> Locked {
        let t = title();
        // SAFETY: app lock function on its lock, as its pager calls it.
        let lock: extern "system" fn(usize) = unsafe { std::mem::transmute(t.lock_fn) };
        lock(t.lock);
        Locked(t)
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: as above.
        let unlock: extern "system" fn(usize) = unsafe { std::mem::transmute(self.0.unlock_fn) };
        unlock(self.0.lock);
    }
}

impl Locked {
    pub(in crate::Graphics::MemoryManagement::Pager) fn used(&self) -> u64 {
        // SAFETY: app counter, eight bytes in its image; written

        unsafe { (self.0.used as *const u64).read_volatile() }
    }
    pub(in crate::Graphics::MemoryManagement::Pager) fn set_used(&self, v: u64) {
        // SAFETY: as above.
        unsafe { (self.0.used as *mut u64).write_volatile(v) }
    }
    pub(in crate::Graphics::MemoryManagement::Pager) fn budget(&self) -> u64 {
        // SAFETY: as above.
        unsafe { (self.0.budget as *const u64).read_volatile() }
    }
    pub(in crate::Graphics::MemoryManagement::Pager) fn starve(&self) {
        // SAFETY: app flag, a byte in its image.
        unsafe { (self.0.starved as *mut u8).write_volatile(1) }
    }
    pub(in crate::Graphics::MemoryManagement::Pager) fn peak(&self) {
        let used = self.used();
        // SAFETY: app peak, eight bytes in its image.
        unsafe {
            let peak = self.0.peak as *mut u64;
            if peak.read_volatile() < used {
                peak.write_volatile(used);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::Graphics::MemoryManagement::Pager) enum Kind {
    Cpu,

    Gpu,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::Graphics::MemoryManagement::Pager) struct Block {
    pub(in crate::Graphics::MemoryManagement::Pager) order: u8,
    pub(in crate::Graphics::MemoryManagement::Pager) kind: Kind,

    pub(in crate::Graphics::MemoryManagement::Pager) committed: u32,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::Graphics::MemoryManagement::Pager) struct Small {
    pub(in crate::Graphics::MemoryManagement::Pager) gpu: bool,
    pub(in crate::Graphics::MemoryManagement::Pager) used: u16,
}

pub(in crate::Graphics::MemoryManagement::Pager) fn longest_free(used: u16) -> (u32, u32) {
    let (mut best, mut at, mut run) = ((0, 0), 0, 0);
    for slot in 0..16 {
        if used >> slot & 1 == 0 {
            if run == 0 {
                at = slot;
            }
            run += 1;
            if run > best.1 {
                best = (at, run);
            }
        } else {
            run = 0;
        }
    }
    best
}

pub(in crate::Graphics::MemoryManagement::Pager) fn first_fit(used: u16, n: u32) -> Option<u32> {
    let mask = ((1u32 << n) - 1) as u16;
    (0..=16 - n).find(|&slot| used & (mask << slot) == 0)
}

pub(in crate::Graphics::MemoryManagement::Pager) struct Buddy {
    pub(in crate::Graphics::MemoryManagement::Pager) free: Vec<BTreeSet<u32>>,
}

impl Buddy {
    pub(in crate::Graphics::MemoryManagement::Pager) fn new(pages: u32) -> Buddy {
        let mut free = vec![BTreeSet::new(); MAX_ORDER + 1];
        let mut at = 0u32;
        while at < pages {
            let order = (0..=MAX_ORDER as u32)
                .rev()
                .find(|&k| at % (1 << k) == 0 && at as u64 + (1u64 << k) <= pages as u64)
                .unwrap_or(0);
            free[order as usize].insert(at);
            at += 1 << order;
        }
        Buddy { free }
    }

    pub(in crate::Graphics::MemoryManagement::Pager) fn take(&mut self, order: usize) -> Option<u32> {
        let (mut k, at) = (order..=MAX_ORDER)
            .filter_map(|k| Some((k, *self.free[k].first()?)))
            .min_by_key(|&(_, at)| at)?;
        self.free[k].remove(&at);
        while k > order {
            k -= 1;
            self.free[k].insert(at + (1 << k));
        }
        Some(at)
    }

    pub(in crate::Graphics::MemoryManagement::Pager) fn give(&mut self, mut at: u32, mut order: usize) {
        while order < MAX_ORDER {
            let buddy = at ^ (1 << order);
            if !self.free[order].remove(&buddy) {
                break;
            }
            at = at.min(buddy);
            order += 1;
        }
        self.free[order].insert(at);
    }
}

pub(in crate::Graphics::MemoryManagement::Pager) fn order_for(bytes: u64) -> usize {
    let pages = bytes.div_ceil(PAGE as u64).max(1);
    pages.next_power_of_two().trailing_zeros() as usize
}

pub(in crate::Graphics::MemoryManagement::Pager) fn round64k(bytes: u64) -> u64 {
    bytes.wrapping_add(0xFFFF) & !0xFFFF
}

pub(in crate::Graphics::MemoryManagement::Pager) struct State {
    pub(in crate::Graphics::MemoryManagement::Pager) base: usize,
    pub(in crate::Graphics::MemoryManagement::Pager) pages: u32,
    pub(in crate::Graphics::MemoryManagement::Pager) buddy: Buddy,

    pub(in crate::Graphics::MemoryManagement::Pager) blocks: BTreeMap<u32, Block>,

    pub(in crate::Graphics::MemoryManagement::Pager) small: BTreeMap<u32, Small>,
    pub(in crate::Graphics::MemoryManagement::Pager) runs: [[BTreeSet<u32>; 17]; 2],

    pub(in crate::Graphics::MemoryManagement::Pager) resting: Vec<(u32, usize, u32)>,

    pub(in crate::Graphics::MemoryManagement::Pager) counted: u64,
}

pub(in crate::Graphics::MemoryManagement::Pager) static STATE: Mutex<Option<State>> = Mutex::new(None);

pub(in crate::Graphics::MemoryManagement::Pager) fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}
