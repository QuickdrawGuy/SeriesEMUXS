mod After;
pub mod CallHook;
mod ConsoleInsn;
mod Crash;
mod Detour;
mod Hooks;
pub mod Prepare;
mod Relocate;
mod Replay;
pub mod Resolve;
mod Stacks;
mod Threads;
mod Thunks;
mod Tls;
mod Windows;

pub use After::call_after;
pub use Crash::{
    locate, log_crash, log_crashes_to, note_title_output, report_crashes, report_unhandled,
};
pub use Detour::{DetourError, call_site, call_stub, detour, near_data, patch, replace};
pub use Hooks::watchdog_heartbeat;
pub use Prepare::{PrepareError, PreparedImage, prepare};
pub use Relocate::{MoveError, Moved, function_ends, move_data};
pub use Replay::{
    MAX_ADDED, detour_found, replay_bytes, replay_dirty, replay_for, replay_install, replayed,
};
pub use Resolve::{ImportResolver, Provenance, Resolution};
pub use Stacks::{dump_stacks, dump_stacks_on_schedule};
pub use Threads::disable_thread_calls;
pub use Thunks::UnimplementedPolicy;
pub use Tls::title_tls_index;
pub use Windows::{
    BindReport, LoadedImage, MissingImport, SlotError, WithTitleDlls, load, load_title_dll,
    load_title_dlls,
};

pub const DLL_PROCESS_ATTACH: u32 = 1;

pub const DLL_PROCESS_DETACH: u32 = 0;
