use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR};

use crate::Graphics::AskWhy::{Ask, Who};
use crate::Graphics::HostMemory::Pool;

thread_local! {
    static TARGET_VIEWS: std::cell::OnceCell<TargetViews> = const { std::cell::OnceCell::new() };
}

thread_local! {

    static CARD_COPIES: std::cell::RefCell<Vec<CardCopy>> = const { std::cell::RefCell::new(Vec::new()) };

    static PLANNED: std::cell::RefCell<std::collections::HashMap<usize, Planned>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// send as prepared.
pub(crate) mod SendPrep;

#[cfg(test)]
mod Tests;

mod CopyRuns;
pub(crate) use self::CopyRuns::*;
mod DropGraveMethods;
pub(crate) use self::DropGraveMethods::*;
mod CreateOps;
pub use self::CreateOps::*;
mod RecordTwinCopy;
pub(crate) use self::RecordTwinCopy::*;
mod CompareRingMethods;
pub(crate) use self::CompareRingMethods::*;
mod DeferredMethods;
pub(crate) use self::DeferredMethods::*;
mod TouchMethods;
pub(crate) use self::TouchMethods::*;
mod PlanCardOrder;
use self::PlanCardOrder::*;
mod LateLine;
pub(crate) use self::LateLine::*;
mod MeshShaders;
mod CopySend;
mod CardReady;
mod CardBeforeOps;
mod ReadNow;
mod RelayLandOps;
mod BehindFetch;
mod Submit;
mod RemovalData;
mod CloseOps;
mod CardConstantsAt;
mod HoldCopy;
pub(crate) use self::HoldCopy::*;
mod HostMethods;
pub(crate) use self::HostMethods::*;
mod MeterMethods;
mod HostMethodsOps;
pub(crate) use self::HostMethodsOps::*;
mod HostMethodsSteps;
use self::HostMethodsSteps::*;
mod SwitchBorderless;
pub use self::SwitchBorderless::*;
