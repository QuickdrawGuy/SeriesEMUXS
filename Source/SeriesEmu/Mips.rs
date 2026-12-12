use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};

use SeriesEmuCore::Title::Hooks::Function;
use SeriesEmuCore::Runtime::Mips::{self as layer, Kind, Range};

mod AtMethods;
use self::AtMethods::*;
mod ResidencyUpdate;
use self::ResidencyUpdate::*;
mod WriteView;
use self::WriteView::*;
mod ReadbackOnce;
pub use self::ReadbackOnce::*;
mod RowsFromMemory;
pub use self::RowsFromMemory::*;
mod Install;
pub use self::Install::*;
