use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::Interface;

use crate::Graphics::Ffx::{self, Header};
use crate::Graphics::ComObjects::This;

#[repr(C)]
#[derive(Clone, Copy)]
struct CreateUpscale {
    header: Header,
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    message: Option<Message>,
}

#[repr(C)]
struct UpscaleVersion {
    header: Header,
    version: u32,
}

type Message = unsafe extern "C" fn(kind: u32, text: *const u16);

#[repr(C)]
#[derive(Clone, Copy)]
struct DispatchUpscale {
    header: Header,
    command_list: *mut c_void,

    resources: [Ffx::Resource; 7],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    render: [u32; 2],
    upscale: [u32; 2],
    sharpen: u8,
    sharpness: f32,
    frame_ms: f32,
    pre_exposure: f32,
    reset: u8,
    planes: [f32; 2],
    fov: f32,
    meters: f32,
    flags: u32,
}

const _: () = {
    assert!(std::mem::size_of::<Ffx::Resource>() == 0x30);
    assert!(std::mem::size_of::<CreateUpscale>() == 0x30);
    assert!(std::mem::offset_of!(DispatchUpscale, jitter) == 0x168);
    assert!(std::mem::offset_of!(DispatchUpscale, sharpness) == 0x18C);
    assert!(std::mem::offset_of!(DispatchUpscale, reset) == 0x198);
    assert!(std::mem::size_of::<DispatchUpscale>() == 0x1B0);
};

const OUTPUT: usize = 6;

const REQUIRED: [usize; 3] = [0, 1, 2];

const DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const MV_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;

static PREPARED: OnceLock<Result<String, String>> = OnceLock::new();

pub fn prepare() -> Result<String, String> {
    PREPARED
        .get_or_init(|| {
            let line = Ffx::prepare()?;
            if Ffx::versions(Ffx::CREATE_UPSCALE).is_empty() {
                return Err(format!(
                    "the FidelityFX runtime offers no upscaler on this device ({line})"
                ));
            }
            Ok(line)
        })
        .clone()
}

pub fn ready() -> bool {
    PREPARED.get().is_some_and(Result::is_ok)
}

static RUNNING: Mutex<Option<String>> = Mutex::new(None);

pub fn version() -> Option<String> {
    let running = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).clone();
    running.or_else(|| {
        if ready() {
            let offered = Ffx::versions(Ffx::CREATE_UPSCALE);
            Ffx::pick_provider(&offered, None).map(|(_, name)| name.to_owned())
        } else {
            None
        }
    })
}

struct Runtime {
    context: Mutex<Ffx::Context>,
}

// SAFETY: the runtime's handle, used under its lock.
unsafe impl Send for Runtime {}
// SAFETY: as above.
unsafe impl Sync for Runtime {}

impl Drop for Runtime {
    fn drop(&mut self) {
        let Some(api) = Ffx::api() else { return };
        let context = self.context.get_mut().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a context the runtime made, used by nothing still to run.
        let result = unsafe { (api.destroy)(context, std::ptr::null()) };
        if result != Ffx::OK {
            tracing::warn!(result, "FSR: a context could not be destroyed");
        }
        DESTROYED.fetch_add(1, Relaxed);
    }
}

pub(crate) struct Context {
    runtime: Option<Arc<Runtime>>,
    /// The largest render and output sizes the FSR context was made for.
    limits: [[u32; 2]; 2],
}

static CREATED: AtomicU64 = AtomicU64::new(0);
static DESTROYED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn message(kind: u32, text: *const u16) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if text.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    let mut len = 0;
    // SAFETY: the runtime passes a terminated string, valid for the call.
    while unsafe { text.add(len).read() } != 0 {
        len += 1;
    }
    // SAFETY: `len` characters, read above.
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    let kind = if kind == 0 { "error" } else { "warning" };
    tracing::warn!(kind, "FSR: the runtime says: {}", text.trim_end());
}

fn title_version(desc: *const u8) -> Option<u32> {
    // SAFETY: app description, its header first.
    let mut next = unsafe { desc.cast::<Header>().read_unaligned() }.next;

    for _ in 0..8 {
        if next.is_null() {
            return None;
        }
        // SAFETY: a description of app chain.
        let header = unsafe { next.read_unaligned() };
        if header.kind == Ffx::CREATE_UPSCALE_VERSION {
            // SAFETY: `ffxCreateContextDescUpscaleVersion`.
            return Some(unsafe { next.cast::<UpscaleVersion>().read_unaligned() }.version);
        }
        next = header.next;
    }
    None
}

pub(crate) fn create(desc: *const u8) -> (Context, u32) {
    let _zone = crate::Profiling::zone!("upscaler: FSR context");
    // SAFETY: app description of this type.
    let title = unsafe { desc.cast::<CreateUpscale>().read_unaligned() };
    let refused = |why: &str, result: u32| {
        REFUSED.fetch_add(1, Relaxed);
        tracing::error!(
            result,
            "FSR: app upscaler context was not made: {why}; its dispatches record nothing and the output keeps \
             what it had"
        );
        (
            Context { runtime: None, limits: [[0; 2]; 2] },
            if result == Ffx::OK {
                Ffx::ERROR
            } else {
                result
            },
        )
    };
    let Some(api) = Ffx::api() else {
        return refused("no FidelityFX runtime", Ffx::ERROR);
    };
    if Ffx::backend().is_none() {
        return refused("no host device", Ffx::ERROR);
    }
    let version = title_version(desc);
    let offered = Ffx::versions(Ffx::CREATE_UPSCALE);
    let picked = Ffx::pick_provider(&offered, None);
    // Room for any render size up to the output (see `dispatch`).
    let limits = [
        [
            title.max_render[0].max(title.max_upscale[0]),
            title.max_render[1].max(title.max_upscale[1]),
        ],
        title.max_upscale,
    ];
    let try_create = |override_id: Option<u64>| -> (Ffx::Context, u32) {
        let Some(mut backend) = Ffx::backend() else {
            return (std::ptr::null_mut(), Ffx::ERROR);
        };
        let mut version_desc = UpscaleVersion {
            header: Header::new(Ffx::CREATE_UPSCALE_VERSION),
            version: version.unwrap_or(0),
        };
        if version.is_some() {
            backend.header.next = &mut version_desc.header;
        }
        let mut override_desc = Ffx::OverrideVersion {
            header: Header {
                kind: Ffx::OVERRIDE_VERSION,
                next: &mut backend.header,
            },
            version_id: override_id.unwrap_or(0),
        };
        let next = if override_id.is_some() {
            &mut override_desc.header
        } else {
            &mut backend.header
        };
        let mut create = CreateUpscale {
            header: Header {
                kind: Ffx::CREATE_UPSCALE,
                next,
            },
            flags: title.flags,
            // Room for any render size up to the output: the sizes the emulator answers
            // (the output's shape, or the full output with the upscaler off) can be larger
            // than the title's own maximum, and FSR read past its buffers there (a crash in
            // the driver and the device removed right after the loading screen).
            max_render: limits[0],
            max_upscale: limits[1],
            message: Some(message as Message),
        };
        let mut context: Ffx::Context = std::ptr::null_mut();
        // SAFETY: the runtime's call with a chain of our descriptions, alive

        let result = unsafe { (api.create)(&mut context, &mut create.header, std::ptr::null()) };
        (context, result)
    };

    let memory = |when| {
        if let Some(host) = crate::Graphics::Host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the FSR context is made");
    let (mut context, result) = match picked.map(|(id, _)| id) {
        Some(id) => {
            let (ctx, res) = try_create(Some(id));
            if res == Ffx::OK && !ctx.is_null() {
                (ctx, res)
            } else {
                tracing::warn!(
                    result = res,
                    provider = picked.map(|(_, name)| name).unwrap_or("?"),
                    "SeriesEmu FSR: provider override failed; retrying with FidelityFX loader default"
                );
                try_create(None)
            }
        }
        None => try_create(None),
    };
    memory("right after the FSR context is made");
    if result != Ffx::OK || context.is_null() {
        return refused("the runtime refused it", result);
    }
    CREATED.fetch_add(1, Relaxed);
    let running = Ffx::provider(&mut context);
    tracing::info!(
        flags = format_args!("{:#x}", title.flags),
        max_render = format_args!("{}x{}", title.max_render[0], title.max_render[1]),
        max_upscale = format_args!("{}x{}", title.max_upscale[0], title.max_upscale[1]),
        headers = version.map_or("none".to_owned(), |v| format!(
            "{}.{}.{}",
            v >> 22,
            (v >> 12) & 0x3FF,
            v & 0xFFF
        )),
        selected = picked.map(|(_, name)| name).unwrap_or("default"),
        runs = running.as_deref().unwrap_or("?"),
        "SeriesEmu FSR: app upscaler context made"
    );
    *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = running;
    (
        Context {
            runtime: Some(Arc::new(Runtime {
                context: Mutex::new(context),
            })),
            limits,
        },
        Ffx::OK,
    )
}

pub(crate) fn query(ctx: &Context, desc: *mut u8) -> Option<u32> {
    let runtime = ctx.runtime.as_ref()?;
    let api = Ffx::api()?;
    // SAFETY: app description, its header first.
    let kind = unsafe { desc.cast::<Header>().read_unaligned() }.kind;
    let size = match kind {
        Ffx::QUERY_UPSCALE_JITTER_PHASE_COUNT => 0x20,
        Ffx::QUERY_UPSCALE_JITTER_OFFSET => 0x28,
        Ffx::QUERY_UPSCALE_GPU_MEMORY => 0x18,
        _ => return None,
    };
    let mut copy = [0u64; 5];
    // SAFETY: app description of `size` bytes, into ours of 40.
    unsafe {
        std::ptr::copy_nonoverlapping(desc.cast_const(), copy.as_mut_ptr().cast::<u8>(), size)
    };
    copy[1] = 0;
    let mut context = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: the runtime's context and a description of the type it names.
    Some(unsafe { (api.query)(&mut *context, copy.as_mut_ptr().cast()) })
}

fn legacy_state(state: u32) -> u32 {
    const MAP: [(u32, u32); 9] = [
        (Ffx::STATE_UNORDERED_ACCESS, 0x8),
        (Ffx::STATE_COMPUTE_READ, 0x40),
        (1 << 3, 0x80),
        (1 << 4, 0x800),
        (1 << 5, 0x400),
        (1 << 6, 0x200),
        (1 << 8, 0x4),
        (1 << 9, 0x10),
        (1 << 0, 0),
    ];
    MAP.iter()
        .filter(|(bit, _)| state & bit != 0)
        .fold(0, |s, (_, legacy)| s | legacy)
}

fn once_failed(what: &str, result: u32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result,
            "FSR: a call failed; app upscaled picture is not written (said once; counted)"
        );
    }
}

pub(crate) fn dispatch(ctx: &Context, ctx_flags: u32, desc: *const u8, title_list: This) -> u32 {
    let _zone = crate::Profiling::zone!("upscaler: FSR dispatch");
    // SAFETY: app description of this type.
    let title = unsafe { desc.cast::<DispatchUpscale>().read_unaligned() };
    let Some(api) = Ffx::api() else {
        return Ffx::ERROR;
    };
    let Some(runtime) = ctx.runtime.clone() else {
        SKIPPED.fetch_add(1, Relaxed);
        return Ffx::ERROR;
    };
    // A dispatch larger than the context was made for reads past FSR's own buffers, which
    // takes the driver down: it is skipped, and the output keeps what it had.
    let [max_render, max_upscale] = ctx.limits;
    if title.render[0] > max_render[0]
        || title.render[1] > max_render[1]
        || title.upscale[0] > max_upscale[0]
        || title.upscale[1] > max_upscale[1]
    {
        SKIPPED.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                render = format_args!("{}x{}", title.render[0], title.render[1]),
                upscale = format_args!("{}x{}", title.upscale[0], title.upscale[1]),
                max_render = format_args!("{}x{}", max_render[0], max_render[1]),
                max_upscale = format_args!("{}x{}", max_upscale[0], max_upscale[1]),
                "FSR: a dispatch larger than its context was skipped (said once; counted)"
            );
        }
        return Ffx::ERROR;
    }
    let mut code = Ffx::ERROR;
    let mut ran = false;
    crate::Graphics::List::with_state(title_list, |list, state| {
        ran = true;
        let named = title.resources.map(|r| r.resource as This);

        let needs = |i: usize| {
            if i == OUTPUT {
                Ffx::STATE_UNORDERED_ACCESS
            } else {
                Ffx::STATE_COMPUTE_READ
            }
        };
        let moved: Vec<(usize, u32, u32)> = (0..7)
            .filter(|&i| !named[i].is_null() && crate::Graphics::Resource::host_side(named[i]).is_some())
            .filter(|&i| title.resources[i].state & needs(i) == 0)
            .map(|i| {
                (
                    i,
                    legacy_state(title.resources[i].state),
                    legacy_state(needs(i)),
                )
            })
            .filter(|&(_, from, to)| from != to)
            .collect();
        for &(i, from, to) in &moved {
            crate::Graphics::Barriers::title_transition(list, named[i] as usize, u32::MAX, from, to);
        }
        let host: Vec<_> = (0..7)
            .map(|i| match i {
                OUTPUT => crate::Graphics::Dlss::output_resource(list, named[i]),
                _ => crate::Graphics::Dlss::input_resource(list, named[i]),
            })
            .collect();
        let missing: Vec<usize> = REQUIRED
            .into_iter()
            .chain([OUTPUT])
            .filter(|&i| host[i].is_none())
            .collect();
        let mut result = None;
        if missing.is_empty() {
            let mut d = title;
            d.header.next = std::ptr::null_mut();
            d.command_list = list.list.as_raw();
            for (i, resource) in d.resources.iter_mut().enumerate() {
                let stated = if moved.iter().any(|m| m.0 == i) {
                    needs(i)
                } else {
                    title.resources[i].state
                };
                *resource = match host[i] {
                    Some(h) => Ffx::resource(h, stated),
                    None => Ffx::Resource::NONE,
                };
            }
            d.vectors_scale = d
                .vectors_scale
                .map(|v| if v.is_finite() && v != 0.0 { v } else { 1.0 });
            if !d.frame_ms.is_finite() || d.frame_ms <= 0.0 {
                d.frame_ms = 16.667;
            }
            if !d.pre_exposure.is_finite() || d.pre_exposure <= 0.0 {
                d.pre_exposure = 1.0;
            }
            let sharpness = crate::Graphics::Sharpen::strength();
            d.sharpen = u8::from(sharpness > 0.0);
            d.sharpness = sharpness;
            let mut context = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: the runtime's context, an open host list and live

            result = Some(unsafe { (api.dispatch)(&mut *context, &d.header) });
        } else {
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    missing = ?missing,
                    "FSR: a dispatch recorded nothing; a resource the title named (by its place: colour 0, depth 1, \
                     motion vectors 2, output 6) has no host copy, and the output keeps what it had (said once; counted)"
                );
            }
        }
        for &(i, from, to) in &moved {
            crate::Graphics::Barriers::title_transition(list, named[i] as usize, u32::MAX, to, from);
        }
        let Some(result) = result else { return };

        state.after_foreign(list);

        list.hold(Box::new(runtime.clone()));
        if result != Ffx::OK {
            once_failed("dispatching", result);
            return;
        }
        EVALUATED.fetch_add(1, Relaxed);
        code = Ffx::OK;

        crate::Graphics::DlssFrameGen::dispatched(
            list,
            title_list,
            &crate::Graphics::DlssFrameGen::Dispatched {
                depth: named[1],
                vectors: named[2],
                render: title.render,
                upscale: title.upscale,
                vectors_scale: title.vectors_scale,
                jitter: title.jitter,
                reset: title.reset != 0,
                planes: title.planes,
                fov: title.fov,
                depth_inverted: ctx_flags & DEPTH_INVERTED != 0,
                vectors_jittered: ctx_flags & MV_JITTERED != 0,
                vectors_at_output: ctx_flags & DISPLAY_RESOLUTION_MV != 0,
            },
        );
    });
    if !ran {
        SKIPPED.fetch_add(1, Relaxed);
    }
    code
}


