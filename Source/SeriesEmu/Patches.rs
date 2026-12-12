use std::sync::atomic::{AtomicUsize, Ordering};

thread_local! {

    static GLOBAL_TABLE_INSIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

mod CapacitiesOps;
pub use self::CapacitiesOps::*;
mod ReadbackDest;
pub use self::ReadbackDest::*;
mod WcheapFinal;
pub use self::WcheapFinal::*;
mod RainHeightRangeOps;
pub use self::RainHeightRangeOps::*;
