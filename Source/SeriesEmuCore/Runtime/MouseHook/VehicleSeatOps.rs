use super::*;

pub fn vehicle_seat() -> VehicleSeat {
    let base = BASE.load(Ordering::Acquire);
    let seat = if base == 0 {
        VehicleSeat::None
    } else {
        // SAFETY: `BASE` is non-zero only after matching the known build's prologue; RVAs lie in `.data`.
        unsafe {
            if *((base + UI_FRONTEND_ACTIVE) as *const u8) != 0
                || *((base + USER_PAUSE) as *const u8) != 0
                || *((base + MENU_PAUSE) as *const u8) != 0
                || *((base + SYS_PAUSE) as *const u8) != 0
            {
                VehicleSeat::None
            } else {
                let local_player = ((base + LOCAL_PLAYER) as *const u64).read_unaligned();
                if !ptr_ok(local_player) {
                    VehicleSeat::None
                } else {
                    let ped_handle = ((local_player + 0x9c) as *const u32).read_unaligned();
                    match vehicle_ped_is_in(base, local_player, ped_handle) {
                        None => VehicleSeat::None,
                        Some(veh) => {
                            if is_ped_driver_of_vehicle(base, veh, local_player) {
                                if is_aircraft_vehicle(veh) {
                                    VehicleSeat::AircraftPilot
                                } else {
                                    VehicleSeat::Driver
                                }
                            } else {
                                VehicleSeat::Passenger
                            }
                        }
                    }
                }
            }
        }
    };
    let code = match seat {
        VehicleSeat::None => 0,
        VehicleSeat::Driver => 1,
        VehicleSeat::Passenger => 2,
        VehicleSeat::AircraftPilot => 3,
    };
    if LAST_LOGGED_SEAT.swap(code, Ordering::Relaxed) != code {
        tracing::info!(?seat, "vehicle seat state changed");
    }
    seat
}

pub unsafe fn install(base: usize) {
    let found = bytes(base, LOOK_PULL, LOOK_PULL_PROLOGUE.len());
    if found != LOOK_PULL_PROLOGUE {
        if *WANTED {
            tracing::warn!(
                ?found,
                "mouse camera: app look function differs (another build?): the mouse stays on the right stick"
            );
        }
        return;
    }
    BASE.store(base, Ordering::Release);
    if !*WANTED {
        return;
    }
    let stub = match CallHook::after_stub(look_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!(error = %e, "mouse camera: no direct camera (after_stub failed)");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    // SAFETY: the caller's promise; `hook_entry` checks the 8-byte prologue again.
    match unsafe { CallHook::hook_entry(base + LOOK_PULL, &LOOK_PULL_PROLOGUE, look_entered) } {
        Ok(()) => tracing::info!(
            at = format_args!("{:#x}", PREFERRED + LOOK_PULL),
            radians_per_count = *CAMERA_SENS,
            "mouse camera: direct 1:1 camera from raw input"
        ),
        Err(e) => {
            tracing::warn!(error = %e, "mouse camera: hook not placed; the mouse stays on the right stick");
        }
    }
}
