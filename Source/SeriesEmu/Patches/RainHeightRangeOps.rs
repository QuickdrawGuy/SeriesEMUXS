use super::*;

pub fn view_pool_free(blake3_hex: &str, base: usize) {
    const WITHOUT: &str =
        "a freed view slot is found by the sweep of the buffer views picked by index";
    let Some(f) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.view_pool_free) else {
        tracing::warn!("hook: none for this build (desc_view_pool_free): {WITHOUT}");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title

    match unsafe {
        SeriesEmuCore::Execution::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            view_pool_freed as *const () as usize,
            &VIEW_POOL_FREE,
        )
    } {
        Ok(()) => {
            SeriesEmuCore::Runtime::SlotFree::placed(VIEW_POOL_FREE.load(Ordering::Acquire));
            tracing::debug!(
                "hook: desc_view_pool_free at title+{:#x} (freed view slots, held back from the pool)",
                f.rva
            );
        }
        Err(e) => tracing::warn!(
            "hook: desc_view_pool_free at title+{:#x} not placed: {e}; {WITHOUT}",
            f.rva
        ),
    }
}

pub(in crate::Patches) extern "system" fn stream_band(d2: f32, thresholds: *const f32, n: u32, scale: f32) -> u32 {
    let x = d2 * scale;

    let i = if n == 0 {
        0
    } else {
        // SAFETY: app `n` thresholds, as the function it replaces

        let thresholds = unsafe { std::slice::from_raw_parts(thresholds, n as usize) };
        thresholds.iter().position(|&t| t > x).unwrap_or(n as usize)
    };
    let band = 3u32.saturating_sub(i as u32);
    let drop = SeriesEmuCore::Runtime::CardMemory::texture_drop();
    if drop == 1 && band == 3 {
        band
    } else {
        band.saturating_sub(drop)
    }
}

pub fn stream_band_choice(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "the texture detail option does nothing";
    let Some(f) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.stream_band) else {
        tracing::warn!("hook: none for this build (tex_stream_band_from_thresholds): {WITHOUT}");
        return;
    };
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, its entry compared by

    match unsafe {
        SeriesEmuCore::Execution::replace(base + f.rva, f.entry, stream_band as *const () as usize)
    } {
        Ok(()) => {
            SeriesEmuCore::Runtime::CardMemory::texture_drop_placed();
            tracing::debug!(
                "hook: tex_stream_band_from_thresholds at title+{:#x} replaced (texture detail)",
                f.rva
            );
        }
        Err(e) => tracing::warn!(
            "hook: tex_stream_band_from_thresholds at title+{:#x} not replaced: {e}; {WITHOUT}",
            f.rva
        ),
    }
}

pub(in crate::Patches) static SETTINGS_APPLY: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static SETTINGS_ASK: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "system" fn settings_applied(manager: usize, settings: usize, flag: u32) -> u64 {
    // SAFETY: app settings block, 0x6F8 bytes, which it is about to

    unsafe { SeriesEmuCore::Runtime::Settings::applying(settings as *mut u8) };
    // SAFETY: the function as it was, with its own arguments.
    let original: extern "system" fn(usize, usize, u32) -> u64 =
        unsafe { std::mem::transmute(SETTINGS_APPLY.load(Ordering::Acquire)) };
    original(manager, settings, flag)
}

pub(in crate::Patches) extern "system" fn settings_asked(manager: usize) -> u64 {
    // SAFETY: app settings manager, at the entry of its update's

    unsafe { SeriesEmuCore::Runtime::Settings::asking(manager) };
    // SAFETY: the function as it was, with its argument.
    let original: extern "system" fn(usize) -> u64 =
        unsafe { std::mem::transmute(SETTINGS_ASK.load(Ordering::Acquire)) };
    original(manager)
}

pub(in crate::Patches) static RAIN_PREPARE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "system" fn rain_collision_prepared(phase: usize) -> u64 {
    // SAFETY: the function as it was, with its own argument.
    let original: extern "system" fn(usize) -> u64 =
        unsafe { std::mem::transmute(RAIN_PREPARE.load(Ordering::Acquire)) };
    let result = original(phase);
    // SAFETY: the rain collision phase object, whose prepare this is.
    unsafe { SeriesEmuCore::Runtime::RainRange::prepared(phase) };
    result
}

pub(in crate::Patches) extern "system" fn rain_height_range_read() -> usize {
    SeriesEmuCore::Runtime::RainRange::read()
}

pub fn rain_height_range(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "the height map's build reads the range as the tick leaves it (heights off for a frame when it changes)";
    let Some(r) =
        SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.rain_height_range.as_ref())
    else {
        tracing::warn!("hook: none for this build (rain height range): {WITHOUT}");
        return;
    };
    for site in &r.reads {
        // SAFETY: the table is for this exact image (its hash), mapped at `base`.
        if unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, 5) } != site.bytes {
            tracing::warn!(
                "hook: the height map build's call at title+{:#x} is not the code the table names: {WITHOUT}",
                site.rva
            );
            return;
        }
    }
    SeriesEmuCore::Runtime::RainRange::hooked(r);
    let f = &r.prepare;
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title

    match unsafe {
        SeriesEmuCore::Execution::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            rain_collision_prepared as *const () as usize,
            &RAIN_PREPARE,
        )
    } {
        Ok(()) => tracing::debug!(
            "hook: pass_rain_collision_render_prepare_q at title+{:#x} (the height range copied with the view)",
            f.rva
        ),
        Err(e) => {
            tracing::warn!(
                "hook: pass_rain_collision_render_prepare_q at title+{:#x} not placed: {e}; {WITHOUT}",
                f.rva
            );
            return;
        }
    }
    for site in &r.reads {
        // SAFETY: a direct call of this exact image, compared above; the hook has the called

        match unsafe {
            SeriesEmuCore::Execution::call_site(
                base + site.rva,
                &site.bytes,
                rain_height_range_read as *const () as usize,
            )
        } {
            Ok(()) => tracing::debug!(
                "hook: the height map build's call at title+{:#x} reads the copied height range",
                site.rva
            ),
            Err(e) => panic!(
                "the height map build's call at title+{:#x} not changed after it was compared: {e}; its two reads would \
                 be of different ranges",
                site.rva
            ),
        }
    }
}

pub fn settings(blake3_hex: &str, base: usize) {
    let Some(m) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.settings.as_ref())
    else {
        tracing::warn!(
            "hook: none for this build (frame_settings_mgr_apply): app settings are not changed"
        );
        return;
    };
    let f = &m.apply;
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title

    match unsafe {
        SeriesEmuCore::Execution::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            settings_applied as *const () as usize,
            &SETTINGS_APPLY,
        )
    } {
        Ok(()) => tracing::debug!(
            "hook: frame_settings_mgr_apply at title+{:#x} (settings)",
            f.rva
        ),
        Err(e) => {
            tracing::warn!(
                "settings: frame_settings_mgr_apply at title+{:#x} not placed: {e}; app settings are not changed",
                f.rva
            );
            return;
        }
    }
    let f = &m.needs_update;
    // SAFETY: as above.
    let live = match unsafe {
        SeriesEmuCore::Execution::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            settings_asked as *const () as usize,
            &SETTINGS_ASK,
        )
    } {
        Ok(()) => {
            tracing::debug!(
                "hook: frame_settings_mgr_needs_update at title+{:#x} (settings changed while the title runs)",
                f.rva
            );
            true
        }
        Err(e) => {
            tracing::warn!(
                "settings: frame_settings_mgr_needs_update at title+{:#x} not placed: {e}; every change waits for the next start",
                f.rva
            );
            false
        }
    };
    SeriesEmuCore::Runtime::Settings::hooked(m, live);
}

pub(in crate::Patches) static FIRST_PERSON_SELECT: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static FIRST_PERSON_STATE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static FIRST_PERSON_MODE_AT: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) extern "C" fn first_person_selecting() {
    // SAFETY: app own accessor, which takes no arguments, called on the camera thread

    let state = unsafe {
        std::mem::transmute::<usize, extern "C" fn() -> usize>(
            FIRST_PERSON_STATE.load(Ordering::Acquire),
        )
    }();
    if state != 0 {
        // SAFETY: the live object whose view mode app own test reads.
        unsafe {
            SeriesEmuCore::Runtime::FirstPerson::selecting(
                (state + FIRST_PERSON_MODE_AT.load(Ordering::Acquire)) as *mut u32,
            )
        };
    }
}

#[unsafe(naked)]
pub(in crate::Patches) extern "C" fn first_person_select() {
    core::arch::naked_asm!(
        "pushfq",
        "push rax",
        "push rcx",
        "push rdx",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "sub rsp, 0x88",
        "movups [rsp + 0x20], xmm0",
        "movups [rsp + 0x30], xmm1",
        "movups [rsp + 0x40], xmm2",
        "movups [rsp + 0x50], xmm3",
        "movups [rsp + 0x60], xmm4",
        "movups [rsp + 0x70], xmm5",
        "call {selecting}",
        "movups xmm0, [rsp + 0x20]",
        "movups xmm1, [rsp + 0x30]",
        "movups xmm2, [rsp + 0x40]",
        "movups xmm3, [rsp + 0x50]",
        "movups xmm4, [rsp + 0x60]",
        "movups xmm5, [rsp + 0x70]",
        "add rsp, 0x88",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rdx",
        "pop rcx",
        "pop rax",
        "popfq",
        "jmp qword ptr [rip + {original}]",
        selecting = sym first_person_selecting,
        original = sym FIRST_PERSON_SELECT,
    )
}

pub fn first_person(blake3_hex: &str, base: usize) {
    let Some(p) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.first_person.as_ref())
    else {
        tracing::warn!(
            "hook: none for this build (camera selector): the first-person option does nothing"
        );
        return;
    };
    FIRST_PERSON_STATE.store(base + p.view_state, Ordering::Release);
    FIRST_PERSON_MODE_AT.store(p.view_mode_at, Ordering::Release);
    let f = &p.select;
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title

    match unsafe {
        SeriesEmuCore::Execution::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            first_person_select as *const () as usize,
            &FIRST_PERSON_SELECT,
        )
    } {
        Ok(()) => tracing::debug!(
            "hook: the camera selector at title+{:#x} (first-person view, F7 or the menu)",
            f.rva
        ),
        Err(e) => tracing::warn!(
            "hook: the camera selector at title+{:#x} not placed: {e}; the first-person option does nothing",
            f.rva
        ),
    }
}

pub(in crate::Patches) static WRITEBACK: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Patches) static VIDEO_FIELDS: [AtomicUsize; 9] = [const { AtomicUsize::new(0) }; 9];

pub(in crate::Patches) extern "system" fn planes_written_back(player: u64, b: u64, c: u64, d: u64) -> u64 {
    use SeriesEmuCore::Runtime::TextureEvents::VideoSkip;
    // SAFETY: the function as it was.
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(WRITEBACK.load(Ordering::Acquire)) };
    let result = original(player, b, c, d);
    let field = |i: usize| VIDEO_FIELDS[i].load(Ordering::Relaxed);
    let [
        no_textures_at,
        state_at,
        playing,
        set_at,
        sets_at,
        set_stride,
        plane_stride,
        sets,
        planes,
    ] = std::array::from_fn(field);
    let p = player as *const u8;
    if p.is_null() {
        return result;
    }
    // SAFETY: the player the title passed, alive through its own call; the

    let (no_textures, state) = unsafe { (p.add(no_textures_at).read(), p.add(state_at).read()) };
    if no_textures != 0 {
        SeriesEmuCore::Runtime::TextureEvents::video_skipped(VideoSkip::NoTextures);
        return result;
    }
    if usize::from(state) != playing {
        SeriesEmuCore::Runtime::TextureEvents::video_skipped(VideoSkip::NotPlaying);
        return result;
    }
    // SAFETY: as above.
    let set = unsafe { p.add(set_at).cast::<u32>().read_unaligned() };
    if set as usize >= sets {
        SeriesEmuCore::Runtime::TextureEvents::video_skipped(VideoSkip::SetIndex);
        return result;
    }
    let mut present = Vec::with_capacity(planes);
    for plane in 0..planes {
        // SAFETY: as above: the set's planes, 16 bytes each.
        let (buffer, allocate) = unsafe {
            let at = p.add(sets_at + set_stride * set as usize + plane_stride * plane);
            (
                at.cast::<u64>().read_unaligned(),
                at.add(8).cast::<u32>().read_unaligned(),
            )
        };
        if allocate != 0 && buffer != 0 {
            present.push((plane as u32, buffer as usize));
        }
    }
    SeriesEmuCore::Runtime::TextureEvents::video_written(pager_windows(), player as usize, set, &present);
    result
}

pub fn video_planes(blake3_hex: &str, base: usize) {
    let Some(v) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.video_planes) else {
        tracing::warn!(
            "hook: none for this build (video planes): video planes get no statement of their write-back (texture events)"
        );
        return;
    };
    if WINDOW_GLOBALS[0].load(Ordering::Relaxed) == 0 {
        tracing::warn!(
            "hook: tex_bink_writeback_frame_planes not placed: the pager's windows are not known; video \
             planes get no statement of their write-back (texture events)"
        );
        return;
    }
    let fields = [
        v.no_textures_at,
        v.state_at,
        usize::from(v.playing),
        v.set_at,
        v.sets_at,
        v.set_stride,
        v.plane_stride,
        v.sets as usize,
        v.planes as usize,
    ];
    for (slot, value) in VIDEO_FIELDS.iter().zip(fields) {
        slot.store(value, Ordering::Relaxed);
    }
    let f = &v.writeback;
    // SAFETY: the table is for this exact image (its hash), mapped at

    match unsafe {
        SeriesEmuCore::Execution::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            planes_written_back as *const () as usize,
            &WRITEBACK,
        )
    } {
        Ok(()) => tracing::debug!(
            "hook: tex_bink_writeback_frame_planes at title+{:#x} (texture events)",
            f.rva
        ),
        Err(e) => tracing::warn!(
            "hook: tex_bink_writeback_frame_planes at title+{:#x} not placed: {e}; video planes get no \
             statement of their write-back (texture events)",
            f.rva
        ),
    }
}

pub fn audio_lock_fix(blake3_hex: &str, base: usize) {
    let Some(fix) = SeriesEmuCore::Title::Hooks::hooks(blake3_hex).and_then(|h| h.audio_lock_fix) else {
        tracing::debug!("hook: none for this build (audio lock-leak fix)");
        return;
    };
    // SAFETY: mapped title image verified by BLAKE3 hash; no title code runs yet.
    let epilogue_matches = unsafe {
        std::slice::from_raw_parts(
            (base + fix.epilogue_rva) as *const u8,
            fix.epilogue_bytes.len(),
        ) == fix.epilogue_bytes
    };
    if !epilogue_matches {
        tracing::warn!(
            epilogue = format_args!("{:#x}", fix.epilogue_rva),
            "hook: audio lock-leak epilogue bytes mismatch; skipping patch"
        );
        return;
    }
    // SAFETY: `SeriesEmuCore::exec::patch` verifies `fix.old` byte-for-byte before writing.
    match unsafe { SeriesEmuCore::Execution::patch(base + fix.branch_rva, &fix.old, &fix.new) } {
        Ok(()) => tracing::info!(
            branch = format_args!("{:#x}", fix.branch_rva),
            target = format_args!("{:#x}", fix.epilogue_rva),
            "hook: patched aud_mix_output_streams_q early return to unlock audio mutex"
        ),
        Err(e) => tracing::warn!(
            "hook: audio lock-leak branch at title+{:#x} not patched: {e}",
            fix.branch_rva
        ),
    }
}

#[cfg(test)]
pub(in crate::Patches) mod AudioLockFixTests {
    #[test]
    fn retail_audio_lock_fix_branch_targets_match_epilogue() {
        const RETAIL_BUILD: &str =
            "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
        let fix = SeriesEmuCore::Title::Hooks::hooks(RETAIL_BUILD)
            .and_then(|h| h.audio_lock_fix)
            .expect("retail build must carry audio_lock_fix");
        assert_eq!(&fix.old[..2], &[0x0F, 0x84]);
        assert_eq!(&fix.new[..2], &[0x0F, 0x84]);
        let next_ip = fix.branch_rva + 6;
        let old_rel = i32::from_le_bytes(fix.old[2..6].try_into().unwrap()) as isize;
        let new_rel = i32::from_le_bytes(fix.new[2..6].try_into().unwrap()) as isize;
        assert_eq!(next_ip.wrapping_add_signed(old_rel), 0x526_7CFB);
        assert_eq!(next_ip.wrapping_add_signed(new_rel), fix.epilogue_rva);
        assert_eq!(fix.epilogue_rva, 0x526_7C7F);
    }
}
