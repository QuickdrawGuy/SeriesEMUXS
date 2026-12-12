use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE, D3D12_COMMAND_LIST_TYPE_DIRECT,
};

pub(crate) const GRAPHICS: usize = 0;

pub(crate) const COMPUTE: usize = 1;

pub(crate) const COMPUTE_TYPE: D3D12_COMMAND_LIST_TYPE = D3D12_COMMAND_LIST_TYPE_DIRECT;

pub(crate) fn for_kind(kind: u32) -> usize {
    if kind == 2 && !one() {
        COMPUTE
    } else {
        GRAPHICS
    }
}

fn one() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = None::<std::ffi::OsString>.is_some_and(|v| v == "1");
        if on {
            tracing::info!("host queues: one; app compute queues' submissions run on the graphics host queue");
        }
        on
    })
}

pub(crate) const fn other(queue: usize) -> usize {
    1 - queue
}

pub(crate) fn name(queue: usize) -> &'static str {
    if queue == COMPUTE {
        "compute"
    } else {
        "graphics"
    }
}

pub(crate) const WHY_TITLE: usize = 0;

pub(crate) const WHY_SHARED: usize = 1;

pub(crate) const WHY_SEND: usize = 2;

pub(crate) const WHY_UNTOLD: usize = 3;

pub(crate) const WHY_SETUP: usize = 4;

pub(crate) const WHY_FETCH: usize = 5;





pub(crate) const SEND_READBACK: usize = 0;
pub(crate) const SEND_EVENT_TEXTURES: usize = 1;
pub(crate) const SEND_MIP_HANDLES: usize = 2;
pub(crate) const SEND_OBJECT_TEXTURES: usize = 3;
pub(crate) const SEND_COPIES: usize = 4;
pub(crate) const SEND_TILES: usize = 5;




pub(crate) fn repeated(queue: usize, syncs: bool, worked: bool) {
    let _ = (queue, syncs, worked);
}


pub(crate) fn submitted(queue: usize) {
    let _ = queue;
}

pub(crate) fn sent(queue: usize, beside: bool) {
    let _ = (queue, beside);
}

pub(crate) fn waited(queue: usize, why: usize) {
    let _ = (queue, why);
}

pub(crate) fn untold_textures(queue: usize, found: [u32; 2], waited: bool) {
    let _ = (queue, found, waited);
}

pub(crate) fn untold_send(kind: usize) {
    let _ = kind;
}

pub(crate) fn settled() {
}

pub(crate) fn unordered(queue: usize, pairs: [u64; 3]) {
    let _ = (queue, pairs);
}

pub(crate) const WRITE_VALUE32: usize = 0;
pub(crate) const WRITE_VALUE64: usize = 1;
pub(crate) const WRITE_GPU_CLOCK: usize = 2;
pub(crate) const WRITE_SYSTEM_CLOCK: usize = 3;

pub(crate) const WRITE_WAITED: usize = 4;
pub(crate) const WRITE_ENDED: usize = 5;
pub(crate) const WRITE_JOINED: usize = 6;
pub(crate) const WRITE_NO_LIST: usize = 7;


pub(crate) fn write(what: usize) {
    let _ = what;
}

pub(crate) fn marked(queue: usize) {
    let _ = queue;
}

pub(crate) fn met_at(early: bool) {
    let _ = early;
}


