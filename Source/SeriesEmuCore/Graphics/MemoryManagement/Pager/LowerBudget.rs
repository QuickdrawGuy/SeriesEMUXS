use super::*;

pub const PAGE: usize = 64 << 10;
const PAGE_SHIFT: u32 = 16;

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

pub(in crate::Graphics::MemoryManagement::Pager) static ARENA: [AtomicUsize; 2] =
    [AtomicUsize::new(0), AtomicUsize::new(0)];

pub(in crate::Graphics::MemoryManagement::Pager) static RESERVED: AtomicUsize = AtomicUsize::new(0);

#[inline(always)]
pub(crate) fn meets_window(at: u64, len: u64) -> bool {
    let base = ARENA[0].load(Relaxed) as u64;
    let size = RESERVED.load(Relaxed) as u64;
    size != 0 && at < base.saturating_add(size) && base < at.saturating_add(len.max(1))
}

#[inline(always)]
pub(crate) fn in_arena(at: usize, len: usize) -> bool {
    let base = ARENA[0].load(Relaxed);
    let size = ARENA[1].load(Relaxed);
    size != 0 && at >= base && len <= size && (at - base) <= (size - len)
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
    crate::System::LaunchOptions::Var(crate::System::LaunchOptions::LaunchOption::FrameGeneration)
        .is_ok_and(|v| {
            let v = v.trim();
            v.as_bytes()
                .first()
                .is_some_and(|&b| b.is_ascii_digit() && b != b'0' && b != b'1')
        })
}

/// Automatic streaming limit in bytes when no `--stream-budget` is supplied.
/// Zero leaves the title's budget unchanged. A limit can only lower it.
#[inline]
pub(in crate::Graphics::MemoryManagement::Pager) const fn auto_budget(
    card: u64,
    frame_gen: bool,
) -> u64
{
    const HIGH_END_CARD: u64 = 10 << 30;
    const EIGHT_GB_CLASS: u64 = 7 << 30;
    const SIX_GB_CLASS: u64 = (4 << 30) + (512 << 20);
    if card == 0 || card >= HIGH_END_CARD
    {
        /*High-end 12/16/24+ GB GPUs stay completely unthrottled.*/
        return 0;
    }
    let (num, den) = if card >= EIGHT_GB_CLASS
    {
        if crate::Graphics::Dxgi::VramTier::from_dedicated_bytes(card).is_8gb_class()
        {
            // Leave 4 GiB of the 5.5 GiB target for other allocations, even with frame generation.
            return 1536 << 20;
        }
        // Keep proportional limits for 10 GB cards reporting less than 10 GiB.
        if frame_gen { (2, 5) } else { (12, 25) }
    }
    else if card >= SIX_GB_CLASS
    {
        /*Silent 6 GB tier: ~1.84 GB w/ FG, ~2.05 GB w/o FG.*/
        if frame_gen { (3, 10) } else { (1, 3) }
    }
    else
    {
        /*Silent 4 GB tier: ~0.82 GB w/ FG, ~1.02 GB w/o FG so render targets + DWM fit inside a ~3.2 GB DXGI budget.*/
        if frame_gen { (1, 5) } else { (1, 4) }
    };
    (card / den * num) & !0xFFFF
}

pub(in crate::Graphics::MemoryManagement::Pager) fn lower_budget() {
    let mut asked = ASKED.load(Relaxed) & !0xFFFF;
    let mut why = "--stream-budget";
    if asked == 0 {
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
        // SAFETY: app ten budgets, eight bytes each, in its mapped image.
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
    let pages = (len >> PAGE_SHIFT) as u32;
    let arena_len = (pages as usize) << PAGE_SHIFT;
    RESERVED.store(len, Relaxed);
    ARENA[0].store(base, Relaxed);
    ARENA[1].store(arena_len, Relaxed);
    *state() = Some(State::new(base, pages));
    lower_budget();
    tracing::debug!(
        base = format_args!("{base:#x}"),
        len = format_args!("{arena_len:#x}"),
        "streamed memory: runtime allocator serves the pager's hand-outs from this arena (both of the pager's \
         windows)"
    );

    crate::Graphics::RayTracing::window_opened(base as u64, len as u64);
}

#[cold]
#[inline(never)]
pub fn not_reserved(len: usize) {
    tracing::error!(
        len = format_args!("{len:#x}"),
        "streamed memory: the arena could not be reserved; the pager's windows stay unset"
    );
}

#[inline(always)]
pub(in crate::Graphics::MemoryManagement::Pager) fn title() -> &'static Title {
    TITLE
        .get()
        .expect("the allocator is installed before the title runs")
}

pub(in crate::Graphics::MemoryManagement::Pager) struct Locked(
    pub(in crate::Graphics::MemoryManagement::Pager) &'static Title,
);

impl Locked {
    #[inline(always)]
    pub(in crate::Graphics::MemoryManagement::Pager) fn take() -> Locked {
        let t = title();
        // SAFETY: app lock function on its lock, as its pager calls it.
        let lock: extern "system" fn(usize) = unsafe { std::mem::transmute(t.lock_fn) };
        lock(t.lock);
        Locked(t)
    }
}

impl Drop for Locked {
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: as above.
        let unlock: extern "system" fn(usize) = unsafe { std::mem::transmute(self.0.unlock_fn) };
        unlock(self.0.lock);
    }
}

impl Locked {
    #[inline(always)]
    pub(in crate::Graphics::MemoryManagement::Pager) fn used(&self) -> u64 {
        // SAFETY: app counter, eight bytes in its image.
        unsafe { (self.0.used as *const u64).read_volatile() }
    }

    #[inline(always)]
    pub(in crate::Graphics::MemoryManagement::Pager) fn set_used(&self, v: u64) {
        // SAFETY: as above.
        unsafe { (self.0.used as *mut u64).write_volatile(v) }
    }

    #[inline(always)]
    pub(in crate::Graphics::MemoryManagement::Pager) fn budget(&self) -> u64 {
        // SAFETY: as above.
        unsafe { (self.0.budget as *const u64).read_volatile() }
    }

    #[inline(always)]
    pub(in crate::Graphics::MemoryManagement::Pager) fn starve(&self) {
        // SAFETY: app flag, a byte in its image.
        unsafe { (self.0.starved as *mut u8).write_volatile(1) }
    }

    #[inline(always)]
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

#[inline]
pub(in crate::Graphics::MemoryManagement::Pager) fn longest_free(used: u16) -> (u32, u32) {
    if used == 0 {
        return (0, 16);
    }
    if used == u16::MAX {
        return (0, 0);
    }
    let mut free = !used;
    let mut best = (0u32, 0u32);
    while free != 0 {
        let at = free.trailing_zeros();
        let run = (free >> at).trailing_ones();
        if run > best.1 {
            best = (at, run);
        }
        if at + run >= 16 {
            break;
        }
        free &= !((((1u32 << run) - 1) << at) as u16);
    }
    best
}

#[inline]
pub(in crate::Graphics::MemoryManagement::Pager) fn first_fit(used: u16, n: u32) -> Option<u32> {
    if n == 0 {
        return Some(0);
    }
    if n > 16 || used == u16::MAX {
        return None;
    }
    let mut free = !used;
    if n == 1 {
        return Some(free.trailing_zeros());
    }
    while free != 0 {
        let at = free.trailing_zeros();
        let run = (free >> at).trailing_ones();
        if run >= n {
            return Some(at);
        }
        if at + run >= 16 {
            break;
        }
        free &= !((((1u32 << run) - 1) << at) as u16);
    }
    None
}

pub(in crate::Graphics::MemoryManagement::Pager) struct Buddy {
    pub(in crate::Graphics::MemoryManagement::Pager) free: [BTreeSet<u32>; MAX_ORDER + 1],
    non_empty: u32,
}

impl Buddy {
    pub(in crate::Graphics::MemoryManagement::Pager) fn new(pages: u32) -> Buddy {
        let mut free = [const { BTreeSet::new() }; MAX_ORDER + 1];
        let mut non_empty = 0u32;
        let mut at = 0u32;
        while at < pages {
            let max_align = if at == 0 {
                MAX_ORDER as u32
            } else {
                at.trailing_zeros().min(MAX_ORDER as u32)
            };
            let max_size = (pages - at).ilog2().min(MAX_ORDER as u32);
            let order = max_align.min(max_size) as usize;
            free[order].insert(at);
            non_empty |= 1u32 << order;
            at += 1u32 << order;
        }
        Buddy { free, non_empty }
    }

    #[inline]
    pub(in crate::Graphics::MemoryManagement::Pager) fn take(&mut self, order: usize) -> Option<u32> {
        let mut mask = self.non_empty & (!0u32 << order);
        if mask == 0 {
            return None;
        }
        let mut best_k = 0usize;
        let mut best_at = u32::MAX;
        while mask != 0 {
            let k = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            if let Some(&at) = self.free[k].first()
                && at < best_at
            {
                best_at = at;
                best_k = k;
            }
        }
        if best_at == u32::MAX {
            return None;
        }
        self.free[best_k].pop_first();
        if self.free[best_k].is_empty() {
            self.non_empty &= !(1u32 << best_k);
        }
        let mut k = best_k;
        while k > order {
            k -= 1;
            self.free[k].insert(best_at + (1u32 << k));
            self.non_empty |= 1u32 << k;
        }
        Some(best_at)
    }

    #[inline]
    pub(in crate::Graphics::MemoryManagement::Pager) fn give(
        &mut self,
        mut at: u32,
        mut order: usize,
    ) {
        while order < MAX_ORDER {
            if (self.non_empty & (1u32 << order)) == 0 {
                break;
            }
            let buddy = at ^ (1u32 << order);
            if !self.free[order].remove(&buddy) {
                break;
            }
            if self.free[order].is_empty() {
                self.non_empty &= !(1u32 << order);
            }
            at = at.min(buddy);
            order += 1;
        }
        self.free[order].insert(at);
        self.non_empty |= 1u32 << order;
    }
}

#[inline(always)]
pub(in crate::Graphics::MemoryManagement::Pager) const fn order_for(bytes: u64) -> usize {
    let pages = (bytes.saturating_add(PAGE as u64 - 1)) >> PAGE_SHIFT;
    let pages = if pages == 0 { 1 } else { pages };
    pages.next_power_of_two().trailing_zeros() as usize
}

#[inline(always)]
pub(in crate::Graphics::MemoryManagement::Pager) const fn round64k(bytes: u64) -> u64 {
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

pub(in crate::Graphics::MemoryManagement::Pager) static STATE: Mutex<Option<State>> =
    Mutex::new(None);

#[inline(always)]
pub(in crate::Graphics::MemoryManagement::Pager) fn state()
-> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_budget_caps_8gb_cards_with_or_without_frame_generation() {
        for frame_gen in [false, true] {
            for mb in [7_168u64, 7_968, 8_192, 8_704] {
                assert_eq!(auto_budget(mb << 20, frame_gen), 1536 << 20);
            }
        }
    }

    #[test]
    fn auto_budget_keeps_high_end_unthrottled_and_scales_smaller_cards() {
        const GIB: u64 = 1 << 30;
        assert_eq!(auto_budget(0, false), 0);
        assert_eq!(auto_budget(10 * GIB, false), 0);
        assert_eq!(auto_budget(16 * GIB, false), 0);
        assert_eq!(auto_budget(16 * GIB, true), 0);

        // Some 10 GB cards report slightly less than 10 GiB through DXGI.
        let ten_no_fg = auto_budget(10_067 << 20, false);
        let ten_fg = auto_budget(10_067 << 20, true);
        assert!(ten_no_fg > ten_fg && ten_fg > 3 * GIB);

        let six_no_fg = auto_budget(6 * GIB, false);
        let six_fg = auto_budget(6 * GIB, true);
        assert!(six_no_fg > six_fg && six_fg > GIB);

        let four_no_fg = auto_budget(4 * GIB, false);
        let four_fg = auto_budget(4 * GIB, true);
        assert!(four_no_fg > four_fg && four_fg > 0);
    }
}
