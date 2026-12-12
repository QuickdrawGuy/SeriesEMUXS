pub mod Apu;
pub mod Audio;
pub mod D3D12x;
pub mod Display;
pub mod Dsp;
pub mod DirectStorage;
pub mod Files;
pub mod GameInput;
pub mod Kernel;
pub mod Lifecycle;
pub mod Media;
pub mod Net;
pub mod Placement;
pub mod Speech;
pub mod Storage;
pub mod Theme;
pub mod Waits;
pub mod XAsync;
pub mod Xg;
pub mod XGame;
pub mod XGameRuntime;
pub mod XGameSave;
pub mod XGameUi;
pub mod XMem;
pub mod XNetworking;
pub mod XPackage;
pub mod XStore;
pub mod XSystem;
pub mod XUser;

use crate::Runtime::HleModule;

pub(crate) fn all() -> Vec<HleModule> {
    vec![
        Kernel::module(),
        XGameRuntime::module(),
        GameInput::module(),
        D3D12x::module(),
        Audio::module(),
        Dsp::module(),
        Xg::module(),
        Apu::module(),
        Media::module(),
        DirectStorage::module(),
        Files::module(),
        Lifecycle::module(),
        Net::module(),
        Placement::module(),
        Waits::module(),
        XMem::module(),
        XSystem::module(),
    ]
}

pub(crate) fn trainer() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        None::<std::ffi::OsString>.is_some_and(|v| v == "1")
            || None::<std::ffi::OsString>.is_some_and(|v| v == "1")
    })
}
