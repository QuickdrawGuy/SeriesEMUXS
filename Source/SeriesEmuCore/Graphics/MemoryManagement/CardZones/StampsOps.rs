use super::*;

pub(crate) const START: &str = "list start, before a draw or dispatch";

pub(crate) fn times() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        Err::<String, std::env::VarError>(std::env::VarError::NotPresent).is_ok_and(|value| !value.is_empty() && value != "0")
    })
}

#[inline(always)]
pub(in crate::Graphics::MemoryManagement::CardZones) fn on() -> bool {
    crate::Profiling::ON || times()
}

#[inline(always)]
pub(crate) fn draws_by_pipeline() -> bool {
    times()
}

pub(in crate::Graphics::MemoryManagement::CardZones) fn limit() -> usize {
    if times() { 4095 } else { 255 }
}

pub(in crate::Graphics::MemoryManagement::CardZones) static FULL: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::MemoryManagement::CardZones) static FRAMES: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
pub(crate) fn frame() {
    if times() {
        FRAMES.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn title_records(what: Option<&'static str>) -> Option<&'static str> {
    SCOPE.replace(what)
}

pub(in crate::Graphics::MemoryManagement::CardZones) struct Stamps {
    pub(in crate::Graphics::MemoryManagement::CardZones) heap: ID3D12QueryHeap,

    pub(in crate::Graphics::MemoryManagement::CardZones) back: ID3D12Resource,

    pub(in crate::Graphics::MemoryManagement::CardZones) at: *const u64,

    pub(in crate::Graphics::MemoryManagement::CardZones) count: u32,
}

pub(in crate::Graphics::MemoryManagement::CardZones) struct Mark {
    pub(in crate::Graphics::MemoryManagement::CardZones) scope: Option<&'static str>,
    pub(in crate::Graphics::MemoryManagement::CardZones) name: Cow<'static, str>,
}

#[derive(Default)]
pub(in crate::Graphics::MemoryManagement::CardZones) struct Marks {
    pub(in crate::Graphics::MemoryManagement::CardZones) stamps: Option<Stamps>,

    pub(in crate::Graphics::MemoryManagement::CardZones) marks: Vec<Mark>,

    pub(in crate::Graphics::MemoryManagement::CardZones) on: bool,

    pub(in crate::Graphics::MemoryManagement::CardZones) closed: usize,

    pub(in crate::Graphics::MemoryManagement::CardZones) probed: bool,
}

// SAFETY: the pointer is into a mapped buffer the struct owns.
unsafe impl Send for Marks {}

#[derive(Default)]
pub(crate) struct OnList {
    pub(in crate::Graphics::MemoryManagement::CardZones) key: AtomicU64,
    pub(in crate::Graphics::MemoryManagement::CardZones) marks: Mutex<Marks>,
}

impl OnList {
    pub(in crate::Graphics::MemoryManagement::CardZones) fn marks(&self) -> std::sync::MutexGuard<'_, Marks> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn reset(&self) {
        if !on() {
            return;
        }
        self.key.store(0, Ordering::Relaxed);
        let mut m = self.marks();
        m.marks.clear();
        (m.on, m.closed, m.probed) = (false, 0, false);
    }
}

pub(in crate::Graphics::MemoryManagement::CardZones) fn stamps(count: u32) -> Option<Stamps> {
    let device = &crate::Graphics::Host::host()?.device;
    let mut heap: Option<ID3D12QueryHeap> = None;
    let mut back: Option<ID3D12Resource> = None;
    let readback = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_READBACK,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: u64::from(count) * 8 * 2,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut at = std::ptr::null_mut();
    // SAFETY: plain object creation; a read-back buffer may stay mapped.
    unsafe {
        device
            .CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                    Count: count,
                    NodeMask: 0,
                },
                &mut heap,
            )
            .ok()?;
        device
            .CreateCommittedResource(
                &readback,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut back,
            )
            .ok()?;
        back.as_ref()?.Map(0, None, Some(&mut at)).ok()?;
    }
    crate::Graphics::HostMemory::committed(
        crate::Graphics::HostMemory::Pool::Diagnostics,
        &readback,
        back.as_ref()?,
    );
    Some(Stamps {
        heap: heap?,
        back: back?,
        at: at.cast(),
        count,
    })
}

#[inline(always)]
pub(crate) fn mark(list: &HostList, what: u64, name: impl FnOnce() -> Cow<'static, str>) {
    if !on() {
        return;
    }
    let scope = SCOPE.get();
    let key = (what ^ scope.map_or(0, |s| (s.as_ptr() as u64).rotate_left(32))) | 1;
    if list.zones.key.load(Ordering::Relaxed) != key {
        marked(&list.list, &list.zones, key, scope, name());
    }
}

#[inline(always)]
pub(crate) fn own(list: &HostList, name: &'static str) {
    mark(list, name.as_ptr() as u64, || Cow::Borrowed(name));
}

pub(in crate::Graphics::MemoryManagement::CardZones) fn marked(
    list: &ID3D12GraphicsCommandList,
    zones: &OnList,
    key: u64,
    scope: Option<&'static str>,
    name: Cow<'static, str>,
) {
    zones.key.store(key, Ordering::Relaxed);
    let mut m = zones.marks();
    if m.marks.is_empty() {
        m.on = times() || crate::Profiling::connected();
        if m.on && m.stamps.is_none() {
            m.stamps = stamps(limit() as u32 + 2);
            m.on = m.stamps.is_some();
        }
    }
    if !m.on {
        return;
    }
    if m.marks.len() == limit() {
        FULL.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let at = m.marks.len() as u32;
    if let Some(stamps) = &m.stamps {
        // SAFETY: an open list and its own heap.
        unsafe { list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, at) };
    }
    m.marks.push(Mark { scope, name });
}

pub(crate) fn close(list: &HostList) {
    if !on() {
        return;
    }
    close_on(&list.list, &list.zones);
}

pub(in crate::Graphics::MemoryManagement::CardZones) fn close_on(list: &ID3D12GraphicsCommandList, zones: &OnList) {
    let mut m = zones.marks();
    let count = m.marks.len() as u32;
    if !m.on || count == 0 {
        return;
    }
    let Some(stamps) = &m.stamps else {
        return;
    };

    let probed = times() && PROBES.fetch_add(1, Ordering::Relaxed) % PROBE_EVERY == 0;
    // SAFETY: an open list, its own heap and read-back buffer.
    unsafe {
        list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, count);
        if probed {
            let half = u64::from(stamps.count) * 8;
            list.ResolveQueryData(
                &stamps.heap,
                D3D12_QUERY_TYPE_TIMESTAMP,
                0,
                count + 1,
                &stamps.back,
                half,
            );
            list.EndQuery(&stamps.heap, D3D12_QUERY_TYPE_TIMESTAMP, count + 1);
        }
        list.ResolveQueryData(
            &stamps.heap,
            D3D12_QUERY_TYPE_TIMESTAMP,
            0,
            count + 1 + u32::from(probed),
            &stamps.back,
            0,
        );
    }
    (m.closed, m.probed) = (count as usize + 1, probed);
}

pub(in crate::Graphics::MemoryManagement::CardZones) const PROBE_EVERY: u64 = 8;

pub(in crate::Graphics::MemoryManagement::CardZones) static PROBES: AtomicU64 = AtomicU64::new(0);

pub(in crate::Graphics::MemoryManagement::CardZones) static READ_BACKS: [Mutex<Sum>; 2] = [const {
    Mutex::new(Sum {
        stretches: 0,
        ticks: 0,
        longest: 0,
    })
}; 2];

pub(crate) struct Layer {
    pub(in crate::Graphics::MemoryManagement::CardZones) list: usize,
    pub(in crate::Graphics::MemoryManagement::CardZones) zones: OnList,
    pub(in crate::Graphics::MemoryManagement::CardZones) queue: usize,

    pub(in crate::Graphics::MemoryManagement::CardZones) ahead: bool,

    pub(in crate::Graphics::MemoryManagement::CardZones) at: Option<usize>,

    pub(in crate::Graphics::MemoryManagement::CardZones) sent: Sending,
}

pub(in crate::Graphics::MemoryManagement::CardZones) static SPARE: Mutex<Vec<Layer>> = Mutex::new(Vec::new());

pub(crate) fn layer(list: &ID3D12GraphicsCommandList, ahead: bool, name: &'static str) {
    if !on() || !(times() || crate::Profiling::connected()) {
        return;
    }
    let spare = SPARE.lock().unwrap_or_else(|e| e.into_inner()).pop();
    let mut layer = match spare {
        Some(layer) => layer,
        None => {
            let Some(stamps) = stamps(3) else {
                return;
            };
            let zones = OnList::default();
            zones.marks().stamps = Some(stamps);
            Layer {
                list: 0,
                zones,
                queue: 0,
                ahead: false,
                at: None,
                sent: Sending::default(),
            }
        }
    };
    layer.zones.reset();
    (layer.list, layer.queue, layer.ahead, layer.at) = (
        list.as_raw() as usize,
        crate::Graphics::Queues::GRAPHICS,
        ahead,
        None,
    );
    layer.sent = Sending::default();
    marked(
        list,
        &layer.zones,
        name.as_ptr() as u64 | 1,
        None,
        Cow::Borrowed(name),
    );
    LAYERS.with(|l| l.borrow_mut().push(layer));
}

pub(crate) fn layer_close(list: &ID3D12GraphicsCommandList) {
    if !on() {
        return;
    }
    let at = list.as_raw() as usize;
    LAYERS.with(|layers| {
        if let Some(layer) = layers
            .borrow_mut()
            .iter_mut()
            .rev()
            .find(|x| x.list == at && x.zones.marks().closed == 0)
        {
            close_on(list, &layer.zones);

            if layer.ahead
                && times()
                && let Some(host) = crate::Graphics::Host::host()
            {
                layer.sent = Sending::now(host, crate::Graphics::Queues::GRAPHICS);
            }
        }
    });
}

pub(crate) const WAIT_COPY: u8 = 1;

pub(crate) const WAIT_OTHER: u8 = 2;

pub(crate) const WAIT_FETCH: u8 = 4;

pub(in crate::Graphics::MemoryManagement::CardZones) static WAITS: [AtomicU8; 2] = [const { AtomicU8::new(0) }; 2];

pub(crate) fn behind(queue: usize, what: u8) {
    if times() {
        WAITS[queue].fetch_or(what, Ordering::Relaxed);
    }
}

pub(in crate::Graphics::MemoryManagement::CardZones) fn behind_name(behind: u8) -> &'static str {
    match behind {
        0 => "no wait put on the queue",
        WAIT_COPY => "behind a wait for the copy queue",
        WAIT_OTHER => "behind a wait for the other queue",
        WAIT_FETCH => "behind a wait for the relay's fetch",
        _ => "behind waits of several kinds",
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Sending {
    pub(in crate::Graphics::MemoryManagement::CardZones) submission: u64,
    pub(in crate::Graphics::MemoryManagement::CardZones) clock: u64,
    pub(in crate::Graphics::MemoryManagement::CardZones) behind: u8,
}

impl Sending {
    pub(in crate::Graphics::MemoryManagement::CardZones) fn now(host: &crate::Graphics::Host::Host, queue: usize) -> Self {
        static SUBMISSIONS: AtomicU64 = AtomicU64::new(0);
        Sending {
            submission: SUBMISSIONS.fetch_add(1, Ordering::Relaxed) + 1,
            clock: host.queue_clock(queue).map_or(0, |(now, _)| now),
            behind: WAITS[queue].swap(0, Ordering::Relaxed),
        }
    }
}

pub(crate) fn sending(host: &crate::Graphics::Host::Host, queue: usize) {
    if !times() {
        return;
    }
    if SENT.get().submission == 0 {
        SENT.set(Sending::now(host, queue));
    } else {
        WAITS[queue].store(0, Ordering::Relaxed);
    }
}

pub(crate) fn sent_at() -> Sending {
    SENT.take()
}

pub(crate) fn layers_before(run: usize, queue: usize) {
    if !on() {
        return;
    }
    LAYERS.with(|layers| {
        for layer in layers
            .borrow_mut()
            .iter_mut()
            .filter(|x| !x.ahead && x.at.is_none())
        {
            (layer.at, layer.queue) = (Some(run), queue);
        }
    });
}

pub(crate) fn layers_sent(runs: usize, queue: usize) -> Vec<Layer> {
    if !on() {
        return Vec::new();
    }
    layers_before(runs, queue);
    let mut layers = LAYERS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    layers.sort_by_key(|l| (l.at.unwrap_or(0), !l.ahead));
    layers
}

pub(crate) fn layers_unread() {
    if !on() {
        return;
    }
    SENT.take();
    let layers = LAYERS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    SPARE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .extend(layers);
}

pub(crate) fn layers_landed(layers: &mut Vec<Layer>, run: usize, sent: Sending) {
    if layers.is_empty() {
        return;
    }
    let n = layers
        .iter()
        .take_while(|l| l.at.unwrap_or(0) <= run)
        .count();
    let done: Vec<Layer> = layers.drain(..n).collect();
    for layer in &done {
        landed_on(
            layer.queue,
            &layer.zones,
            if layer.ahead { layer.sent } else { sent },
        );
    }
    SPARE.lock().unwrap_or_else(|e| e.into_inner()).extend(done);
}

pub(in crate::Graphics::MemoryManagement::CardZones) struct Row {
    pub(in crate::Graphics::MemoryManagement::CardZones) row: crate::Profiling::CardRow,
    pub(in crate::Graphics::MemoryManagement::CardZones) synced: Mutex<std::time::Instant>,
}

pub(in crate::Graphics::MemoryManagement::CardZones) fn row(queue: usize) -> Option<&'static crate::Profiling::CardRow> {
    static ROWS: [OnceLock<Option<Row>>; 2] = [const { OnceLock::new() }; 2];
    let host = crate::Graphics::Host::host()?;
    let row = ROWS[queue]
        .get_or_init(|| {
            let made = host.queue_clock(queue).and_then(|(now, hz)| {
                let name = ["card: graphics queue", "card: compute queue"][queue];
                crate::Profiling::CardRow::new(name, now as i64, (1e9 / hz.max(1) as f64) as f32)
            });
            if made.is_none() {
                tracing::warn!(
                    queue,
                    "card time zones: none for this queue; its clock could not be read against ours"
                );
            }
            made.map(|row| Row {
                row,
                synced: Mutex::new(std::time::Instant::now()),
            })
        })
        .as_ref()?;
    let mut synced = row.synced.lock().unwrap_or_else(|e| e.into_inner());
    if synced.elapsed().as_secs() >= 1
        && let Some((now, _)) = host.queue_clock(queue)
    {
        row.row.sync(now as i64);
        *synced = std::time::Instant::now();
    }
    Some(&row.row)
}

pub(crate) fn landed(queue: usize, list: &HostList, sent: Sending) {
    if !on() {
        return;
    }
    landed_on(queue, &list.zones, sent);
}

pub(in crate::Graphics::MemoryManagement::CardZones) fn landed_on(queue: usize, zones: &OnList, sent: Sending) {
    let m = zones.marks();
    let Some(stamps) = m.stamps.as_ref().filter(|_| m.closed == m.marks.len() + 1) else {
        return;
    };
    // SAFETY: the mapped buffer the list's run copied `closed` timestamps

    let t = unsafe { std::slice::from_raw_parts(stamps.at, m.closed + usize::from(m.probed)) };
    if times() {
        sum(queue, &m.marks, t);

        let mut end = t[m.closed - 1];
        if m.probed {
            READ_BACKS[queue]
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .add(t[m.closed].saturating_sub(end));
            end = end.max(t[m.closed]);
        }
        SPANS[queue]
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .spans
            .push(Span {
                start: t[0],
                end,
                sent,
                last: m.marks[m.marks.len() - 1].name.clone(),
            });
    }
    if !crate::Profiling::ON || !crate::Profiling::connected() {
        return;
    }
    let Some(row) = row(queue) else {
        return;
    };
    let same = |a: Option<&str>, b: Option<&str>| a.map(str::as_ptr) == b.map(str::as_ptr);
    let mut i = 0;
    while i < m.marks.len() {
        let scope = m.marks[i].scope;
        let end = (i + 1..m.marks.len())
            .find(|&j| !same(m.marks[j].scope, scope))
            .unwrap_or(m.marks.len());
        if let Some(scope) = scope {
            row.begin(scope, t[i] as i64);
        }
        for k in i..end {
            row.begin(&m.marks[k].name, t[k] as i64);
            row.end(t[k + 1] as i64);
        }
        if scope.is_some() {
            row.end(t[end] as i64);
        }
        i = end;
    }
}
