use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;

use crate::Graphics::Descriptor::View;
use crate::Graphics::TextureEvents::{Hosted, Maker, Shape};

thread_local! {

    static NOTES: std::cell::RefCell<Vec<(u64, usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {

    static ARENA_NOTES: std::cell::RefCell<VecDeque<(u64, bool, [u32; 14])>> =
        const { std::cell::RefCell::new(VecDeque::new()) };
}

mod ReadInto;
pub use self::ReadInto::*;
mod Landed;
pub use self::Landed::*;
mod StoreMethods;
pub use self::StoreMethods::*;
mod HandOutLoaded;
pub use self::HandOutLoaded::*;
mod LevelImage;
pub use self::LevelImage::*;
