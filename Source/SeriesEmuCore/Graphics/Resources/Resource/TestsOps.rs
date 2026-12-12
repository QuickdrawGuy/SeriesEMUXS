use super::*;

pub(in crate::Graphics::Resources::Resource) extern "system" fn map(this: This, _sub: u32, read: *const c_void, out: *mut *mut u8) -> HRESULT {
    if let Backing::Handle(handle) = resource(this).backing {
        crate::Graphics::Mips::object_mapped(handle);
        if !out.is_null() {
            // SAFETY: checked non-null; the title passes room for a pointer.
            unsafe { out.write(handle as *mut u8) };
        }
        return S_OK;
    }
    if !out.is_null() {
        let data = resource(this).data();
        let data = if resource(this).desc.dimension == BUFFER
            && crate::Graphics::Pieces::holds(data as u64, 1)
        {
            crate::Graphics::Pieces::readable(
                data as u64,
                resource(this).desc.width,
                crate::Graphics::Pieces::Reader::Map,
            ) as *mut u8
        } else {
            data
        };
        // SAFETY: checked non-null; the title passes room for a pointer.
        unsafe { out.write(data) };

        if resource(this).desc.dimension != BUFFER {
            crate::Graphics::TextureEvents::object_mapped(this);
        }

        if resource(this).desc.dimension != BUFFER
            && let Some(buffer) = crate::Graphics::CopyBack::mapped(this, read, out)
        {
            // SAFETY: as above.
            unsafe { out.write(buffer) };
        }
    }
    S_OK
}

pub(in crate::Graphics::Resources::Resource) extern "system" fn unmap(this: This, _sub: u32, _written: *const c_void) {
    if resource(this).desc.dimension != BUFFER
        && !matches!(resource(this).backing, Backing::Handle(_))
    {
        crate::Graphics::TextureEvents::object_unmapped(this);
    }
}

pub(in crate::Graphics::Resources::Resource) extern "system" fn resource_desc(this: This, out: *mut ResourceDesc) {
    if !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a description.
        unsafe { out.write(resource(this).desc) };
    }
}

pub(crate) extern "system" fn custom_heap_properties(
    out: *mut HeapProperties,
    _: This,
    nodes: u32,
    kind: u32,
) -> *mut HeapProperties {
    const CUSTOM: u32 = 4;
    const NOT_AVAILABLE: u32 = 1;
    const WRITE_BACK: u32 = 3;
    const L0: u32 = 1;
    let nodes = nodes.max(1);
    let cpu_pages = match kind {
        1 => NOT_AVAILABLE,
        2 | 3 => WRITE_BACK,
        _ => 0,
    };
    let properties = HeapProperties {
        kind: CUSTOM,
        cpu_pages,
        pool: if cpu_pages == 0 { 0 } else { L0 },
        creation_nodes: nodes,
        visible_nodes: nodes,
    };
    // SAFETY: the title passes room for the result (null is tolerated).
    if let Some(out) = unsafe { out.as_mut() } {
        *out = properties;
    }
    out
}

pub(in crate::Graphics::Resources::Resource) extern "system" fn gpu_address(this: This) -> u64 {
    let r = resource(this);

    let at = r.data() as u64;

    at
}

pub(in crate::Graphics::Resources::Resource) extern "system" fn heap_properties(
    this: This,
    properties: *mut HeapProperties,
    flags: *mut u32,
) -> HRESULT {
    let r = resource(this);
    // SAFETY: either pointer may be null; otherwise the title passes room.
    unsafe {
        if let Some(p) = properties.as_mut() {
            *p = r.heap;
        }
        if let Some(f) = flags.as_mut() {
            *f = r.heap_flags;
        }
    }
    S_OK
}

pub(in crate::Graphics::Resources::Resource) static HEAP_FUNCTIONS: Table<24> = {
    let mut f = ComObjects::d3d12_object(ComObjects::missing_table::<HEAP, 24>());
    f[0] = heap_query as *const ();
    f[2] = heap_release as *const ();
    f[7] = ComObjects::parent_device as *const ();
    f[8] = heap_desc as *const ();
    Table(f)
};

pub(in crate::Graphics::Resources::Resource) static RESOURCE_FUNCTIONS: Table<32> = {
    let mut f = ComObjects::d3d12_object(ComObjects::missing_table::<RESOURCE, 32>());
    f[0] = resource_query as *const ();
    f[2] = resource_release as *const ();
    f[7] = ComObjects::parent_device as *const ();
    f[8] = map as *const ();
    f[9] = unmap as *const ();
    f[10] = resource_desc as *const ();
    f[11] = gpu_address as *const ();
    f[14] = heap_properties as *const ();
    Table(f)
};

#[cfg(test)]
pub(in crate::Graphics::Resources::Resource) mod Tests {
    use super::*;

    #[test]
    fn placed_desc_key_zeroes_only_padding_words() {
        let mut a = [0u32; 14];
        for (i, w) in a.iter_mut().enumerate() {
            *w = 0x100 + i as u32;
        }
        let mut b = a;
        b[1] = 0xDEAD_BEEF;
        b[13] = 0xCAFE_BABE;

        let ka = placed_desc_key(&a);
        let kb = placed_desc_key(&b);
        assert_eq!(ka, kb);
        assert_eq!(ka[1], 0);
        assert_eq!(ka[13], 0);

        for i in [0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12] {
            assert_eq!(ka[i], 0x100 + i as u32, "word {i} must be preserved");
        }
        assert_eq!(std::mem::offset_of!(ResourceDesc, alignment), 8);
        assert_eq!(std::mem::offset_of!(ResourceDesc, flags), 48);
        assert_eq!(std::mem::size_of::<ResourceDesc>(), 56);
    }

    #[test]
    fn plausible_object_rejects_null_low_tagged_and_unaligned_pointers() {
        assert!(!plausible_object(0));
        assert!(!plausible_object(0x1000));
        assert!(!plausible_object(0xFFF8));

        assert!(!plausible_object(0xc000_0002_58a9_8ace));
        assert!(!plausible_object(0x8000_0000_0001_0000));
        assert!(!plausible_object(1usize << 47));

        assert!(!plausible_object(0x0000_0258_aae7_2b04));
        assert!(!plausible_object(0x10001));
        assert!(!plausible_object(0x10002));

        assert!(plausible_object(0x10000));
        assert!(plausible_object(0x0000_0258_aae7_2b00));
        assert!(plausible_object(
            (1usize << 47) - std::mem::align_of::<usize>()
        ));

        assert!(buffer_bytes(std::ptr::null_mut()).is_none());
        assert!(buffer_bytes(0x1000 as This).is_none());
        assert!(buffer_bytes(0xc000_0002_58a9_8ace as This).is_none());
        assert!(buffer_bytes(0x0000_0258_aae7_2b04 as This).is_none());
    }
}
