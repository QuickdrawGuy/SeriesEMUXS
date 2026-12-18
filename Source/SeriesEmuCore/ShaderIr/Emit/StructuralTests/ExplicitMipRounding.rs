use super::*;

struct RoundingHost(Option<bool>);
impl RoundingHost {
    fn set(amd: bool) -> Self {
        Self(super::super::TEST_SAMPLE_ROUNDING_AMD.replace(Some(amd)))
    }
}
impl Drop for RoundingHost {
    fn drop(&mut self) {
        super::super::TEST_SAMPLE_ROUNDING_AMD.set(self.0);
    }
}

/*Entirely synthetic ISA, descriptors and shader inputs. No captured containers.*/
fn program(op: u32, dim: u32) -> NativeProgram {
    let mut w = vec![
        sop1(0x03, 6, 4),
        sop1(0x03, 7, CONST_0),
        sop1(0x03, 40, 5),
        sop1(0x03, 41, CONST_0),
    ];
    let sload = |op: u32, dst: u32, base: u32, off: u32| {
        [
            0xF400_0000 | (op << 18) | (dst << 6) | (base >> 1),
            0xFA00_0000 | off,
        ]
    };
    w.extend(sload(0x03, 8, 6, 0));
    w.extend(sload(0x02, 16, 6, 0x20));
    w.extend(sload(0x02, 20, 40, 0));
    let offset = matches!(op, 0x34 | 0x37);
    if offset {
        w.push(vop1(0x01, 1, CONST_0));
    }
    for (v, s) in [(1, 0), (2, 1), (3, 2), (4, 3)] {
        w.push(vop1(0x01, v + u32::from(offset), s));
    }
    w.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w.extend(mimg_inst(op, 1, dim, 12, 1, 8, 20));
    w.extend(buffer_store_dword(12, 10, 16));
    w.push(sopp(0x01, 0));
    let mut p = cs_native(&w, false, [32, 1, 1], 0);
    p.vgprs = 32;
    p.io = StageIo::Cs(ComputeIo {
        rsrc2: 6 << 1,
        threads: [32, 1, 1],
    });
    p.layout.push(RootParam {
        root: RootType::Table,
        table_offset_dwords: 0,
        sgprs: 1,
        base_register: 0,
        user_data: 5,
        slot: 2,
    });
    p.used = vec![
        UsedResource {
            kind: ResourceType::Srv,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 4,
            dwords: 8,
            user_data: 4,
            slot: 1,
        },
        UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 8,
            lower_bound: 0,
            stride: 4,
            dwords: 4,
            user_data: 4,
            slot: 1,
        },
        UsedResource {
            kind: ResourceType::Sampler,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 4,
            dwords: 4,
            user_data: 5,
            slot: 2,
        },
    ];
    p
}

fn compiler() -> std::path::PathBuf {
    if let Some(path) = std::env::var_os("SERIESEMU_TEST_DXC") {
        return path.into();
    }
    Validator::Validator::default_path()
        .map(|p| p.with_file_name("dxc.exe"))
        .filter(|p| p.is_file())
        .expect("set SERIESEMU_TEST_DXC to the DXC executable for bytecode inspection")
}

fn translate(op: u32, dim: u32, amd: bool) -> (Vec<u8>, String) {
    let _hw = HostWave::set(32);
    let _host = RoundingHost::set(amd);
    let mut dxil = lower_native(&program(op, dim), Vec::new())
        .expect("synthetic image shader lowers")
        .dxil;
    let mut validator = Validator::Validator::load(Validator::Validator::default_path().as_deref())
        .expect("DirectX validator is required for this test");
    validator
        .validate(&mut dxil)
        .expect("DirectX validator accepts synthetic image shader");
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "seriesemu-image-test-{}-{}.dxil",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&path, &dxil).expect("write temporary synthetic DXIL");
    let output = std::process::Command::new(compiler())
        .arg("-dumpbin")
        .arg(&path)
        .output();
    let _ = std::fs::remove_file(&path);
    let output = output.expect("run DXC disassembler");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        dxil,
        String::from_utf8(output.stdout).expect("DXC produces text"),
    )
}

#[test]
fn explicit_2d_mips_emit_half_subtexel_step_and_validate() {
    for (op, dim) in [(0x24, 1), (0x27, 1), (0x34, 1), (0x37, 1), (0x24, 5)] {
        let (_, text) = translate(op, dim, false);
        assert!(
            text.contains("@dx.op.getDimensions"),
            "op={op:#x}, dim={dim}"
        );
        assert_eq!(
            text.lines().filter(|l| l.contains(" = fdiv ")).count(),
            2,
            "{text}"
        );
        assert!(
            text.contains("1.953125e-03") || text.contains("0x3F60000000000000"),
            "{text}"
        );
        assert!(text.contains("@dx.op.sampleLevel.f32"), "{text}");
    }
}

#[test]
fn amd_explicit_mips_keep_native_sampling_path() {
    for (op, dim) in [(0x24, 1), (0x27, 1), (0x34, 1), (0x37, 1), (0x24, 5)] {
        let (_, text) = translate(op, dim, true);
        assert!(!text.contains("@dx.op.getDimensions"), "{text}");
        assert!(!text.lines().any(|l| l.contains(" = fdiv ")), "{text}");
        assert!(text.contains("@dx.op.sampleLevel.f32"), "{text}");
    }
}

#[test]
fn gather_compare_cube_and_integer_reads_are_byte_identical() {
    // The newly accepted offset form is deliberately limited to 2D/2D-array.
    // Previously unsupported 1D and cube offset forms must stay unsupported.
    for dim in [0, 3] {
        for amd in [false, true] {
            let _hw = HostWave::set(32);
            let _host = RoundingHost::set(amd);
            let error = lower_native(&program(0x34, dim), Vec::new())
                .err()
                .expect("excluded offset form remains unsupported");
            assert!(
                matches!(
                    error,
                    crate::ShaderIr::ShaderError::Unsupported {
                        what: "image_sample_l_o",
                        ..
                    }
                ),
                "unexpected error for excluded dimension {dim}: {error:?}"
            );
        }
    }
    for (op, dim) in [(0x47, 1), (0x2f, 1), (0x24, 3), (0x01, 1), (0x20, 1)] {
        let (native, _) = translate(op, dim, true);
        let (corrected, _) = translate(op, dim, false);
        assert_eq!(native, corrected, "excluded op={op:#x}, dim={dim} changed");
    }
}

#[test]
fn cpu_float_edge_model_sweep() {
    // Numerical sanity check only: this does not simulate a GPU texture unit.
    let mut uncorrected_round_down = 0u64;
    let mut edges = 0u64;
    for size in 12..=4096u32 {
        let extent = size as f32;
        for edge in 0..size {
            for uv in [edge as f32 / extent, edge as f32 * (1.0 / extent)] {
                uncorrected_round_down += u64::from((uv * extent) < edge as f32);
                let moved = uv + (1.0 / 512.0) / extent;
                let texel = (moved * extent).floor() as u32;
                assert_eq!(texel, edge, "size={size}, edge={edge}, uv={uv}");
                edges += 1;
            }
        }
    }
    assert!(
        uncorrected_round_down > 0,
        "model must exercise rounding loss"
    );
    eprintln!(
        "CPU-only model: {edges} edges, {uncorrected_round_down} uncorrected round-down cases, 0 corrected failures"
    );
}
