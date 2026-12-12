use super::*;

impl Hub {
    pub(in crate::Runtime::Modules::GameInput) fn new(source: Box<dyn Source>, one_pad: bool) -> &'static Hub {
        let hub = Box::into_raw(Box::new(Hub {
            object: Object {
                vtable: &INPUT,
                hub: std::ptr::null(),
            },
            devices: std::array::from_fn(Device::new),
            rumbler: Mutex::new(source.rumbler()),
            rumble: [const { AtomicU64::new(0) }; PADS],
            connected_pads: AtomicU8::new(0),
            one_pad,
            source: Mutex::new(source),
            state: Mutex::new(State {
                slots: Default::default(),
                callbacks: Vec::new(),
                pending: Vec::new(),
                running: Vec::new(),
                last_pads: [None; PADS],
                last_fallback_us: 0,
                taps: Default::default(),
            }),
            returned: Condvar::new(),
        }));
        // SAFETY: just allocated and never freed; nothing else sees it yet.
        unsafe {
            (*hub).object.hub = hub;
            for device in &mut (*hub).devices {
                device.hub = hub;
            }
            &*hub
        }
    }

    pub(in crate::Runtime::Modules::GameInput) fn start(source: Box<dyn Source>) -> &'static Hub {
        let hub = Hub::new(source, one_pad());
        crate::Graphics::on_every_report(Stats::report);
        crate::Graphics::Queue::on_present(Stats::presented);
        hub.poll();
        let interval = poll_interval_for(fast_input());
        std::thread::spawn(move || {
            crate::Profiling::thread_name("gameinput: poll");
            super::super::Placement::title_thread();
            loop {
                std::thread::sleep(interval);
                hub.poll();
            }
        });
        std::thread::spawn(move || {
            crate::Profiling::thread_name("gameinput: rumble");
            loop {
                std::thread::sleep(POLL);
                hub.rumble();
            }
        });
        hub
    }

    pub(in crate::Runtime::Modules::GameInput) fn rumble(&self) {
        for (slot, wanted) in self.rumble.iter().enumerate() {
            let wanted = wanted.swap(0, Ordering::Relaxed);
            if wanted & RUMBLE_SET != 0 {
                (lock(&self.rumbler))(slot, (wanted >> 16) as u16, wanted as u16);
            }
        }
    }

    pub(in crate::Runtime::Modules::GameInput) fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub(in crate::Runtime::Modules::GameInput) fn poll(&self) {
        Stats::poll_begins();
        let (pads, keys) = {
            let asked = Instant::now();
            let mut source = lock(&self.source);
            let wait = asked.elapsed();
            let mut pads: [_; PADS] = std::array::from_fn(|slot| source.pad(slot));

            let all_buttons = pads.iter().flatten().fold(0u32, |b, p| b | p.buttons);
            let held_by_trainer = MenuShare::exchange(all_buttons);
            if held_by_trainer != 0 {
                for pad in pads.iter_mut().flatten() {
                    pad.buttons &= !held_by_trainer;
                }
            }
            let typed = Instant::now();
            let keys = source.keys();
            Stats::poll_host(wait, typed.elapsed());
            (pads, keys)
        };
        let mask = pads
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.is_some().then_some(1u8 << i))
            .fold(0u8, |a, b| a | b);
        self.connected_pads.store(mask, Ordering::Relaxed);
        let (pads, keys) = held_at_menu(menu_input(pads, perf_key(keys)));
        let events = self.state().poll(&self.devices, self.one_pad, pads, keys);
        Stats::polled();
        self.deliver(events);
    }

    pub(in crate::Runtime::Modules::GameInput) fn deliver(&self, events: Vec<Event>) {
        let me = std::thread::current().id();
        for e in events {
            let r = e.registration;
            {
                let mut state = self.state();
                if !state.callbacks.iter().any(|c| c.token == r.token) {
                    continue;
                }
                state.running.push((r.token, me));
            }
            (r.callback)(
                r.token,
                r.context as *mut c_void,
                &self.devices[e.device],
                e.timestamp,
                e.current,
                e.previous,
            );
            let mut state = self.state();
            if let Some(i) = state.running.iter().position(|&x| x == (r.token, me)) {
                state.running.swap_remove(i);
            }
            self.returned.notify_all();
        }
    }

    pub(in crate::Runtime::Modules::GameInput) fn index(&self, device: *const Device) -> Option<usize> {
        self.devices.iter().position(|d| std::ptr::eq(d, device))
    }
}

impl State {
    pub(in crate::Runtime::Modules::GameInput) fn poll(
        &mut self,
        devices: &[Device; DEVICES],
        one_pad: bool,
        pads: [Option<PadState>; PADS],
        keys: Vec<KeyState>,
    ) -> Vec<Event> {
        let now = now();
        let mut events = std::mem::take(&mut self.pending);
        self.last_pads = pads;
        self.last_fallback_us = now;

        let muted = crate::Runtime::Settings::is_open() || crate::Graphics::Pipeline::holding_input();
        if muted {
            Mouse::clear_motion();
        }

        let typed = if muted || (!Mouse::mnk_enabled() && HOST_PAD_USED.load(Ordering::Relaxed)) {
            PadState::default()
        } else {
            fallback(&keys)
        };
        // A press and release both between two reads of the title stays down until one read has seen it.
        let typed = self.taps.poll(typed, !muted, now);

        let title_keys = if Mouse::mnk_enabled() {
            Vec::new()
        } else {
            keys
        };
        if one_pad {
            let pad = pads.into_iter().flatten().fold(typed, merged);
            for slot in 0..PADS {
                self.update(devices, slot, None, now, &mut events);
            }
            self.update(devices, FALLBACK, Some(Value::Pad(pad)), now, &mut events);
            self.update(
                devices,
                KEYBOARD,
                Some(Value::Keys(title_keys)),
                now,
                &mut events,
            );
            return events;
        }
        let any_pad = pads.iter().any(Option::is_some);
        for (slot, pad) in pads.into_iter().enumerate() {
            let pad = pad.map(|p| merged(p, typed));
            self.update(devices, slot, pad.map(Value::Pad), now, &mut events);
        }
        let fallback = (!any_pad).then_some(Value::Pad(typed));
        self.update(devices, FALLBACK, fallback, now, &mut events);
        self.update(
            devices,
            KEYBOARD,
            Some(Value::Keys(title_keys)),
            now,
            &mut events,
        );
        events
    }

    pub(in crate::Runtime::Modules::GameInput) fn refresh_fallback_at(
        &mut self,
        devices: &[Device; DEVICES],
        one_pad: bool,
        ts: u64,
        sample_fb: impl FnOnce() -> PadState,
    ) -> bool {
        if !self.slots[FALLBACK].connected
            || ts.saturating_sub(self.last_fallback_us) < FRESH_FALLBACK_MIN_US
        {
            return false;
        }
        let fb = sample_fb();
        let pad = if one_pad {
            self.last_pads.into_iter().flatten().fold(fb, merged)
        } else {
            fb
        };
        let mut ignored = Vec::new();
        self.update(devices, FALLBACK, Some(Value::Pad(pad)), ts, &mut ignored);
        self.last_fallback_us = ts;
        true
    }

    pub(in crate::Runtime::Modules::GameInput) fn update(
        &mut self,
        devices: &[Device; DEVICES],
        index: usize,
        value: Option<Value>,
        now: u64,
        events: &mut Vec<Event>,
    ) {
        let slot = &mut self.slots[index];
        let was = slot.connected;
        slot.connected = value.is_some();
        if let Some(value) = value
            && (!was || slot.history.back().is_none_or(|r| r.value != value))
        {
            slot.sequence += 1;
            if let Value::Pad(pad) = &value {
                Stats::changed(index, slot.sequence, now, pad);
            }
            if slot.history.len() == HISTORY {
                slot.history.pop_front();
            }
            slot.history.push_back(Ref::new(Reading {
                vtable: &READING,
                refs: AtomicU32::new(1),
                device: &devices[index],
                sequence: slot.sequence,
                timestamp: now,
                value,
            }));
        }
        if was != slot.connected {
            tracing::debug!(
                device = index,
                connected = !was,
                "input device: connection changed"
            );
            let (current, previous) = if was {
                (0, STATUS_CONNECTED)
            } else {
                (STATUS_CONNECTED, 0)
            };
            events.extend(
                self.callbacks
                    .iter()
                    .filter(|r| r.matches(devices, index) && r.status & STATUS_CONNECTED != 0)
                    .map(|r| r.event(index, now, current, previous)),
            );
        }
    }
}

pub(in crate::Runtime::Modules::GameInput) fn host() -> Box<dyn Source> {
    match Sdl::start() {
        Ok(sdl) => sdl,
        Err(why) => {
            tracing::info!(
                "host pads: native XInput + PlayStation HID (DualSense / DualSense Edge / DualShock 4 over USB & Bluetooth); SDL3.dll not loaded ({why})"
            );
            Box::new(Host::Host::default())
        }
    }
}

pub(in crate::Runtime::Modules::GameInput) static HUB: LazyLock<&'static Hub> = LazyLock::new(|| Hub::start(Script::wrap(host())));

pub(in crate::Runtime::Modules::GameInput) type This = *const Object;

pub(in crate::Runtime::Modules::GameInput) type Out = *mut *const c_void;

pub extern "system" fn GameInputCreate(out: *mut This) -> HRESULT {
    tracing::debug!("GameInputCreate: called");
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes room for a pointer.
    unsafe { out.write(&HUB.object) };
    S_OK
}

pub(in crate::Runtime::Modules::GameInput) fn hub(this: This) -> &'static Hub {
    // SAFETY: `this` is a hub's object; hubs are never freed.
    unsafe { &*(*this).hub }
}

pub(in crate::Runtime::Modules::GameInput) fn fail(out: Out, hr: HRESULT) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a pointer.
        unsafe { out.write(std::ptr::null()) };
    }
    hr
}

pub(in crate::Runtime::Modules::GameInput) fn hand(out: Out, reading: Option<&Ref>) -> HRESULT {
    match reading {
        _ if out.is_null() => E_INVALIDARG,
        Some(reading) => {
            // SAFETY: checked non-null; the title passes room for a pointer.
            unsafe { out.write(reading.share().cast()) };
            S_OK
        }
        None => fail(out, READING_NOT_FOUND),
    }
}

pub(in crate::Runtime::Modules::GameInput) extern "system" fn no_interface(_: *const c_void, _iid: *const c_void, out: Out) -> HRESULT {
    tracing::warn!("input: QueryInterface not implemented");
    fail(out, E_NOINTERFACE)
}

pub(in crate::Runtime::Modules::GameInput) extern "system" fn add_ref(_: *const c_void) -> u32 {
    1
}

pub(in crate::Runtime::Modules::GameInput) extern "system" fn timestamp(_: This) -> u64 {
    Stats::timestamp();
    now()
}

pub(in crate::Runtime::Modules::GameInput) extern "system" fn current_reading(
    this: This,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    Stats::call(Stats::Call::Current, hub.index(device));
    let mut state = hub.state();
    if fast_input()
        && kind & GAMEPAD_KIND != 0
        && Mouse::mnk_enabled()
        && !crate::Runtime::Settings::is_open()
        && !crate::Graphics::Pipeline::holding_input()
        && (device.is_null() || hub.index(device) == Some(FALLBACK))
    {
        let ts = now();
        state.refresh_fallback_at(&hub.devices, hub.one_pad, ts, || {
            let keys = Host::keys();
            fallback(&keys)
        });
    }
    let newest = |i: usize| {
        state.slots[i]
            .history
            .back()
            .filter(|r| r.kind() & kind != 0)
    };
    let found = if device.is_null() {
        (0..DEVICES)
            .filter(|&i| state.slots[i].connected)
            .filter_map(newest)
            .max_by_key(|r| r.timestamp)
    } else {
        match hub.index(device) {
            None => return fail(out, E_INVALIDARG),
            Some(i) if !state.slots[i].connected => return fail(out, DEVICE_DISCONNECTED),
            Some(i) => newest(i),
        }
    };
    tracing::trace!(
        kind = format_args!("{kind:#x}"),
        device = ?hub.index(device),
        sequence = found.map(|r| r.sequence),
        "input: current reading"
    );
    counted(&state, hub.index(device), found, true);
    let seen = found.and_then(|r| match r.value {
        Value::Pad(p) => Some(p),
        _ => None,
    });
    let result = hand(out, found);
    if result == S_OK
        && let Some(pad) = seen
    {
        state.taps.read(pad);
    }
    result
}

pub(in crate::Runtime::Modules::GameInput) fn counted(state: &State, device: Option<usize>, found: Option<&Ref>, current: bool) {
    match found {
        Some(r) if matches!(r.value, Value::Pad(_)) => {
            // SAFETY: our readings name one of the hub's devices.
            let index = unsafe { (*r.device).index };
            let newest = state.slots[index].sequence;
            Stats::pad_reading(index, r.sequence, r.timestamp, newest, current);
        }
        Some(_) => {}
        None => Stats::failed(device, false),
    }
}

pub(in crate::Runtime::Modules::GameInput) fn relative(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
    forward: bool,
) -> HRESULT {
    if reference.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let hub = hub(this);
    // SAFETY: a reading we handed out and the title still holds.
    let reference = unsafe { &*reference };
    let call = if forward {
        Stats::Call::Next
    } else {
        Stats::Call::Previous
    };
    Stats::call(call, hub.index(reference.device));

    let Some(index) = hub.index(reference.device) else {
        return fail(out, E_INVALIDARG);
    };
    if !device.is_null() && !std::ptr::eq(device, reference.device) {
        return fail(out, E_INVALIDARG);
    }
    let state = hub.state();
    let history = &state.slots[index].history;
    if history
        .front()
        .is_none_or(|oldest| reference.sequence < oldest.sequence)
    {
        Stats::failed(Some(index), true);
        return fail(out, REFERENCE_TOO_OLD);
    }
    let wanted = |r: &&Ref| r.kind() & kind != 0;
    let found = if forward {
        history
            .iter()
            .filter(|r| r.sequence > reference.sequence)
            .find(wanted)
    } else {
        history
            .iter()
            .rev()
            .filter(|r| r.sequence < reference.sequence)
            .find(wanted)
    };
    counted(&state, Some(index), found, false);
    hand(out, found)
}

pub(in crate::Runtime::Modules::GameInput) extern "system" fn next_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, true)
}

pub(in crate::Runtime::Modules::GameInput) extern "system" fn previous_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, false)
}

pub(in crate::Runtime::Modules::GameInput) extern "system" fn temporal_reading(
    this: This,
    time: u64,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    Stats::call(Stats::Call::Temporal, hub.index(device));
    let Some(index) = hub.index(device) else {
        return fail(out, E_INVALIDARG);
    };
    let state = hub.state();
    let history = &state.slots[index].history;
    let found = history.iter().rev().find(|r| r.timestamp <= time);
    counted(&state, Some(index), found, false);
    hand(out, found)
}

pub(in crate::Runtime::Modules::GameInput) static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

pub(in crate::Runtime::Modules::GameInput) fn token(out: *mut u64) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)) };
    }
    S_OK
}

pub(in crate::Runtime::Modules::GameInput) extern "system" fn register_reading(
    _: This,
    _device: *const c_void,
    _kind: u32,
    _threshold: f32,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    tracing::warn!("input: reading callbacks are never called");
    token(out)
}
