use super::*;

#[derive(Debug, Clone, Copy)]
pub struct Function {
    pub rva: usize,

    pub entry: &'static [u8],

    pub rip_relative: &'static [usize],
}

#[derive(Debug, Clone, Copy)]
pub struct Pieces {
    pub create: Function,

    pub lock: Function,

    pub graphics_root_view: Function,
    pub compute_root_view: Function,

    pub bvh_geometry: Function,

    pub uav_alias: Function,

    pub loads: &'static [Load],
    pub calls: PiecesCalls,
    pub globals: PiecesGlobals,

    pub graphics_address_at: usize,
    pub graphics_size_at: usize,
    pub graphics_dirty_at: usize,
    pub graphics_page_at: usize,
    pub compute_address_at: usize,
    pub compute_size_at: usize,
    pub compute_dirty_at: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Load {
    pub rva: usize,
    pub old: &'static [u8],
    pub new: &'static [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct PiecesCalls {
    pub alloc_gpu_memory: usize,

    pub free_gpu_memory: usize,

    pub wants_d3d_resource: usize,

    pub check_hresult: usize,

    pub view_pool_alloc: usize,

    pub transient_page_release: usize,

    pub plane_layout: usize,

    pub bits_per_element: usize,

    pub new_rw: usize,

    pub alias_make_views: usize,
    pub alias_views_release: usize,
    pub buffer_release: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct PiecesGlobals {
    pub device: usize,
    pub device_main: usize,

    pub resource_iid: usize,
    pub buffer_desc: usize,

    pub window_a: usize,
    pub window_size: usize,
    pub window_b: usize,

    pub placed_vtable: usize,
    pub vertex_vtable: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct StreamedChunks {
    pub place: Function,

    pub release: Function,

    pub release_map: Function,

    pub window_a: usize,
    pub window_size: usize,
    pub window_b: usize,

    pub vertex_copy_fills: [Function; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct WcHeapWrites {
    pub ring_lock: Function,

    pub unlock: Function,

    pub release: Function,

    pub ring_fill: Function,

    pub taken_rings: [Function; 4],

    pub object_rings: [Function; 1],

    pub buffer_release: Function,

    pub watched_rings: WatchedRings,
}

#[derive(Debug, Clone, Copy)]
pub struct WatchedRings {
    pub rings: &'static [usize],

    pub thread_flags: usize,
    pub thread_mask: u8,

    pub live_counter: usize,
    pub snapshot_counter: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Viewports {
    pub table: usize,
    pub record: usize,

    pub index: [usize; 2],

    pub thread_flags: usize,
    pub thread_mask: u32,

    pub camera: usize,
    pub perspective: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Capacities {
    pub wc_heap: [(usize, u64); 2],

    pub wc_heap_allocator: usize,

    pub wc_heap_alloc: Function,
    pub wc_heap_free: Function,

    pub alias_pages: [(usize, u8, u32); 2],

    pub alias_page_table: usize,

    pub alias_page_table_uses: [(usize, [u8; 3]); 4],
}

#[derive(Debug, Clone, Copy)]
pub struct UpscalerMode {
    pub pick: Function,

    pub caps: usize,

    pub render_size: Function,

    pub reset_sizes: Function,

    pub reset_request: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct CopyBack {
    pub view_init: Function,

    pub views_setup: Function,

    pub target_create: Function,

    pub targets_a_clear: Function,

    pub copy_from_texture: Function,

    pub free_copy_dest: Function,

    pub query_item_create: Function,

    pub query_read: CallSite,
    pub calls: CopyBackCalls,
    pub globals: CopyBackGlobals,

    pub region_sample: Function,

    pub set_b_sample: Function,
    pub set_b: WaterSetB,
    pub set_a_sample: Function,
    pub set_a_pointers: &'static [usize],
}

#[derive(Debug, Clone, Copy)]
pub struct RainHeightRange {
    pub prepare: Function,

    pub reads: [CallSite; 2],

    pub range_at: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct CopyBackCalls {
    pub bits_per_element: usize,

    pub thread_id: usize,

    pub uav_target_create: usize,

    pub uav_target_create_square: usize,

    pub query_item_buffer: usize,

    pub fill_watersystemheightmap: usize,
    pub fill_heightmap_bc7: usize,
    pub fill_rgba8_256x128: usize,

    pub gpu_address: usize,

    pub cmdlist_begin: usize,

    pub free: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct CopyBackGlobals {
    pub region_map_layout: usize,

    pub views: [usize; 3],

    pub query_sampler: usize,
    pub query_scale: usize,

    pub context_list: usize,
    pub context_begin: usize,

    pub tls_thread_id: usize,
    pub tls_thread_id_set: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct WaterSetB {
    pub slot: usize,

    pub kinds: [(usize, usize, usize); 3],
    pub record: usize,

    pub pointers: [usize; 2],
    pub written: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct VideoPlanes {
    pub writeback: Function,

    pub no_textures_at: usize,
    pub state_at: usize,
    pub playing: u8,
    pub set_at: usize,
    pub sets_at: usize,
    pub set_stride: usize,
    pub plane_stride: usize,

    pub sets: u32,
    pub planes: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct MipCounts {
    pub add_entry: Function,

    pub eligible: Function,

    pub lower_caps: Function,

    pub expire: Function,

    pub release: Function,

    pub record_init: Function,

    pub set_band: Function,

    pub slots: usize,
    pub classes: usize,
    pub limits: usize,
    pub starved: usize,
    pub pressure: usize,
    pub reserve: usize,
    pub used: usize,
    pub budget: usize,
    pub step: usize,
    pub view: usize,
    pub scales: usize,
    pub mip_bias: usize,
    pub motion: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct SettingsManager {
    pub apply: Function,

    pub update: Function,

    pub needs_update: Function,

    pub current_at: usize,
    pub pending_flag_at: usize,
    pub restart_flag_at: usize,

    pub set_slot: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct StreamPager {
    pub init: Function,

    pub alloc_map: Function,
    pub free_map: Function,

    pub span_encode: Function,

    pub readback_dest: Function,
    pub readback_calls: ReadbackCalls,

    pub lock: usize,
    pub lock_fn: usize,
    pub unlock_fn: usize,

    pub used: usize,
    pub budget: usize,
    pub starved: usize,
    pub peak: usize,

    pub categories: usize,

    pub prereserved: usize,
    pub prereserved_size: usize,

    pub window_a: usize,
    pub window_size: usize,
    pub window_b: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct ReadbackCalls {
    pub substitute: usize,

    pub blocks: usize,

    pub bits: usize,

    pub getter: usize,
    pub set_getter: usize,

    pub copy_wanted: usize,

    pub new16: usize,

    pub plain_size: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct GlobalTables {
    pub binds: [Function; 2],

    pub written: usize,
    pub blocks: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct DescriptorTables {
    pub fills: [Function; 2],

    pub objects: usize,
    pub count: usize,
    pub made: usize,
    pub layout_at: usize,
    pub table_at: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct RenderPhases {
    pub invoke: Function,

    pub id: usize,

    pub names: &'static [(u32, &'static str)],
}

#[derive(Debug, Clone, Copy)]
pub struct HeapEvents {
    pub writeback: Function,

    pub flip: Function,

    pub enqueue_lists: Function,

    pub enqueue_batch: Function,

    pub discard_batch: Function,

    pub kick: Function,

    pub kick_async: Function,

    pub end_phase_submit: Function,

    pub material_create: Function,
    pub material_set_param: Function,

    pub material_copy_param: Function,
    pub material_set_texture: Function,
    pub material_rebuild_textures: Function,

    pub material_bind: Function,

    pub hit_record: Function,
    pub hit_table_at: usize,

    pub record_rebuild: Function,

    pub drawpacket_build: Function,

    pub view_finish: Function,
    pub view_items: ViewItems,
    pub frame_heaps: FrameHeapGlobals,
    pub transient: TransientPages,
    pub materials: MaterialInstances,
    pub record_pool: RecordPool,

    pub draw_record_at: usize,
    pub draw_record: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct ViewItems {
    pub view_at: usize,

    pub lists: usize,
    pub list_stride: usize,
    pub count_at: usize,
    pub entries_at: usize,

    pub entry: usize,
    pub entry_entity_at: usize,

    pub skip_at: usize,
    pub skip_bit: u8,

    pub item_count_at: usize,
    pub items_at: usize,
    pub items_most: usize,

    pub item_key_at: usize,
    pub view_shift: u32,
    pub sub_shift: u32,
    pub sub_mask: u32,

    pub lod_lists_at: usize,
    pub lods: usize,
    pub list_entry: usize,
    pub record_count_at: usize,

    pub map: usize,
    pub map_group: usize,

    pub entry_object_at: usize,

    pub pool_at: usize,
    pub pools: usize,
    pub pool_stride_at: usize,
    pub pool_generations_at: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct FrameHeapGlobals {
    pub base: usize,

    pub state: usize,

    pub buffers: usize,
    pub buffer_stride: usize,
    pub buffer_slots: usize,

    pub sizes: usize,
    pub counts: usize,

    pub written_back: [usize; 3],
    pub cards: [usize; 1],

    pub gpupool: usize,
    pub gpupool_size: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct TransientPages {
    pub pool_base: usize,
    pub pool_size: usize,
    pub page_count: usize,
    pub page_size: usize,

    pub batch_entries_at: usize,
    pub entry_next_at: usize,
    pub entry_freed_at: usize,
    pub page_next_at: usize,
    pub page_memory_at: usize,

    pub entry_taken_at: usize,
    pub page_next_taken_at: usize,

    pub page_at: usize,
    pub cursor_at: usize,
    pub left_at: usize,

    pub trim: usize,

    pub context_cmdbuf_at: usize,
    pub submit_flag_at: usize,
    pub submit_flag: u8,
}
