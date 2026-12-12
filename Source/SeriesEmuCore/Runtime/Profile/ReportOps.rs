use super::*;

#[allow(clippy::too_many_arguments)]
pub(in crate::Runtime::Profile) fn report(
    threads: &mut [Th],
    _namer: &mut Namer,
    secs: f64,
    ticks: u64,
    cpu_sets: &[crate::Runtime::Modules::Placement::CpuSetEntry],
    lps_before: &[LpTimes],
    lps_now: &[LpTimes],
    exc0: [u64; 5],
    exc1: [u64; 5],
) {
    // Thread CPU since the last report.
    for t in threads.iter_mut() {
        if let Some((u, k)) = thread_times(t.handle) {
            t.d_user = u.saturating_sub(t.user);
            t.d_kernel = k.saturating_sub(t.kernel);
            t.user = u;
            t.kernel = k;
        }
    }
    let wall = secs * 10_000_000.0;
    let mut title_kinds = [0u64; KINDS];
    for t in threads.iter().filter(|t| t.title) {
        for k in 0..KINDS {
            title_kinds[k] += t.counts[k];
        }
    }
    let title_all: u64 = title_kinds.iter().sum();
    let title_busy = title_all - title_kinds[Kind::Wait as usize];
    let title_cpu: f64 = threads
        .iter()
        .filter(|t| t.title)
        .map(|t| (t.d_user + t.d_kernel) as f64 / wall)
        .sum();
    tracing::info!(
        "profile: {secs:.1} s, {ticks} sampling rounds; title threads {} using {:.2} cores; of their samples: {}",
        threads.iter().filter(|t| t.title).count(),
        title_cpu,
        (0..KINDS)
            .map(|k| format!("{} {:.1}%", KIND_NAMES[k], pct(title_kinds[k], title_all)))
            .collect::<Vec<_>>()
            .join(", ")
    );

    let mut busy: Vec<&Th> = threads.iter().collect();
    busy.sort_by(|a, b| (b.d_user + b.d_kernel).cmp(&(a.d_user + a.d_kernel)));
    let line = busy
        .iter()
        .take(16)
        .map(|t| {
            let all: u64 = t.counts.iter().sum();
            let name = if t.name.is_empty() { "?" } else { t.name.as_str() };
            format!(
                "{}{name}[{}] {:.0}% cpu ({:.0}% kernel) title {:.0}/emu {:.0}/sys {:.0}/drv {:.0}/wait {:.0}/yield {:.0}",
                if t.title { "T:" } else { "" },
                t.tid,
                (t.d_user + t.d_kernel) as f64 * 100.0 / wall,
                (t.d_kernel) as f64 * 100.0 / wall,
                pct(t.counts[0], all),
                pct(t.counts[1], all),
                pct(t.counts[2], all),
                pct(t.counts[3], all),
                pct(t.counts[4], all),
                pct(t.counts[5], all),
            )
        })
        .collect::<Vec<_>>()
        .join(" || ");
    tracing::info!("profile: busiest threads (T: = title): {line}");

    let mut g = TOTALS.lock().unwrap_or_else(|e| e.into_inner());
    let tot = g.take().unwrap_or_default();
    drop(g);
    tracing::info!(
        "profile: emulator code inside title threads ({:.1}% of their busy samples): {}",
        pct(title_kinds[Kind::Emu as usize], title_busy),
        top_fns(&tot.emu_title, title_busy, 25)
    );
    let other_all: u64 = tot.emu_other.values().map(|v| v.0).sum();
    tracing::info!(
        "profile: emulator code in its own threads ({other_all} samples): {}",
        top_fns(&tot.emu_other, other_all, 15)
    );
    let mut sys: Vec<_> = tot.sys_title.iter().collect();
    sys.sort_by(|a, b| b.1.cmp(a.1));
    tracing::info!(
        "profile: system/driver code inside title threads: {}",
        sys.iter()
            .take(15)
            .map(|(f, c)| format!("{:.1}% {f}", pct(**c, title_all)))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    let mut spots: Vec<_> = tot.title_spots.iter().collect();
    spots.sort_by(|a, b| b.1.cmp(a.1));
    tracing::info!(
        "profile: title hot spots (64-byte blocks, % of title-thread busy samples): {}",
        spots
            .iter()
            .take(20)
            .map(|(a, c)| format!("{a:#x} {:.1}%", pct(**c, title_busy)))
            .collect::<Vec<_>>()
            .join(", ")
    );

    if lps_before.len() == lps_now.len() && !lps_now.is_empty() {
        let line = lps_now
            .iter()
            .zip(lps_before)
            .enumerate()
            .map(|(i, (n, b))| {
                let total = (n.kernel - b.kernel) + (n.user - b.user);
                let idle = n.idle - b.idle;
                let busy = if total > 0 {
                    100.0 * (total - idle).max(0) as f64 / total as f64
                } else {
                    0.0
                };
                let class = cpu_sets
                    .iter()
                    .find(|s| usize::from(s.logical_processor) == i && s.group == 0)
                    .map(|s| format!("c{}/core{}", s.efficiency_class, s.core_index))
                    .unwrap_or_default();
                format!("{i}[{class}] {busy:.0}%")
            })
            .collect::<Vec<_>>()
            .join(", ");
        tracing::info!("profile: logical processors busy: {line}");
    }

    let d: Vec<f64> = (0..5).map(|k| (exc1[k] - exc0[k]) as f64 / secs).collect();
    let mut at: Vec<(u64, u64)> = (0..EXC_SLOTS)
        .map(|s| (EXC_AT[s].load(Relaxed), EXC_AT_N[s].swap(0, Relaxed)))
        .filter(|x| x.0 != 0 && x.1 != 0)
        .collect();
    at.sort_by(|a, b| b.1.cmp(&a.1));
    tracing::info!(
        "profile: exceptions continued per second: access {:.0}, illegal instruction {:.0}, privileged {:.0}, guard page {:.0}, other {:.0}; most at: {}",
        d[0],
        d[1],
        d[2],
        d[3],
        d[4],
        at.iter()
            .take(8)
            .map(|(a, n)| format!("{a:#x} {:.0}/s", *n as f64 / secs))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for t in threads.iter_mut() {
        t.counts = [0; KINDS];
    }
}
