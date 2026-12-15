use super::*;

impl Meter {
    pub(in crate::Graphics::Host) fn new() -> Self {
        let now = std::time::Instant::now();
        Meter {
            since: now,
            frames: 0,
            drawn: crate::Graphics::Draw::drawn(),
            logged: now,
            presented: None,
            intervals: Vec::new(),
            caption: None,
            plots: Plots::new(),
        }
    }

    pub(in crate::Graphics::Host) fn log_intervals(mut times: Vec<u32>) {
        if times.len() >= 2 {
            let mut steps: Vec<u32> = times.windows(2).map(|w| w[0].abs_diff(w[1])).collect();
            times.sort_unstable();
            steps.sort_unstable();
            let at = |sorted: &[u32], share: f64| {
                f64::from(sorted[((sorted.len() - 1) as f64 * share).round() as usize]) / 1e3
            };
            tracing::info!(
                "times between presents over {} frames: shortest {:.1} ms, median {:.1}, 95th percentile {:.1}, 99th \
                 {:.1}, longest {:.1}; change from one to the next: median {:.1} ms, 95th percentile {:.1}, largest {:.1}",
                times.len(),
                at(&times, 0.0),
                at(&times, 0.5),
                at(&times, 0.95),
                at(&times, 0.99),
                at(&times, 1.0),
                at(&steps, 0.5),
                at(&steps, 0.95),
                at(&steps, 1.0),
            );
        }
    }

    pub(in crate::Graphics::Host) fn frame(&mut self, hwnd: HWND) {
        let now = std::time::Instant::now();
        if let Some(before) = self.presented.replace(now) {
            self.intervals
                .push((now - before).as_micros().min(u128::from(u32::MAX)) as u32);
        }
        self.frames += 1;
        self.plots.frame();
        crate::Graphics::Overlay::Perf::frame();
        crate::Graphics::CardZones::frame();
        let elapsed = self.since.elapsed();
        if elapsed < std::time::Duration::from_secs(1) {
            return;
        }
        let drawn = crate::Graphics::Draw::drawn();
        let frames = f64::from(self.frames);
        let fps = frames / elapsed.as_secs_f64();
        let ms = elapsed.as_secs_f64() * 1000.0 / frames;
        let draws = (drawn - self.drawn) as f64 / frames;
        (self.since, self.frames, self.drawn) = (std::time::Instant::now(), 0, drawn);

        let [cpu, gpu] =
            [0, 1].map(|i| SUBMISSION_US[i].swap(0, Ordering::Relaxed) as f64 / 1000.0 / frames);
        let [copy_ms, copy_mb] = [0, 1].map(|i| {
            let scale = if i % 2 == 0 { 1e3 } else { 1e6 };
            PREPARING[i].swap(0, Ordering::Relaxed) as f64 / scale / frames
        });
        let [back_ms, back_mb] =
            [0, 1].map(|i| COPY_BACK[i].swap(0, Ordering::Relaxed) as f64 / [1e3, 1e6][i] / frames);
        let dropped = crate::Graphics::Draw::take_dropped() as f64 / frames;
        self.plots.taken(&TAKEN_EACH_SECOND);
        let five_sec = self.logged.elapsed() >= std::time::Duration::from_secs(5);
        let intervals = if five_sec {
            self.logged = std::time::Instant::now();
            std::mem::take(&mut self.intervals)
        } else {
            Vec::new()
        };
        if self.caption.is_none() {
            let mut buffer = vec![0u16; 512];
            // SAFETY: a window handle and a buffer of that length.
            let n = unsafe { InternalGetWindowText(hwnd, &mut buffer) };
            buffer.truncate(n.max(0) as usize);
            self.caption = Some(buffer);
        }
        let caption = self.caption.clone();
        let hwnd_raw = hwnd.0 as usize;

        let report_job = move || {
            let indirect = crate::Graphics::List::take_indirect() as f64 / frames;
            let mesh_largest = MESH_GROUPS[0].swap(0, Ordering::Relaxed);
            let mesh_groups = MESH_GROUPS[1].swap(0, Ordering::Relaxed) as f64 / frames;
            let [spent, full] = [0, 1].map(|i| BUDGET_SPENT[i].swap(0, Ordering::Relaxed));
            tracing::debug!(
                "indirect mesh dispatches: the largest group count asked for {mesh_largest} (run: at most 65535), {mesh_groups:.0} groups asked per frame \
                 by records clamped for their own draw (alone or replayed); the most of a list's indirect budget one run spent {:.2}%, \
                 {full} runs spent all of it (their later records ran empty)",
                spent as f64 * 100.0 / f64::from(1u32 << 27),
            );
            {
                let n = CLAMP_NOTES
                    .each_ref()
                    .map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
                tracing::debug!(
                    "indirect records the clamp bounded per frame: for their own execution {:.1}, the counts of {:.2} of them \
                     changed (bounds or budget)",
                    n[1],
                    n[0],
                );
            }
            {
                let m = |i: usize| crate::Graphics::Shadow::MAPPED[i].load(Ordering::Relaxed);
                let c = |i: usize| SCRATCH_ON_CARD[i].load(Ordering::Relaxed);
                tracing::debug!(
                    "buffers in the card's memory that the CPU maps (GPU upload heaps), since the start: windows outside buffers \
                     {} MB alive ({} made, {} left in the PC's memory for room), {} declarations of \
                     shader writes to them (the CPU reads those over the bus); list scratch {} chunks {} MB",
                    m(0) >> 20,
                    m(1),
                    m(2),
                    m(3),
                    c(0),
                    c(1) >> 20
                );
                let r = crate::Graphics::Shadow::MAPPED_READ
                    .each_ref()
                    .map(|r| r.swap(0, Ordering::Relaxed) as f64 / 1e6 / frames);
                tracing::debug!(
                    "  read by the CPU from copies mapped in the card's memory (write-combined, over the bus; each megabyte \
                     costs some tens of milliseconds), MB per frame: snapshots of declared ranges {:.3}, the compare after \
                     the card {:.3}, the landing's merges {:.3}, diagnostics {:.3}",
                    r[0],
                    r[1],
                    r[3],
                    r[4],
                );
            }
            {
                let r = crate::Graphics::Shadow::RACE
                    .each_ref()
                    .map(|r| r.swap(0, Ordering::Relaxed));
                tracing::debug!(
                    "  shader-written bytes at risk since the last line (each kind warned the first 8 times): declared ranges \
                     released while a flight in the air still declared them {} (diagnostics builds), released twice by one \
                     landing {}, snapshots given back with parts not yet taken {}, compares or merges that \
                     found no snapshot {}, merges left with title memory not there {}; snapshot parts taken {}; \
                     4 KiB pieces of our writes into title memory that failed {}",
                    r[0],
                    r[1],
                    r[2],
                    r[4],
                    r[5],
                    r[6],
                    r[7],
                );
            }
            late_line(frames);
            crate::Graphics::Overlay::Perf::second(card_clock_line(frames, ms), copy_mb);
            crate::Graphics::HostMemory::second();
            crate::Graphics::HeapFeed::line(frames);
            copy_line(frames);
            presents_ahead_line();
            crate::Graphics::Shadow::back_line(frames);
            {
                let [passes, pieces, compares] =
                    [0, 1, 2].map(|i| CARD_PASSES[i].swap(0, Ordering::Relaxed) as f64 / frames);
                if passes + compares > 0.0 {
                    tracing::debug!(
                        "our passes over copies in the card's memory per frame: {passes:.0} hash passes over {pieces:.0} pieces after \
                         ranges were sent up, {compares:.0} compare passes"
                    );
                }
            }
            {
                let [changes, waiting, under_way] = [0, 1, 2].map(|i| {
                    crate::Graphics::Watch::REMAPS[i].swap(0, Ordering::Relaxed) as f64
                        / [1.0, 1e3, 1e3][i]
                        / frames
                });
                if changes > 0.0 {
                    let [
                        maps,
                        mapped,
                        unmaps,
                        unmapped,
                        cuts,
                        again,
                        faults,
                        late,
                        section,
                        place,
                        singly,
                        joined,
                    ] = crate::Graphics::Watch::VIEW_CALLS
                        .each_ref()
                        .map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
                    tracing::debug!(
                        "changes of title memory's mapping per frame: {changes:.0}, {waiting:.1} ms of them waiting for reads in place, \
                         {under_way:.1} ms under way (each holds the bytes it changes); views mapped {maps:.1} showing {mapped:.1} \
                         pages, taken away {unmaps:.1} showing {unmapped:.1} pages, of them {cuts:.1} for a part only ({again:.1} \
                         pages mapped again) and {joined:.1} to be mapped again as part of a longer view; views that \
                         ended short of the pages asked for: {section:.1} at a page of another section, {place:.1} at a page not at the next place of the section, {singly:.1} pages \
                         mapped one by one over placeholders that would not join; title threads' faults in such a gap: \
                         {faults:.2} waited out, {late:.2} that found the address mapped again; views alive now {}",
                        crate::Graphics::Watch::VIEWS_ALIVE.load(Ordering::Relaxed)
                    );
                }

                crate::Graphics::Pager::line(frames);
                crate::Graphics::Mips::line(frames);
                crate::Graphics::SlotFree::line(frames);
            }

            let picked =
                crate::Graphics::Draw::HEAP_BUFFER_PASSES.swap(0, Ordering::Relaxed) as f64 / frames;
            let picked_ms = crate::Graphics::Draw::HEAP_BUFFER_MICROS.swap(0, Ordering::Relaxed) as f64
                / 1e3
                / frames;
            let [picked_views, picked_copies] = [0, 1].map(|i| {
                crate::Graphics::Draw::HEAP_PASS_VIEWS[i].swap(0, Ordering::Relaxed) as f64 / frames
            });

            let [twin_to_depth, twin_to_colour] = [2, 3]
                .map(|i| crate::Graphics::Resource::TWINS[i].swap(0, Ordering::Relaxed) as f64 / frames);

            let planes = crate::Graphics::Resource::PLANES[0].swap(0, Ordering::Relaxed) as f64 / frames;

            let card = crate::Graphics::Shadow::card_stats();

            if five_sec {
                Meter::log_intervals(intervals);
                if crate::System::Logging::IsActive() {
                    if let Some(host) = host() {
                        host.log_video_memory("session diagnostics");
                    }
                    tracing::info!(
                        fg_requested = crate::Graphics::DlssFrameGen::asked(),
                        fg_backend = crate::Graphics::DlssFrameGen::running().map(|g| g.name()).unwrap_or("off"),
                        fg_generated_each = crate::Graphics::DlssFrameGen::generated_each(),
                        hardware_rt = crate::ShaderIr::Emit::hw_rt(),
                        "session frame generation status"
                    );
                }
                crate::Graphics::Reflex::line();
                {
                    use crate::Graphics::Shadow::SMALL;
                    let taken: [f64; 2] = std::array::from_fn(|i| {
                        SMALL[1 + i].swap(0, Ordering::Relaxed) as f64 / frames
                    });
                    let merge: [f64; 4] = std::array::from_fn(|i| {
                        crate::Graphics::Shadow::MERGE_SETTLES[i].swap(0, Ordering::Relaxed) as f64
                            / frames
                    });
                    tracing::debug!(
                        "small title buffers' copies (under the least size of a copy in the card's memory) alive: {} in the \
                         PC's memory; per frame: {:.0} asked for in the card's memory, {:.0} in the PC's memory only; \
                         settles asked by the merge of title bytes under flights' writes, per frame, by why: not \
                         write-watched {:.2}, the journal could not say {:.2}, no snapshot {:.2}, too many changed runs for \
                         copies in the card's memory {:.2}",
                        SMALL[0].load(Ordering::Relaxed),
                        taken[0],
                        taken[1],
                        merge[0],
                        merge[1],
                        merge[2],
                        merge[3],
                    );
                }
                {
                    let per_frame = |i: usize| card[i] as f64 / frames;
                    tracing::debug!(
                        "host copies in the card's memory: {} copies {} MB, their bytes from before {} MB; per frame: \
                         {:.1} MB sent up in {:.0} ranges, {:.0} pieces compared on the card, {:.0} of them fetched \
                         ({:.1} MB) with {:.1} more waits for the card ({:.1} ms)",
                        card[7],
                        card[8] >> 20,
                        card[9] >> 20,
                        per_frame(0) / 1e6,
                        per_frame(1),
                        per_frame(2),
                        per_frame(3),
                        per_frame(4) / 1e6,
                        per_frame(5),
                        per_frame(6) / 1e3
                    );
                }
                crate::Graphics::Made::log(frames);
                crate::Graphics::Allocators::log(frames);
                {
                    let why = [0, 1, 2, 3, 4].map(|i| {
                        crate::Graphics::Draw::HEAP_PASS_WHY[i].swap(0, Ordering::Relaxed) as f64
                            / frames
                    });
                    let freed = [0, 1].map(|i| {
                        crate::Graphics::Descriptor::Host::FREED_SLOTS[i].swap(0, Ordering::Relaxed)
                            as f64
                            / frames
                    });

                    let sweep = "no sweep in this build";
                    tracing::debug!(
                        "buffer views picked by index, looked at per frame by what named them: {:.0} written, {:.0} whose \
                         view a release ended, {:.0} whose memory's host copies changed, {:.0} in a pass over all of them, \
                         {sweep}; view slots the title freed per frame: {:.0}, {:.0} of them holding a buffer view (named as \
                         written)",
                        why[0],
                        why[1],
                        why[2],
                        why[3],
                        freed[0],
                        freed[1],
                    );
                }
                tracing::debug!(
                    "heap buffer views picked by index per frame: {picked:.1} passes, {picked_ms:.1} ms, {picked_views:.0} \
                     buffer views looked at, {picked_copies:.0} host copies refreshed; texture slots written so far: {placed} \
                     placed, {objects} of objects; buffer views left null as the host would refuse them, so far: {refused}",
                    placed =
                        crate::Graphics::Descriptor::Host::PLACED_TEXTURE_SLOTS.load(Ordering::Relaxed),
                    objects =
                        crate::Graphics::Descriptor::Host::OBJECT_TEXTURE_SLOTS.load(Ordering::Relaxed),
                    refused = crate::Graphics::Descriptor::Host::REFUSED_VIEWS.load(Ordering::Relaxed),
                );
                tracing::debug!(
                    "depth textures with unordered access, so far: {du0} made, bound as depth {du1} times, cleared as depth \
                     {du2} times, unordered views refused {du3} times; depth twins: {} alive, {} depth textures left without \
                     one; per frame: twin copies {twin_to_depth:.1} into depth textures and {twin_to_colour:.1} into twins, \
                     depth planes drawn from their twins {planes:.1}; depth planes not given back to a twin, so far: {}",
                    crate::Graphics::Resource::TWINS[0].load(Ordering::Relaxed),
                    crate::Graphics::Resource::TWINS[1].load(Ordering::Relaxed),
                    crate::Graphics::Resource::PLANES[1].load(Ordering::Relaxed),
                    du0 = crate::Graphics::Resource::DEPTH_UNORDERED[0].load(Ordering::Relaxed),
                    du1 = crate::Graphics::Resource::DEPTH_UNORDERED[1].load(Ordering::Relaxed),
                    du2 = crate::Graphics::Resource::DEPTH_UNORDERED[2].load(Ordering::Relaxed),
                    du3 = crate::Graphics::Resource::DEPTH_UNORDERED[3].load(Ordering::Relaxed),
                );
                tracing::info!(
                    "{fps:.1} fps, {ms:.1} ms/frame ({cpu:.1} ms preparing: copies {copy_ms:.1} ms {copy_mb:.1} MB; {gpu:.1} ms \
                     on the GPU; {back_ms:.1} ms copying back {back_mb:.1} MB), {draws:.0} draws/frame; dropped per frame: \
                     {dropped:.0} without a host pipeline ({making} being made), {indirect:.0} indirect executions",
                    making = crate::Graphics::Pipeline::making(),
                );
                crate::Graphics::CpuCost::report(frames);
                crate::Graphics::SubmitZones::report(frames);
                crate::Graphics::CardZones::report();
                if let Some(report) = ON_EVERY_REPORT.get() {
                    report();
                }
            }
            let Some(caption) = caption else { return };
            let base = String::from_utf16_lossy(&caption);
            let text = crate::Graphics::Dxgi::format_window_caption(&base, fps, ms, draws, None, None);
            let mut text: Vec<u16> = text.encode_utf16().collect();
            text.push(0);

            static PENDING: Mutex<Option<(usize, Vec<u16>)>> = Mutex::new(None);
            static SETTER: std::sync::Once = std::sync::Once::new();
            *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some((hwnd_raw, text));
            SETTER.call_once(|| {
                let _ = std::thread::Builder::new()
                    .name("SeriesEmu-caption".into())
                    .spawn(|| {
                        crate::System::Threads::hint_background();
                        loop {
                            let next = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
                            match next {
                                // SAFETY: a window handle and a NUL-terminated text.
                                Some((hwnd, text)) => unsafe {
                                    let _ =
                                        SetWindowTextW(HWND(hwnd as *mut _), PCWSTR(text.as_ptr()));
                                },
                                None => std::thread::sleep(std::time::Duration::from_millis(100)),
                            }
                        }
                    });
            });
        };

        if meter_async_on() {
            crate::Graphics::Frame::Pacing::submit_meter_job(report_job);
        } else {
            report_job();
        }
    }
}
