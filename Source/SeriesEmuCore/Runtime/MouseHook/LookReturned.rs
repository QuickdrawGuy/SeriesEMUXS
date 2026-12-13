use super::*;

pub(in crate::Runtime::MouseHook) const PREFERRED: usize = 0x1_4000_0000;

pub(in crate::Runtime::MouseHook) const LOOK_PULL: usize = 0x00e4_e3d0;

pub(in crate::Runtime::MouseHook) const LOOK_PULL_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];

pub(in crate::Runtime::MouseHook) const ENGINE_TIME_MS: usize = 0x0abb_ef40;

pub(in crate::Runtime::MouseHook) const UI_FRONTEND_ACTIVE: usize = 0x0984_8c01;

pub(in crate::Runtime::MouseHook) const USER_PAUSE: usize = 0x0abb_e2e0;

pub(in crate::Runtime::MouseHook) const MENU_PAUSE: usize = 0x0abb_e2e1;

pub(in crate::Runtime::MouseHook) const SYS_PAUSE: usize = 0x0744_6278;

pub(in crate::Runtime::MouseHook) const LOCAL_PLAYER: usize = 0x0ab5_6e38;

pub(in crate::Runtime::MouseHook) const UI_HUD_MGR: usize = 0x0999_abd8;

pub(in crate::Runtime::MouseHook) const HUD_STD_STATE_VFN: usize = 0x04df_8430;

pub(in crate::Runtime::MouseHook) const HUD_QUICK_SELECT: u32 = 0x2c79_0e9c;

pub(in crate::Runtime::MouseHook) const HUD_PAUSE_MENU: u32 = 0x01c4_6ad2;

pub(in crate::Runtime::MouseHook) const HUD_SHOP_MENU: u32 = 0x4ce0_2008;

pub(in crate::Runtime::MouseHook) const ENTITY_TYPE_VEHICLE: u8 = 2;

pub(in crate::Runtime::MouseHook) const ENTITY_TYPE_PED: u8 = 3;

pub(in crate::Runtime::MouseHook) const INVALID_HANDLE_IDX: u32 = 0x0001_ffff;

pub(in crate::Runtime::MouseHook) const MODEL_TYPE_MASK: u8 = 0x07;

pub(in crate::Runtime::MouseHook) const MODEL_TYPE_VEHICLE: u8 = 5;

pub(in crate::Runtime::MouseHook) const VEH_MODEL_TYPE_OFF: u64 = 0x1dc;

pub(in crate::Runtime::MouseHook) const VEH_TYPE_AIRCRAFT_MASK: u32 = 0x62;

pub(in crate::Runtime::MouseHook) const PED_COMP_STRIDE: usize = 0x0abb_eecc;

pub(in crate::Runtime::MouseHook) const PED_COMP_MAP: usize = 0x0abb_eed8;

pub(in crate::Runtime::MouseHook) const PED_COMP_POOLS: usize = 0x0abb_eee8;

pub(in crate::Runtime::MouseHook) const PED_COMP_VEH_ALT: usize = 0x46;

pub(in crate::Runtime::MouseHook) const PED_COMP_VEHICLE: usize = 0x47;

pub(in crate::Runtime::MouseHook) const PED_IN_VEHICLE_BIT: u32 = 0x20;

pub(in crate::Runtime::MouseHook) const PED_POOL: usize = 0x0abb_6918;

pub(in crate::Runtime::MouseHook) const ENTITY_POOL_PED: usize = 0x0abb_e7d8;

pub(in crate::Runtime::MouseHook) const GLOBAL_COMP_REGISTRY: usize = 0x0abb_f3b0;

pub(in crate::Runtime::MouseHook) const GLOBAL_COMP_REG_STRIDE: usize = 0x238;

pub(in crate::Runtime::MouseHook) const VEH_SEAT_COMP_SLOT_OFF: usize = 0x77;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VehicleSeat {
    #[default]
    None,
    Driver,
    AircraftPilot,
    Passenger,
}

pub(in crate::Runtime::MouseHook) static LAST_LOGGED_SEAT: AtomicU8 = AtomicU8::new(0);

pub(in crate::Runtime::MouseHook) const DEFAULT_CAMERA_SENS: f32 = 0.0022;

/// How long after the title's last camera read the camera still counts as
/// live: long enough that a slow frame or a hitch never hands the mouse to the
/// stick, short enough that a minigame gets the stick quickly.
pub(in crate::Runtime::MouseHook) const LIVE_US: u64 = 300_000;

/// A camera not read for this long starts again from now, so a camera that
/// comes back (getting in a car, leaving a cutscene) does not jump.
pub(in crate::Runtime::MouseHook) const STALE_US: u64 = 400_000;

/// Cameras remembered at once; the one read longest ago gives way.
pub(in crate::Runtime::MouseHook) const READERS_MAX: usize = 8;

pub(in crate::Runtime::MouseHook) static BASE: AtomicUsize = AtomicUsize::new(0);

pub(in crate::Runtime::MouseHook) static AFTER: AtomicUsize = AtomicUsize::new(0);

/// Every count of raw motion since start. Each camera remembers where it
/// last read these, so each one gets all the motion since its own last read
/// and none is lost to another camera or to a slow frame.
pub(in crate::Runtime::MouseHook) static TOTAL_X: AtomicI64 = AtomicI64::new(0);

pub(in crate::Runtime::MouseHook) static TOTAL_Y: AtomicI64 = AtomicI64::new(0);

pub(in crate::Runtime::MouseHook) struct Reader {
    block: usize,
    round: u64,
    x: i64,
    y: i64,
    us: u64,
}

/// The cameras being read, and where motion was last thrown away
/// ([`clear_motion`]): a camera read before that point starts from it.
pub(in crate::Runtime::MouseHook) struct Readers {
    round: u64,
    cleared: (i64, i64),
    list: Vec<Reader>,
}

pub(in crate::Runtime::MouseHook) static READERS: Mutex<Readers> = Mutex::new(Readers {
    round: 0,
    cleared: (0, 0),
    list: Vec::new(),
});

pub(in crate::Runtime::MouseHook) static LAST_LOOK_US: AtomicU64 = AtomicU64::new(0);

pub(in crate::Runtime::MouseHook) static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// The mouse can turn the camera directly from raw input (1:1, no stick
/// emulation). While a
/// drag drives a stick (Alt or a side button held: hotwiring and the like),
/// the camera is left alone and the drag goes to the stick ([`set_dragging`]).
///
/// On: the camera turns as the mouse moves, with no stick, no smoothing and no
/// controller acceleration in between. Where the title stops reading the camera
/// (hotwiring and other minigames), the mouse drives the right stick again
/// ([`camera_live`]).
pub(in crate::Runtime::MouseHook) static WANTED: LazyLock<bool> = LazyLock::new(|| true);

pub(in crate::Runtime::MouseHook) static DRAGGING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A mouse drag is driving a stick (Alt / a side button held): the direct
/// camera takes no motion meanwhile.
pub fn set_dragging(dragging: bool) {
    if DRAGGING.swap(dragging, Ordering::Relaxed) != dragging && dragging {
        clear_motion();
    }
}

/// Mouse look is wanted right now (with the semu_kbm controls: mouse look
/// on, the mouse locked with F8, no map or settings open).
pub(in crate::Runtime::MouseHook) fn look_wanted() -> bool {
    !Mouse::semu_kbm_active() || crate::Runtime::Modules::GameInput::KbmInput::fox_capture()
}

pub(in crate::Runtime::MouseHook) static CAMERA_SENS: LazyLock<f32> = LazyLock::new(|| {
    Err::<String, std::env::VarError>(std::env::VarError::NotPresent)
        
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && (0.00005..=0.05).contains(v))
        .unwrap_or(DEFAULT_CAMERA_SENS)
});

pub(in crate::Runtime::MouseHook) fn now_us() -> u64 {
    START.elapsed().as_micros() as u64 + 1
}

pub(in crate::Runtime::MouseHook) fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

pub(in crate::Runtime::MouseHook) fn ptr_ok_u16(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 1) == 0
}

pub(in crate::Runtime::MouseHook) fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers: `e_lfanew` at 0x3c, and the

    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

pub(in crate::Runtime::MouseHook) fn bytes(base: usize, rva: usize, n: usize) -> Vec<u8> {
    if rva.saturating_add(n) > image_size(base) {
        return Vec::new();
    }
    // SAFETY: inside the mapped image, whose headers gave its size.
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec()
}

pub fn add_motion(dx: i32, dy: i32) {
    if BASE.load(Ordering::Relaxed) != 0 {
        TOTAL_X.fetch_add(i64::from(dx), Ordering::AcqRel);
        TOTAL_Y.fetch_add(i64::from(dy), Ordering::AcqRel);
    }
}

pub fn clear_motion() {
    let mut readers = READERS.lock().unwrap_or_else(|e| e.into_inner());
    readers.round = readers.round.wrapping_add(1);
    readers.cleared = (TOTAL_X.load(Ordering::Acquire), TOTAL_Y.load(Ordering::Acquire));
}

pub fn camera_live() -> bool {
    if BASE.load(Ordering::Relaxed) == 0 {
        return false;
    }
    let last = LAST_LOOK_US.load(Ordering::Relaxed);
    last != 0 && now_us().saturating_sub(last) < LIVE_US && !is_radial_wheel_active()
}

pub(in crate::Runtime::MouseHook) fn take_motion(block: usize) -> (i32, i32) {
    let now = now_us();
    LAST_LOOK_US.store(now, Ordering::Relaxed);
    let total = (TOTAL_X.load(Ordering::Acquire), TOTAL_Y.load(Ordering::Acquire));
    let mut readers = READERS.lock().unwrap_or_else(|e| e.into_inner());
    let (round, cleared) = (readers.round, readers.cleared);
    let Some(reader) = readers.list.iter_mut().find(|r| r.block == block) else {
        if readers.list.len() >= READERS_MAX
            && let Some(oldest) = (0..readers.list.len()).min_by_key(|&i| readers.list[i].us)
        {
            readers.list.swap_remove(oldest);
        }
        readers.list.push(Reader { block, round, x: total.0, y: total.1, us: now });
        return (0, 0);
    };
    let from = if now.saturating_sub(reader.us) >= STALE_US {
        total
    } else if reader.round != round {
        cleared
    } else {
        (reader.x, reader.y)
    };
    *reader = Reader { block, round, x: total.0, y: total.1, us: now };
    let part = |d: i64| d.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    (part(total.0 - from.0), part(total.1 - from.1))
}

pub(in crate::Runtime::MouseHook) unsafe extern "C" fn look_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers and stack return slot.
    let regs = unsafe { &mut *regs };
    let block = regs.rcx;
    if !ptr_ok(block) {
        return;
    }
    LOOK_CALLS.with(|c| c.borrow_mut().push((regs.ret, block)));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

pub(in crate::Runtime::MouseHook) unsafe extern "C" fn look_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, block)) = LOOK_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: `after_code`'s return-address slot on the stack.
    unsafe { *slot = ret };

    if !Mouse::mouse_captured() {
        clear_motion();
        LAST_LOOK_US.store(now_us(), Ordering::Relaxed);
        return;
    }
    if is_radial_wheel_active() {
        clear_motion();
        return;
    }
    if DRAGGING.load(Ordering::Relaxed) || !look_wanted() {
        clear_motion();
        LAST_LOOK_US.store(now_us(), Ordering::Relaxed);
        return;
    }
    let (dx, dy) = take_motion(block as usize);
    if dx == 0 && dy == 0 {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        let base = BASE.load(Ordering::Relaxed);
        // The launcher's mouse sensitivity slider, as it is: 1 is the
        // camera's own rate per count of raw mouse motion.
        let sens = *CAMERA_SENS * crate::Runtime::Modules::GameInput::KbmInput::env_mouse_sens();
        let invert_y = Mouse::look_invert_y();
        // SAFETY: `block` is the live `LookInputBlock` whose callee just

        unsafe {
            let zoom_x = (block as *const u8)
                .add(0x30)
                .cast::<f32>()
                .read_unaligned();
            let zoom_y = (block as *const u8)
                .add(0x34)
                .cast::<f32>()
                .read_unaligned();
            let sx = if zoom_x.is_finite() && (0.02..=2.0).contains(&zoom_x) {
                zoom_x
            } else {
                1.0
            };
            let sy = if zoom_y.is_finite() && (0.02..=2.0).contains(&zoom_y) {
                zoom_y
            } else {
                1.0
            };

            let dh = -(dx as f32) * sens * sx;
            let dp = if invert_y { dy as f32 } else { -(dy as f32) } * sens * sy;
            let heading_ptr = (block as *mut u8).cast::<f32>();
            let pitch_ptr = (block as *mut u8).add(0x04).cast::<f32>();
            let cur_h = heading_ptr.read_unaligned();
            let cur_p = pitch_ptr.read_unaligned();
            heading_ptr.write_unaligned(if cur_h.is_finite() { cur_h + dh } else { dh });
            pitch_ptr.write_unaligned(if cur_p.is_finite() { cur_p + dp } else { dp });

            let now_ms = ((base + ENGINE_TIME_MS) as *const u32).read_unaligned();
            (block as *mut u8)
                .add(0x8c)
                .cast::<f32>()
                .write_unaligned(1.0);
            (block as *mut u8)
                .add(0x90)
                .cast::<u32>()
                .write_unaligned(now_ms);
            (block as *mut u8).add(0x94).write(1);
        }
    });
}

pub(in crate::Runtime::MouseHook) unsafe fn hud_comp_visible(base: usize, entries: u64, count: usize, hash: u32) -> bool {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let entry = entries + (mid * 16) as u64;
        // SAFETY: the caller checked `entries` points at a table of `count` entries.
        let entry_hash = unsafe { (entry as *const u32).read_unaligned() };
        match entry_hash.cmp(&hash) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                // SAFETY: each pointer is checked before it is read through.
                unsafe {
                    let comp = ((entry + 8) as *const u64).read_unaligned();
                    if !ptr_ok(comp) {
                        return false;
                    }
                    let vtbl = (comp as *const u64).read_unaligned();
                    if !ptr_ok(vtbl)
                        || ((vtbl + 0x28) as *const u64).read_unaligned()
                            != (base + HUD_STD_STATE_VFN) as u64
                    {
                        return false;
                    }
                    if ((comp + 0x3a) as *const u8).read() != 2
                        || ((comp + 0x38) as *const u16).read_unaligned() != 0
                    {
                        return false;
                    }
                    let vis = ((comp + 0x34) as *const u32).read_unaligned();
                    return (vis & 2) != 0 || (vis & 1) == 0;
                }
            }
        }
    }
    false
}

pub(in crate::Runtime::MouseHook) unsafe fn hud_table(base: usize) -> Option<(u64, usize)> {
    // SAFETY: `base + UI_HUD_MGR` lies in the known build's `.data`; the

    unsafe {
        let mgr = ((base + UI_HUD_MGR) as *const u64).read_unaligned();
        if !ptr_ok(mgr) {
            return None;
        }
        let entries = ((mgr + 0x20) as *const u64).read_unaligned();
        let count = ((mgr + 0x28) as *const u16).read_unaligned() as usize;
        ((1..=4096).contains(&count) && ptr_ok(entries)).then_some((entries, count))
    }
}

pub fn is_radial_wheel_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return false;
    }
    // SAFETY: `BASE` is set only for the known build; the RVAs lie in its `.data`.
    unsafe {
        if *((base + UI_FRONTEND_ACTIVE) as *const u8) != 0
            || *((base + USER_PAUSE) as *const u8) != 0
            || *((base + MENU_PAUSE) as *const u8) != 0
            || *((base + SYS_PAUSE) as *const u8) != 0
            || ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0
        {
            return false;
        }
        if let Some((entries, count)) = hud_table(base) {
            if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU)
                || hud_comp_visible(base, entries, count, HUD_SHOP_MENU)
            {
                return false;
            }
            return hud_comp_visible(base, entries, count, HUD_QUICK_SELECT);
        }
    }
    false
}

pub(in crate::Runtime::MouseHook) unsafe fn ecs_slot_ptr(
    ent_idx: usize,
    stride: usize,
    map: u64,
    pools: u64,
    comp_id: usize,
) -> Option<u64> {
    if ent_idx == INVALID_HANDLE_IDX as usize
        || !(1..=512).contains(&stride)
        || comp_id >= stride
        || !ptr_ok_u16(map)
        || !ptr_ok(pools)
    {
        return None;
    }
    // SAFETY: `map` and `pools` were validated with `ptr_ok_u16`/`ptr_ok`, and `comp_id < stride`.
    unsafe {
        let slot = (map as *const u16)
            .add(ent_idx * stride + comp_id)
            .read_unaligned();
        if slot == 0xffff {
            return None;
        }
        let pool_base = ((pools + (comp_id * 16) as u64) as *const u64).read_unaligned();
        let elem_size = ((pools + (comp_id * 16 + 8) as u64) as *const u64).read_unaligned();
        if !ptr_ok(pool_base) || !(1..=0x4_0000).contains(&elem_size) {
            return None;
        }
        let comp = pool_base.checked_add(u64::from(slot).checked_mul(elem_size)?)?;
        ptr_ok(comp).then_some(comp)
    }
}

pub(in crate::Runtime::MouseHook) unsafe fn ped_ecs_comp(base: usize, ped_handle: u32, comp_id: usize) -> Option<u64> {
    if (ped_handle & 0x003e_0000) != 0x0006_0000 {
        return None;
    }
    let ent_idx = (ped_handle & INVALID_HANDLE_IDX) as usize;
    // SAFETY: `base` points to the mapped game image and the RVA triple points inside `.data`.
    unsafe {
        let stride = ((base + PED_COMP_STRIDE) as *const u32).read_unaligned() as usize;
        let map = ((base + PED_COMP_MAP) as *const u64).read_unaligned();
        let pools = ((base + PED_COMP_POOLS) as *const u64).read_unaligned();
        ecs_slot_ptr(ent_idx, stride, map, pools, comp_id)
    }
}

pub(in crate::Runtime::MouseHook) unsafe fn ped_from_pool_ref(base: usize, ped_ref: u32) -> Option<u64> {
    let idx = ped_ref & INVALID_HANDLE_IDX;
    if idx == INVALID_HANDLE_IDX {
        return None;
    }
    // SAFETY: reads `CPed::ms_pPool` or `ENTITY_POOLS[3]` guarded by `ptr_ok` & masks.
    unsafe {
        let mut pool = ((base + PED_POOL) as *const u64).read_unaligned();
        if !ptr_ok(pool) {
            pool = ((base + ENTITY_POOL_PED) as *const u64).read_unaligned();
        }
        if !ptr_ok(pool) {
            return None;
        }
        let storage = (pool as *const u64).read_unaligned();
        let elem_size = u64::from(((pool + 0x08) as *const u32).read_unaligned());
        let flags_ptr = ((pool + 0x28) as *const u64).read_unaligned();
        let occ_mask = ((pool + 0x30) as *const u32).read_unaligned();
        if !ptr_ok(storage)
            || !ptr_ok(flags_ptr)
            || occ_mask == 0
            || !(1..=0x4_0000).contains(&elem_size)
        {
            return None;
        }
        let flag = ((flags_ptr + u64::from(idx) * 4) as *const u32).read_unaligned();
        if (flag & occ_mask) != occ_mask || (flag & 0x07fe_0000) != (ped_ref & 0xfffe_0000) {
            return None;
        }
        let ped = storage.checked_add(u64::from(idx).checked_mul(elem_size)?)?;
        if ptr_ok(ped) && ((ped + 0x30) as *const u8).read() == ENTITY_TYPE_PED {
            Some(ped)
        } else {
            None
        }
    }
}

pub(in crate::Runtime::MouseHook) unsafe fn vehicle_ped_is_in(base: usize, local_player: u64, ped_handle: u32) -> Option<u64> {
    if !ptr_ok(local_player) {
        return None;
    }
    // SAFETY: verifies `local_player` entity type is `CPed` (3), then queries components 0x47 / 0x46.
    unsafe {
        if ((local_player + 0x30) as *const u8).read() != ENTITY_TYPE_PED {
            return None;
        }
        if let Some(comp47) = ped_ecs_comp(base, ped_handle, PED_COMP_VEHICLE) {
            let flags = ((comp47 + 0x10) as *const u32).read_unaligned();
            let veh = ((comp47 + 0x898) as *const u64).read_unaligned();
            if (flags & PED_IN_VEHICLE_BIT) != 0
                && ptr_ok(veh)
                && ((veh + 0x30) as *const u8).read() == ENTITY_TYPE_VEHICLE
            {
                return Some(veh);
            }
        }
        if let Some(comp46) = ped_ecs_comp(base, ped_handle, PED_COMP_VEH_ALT)
            && (((comp46 + 0xdb2) as *const u8).read() & 1) != 0
        {
            let veh = ((comp46 + 0xda0) as *const u64).read_unaligned();
            if ptr_ok(veh) && ((veh + 0x30) as *const u8).read() == ENTITY_TYPE_VEHICLE {
                return Some(veh);
            }
        }
        None
    }
}

pub(in crate::Runtime::MouseHook) unsafe fn veh_seat_comp(base: usize, veh_handle: u32) -> Option<u64> {
    if (veh_handle & 0x003e_0000) != 0x0004_0000 {
        return None;
    }
    let ent_idx = (veh_handle & INVALID_HANDLE_IDX) as usize;
    if ent_idx == INVALID_HANDLE_IDX as usize {
        return None;
    }
    let type_idx = ((veh_handle >> 17) & 0x1f) as usize;
    // SAFETY: reads `GLOBAL_COMP_REGISTRY` at `base + 0x0abb_f3b0`.
    unsafe {
        let reg = base + GLOBAL_COMP_REGISTRY + type_idx * GLOBAL_COMP_REG_STRIDE;
        let stride = ((reg + 0x14) as *const u32).read_unaligned() as usize;
        let comp_slot = *((reg + VEH_SEAT_COMP_SLOT_OFF) as *const u8) as usize;
        if comp_slot == 0xff {
            return None;
        }
        let map = ((reg + 0x20) as *const u64).read_unaligned();
        let pools = ((reg + 0x30) as *const u64).read_unaligned();
        ecs_slot_ptr(ent_idx, stride, map, pools, comp_slot)
    }
}

pub(in crate::Runtime::MouseHook) unsafe fn is_ped_driver_of_vehicle(base: usize, veh: u64, local_player: u64) -> bool {
    // SAFETY: queries `CSeatManager` (`seat_comp + 0x40`) and resolves driver seat ref via `CPed::ms_pPool`.
    unsafe {
        let veh_handle = ((veh + 0x9c) as *const u32).read_unaligned();
        let Some(seat_comp) = veh_seat_comp(base, veh_handle) else {
            return false;
        };
        let seat_mgr = seat_comp + 0x40;
        let driver_seat = *(seat_mgr as *const u8) as usize;
        if driver_seat > 0x0f {
            return false;
        }
        let ped_ref =
            ((seat_mgr + 0x44 + (driver_seat * 4) as u64) as *const u32).read_unaligned();
        ped_from_pool_ref(base, ped_ref) == Some(local_player)
    }
}

pub(in crate::Runtime::MouseHook) unsafe fn is_aircraft_vehicle(veh: u64) -> bool {
    let veh_untagged = veh & !0x0f;
    if !ptr_ok(veh_untagged) {
        return false;
    }
    // SAFETY: `veh_untagged` is a validated `CVehicle` (`+0x20` = `CVehicleModelInfo*`).
    unsafe {
        let model_info = ((veh_untagged + 0x20) as *const u64).read_unaligned();
        if !ptr_ok(model_info) {
            return false;
        }
        if (((model_info + 0x99) as *const u8).read() & MODEL_TYPE_MASK) != MODEL_TYPE_VEHICLE {
            return false;
        }
        let veh_type = ((model_info + VEH_MODEL_TYPE_OFF) as *const u32).read_unaligned();
        veh_type <= 6 && ((VEH_TYPE_AIRCRAFT_MASK >> veh_type) & 1) != 0
    }
}
