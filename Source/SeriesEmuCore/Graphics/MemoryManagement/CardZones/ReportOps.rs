use super::*;

#[derive(Default, Clone, Copy)]
pub(in crate::Graphics::MemoryManagement::CardZones) struct Sum {
    pub(in crate::Graphics::MemoryManagement::CardZones) stretches: u64,
    pub(in crate::Graphics::MemoryManagement::CardZones) ticks: u64,
    pub(in crate::Graphics::MemoryManagement::CardZones) longest: u64,
}

pub(in crate::Graphics::MemoryManagement::CardZones) static SUMS: [Mutex<Option<std::collections::HashMap<String, Sum>>>; 2] =
    [const { Mutex::new(None) }; 2];

pub(in crate::Graphics::MemoryManagement::CardZones) fn sum(queue: usize, marks: &[Mark], t: &[u64]) {
    let mut sums = SUMS[queue].lock().unwrap_or_else(|e| e.into_inner());
    let sums = sums.get_or_insert_with(Default::default);
    for (k, mark) in marks.iter().enumerate() {
        let ticks = t[k + 1].saturating_sub(t[k]);
        let s = match sums.get_mut(mark.name.as_ref()) {
            Some(s) => s,
            None => sums.entry(mark.name.as_ref().to_owned()).or_default(),
        };
        s.stretches += 1;
        s.ticks += ticks;
        s.longest = s.longest.max(ticks);
    }
}

pub(in crate::Graphics::MemoryManagement::CardZones) const BETWEEN: &str = "between lists";

pub(in crate::Graphics::MemoryManagement::CardZones) struct Span {
    pub(in crate::Graphics::MemoryManagement::CardZones) start: u64,
    pub(in crate::Graphics::MemoryManagement::CardZones) end: u64,
    pub(in crate::Graphics::MemoryManagement::CardZones) sent: Sending,
    pub(in crate::Graphics::MemoryManagement::CardZones) last: Cow<'static, str>,
}

pub(in crate::Graphics::MemoryManagement::CardZones) struct Spans {
    pub(in crate::Graphics::MemoryManagement::CardZones) spans: Vec<Span>,
    pub(in crate::Graphics::MemoryManagement::CardZones) reach: u64,
    pub(in crate::Graphics::MemoryManagement::CardZones) last: Cow<'static, str>,
    pub(in crate::Graphics::MemoryManagement::CardZones) submission: u64,
}

pub(in crate::Graphics::MemoryManagement::CardZones) static SPANS: [Mutex<Spans>; 2] = [const {
    Mutex::new(Spans {
        spans: Vec::new(),
        reach: 0,
        last: Cow::Borrowed(""),
        submission: 0,
    })
}; 2];

#[derive(Default)]
pub(in crate::Graphics::MemoryManagement::CardZones) struct Gaps {
    pub(in crate::Graphics::MemoryManagement::CardZones) all: Sum,

    pub(in crate::Graphics::MemoryManagement::CardZones) inside: Sum,

    pub(in crate::Graphics::MemoryManagement::CardZones) unsent: Sum,

    pub(in crate::Graphics::MemoryManagement::CardZones) sent: Sum,
    pub(in crate::Graphics::MemoryManagement::CardZones) sent_behind: [Sum; 8],

    pub(in crate::Graphics::MemoryManagement::CardZones) sent_late: [Sum; 8],

    pub(in crate::Graphics::MemoryManagement::CardZones) sent_lead: [Sum; 8],

    pub(in crate::Graphics::MemoryManagement::CardZones) unknown: Sum,

    pub(in crate::Graphics::MemoryManagement::CardZones) after: std::collections::HashMap<String, Sum>,
}

impl Sum {
    pub(in crate::Graphics::MemoryManagement::CardZones) fn add(&mut self, ticks: u64) {
        if ticks > 0 {
            self.stretches += 1;
            self.ticks += ticks;
            self.longest = self.longest.max(ticks);
        }
    }
}

pub(in crate::Graphics::MemoryManagement::CardZones) const SENT_LATE_MS: u64 = 1;

pub(in crate::Graphics::MemoryManagement::CardZones) fn between(queue: usize, late: u64) -> Gaps {
    let mut spans = SPANS[queue].lock().unwrap_or_else(|e| e.into_inner());
    let mut landed = std::mem::take(&mut spans.spans);
    landed.sort_unstable_by_key(|s| s.start);
    let mut gaps = Gaps::default();
    for s in landed {
        if spans.reach != 0 && s.start > spans.reach {
            let gap = s.start - spans.reach;
            gaps.all.add(gap);
            let had = if s.sent.submission != 0 && s.sent.submission == spans.submission {
                gaps.inside.add(gap);
                gap
            } else if s.sent.clock == 0 {
                gaps.unknown.add(gap);
                0
            } else {
                let cut = s.sent.clock.clamp(spans.reach, s.start);
                gaps.unsent.add(cut - spans.reach);
                gaps.sent.add(s.start - cut);
                let behind = usize::from(s.sent.behind & 7);
                gaps.sent_behind[behind].add(s.start - cut);
                let lead = spans.reach.saturating_sub(s.sent.clock);
                gaps.sent_lead[behind].add(lead);
                if lead < late {
                    gaps.sent_late[behind].add(s.start - cut);
                }
                s.start - cut
            };
            if had > 0 {
                match gaps.after.get_mut(spans.last.as_ref()) {
                    Some(sum) => sum.add(had),
                    None => gaps
                        .after
                        .entry(spans.last.as_ref().to_owned())
                        .or_default()
                        .add(had),
                }
            }
        }
        if s.end >= spans.reach {
            (spans.reach, spans.last, spans.submission) = (s.end, s.last, s.sent.submission);
        }
    }
    gaps
}

pub(crate) fn report() {
    if !times() {
        return;
    }
    let frames = FRAMES.swap(0, Ordering::Relaxed).max(1) as f64;
    let mut all: Vec<(f64, f64, f64, String)> = Vec::new();
    let mut queues = [(0.0, 0); 2];

    let mut last_stage: std::collections::HashMap<String, f64> = Default::default();

    let mut stood: Vec<String> = Vec::new();
    for queue in 0..2 {
        let hz = crate::Graphics::Host::host()
            .and_then(|h| h.queue_clock(queue))
            .map(|(_, hz)| hz)
            .filter(|&hz| hz != 0);
        let gaps = between(queue, hz.map_or(0, |hz| hz * SENT_LATE_MS / 1000));
        let Some(sums) = SUMS[queue].lock().unwrap_or_else(|e| e.into_inner()).take() else {
            continue;
        };
        let Some(hz) = hz else {
            continue;
        };
        let ms = |ticks: u64| ticks as f64 * 1e3 / hz as f64;
        queues[queue] = (
            sums.values().map(|s| ms(s.ticks)).sum::<f64>() / frames,
            sums.len(),
        );
        let tag = ["", " (compute queue)"][queue];
        for (name, s) in &sums {
            if let Some(programs) = name.strip_prefix(DRAWS) {
                let last = programs.rsplit(" + ").next().unwrap_or(programs);
                *last_stage.entry(last.to_owned()).or_default() += ms(s.ticks) / frames;
            }
        }
        all.extend(sums.into_iter().map(|(name, s)| {
            (
                ms(s.ticks) / frames,
                s.stretches as f64 / frames,
                ms(s.longest),
                format!("{name}{tag}"),
            )
        }));
        let mut gap = |s: Sum, name: String| {
            if s.stretches > 0 {
                all.push((
                    ms(s.ticks) / frames,
                    s.stretches as f64 / frames,
                    ms(s.longest),
                    name,
                ));
            }
        };
        gap(gaps.all, format!("{BETWEEN}{tag}"));
        gap(
            gaps.inside,
            format!("{BETWEEN}: lists of one submission{tag}"),
        );
        gap(
            gaps.unsent,
            format!("{BETWEEN}: a submission not yet sent{tag}"),
        );
        gap(
            gaps.sent,
            format!("{BETWEEN}: a submission sent and not begun{tag}"),
        );
        for (behind, s) in gaps.sent_behind.into_iter().enumerate() {
            if s.stretches > 0 {
                let (late, lead) = (gaps.sent_late[behind], gaps.sent_lead[behind]);
                stood.push(format!(
                    "{}{tag} {:.3} ms in {:.1} stretches, of them {:.3} ms in {:.1} before a submission sent under \
                     {SENT_LATE_MS} ms before the list ahead of it ended or after; {:.1} were sent before that, by {:.2} \
                     ms on average and {:.2} at most",
                    behind_name(behind as u8),
                    ms(s.ticks) / frames,
                    s.stretches as f64 / frames,
                    ms(late.ticks) / frames,
                    late.stretches as f64 / frames,
                    lead.stretches as f64 / frames,
                    ms(lead.ticks) / lead.stretches.max(1) as f64,
                    ms(lead.longest),
                ));
            }
            gap(
                s,
                format!(
                    "{BETWEEN}: a submission sent and not begun, {}{tag}",
                    behind_name(behind as u8)
                ),
            );
        }
        gap(
            gaps.unknown,
            format!("{BETWEEN}: when a submission was sent not read{tag}"),
        );

        let mut read =
            std::mem::take(&mut *READ_BACKS[queue].lock().unwrap_or_else(|e| e.into_inner()));
        (read.ticks, read.stretches) = (read.ticks * PROBE_EVERY, read.stretches * PROBE_EVERY);
        gap(
            read,
            format!(
                "{BETWEEN}: the lists' read-backs of their timestamps, by one in {PROBE_EVERY} measured{tag}"
            ),
        );
        if queue == crate::Graphics::Queues::GRAPHICS {
            let mut after: Vec<(String, Sum)> = gaps.after.into_iter().collect();
            after.sort_by_key(|(_, s)| std::cmp::Reverse(s.ticks));
            for (name, s) in after.into_iter().take(3) {
                gap(
                    s,
                    format!("{BETWEEN}: a list the queue had and not begun, after {name}"),
                );
            }
        }
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let heaviest: Vec<String> = all
        .iter()
        .take(40)
        .map(|(ms, n, longest, name)| format!("{name} {ms:.3} ({n:.1}, {longest:.3})"))
        .collect();
    let mut last_stage: Vec<(String, f64)> = last_stage.into_iter().collect();
    last_stage.sort_by(|a, b| b.1.total_cmp(&a.1));
    let draws: Vec<String> = last_stage
        .iter()
        .take(30)
        .map(|(name, ms)| format!("{name} {ms:.3}"))
        .collect();
    tracing::info!(
        "the card's time by what ran, per frame over {frames:.0} frames: graphics queue {:.2} ms in {} kinds, compute \
         queue {:.2} ms in {} kinds, {:.1} marks not taken (list full); the heaviest as ms a frame (stretches a \
         frame, the longest stretch in ms): {}; the draws of all pipelines by their last stage's program (the pixel \
         program where there is one), the heaviest thirty of {} as ms a frame: {}",
        queues[0].0,
        queues[0].1,
        queues[1].0,
        queues[1].1,
        FULL.swap(0, Ordering::Relaxed) as f64 / frames,
        heaviest.join("; "),
        last_stage.len(),
        draws.join("; ")
    );
    crate::Graphics::FrameWaits::report(frames);
    crate::Graphics::TableFill::report(frames);
    crate::Graphics::Descriptor::Stage::Ways::report(frames);
    if !stood.is_empty() {
        tracing::info!(
            "the time submissions stood sent and not begun, per frame over {frames:.0} frames, by the \
             waits put on their queue ahead of them: {}",
            stood.join("; ")
        );
    }
}

pub(in crate::Graphics::MemoryManagement::CardZones) const DRAWS: &str = "draws: ";

pub(crate) fn pipeline(p: &crate::Graphics::Pipeline::Host::HostPipeline) -> Cow<'static, str> {
    Cow::Borrowed(p.card_name.get_or_init(|| {
        let programs: Vec<Cow<'static, str>> = p
            .stages
            .iter()
            .map(|s| program(s.shader.stage, &s.shader.hash))
            .collect();
        let text = match (p.compute, programs.is_empty()) {
            (true, true) => "dispatches".to_owned(),
            (true, false) => programs.join(" + "),
            (false, true) => "draws".to_owned(),
            (false, false) => format!("{DRAWS}{}", programs.join(" + ")),
        };
        Box::leak(text.into_boxed_str())
    }))
}

pub(crate) fn program(stage: &str, hash: &str) -> Cow<'static, str> {
    static NAMES: OnceLock<std::collections::HashMap<String, String>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let text = None::<std::ffi::OsString>
            .and_then(|path| std::fs::read_to_string(path).ok());
        text.iter()
            .flat_map(|t| t.lines())
            .filter_map(|line| {
                let mut columns = line.split('\t');
                let (hash, name) = (columns.next()?, columns.next()?);
                (!name.is_empty()).then(|| (hash.to_owned(), name.to_owned()))
            })
            .collect()
    });
    match names.get(hash) {
        Some(name) if times() => Cow::Owned(format!("{name} [{stage} {hash}]")),
        Some(name) => Cow::Owned(name.clone()),
        None => Cow::Owned(format!("{stage} {hash}")),
    }
}
