use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{
    AtomicBool, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};

use crate::ShaderIr::Emit::Sites::{
    RTAS_VIEWS, SLOT_RT_COUNTS, SLOT_RTAS, USER_RTAS, USER_RTAS_HEAP, is_rtas_slot,
};
use crate::ShaderIr::Emit::{
    HostShader, ROOT_CBV_SPACE, SAMPLER_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES,
    StaticSampler, USER_DATA_SPACE, USER_GROUP_BASE, UserData,
};
use crate::ShaderIr::{
    Container, DxilProgram, FourCC, HwStage, NativeProgram, ResourceType, RootType, ShaderKind,
};

#[cfg(test)]
mod Tests;

mod ReadBundle;
pub use self::ReadBundle::*;
mod ReadOps;
use self::ReadOps::*;
mod WithoutTranslation;
pub use self::WithoutTranslation::*;
