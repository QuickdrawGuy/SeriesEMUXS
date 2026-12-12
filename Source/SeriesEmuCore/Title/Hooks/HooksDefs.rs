use super::*;

#[derive(Debug, Clone, Copy)]
pub struct MaterialInstances {
    pub handles_at: usize,
    pub handle: usize,
    pub stamp_at: usize,

    pub block_count_at: usize,
    pub block_sizes_at: usize,
    pub params_at: usize,
    pub param_stride: usize,
    pub param_block_at: usize,

    pub param_kind_at: usize,
    pub param_constant: u8,

    pub table_slots_at: usize,
    pub table_slot: usize,

    pub view_index_base: usize,

    pub bind_root_at: usize,
    pub bind_view_at: usize,
    pub bind_textures_at: usize,
    pub no_root_constant: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct RecordPool {
    pub rebuild_at: usize,

    pub index_mask: u64,

    pub pool: usize,
    pub records_at: usize,
    pub stride_at: usize,
    pub record: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Speech {
    pub line_play: Function,

    pub prepare_sound: Function,
    pub prepare_with_dsp: Function,
}

#[derive(Debug, Clone, Copy)]
pub struct Hooks {
    pub blake3: &'static str,
    pub pieces: Option<Pieces>,
    pub streamed: Option<StreamedChunks>,
    pub stream_pager: Option<StreamPager>,
    pub render_phases: Option<RenderPhases>,

    pub render_phases_create: Option<Function>,

    pub ingame_tick: Option<Function>,

    pub post_frame_token: Option<Function>,
    pub global_tables: Option<GlobalTables>,
    pub descriptor_tables: Option<DescriptorTables>,
    pub wcheap: Option<WcHeapWrites>,
    pub upscaler_mode: Option<UpscalerMode>,
    pub capacities: Option<Capacities>,

    pub subrender: Option<&'static crate::Title::SubRender::Subrender>,
    pub viewports: Option<Viewports>,

    pub bvh_alloc: Option<Function>,

    pub bvh_free: Option<Function>,

    pub bvh_arena: Option<usize>,

    pub bvh_alloc_fail: Option<usize>,

    pub view_pool_free: Option<Function>,

    pub stream_band: Option<Function>,
    pub settings: Option<SettingsManager>,
    pub copy_back: Option<CopyBack>,
    pub mip_counts: Option<MipCounts>,
    pub video_planes: Option<VideoPlanes>,
    pub heap_events: Option<HeapEvents>,
    pub rain_height_range: Option<RainHeightRange>,
    pub speech: Option<Speech>,
    pub first_person: Option<FirstPerson>,
    pub audio_lock_fix: Option<AudioLockFix>,

    pub constant_alignments: &'static [usize],
}
