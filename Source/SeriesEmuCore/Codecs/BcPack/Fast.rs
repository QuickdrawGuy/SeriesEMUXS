use std::fmt;

mod Bc2Tables;

#[cfg(target_arch = "x86_64")]
mod Avx2;

#[cfg(all(test, target_arch = "x86_64"))]
thread_local! {

    static AVX2_OVERRIDE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

thread_local! {

    static BC7_HISTORY: std::cell::RefCell<Box<[(Bc7Ep, Bc7Ix); HISTORY]>> =
        std::cell::RefCell::new(alloc_boxed_array());
}

thread_local! {

    static BC6_HISTORY: std::cell::RefCell<Box<[(Bc6Ep, Bc6Ix); HISTORY]>> =
        std::cell::RefCell::new(alloc_boxed_array());
}

mod TablesMethods;
pub use self::TablesMethods::*;
mod LanesStrip;
pub use self::LanesStrip::*;
mod ReconstructBc7Strip;
use self::ReconstructBc7Strip::*;
mod ReconstructBc6Strip;
use self::ReconstructBc6Strip::*;
mod RunStripPipeline;
use self::RunStripPipeline::*;
