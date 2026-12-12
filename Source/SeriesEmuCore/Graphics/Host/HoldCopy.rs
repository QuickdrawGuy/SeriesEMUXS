use super::*;

impl HostList {
pub(crate) fn hold_copy(&self, shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>) -> bool {
        let copy = std::sync::Arc::as_ptr(shadow) as usize;

        let lately = &self.held_lately[(copy >> 6) % HELD_LATELY];
        let first = if lately.load(Ordering::Relaxed) == copy {
            false
        } else {
            let mut deferred = self.deferred();
            let first = match deferred.copies_held.entry(copy) {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(shadow.clone());
                    true
                }
                std::collections::hash_map::Entry::Occupied(_) => false,
            };
            lately.store(copy, Ordering::Relaxed);
            first
        };
        first
    }


    pub(crate) fn keep(&self, object: &impl Interface) {
        let mut deferred = self.deferred();

        if deferred.kept_ids.insert(object.as_raw() as usize)
            && let Ok(object) = object.cast::<windows::core::IUnknown>()
        {
            deferred.kept.push(object);
        }
    }

    pub(crate) fn first(&self, id: usize) -> bool {
        self.deferred().kept_ids.insert(id)
    }

    pub(crate) fn hold(&self, thing: Box<dyn std::any::Any + Send>) {
        self.deferred().held.push(thing);
    }

    pub(crate) fn queries(&self) -> &crate::Graphics::Query::OnList {
        &self.queries
    }

    pub(crate) fn id(&self) -> u64 {
        self.id.load(Ordering::Relaxed)
    }


    pub(crate) fn first_use(&self, key: usize) -> bool {
        self.deferred().textures.insert(key)
    }

    pub(crate) fn defer(&self, work: impl Fn() + Send + 'static) {
        let mut deferred = self.deferred();
        deferred.copies.push(Step::Run(Box::new(work)));
        deferred.refreshed.clear();
        self.refresh_epoch.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn defer_host(&self, work: impl Fn() + Send + 'static) {
        self.deferred().copies.push(Step::Host(Box::new(work)));
    }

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
        for step in &self.deferred().copies {
            let _zone = if crate::Profiling::fine() {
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

            let started = matches!(
                step,
                Step::Copy(..) | Step::Fill(..) | Step::Run(_) | Step::Host(_) | Step::HostRead(..)
            )
            .then(std::time::Instant::now);
            let since = || started.map_or(0, |s| s.elapsed().as_micros() as u64);
            let copied = match step {
                &Step::Copy(dst, src, len, made) => {
                    let _ = made;

                    if let Some((source, dest, extra)) =
                        PLANNED.with(|p| match p.borrow().get(&(step as *const Step as usize)) {
                            Some(Planned::Copy(a, b, _, _, extra)) => {
                                Some((a.clone(), b.clone(), extra.clone()))
                            }
                            _ => None,
                        })
                    {
                        self.copy_on_card(&source, &dest, dst, src, len, batch);
                        CARD_ORDER[0].fetch_add(1, Ordering::Relaxed);
                        CARD_ORDER[1].fetch_add(len as u64, Ordering::Relaxed);

                        for (other, a, b) in &extra {
                            self.copy_on_card(&source, other, *a, src + (a - dst), b - a, batch);
                            CARD_ORDER[8].fetch_add(1, Ordering::Relaxed);
                        }
                        continue;
                    }
                    batch.title_written();
                    let _phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::Steps);
                    let read = crate::Graphics::SafeCopy::step();
                    copy_mapped(dst as *mut u8, src as *const u8, len, true);
                    drop(read);

                    crate::Graphics::Watch::wrote(dst, len);
                    len
                }
                &Step::Fill(dst, src, len, made) => {
                    let _ = made;

                    if let Some((shadow, chunk, at, from)) =
                        PLANNED.with(|p| match p.borrow().get(&(step as *const Step as usize)) {
                            Some(Planned::Fill(shadow, chunk, at, from, ..)) => {
                                Some((shadow.clone(), chunk.clone(), *at, *from))
                            }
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
                    let _phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::Steps);

                    let read = crate::Graphics::SafeCopy::step();
                    copy_mapped(dst as *mut u8, src as *const u8, len, false);
                    drop(read);
                    len
                }
                Step::Refresh(shadow, address, len, ask) => {

                    PLANNED.with(|p| {
                        if let Some(Planned::Refresh(pieces)) =
                            p.borrow().get(&(step as *const Step as usize))
                        {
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
                                        .push((shadow.clone(), *a, b - a, source.clone()));
                                    CARD_COPIES.with(|c| {
                                        c.borrow_mut().push(CardCopy {
                                            src: source.clone(),
                                            from,
                                            dst: shadow.clone(),
                                            to,
                                            len: (b - a) as u64,
                                        })
                                    });
                                    CARD_ORDER[4].fetch_add((b - a) as u64, Ordering::Relaxed);
                                }
                            }
                            CARD_ORDER[3].fetch_add(1, Ordering::Relaxed);
                            if !shadow.carded() {
                                CARD_ORDER[9].fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    });
                    batch.add(shadow, *address, *len, *ask);
                    continue;
                }
                Step::Exact(shadow, address, len, ask) => {
                    batch.add_exact(shadow, *address, *len, *ask);
                    continue;
                }
                Step::Run(work) | Step::Host(work) | Step::HostRead(_, _, work) => {
                    if matches!(step, Step::Run(_)) {
                        batch.title_written();
                    }
                    let phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::Steps);
                    work();
                    drop(phase);

                    if matches!(step, Step::Run(_)) {
                        crate::Graphics::Watch::ask_once_end();
                    }
                    continue;
                }
                Step::GpuWrite(shadow, address, len) => {
                    if batch.has(shadow) {
                        let _phase =
                            crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::RefreshOne);
                        batch.flush_one(shadow);
                    }
                    let _phase = crate::Graphics::VmCalls::enter(crate::Graphics::VmCalls::Phase::Declare);
                    shadow.writing(*address, *len);
                    continue;
                }
            };
            PREPARING[0].fetch_add(since(), Ordering::Relaxed);
            PREPARING[1].fetch_add(copied as u64, Ordering::Relaxed);
        }
    }
}

pub(in crate::Graphics::Host) const WIDE_FROM: usize = 4;

pub(in crate::Graphics::Host) static WIDE_REFRESH: [std::sync::atomic::AtomicU64; 6] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 6];

#[derive(Default)]
pub(in crate::Graphics::Host) struct Batch {
    pub(in crate::Graphics::Host) refreshes: Vec<Gathered>,

    pub(in crate::Graphics::Host) index: std::collections::HashMap<usize, usize>,
}

pub(in crate::Graphics::Host) struct Gathered {
    pub(in crate::Graphics::Host) shadow: std::sync::Arc<crate::Graphics::Shadow::Shadow>,

    pub(in crate::Graphics::Host) from: usize,
    pub(in crate::Graphics::Host) to: usize,

    pub(in crate::Graphics::Host) exact: Vec<(usize, usize)>,

}

impl Batch {
    pub(in crate::Graphics::Host) fn entry(&mut self, shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>) -> &mut Gathered {
        let key = std::sync::Arc::as_ptr(shadow) as usize;
        let at = match self.index.get(&key) {
            Some(&at) => at,
            None => {
                self.index.insert(key, self.refreshes.len());
                self.refreshes.push(Gathered {
                    shadow: shadow.clone(),
                    from: usize::MAX,
                    to: 0,
                    exact: Vec::new(),
                });
                self.refreshes.len() - 1
            }
        };
        &mut self.refreshes[at]
    }

    pub(in crate::Graphics::Host) fn add(
        &mut self,
        shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>,
        address: usize,
        len: usize,
        ask: Ask,
    ) {
        let end = address + len;
        let r = self.entry(shadow);
        (r.from, r.to) = (r.from.min(address), r.to.max(end));
        let _ = ask;
    }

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

    pub(in crate::Graphics::Host) fn has(&self, shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>) -> bool {
        self.index
            .contains_key(&(std::sync::Arc::as_ptr(shadow) as usize))
    }

    pub(in crate::Graphics::Host) fn flush_one(&mut self, shadow: &std::sync::Arc<crate::Graphics::Shadow::Shadow>) {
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

        if from <= to {
            let started = std::time::Instant::now();
            let copied = shadow.update(*from, to - from);
            let us = started.elapsed().as_micros() as u64;
            PREPARING[0].fetch_add(us, Ordering::Relaxed);
            PREPARING[1].fetch_add(copied as u64, Ordering::Relaxed);
        }
        if !gathered.exact.is_empty() {
            let started = std::time::Instant::now();
            let (ranges, copied, busy) = shadow.take_exact(&gathered.exact);
            let us = started.elapsed().as_micros() as u64;
            let _ = (ranges, busy);
            PREPARING[0].fetch_add(us, Ordering::Relaxed);
            PREPARING[1].fetch_add(copied as u64, Ordering::Relaxed);
        }
    }

    pub(in crate::Graphics::Host) fn title_written(&mut self) {
        self.flush();
    }

    pub(in crate::Graphics::Host) fn flush(&mut self) {
        let _zone = crate::Profiling::zone!("flush: refreshes");
        self.index.clear();
        let _phase = crate::Graphics::VmCalls::enter(if self.refreshes.len() >= WIDE_FROM {
            crate::Graphics::VmCalls::Phase::RefreshWide
        } else {
            crate::Graphics::VmCalls::Phase::RefreshSmall
        });

        let ahead = self.refreshes.len() > 1;
        if ahead {
            let started = std::time::Instant::now();
            let ranges: Vec<(usize, usize)> = self
                .refreshes
                .iter()
                .filter(|r| r.from <= r.to && !r.shadow.unwatched())
                .map(|r| (r.from, r.to))
                .collect();
            crate::Graphics::Watch::ask_ahead(&ranges);
            PREPARING[0].fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
        }
        if self.refreshes.len() >= WIDE_FROM {
            let started = std::time::Instant::now();
            let before = PREPARING[0].load(Ordering::Relaxed);

            let me = std::thread::current().id();
            let times = std::sync::Arc::new([const { std::sync::atomic::AtomicU64::new(0) }; 3]);
            let n = self.refreshes.len() as u64;
            let jobs: Vec<Box<dyn FnOnce() + Send>> = self
                .refreshes
                .drain(..)
                .map(|gathered| {
                    let times = times.clone();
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
                WIDE_REFRESH[i].fetch_add(v, Ordering::Relaxed);
            }
            let summed = PREPARING[0].load(Ordering::Relaxed).saturating_sub(before);
            PREPARING[0].fetch_sub(
                summed.saturating_sub(started.elapsed().as_micros() as u64),
                Ordering::Relaxed,
            );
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

    let whole = read_to(src, dst, len, !title_dst);
    if whole {
        return;
    }

    if title_dst && !crate::Graphics::Texture::committed(dst, len) {
        return;
    }
    if !title_dst && len >= 64 << 10 {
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
        // SAFETY: the query inspects an address and fills a local structure.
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


        let guard = info.Protect & windows_sys::Win32::System::Memory::PAGE_GUARD != 0;
        if info.State != MEM_COMMIT || info.Protect == PAGE_NOACCESS || guard {
            // SAFETY: this path is only used with a writable host destination.
            unsafe { to.write_bytes(0, n) };
        } else if !read(at, to, n) {
            read_pieces(at, to, n, true);
        }
        offset += n;
    }
}

pub(in crate::Graphics::Host) fn read_pieces(src: *const u8, dst: *mut u8, len: usize, in_place: bool) {
    for_pieces(src as usize, len, 64 << 10, |at, n| {
        let to = dst.wrapping_add(at - src as usize);
        if !read_to(at as *const u8, to, n, in_place) {
            for_pieces(at, n, 4 << 10, |at, n| {
                let to = dst.wrapping_add(at - src as usize);
                if !read_to(at as *const u8, to, n, in_place) {
                    // SAFETY: inside the destination, which is mapped.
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
