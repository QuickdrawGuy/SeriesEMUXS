use super::*;

impl HostList {
    #[inline]
    pub(crate) fn hold_copy(
        &self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    ) -> bool {
        let copy = std::sync::Arc::as_ptr(shadow) as usize;
        let lately = &self.held_lately[(copy >> 6) % HELD_LATELY];
        if lately.load(Ordering::Relaxed) == copy {
            return false;
        }
        let mut deferred = self.deferred();
        let first = match deferred.copies_held.entry(copy) {
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(std::sync::Arc::clone(shadow));
                true
            }
            std::collections::hash_map::Entry::Occupied(_) => false,
        };
        lately.store(copy, Ordering::Relaxed);
        first
    }

    #[inline]
    pub(crate) fn keep(&self, object: &impl Interface) {
        let raw = object.as_raw() as usize;
        let slot = &self.kept_lately[(raw >> 5) & (KEPT_LATELY - 1)];
        if slot.load(Ordering::Relaxed) == raw {
            return;
        }
        let mut deferred = self.deferred();
        if deferred.kept_ids.insert(raw)
            && let Ok(object) = object.cast::<windows::core::IUnknown>()
        {
            deferred.kept.push(object);
        }
        slot.store(raw, Ordering::Relaxed);
    }

    #[inline]
    pub(crate) fn first(&self, id: usize) -> bool {
        self.deferred().kept_ids.insert(id)
    }

    #[inline]
    pub(crate) fn hold(&self, thing: Box<dyn std::any::Any + Send>) {
        self.deferred().held.push(thing);
    }

    #[inline(always)]
    pub(crate) fn queries(&self) -> &crate::Graphics::Query::OnList {
        &self.queries
    }

    #[inline(always)]
    pub(crate) fn id(&self) -> u64 {
        self.id.load(Ordering::Relaxed)
    }

    #[inline]
    pub(crate) fn first_use(&self, key: usize) -> bool {
        let slot = &self.textures_lately[(key >> 5) & (KEPT_LATELY - 1)];
        if slot.load(Ordering::Relaxed) == key {
            return false;
        }
        let inserted = self.deferred().textures.insert(key);
        slot.store(key, Ordering::Relaxed);
        inserted
    }

    #[inline]
    pub(crate) fn defer(&self, work: impl Fn() + Send + 'static) {
        let mut deferred = self.deferred();
        deferred.copies.push(Step::Run(Box::new(work)));
        deferred.refreshed.clear();
        self.refresh_epoch.fetch_add(1, Ordering::Relaxed);
    }

    #[inline]
    pub(crate) fn defer_host(&self, work: impl Fn() + Send + 'static) {
        self.deferred().copies.push(Step::Host(Box::new(work)));
    }

    #[inline]
    pub(crate) fn defer_host_read(
        &self,
        src: *const u8,
        len: usize,
        work: impl Fn() + Send + 'static,
    ) {
        self.deferred()
            .copies
            .push(Step::HostRead(src as usize, len, Box::new(work)));
    }

    pub(in crate::Graphics::Host) fn run_deferred(&self, batch: &mut Batch) {
        let _zone = crate::Profiling::zone!("steps of a list");
        {
            let mut deferred = self.deferred();
            deferred.at_close.run(false);
        }

        self.card_declared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.card_closed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();

        let has_planned = PLANNED.with(|p| !p.borrow().is_empty());
        let fine = crate::Profiling::fine();
        let mut prep_us = 0u64;
        let mut prep_bytes = 0u64;

        for step in &self.deferred().copies {
            let _zone = if fine {
                use crate::Profiling::location as at;
                crate::Profiling::Zone::at(match step {
                    Step::Copy(..) => at!("step: title buffer copy"),
                    Step::Fill(..) => at!("step: fill of upload memory"),
                    Step::Refresh(..) => at!("step: refresh"),
                    Step::Exact(..) => at!("step: exact refresh"),
                    Step::Run(_) => at!("step: work that may write title memory"),
                    Step::Host(_) | Step::HostRead(..) => at!("step: host work"),
                    Step::GpuWrite(..) => at!("step: shader writes declared"),
                })
            } else {
                crate::Profiling::Zone::off()
            };

            match step {
                &Step::Copy(dst, src, len, _made) => {
                    if has_planned
                        && let Some((source, dest, extra)) =
                            PLANNED.with(|p| match p.borrow().get(&(step as *const Step as usize)) {
                                Some(Planned::Copy(a, b, _, _, extra)) => {
                                    Some((std::sync::Arc::clone(a), std::sync::Arc::clone(b), extra.clone()))
                                }
                                _ => None,
                            })
                    {
                        self.copy_on_card(&source, &dest, dst, src, len, batch);
                        CARD_ORDER[0].fetch_add(1, Ordering::Relaxed);
                        CARD_ORDER[1].fetch_add(len as u64, Ordering::Relaxed);
                        for (other, a, b) in &extra {
                            self.copy_on_card(&source, other, *a, src + (a - dst), b - a, batch);
                        }
                        if !extra.is_empty() {
                            CARD_ORDER[8].fetch_add(extra.len() as u64, Ordering::Relaxed);
                        }
                        continue;
                    }
                    let started = std::time::Instant::now();
                    batch.title_written();
                    let _phase =
                        crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::Steps);
                    let read = crate::Graphics::SafeCopy::step();
                    copy_mapped(dst as *mut u8, src as *const u8, len, true);
                    drop(read);
                    crate::Graphics::Watch::wrote(dst, len);
                    prep_us += started.elapsed().as_micros() as u64;
                    prep_bytes += len as u64;
                }
                &Step::Fill(dst, src, len, _made) => {
                    if has_planned
                        && let Some((shadow, chunk, at, from)) =
                            PLANNED.with(|p| match p.borrow().get(&(step as *const Step as usize)) {
                                Some(Planned::Fill(shadow, chunk, at, from, ..)) => Some((
                                    std::sync::Arc::clone(shadow),
                                    chunk.clone(),
                                    *at,
                                    *from,
                                )),
                                _ => None,
                            })
                    {
                        batch.add(&shadow, src, len, Ask::sized(Who::Fill, len as u64));
                        self.card_fills
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push((chunk, at, shadow, from, len as u64));
                        FILL_LATE[0].fetch_add(1, Ordering::Relaxed);
                        FILL_LATE[4].fetch_add(len as u64, Ordering::Relaxed);
                        continue;
                    }
                    let started = std::time::Instant::now();
                    let _phase =
                        crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::Steps);
                    let read = crate::Graphics::SafeCopy::step();
                    copy_mapped(dst as *mut u8, src as *const u8, len, false);
                    drop(read);
                    prep_us += started.elapsed().as_micros() as u64;
                    prep_bytes += len as u64;
                }
                Step::Refresh(shadow, address, len, ask) => {
                    if has_planned {
                        PLANNED.with(|p| {
                            if let Some(Planned::Refresh(pieces)) =
                                p.borrow().get(&(step as *const Step as usize))
                            {
                                let mut bytes_total = 0u64;
                                for (source, a, b) in pieces {
                                    if let (Some(from), Some(to)) =
                                        (source.offset_in(*a as u64), shadow.offset_in(*a as u64))
                                    {
                                        {
                                            let _phase = crate::Graphics::VmCalls::enter(
                                                crate::Graphics::VmCalls::Phase::Declare,
                                            );
                                            shadow.closing(*a, b - a);
                                        }
                                        self.card_closed
                                            .lock()
                                            .unwrap_or_else(|e| e.into_inner())
                                            .push((
                                                std::sync::Arc::clone(shadow),
                                                *a,
                                                b - a,
                                                std::sync::Arc::clone(source),
                                            ));
                                        CARD_COPIES.with(|c| {
                                            c.borrow_mut().push(CardCopy {
                                                src: std::sync::Arc::clone(source),
                                                from,
                                                dst: std::sync::Arc::clone(shadow),
                                                to,
                                                len: (b - a) as u64,
                                            })
                                        });
                                        bytes_total += (b - a) as u64;
                                    }
                                }
                                if bytes_total != 0 {
                                    CARD_ORDER[4].fetch_add(bytes_total, Ordering::Relaxed);
                                }
                                CARD_ORDER[3].fetch_add(1, Ordering::Relaxed);
                                if !shadow.carded() {
                                    CARD_ORDER[9].fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        });
                    }
                    batch.add(shadow, *address, *len, *ask);
                }
                Step::Exact(shadow, address, len, ask) => {
                    batch.add_exact(shadow, *address, *len, *ask);
                }
                Step::Run(work) | Step::Host(work) | Step::HostRead(_, _, work) => {
                    let is_run = matches!(step, Step::Run(_));
                    if is_run {
                        batch.title_written();
                    }
                    let phase =
                        crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::Steps);
                    work();
                    drop(phase);
                    if is_run {
                        crate::Graphics::Watch::ask_once_end();
                    }
                }
                Step::GpuWrite(shadow, address, len) => {
                    if batch.has(shadow) {
                        let _phase = crate::Graphics::VmCalls::enter(
                            crate::Graphics::VmCalls::Phase::RefreshOne,
                        );
                        batch.flush_one(shadow);
                    }
                    let _phase =
                        crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::Declare);
                    shadow.writing(*address, *len);
                }
            }
        }

        if prep_us != 0 {
            PREPARING[0].fetch_add(prep_us, Ordering::Relaxed);
        }
        if prep_bytes != 0 {
            PREPARING[1].fetch_add(prep_bytes, Ordering::Relaxed);
        }
    }
}

pub(in crate::Graphics::Host) const WIDE_FROM: usize = 4;

pub(in crate::Graphics::Host) static WIDE_REFRESH: [std::sync::atomic::AtomicU64; 6] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 6];

#[derive(Default)]
pub(in crate::Graphics::Host) struct Batch {
    pub(in crate::Graphics::Host) refreshes: Vec<Gathered>,
    pub(in crate::Graphics::Host) index: FastMap<usize, usize>,
}

pub(in crate::Graphics::Host) struct Gathered {
    pub(in crate::Graphics::Host) shadow: std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    pub(in crate::Graphics::Host) from: usize,
    pub(in crate::Graphics::Host) to: usize,
    pub(in crate::Graphics::Host) exact: Vec<(usize, usize)>,
}

impl Batch {
    #[inline]
    pub(in crate::Graphics::Host) fn entry(
        &mut self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    ) -> &mut Gathered {
        let key = std::sync::Arc::as_ptr(shadow) as usize;
        let at = *self.index.entry(key).or_insert_with(|| {
            let idx = self.refreshes.len();
            self.refreshes.push(Gathered {
                shadow: std::sync::Arc::clone(shadow),
                from: usize::MAX,
                to: 0,
                exact: Vec::new(),
            });
            idx
        });
        &mut self.refreshes[at]
    }

    #[inline]
    pub(in crate::Graphics::Host) fn add(
        &mut self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        address: usize,
        len: usize,
        ask: Ask,
    ) {
        let end = address + len;
        let r = self.entry(shadow);
        r.from = r.from.min(address);
        r.to = r.to.max(end);
        let _ = ask;
    }

    #[inline]
    pub(in crate::Graphics::Host) fn add_exact(
        &mut self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        address: usize,
        len: usize,
        ask: Ask,
    ) {
        let r = self.entry(shadow);
        r.exact.push((address, address + len));
        let _ = ask;
    }

    #[inline(always)]
    pub(in crate::Graphics::Host) fn has(
        &self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    ) -> bool {
        !self.index.is_empty()
            && self
                .index
                .contains_key(&(std::sync::Arc::as_ptr(shadow) as usize))
    }

    pub(in crate::Graphics::Host) fn flush_one(
        &mut self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
    ) {
        let Some(at) = self
            .index
            .remove(&(std::sync::Arc::as_ptr(shadow) as usize))
        else {
            return;
        };
        let gathered = self.refreshes.swap_remove(at);
        if let Some(moved) = self.refreshes.get(at) {
            self.index
                .insert(std::sync::Arc::as_ptr(&moved.shadow) as usize, at);
        }
        Self::update(gathered);
    }

    pub(in crate::Graphics::Host) fn update(gathered: Gathered) {
        let Gathered {
            shadow, from, to, ..
        } = &gathered;
        let mut us = 0u64;
        let mut bytes = 0u64;
        if from <= to {
            let started = std::time::Instant::now();
            bytes += shadow.update(*from, to - from) as u64;
            us += started.elapsed().as_micros() as u64;
        }
        if !gathered.exact.is_empty() {
            let started = std::time::Instant::now();
            let (_ranges, copied, _busy) = shadow.take_exact(&gathered.exact);
            bytes += copied as u64;
            us += started.elapsed().as_micros() as u64;
        }
        if us != 0 {
            PREPARING[0].fetch_add(us, Ordering::Relaxed);
        }
        if bytes != 0 {
            PREPARING[1].fetch_add(bytes, Ordering::Relaxed);
        }
    }

    #[inline]
    pub(in crate::Graphics::Host) fn title_written(&mut self) {
        if !self.refreshes.is_empty() {
            self.flush();
        }
    }

    pub(in crate::Graphics::Host) fn flush(&mut self) {
        if self.refreshes.is_empty() {
            return;
        }
        let _zone = crate::Profiling::zone!("flush: refreshes");
        self.index.clear();
        let count = self.refreshes.len();
        let _phase = crate::Graphics::VmCalls::enter(if count >= WIDE_FROM {
            crate::Graphics::VmCalls::Phase::RefreshWide
        } else {
            crate::Graphics::VmCalls::Phase::RefreshSmall
        });

        let ahead = count > 1;
        if ahead {
            let started = std::time::Instant::now();
            let ranges: Vec<(usize, usize)> = self
                .refreshes
                .iter()
                .filter(|r| r.from <= r.to && !r.shadow.unwatched())
                .map(|r| (r.from, r.to))
                .collect();
            if !ranges.is_empty() {
                crate::Graphics::Watch::ask_ahead(&ranges);
                PREPARING[0].fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
            }
        }
        if count >= WIDE_FROM {
            let started = std::time::Instant::now();
            let before = PREPARING[0].load(Ordering::Relaxed);

            let me = std::thread::current().id();
            let times = std::sync::Arc::new([const { std::sync::atomic::AtomicU64::new(0) }; 3]);
            let n = count as u64;
            let jobs: Vec<Box<dyn FnOnce() + Send>> = self
                .refreshes
                .drain(..)
                .map(|gathered| {
                    let times = std::sync::Arc::clone(&times);
                    Box::new(move || {
                        let at = std::time::Instant::now();
                        Self::update(gathered);
                        let us = at.elapsed().as_micros() as u64;
                        times[0].fetch_add(us, Ordering::Relaxed);
                        times[1].fetch_max(us, Ordering::Relaxed);
                        if std::thread::current().id() == me {
                            times[2].fetch_add(us, Ordering::Relaxed);
                        }
                    }) as Box<dyn FnOnce() + Send>
                })
                .collect();
            crate::Graphics::Shadow::wide_run(jobs);
            let wall = started.elapsed().as_micros() as u64;
            for (i, v) in [
                1,
                wall,
                n,
                times[0].load(Ordering::Relaxed),
                times[1].load(Ordering::Relaxed),
                times[2].load(Ordering::Relaxed),
            ]
            .into_iter()
            .enumerate()
            {
                if v != 0 {
                    WIDE_REFRESH[i].fetch_add(v, Ordering::Relaxed);
                }
            }
            let summed = PREPARING[0].load(Ordering::Relaxed).saturating_sub(before);
            let excess = summed.saturating_sub(started.elapsed().as_micros() as u64);
            if excess != 0 {
                PREPARING[0].fetch_sub(excess, Ordering::Relaxed);
            }
        } else {
            for gathered in self.refreshes.drain(..) {
                Self::update(gathered);
            }
        }
        if ahead {
            crate::Graphics::Watch::ask_ahead_done();
        }
    }
}

#[track_caller]
pub(crate) fn copy_mapped(dst: *mut u8, src: *const u8, len: usize, title_dst: bool) {
    let _zone = crate::Profiling::zone_fine!("copy of title memory");

    if title_dst
        && (crate::Graphics::Pieces::holds(dst as u64, len as u64)
            || crate::Graphics::Pieces::holds(src as u64, len as u64))
    {
        crate::Graphics::Pieces::refused(
            crate::Graphics::Pieces::Refused::TitleCopy,
            dst as u64,
            len as u64,
        );
        return;
    }

    if crate::Graphics::Regions::touches_taken(src as usize, len) {
        crate::Graphics::Regions::stale_read(src as usize, len, std::panic::Location::caller());
    }
    if len == 0 {
        return;
    }

    let _written = title_dst.then(|| {
        crate::Graphics::BufferObjects::layer_writes(dst as usize, len);
        crate::Graphics::Watch::writing(dst as usize, len)
    });

    if read_to(src, dst, len, !title_dst) {
        return;
    }

    if title_dst && !crate::Graphics::Texture::committed(dst, len) {
        return;
    }
    if !title_dst && len >= (64 << 10) {
        read_sparse(src, dst, len);
    } else {
        read_pieces(src, dst, len, !title_dst);
    }
}

pub(in crate::Graphics::Host) fn read_sparse(src: *const u8, dst: *mut u8, len: usize) {
    let _zone = crate::Profiling::zone!("read around unmapped pages");
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_NOACCESS, VirtualQuery,
    };
    let mut offset = 0;
    while offset < len {
        let at = src.wrapping_add(offset);
        let to = dst.wrapping_add(offset);
        let remaining = len - offset;
        // SAFETY: queries virtual memory info into local POD struct.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let size = unsafe { VirtualQuery(at.cast(), &mut info, size_of_val(&info)) };
        let n = (info.BaseAddress as usize)
            .saturating_add(info.RegionSize)
            .saturating_sub(at as usize)
            .min(remaining);
        if size != size_of_val(&info) || n == 0 {
            read_pieces(at, to, remaining, true);
            break;
        }

        let guard = (info.Protect & windows_sys::Win32::System::Memory::PAGE_GUARD) != 0;
        if info.State != MEM_COMMIT || info.Protect == PAGE_NOACCESS || guard {
            // SAFETY: host destination is writable.
            unsafe { to.write_bytes(0, n) };
        } else if !read(at, to, n) {
            read_pieces(at, to, n, true);
        }
        offset += n;
    }
}

pub(in crate::Graphics::Host) fn read_pieces(
    src: *const u8,
    dst: *mut u8,
    len: usize,
    in_place: bool,
) {
    for_pieces(src as usize, len, 64 << 10, |at, n| {
        let to = dst.wrapping_add(at - src as usize);
        if !read_to(at as *const u8, to, n, in_place) {
            for_pieces(at, n, 4 << 10, |at, n| {
                let to = dst.wrapping_add(at - src as usize);
                if !read_to(at as *const u8, to, n, in_place) {
                    // SAFETY: destination is mapped and writable.
                    unsafe { to.write_bytes(0, n) };
                }
            });
        }
    });
}

pub(in crate::Graphics::Host) fn flights_of(line: &Line) -> Vec<&Flight> {
    line.line
        .iter()
        .filter_map(|l| match l {
            Late::Run(flight) => Some(flight),
            _ => None,
        })
        .collect()
}
