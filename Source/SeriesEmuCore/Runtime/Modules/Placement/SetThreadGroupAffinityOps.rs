use super::*;

pub extern "system" fn SetThreadAffinityMask(thread: *mut c_void, mask: usize) -> usize {
    static SAID: Once = Once::new();
    let set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
    if mode() == Mode::Hybrid {
        let topo = topology();
        if topo.is_hybrid {
            match title_affinity_mode() {
                TitleAffinityMode::Keep => return set(thread, mask),
                TitleAffinityMode::Free => {
                    return process_affinity_mask().unwrap_or(mask);
                }
                TitleAffinityMode::Remap => {
                    let m = if mask != 0 && (mask as u64) >> CONSOLE_PROCESSORS == 0 {
                        clamp_to_process(remap_title_affinity_mask_for(topo, mask))
                    } else {
                        mask
                    };
                    return set(thread, m);
                }
            }
        }
    }
    match bound_to() {
        Some(bound) => {
            SAID.call_once(|| {
                tracing::debug!(
                    asked = listed(mask as u64),
                    "thread placement: a title image places a thread with SetThreadAffinityMask; not passed on"
                )
            });
            bound
        }
        None => set(thread, mask),
    }
}

pub(in crate::Runtime::Modules::Placement) fn select_physical_cores(found: &[(u8, u64)]) -> Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    let fastest = found
        .iter()
        .map(|core| core.0)
        .max()
        .ok_or(NoCores::NotTold)?;
    let mut masks: Vec<u64> = found
        .iter()
        .filter(|core| core.0 == fastest && core.1 != 0)
        .map(|core| core.1)
        .collect();
    masks.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if masks.len() < CONSOLE_PROCESSORS {
        return Err(NoCores::Few(masks.len()));
    }
    Ok(std::array::from_fn(|k| masks[k]))
}

pub(in crate::Runtime::Modules::Placement) fn host_cores() -> Result<[u64; CONSOLE_PROCESSORS], NoCores> {
    let found = classed_cores()?;
    select_physical_cores(&found)
}

pub(in crate::Runtime::Modules::Placement) fn listed(mask: u64) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut n = 0;
    while n < 64 {
        if mask >> n & 1 == 0 {
            n += 1;
            continue;
        }
        let first = n;
        while n < 64 && mask >> n & 1 == 1 {
            n += 1;
        }
        out.push(if n - 1 == first {
            format!("{first}")
        } else {
            format!("{first}-{}", n - 1)
        });
    }
    out.join(", ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::Runtime::Modules::Placement) enum Placed {
    Host(u64),

    Dropped,

    AsItIs,
}

pub(in crate::Runtime::Modules::Placement) fn unpack_console_mask(cores: &Result<[u64; CONSOLE_PROCESSORS], NoCores>, mask: u64) -> Placed {
    if mask == 0 || mask >> CONSOLE_PROCESSORS != 0 {
        return Placed::AsItIs;
    }
    match cores {
        Ok(cores) => Placed::Host(
            (0..CONSOLE_PROCESSORS)
                .filter(|k| mask >> k & 1 == 1)
                .fold(0, |host, k| host | cores[k]),
        ),
        Err(_) => Placed::Dropped,
    }
}

pub(in crate::Runtime::Modules::Placement) fn placed(mask: u64) -> Placed {
    unpack_console_mask(cores(), mask)
}

pub(in crate::Runtime::Modules::Placement) fn said(mask: u64, host: Option<u64>, done: bool) {
    static SAID: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&mask) {
        return;
    }
    said.push(mask);
    match host {
        Some(host) => tracing::debug!(
            console = listed(mask),
            host = listed(host),
            accepted = done,
            "thread placement: the title places a thread on console processors; it runs on the host's"
        ),
        None => tracing::debug!(
            console = listed(mask),
            "thread placement: the title places a thread on console processors; not passed on"
        ),
    }
}

pub extern "system" fn SetThreadGroupAffinity(
    thread: *mut c_void,
    affinity: *const GroupAffinity,
    previous: *mut GroupAffinity,
) -> i32 {
    let set = host!("kernel32.dll", "SetThreadGroupAffinity": extern "system" fn(*mut c_void, *const GroupAffinity, *mut GroupAffinity) -> i32);
    if affinity.is_null() {
        return set(thread, affinity, previous);
    }
    // SAFETY: the title passes a `GROUP_AFFINITY`.
    let mut asked = unsafe { affinity.read_unaligned() };
    if mode() == Mode::Hybrid {
        let topo = topology();
        if topo.is_hybrid {
            return match title_affinity_mode() {
                TitleAffinityMode::Keep => set(thread, affinity, previous),
                TitleAffinityMode::Free => {
                    said(asked.mask as u64, None, true);
                    if previous.is_null() {
                        return 1;
                    }
                    let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
                    get(thread, previous)
                }
                TitleAffinityMode::Remap => {
                    if asked.group == 0 {
                        let raw = asked.mask;
                        let mapped = clamp_to_process(remap_title_affinity_mask_for(topo, raw));
                        if mapped != 0 && mapped != raw {
                            asked.mask = mapped;
                        }
                        let done = set(thread, &asked, previous);
                        said(raw as u64, Some(asked.mask as u64), done != 0);
                        done
                    } else {
                        set(thread, affinity, previous)
                    }
                }
            };
        }
    }
    let placed = if mode() == Mode::Title {
        placed(asked.mask as u64)
    } else {
        Placed::Dropped
    };
    match placed {
        Placed::AsItIs => set(thread, affinity, previous),
        Placed::Host(mask) => {
            let host = GroupAffinity {
                mask: mask as usize,
                ..asked
            };
            let done = set(thread, &host, previous);
            said(asked.mask as u64, Some(mask), done != 0);
            done
        }
        Placed::Dropped => {
            said(asked.mask as u64, None, true);
            if previous.is_null() {
                return 1;
            }

            let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
            get(thread, previous)
        }
    }
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "placement",
        dlls: &[
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-processtopology-*",
            "api-ms-win-core-processthreads-*",
        ],
        exports: vec![
            hle_export!(SetThreadGroupAffinity),
            hle_export!(SetThreadAffinityMask),
            hle_export!(CreateThread),
        ],
    }
}
