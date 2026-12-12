use super::*;

#[test]
pub(in crate::ShaderIr::Emit::StructuralTests) fn intel_wave_lane_count_min_emits_wave_size_32_for_lds_and_wave_ops() {
    let _hw = HostWave::set(32);
    assert_eq!(super::super::wave_lane_count_min(), 32);

    let mut w_lds = load_srv_uav();
    w_lds.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w_lds.extend(buffer_load_dword(1, 10, 8));
    w_lds.extend(ds_inst(0x0D, 0, 10, 1, 0, 0, 0));
    w_lds.push(sopp(0x0A, 0));
    w_lds.extend(ds_inst(0x36, 2, 10, 0, 0, 0, 0));
    w_lds.extend(buffer_store_dword(2, 10, 12));
    w_lds.push(sopp(0x01, 0));

    {
        let _min = HostMinWave::set(32);
        let mut l = lower_native(&cs_native(&w_lds, false, [8, 8, 1], 512), Vec::new())
            .expect("LDS CS lowers on min=32");
        assert_eq!(l.wave_size, None);
        let (min_w, max_w, threads) = psv0_info(&l.dxil);
        assert_eq!((min_w, max_w, threads), (0, u32::MAX, [8, 8, 1]));
        validate_dxil(&mut l.dxil);
    }

    {
        let _min = HostMinWave::set(16);
        assert_eq!(super::super::wave_lane_count_min(), 16);
        for (dims, expected_threads) in [([8, 8, 1], [64, 1, 1]), ([16, 1, 1], [16, 1, 1])] {
            let mut l = lower_native(&cs_native(&w_lds, false, dims, 512), Vec::new())
                .expect("LDS CS lowers on min=16");
            assert_eq!(l.wave_size, Some(32), "dims={dims:?}");
            let (min_w, max_w, threads) = psv0_info(&l.dxil);
            assert_eq!(
                (min_w, max_w, threads),
                (32, 32, expected_threads),
                "PSV0 must pin WaveSize(32) on SIMD16 host for dims={dims:?}"
            );
            validate_dxil(&mut l.dxil);
        }
    }

    let mut w_wave = load_srv_uav();
    w_wave.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w_wave.extend(buffer_load_dword(1, 10, 8));
    w_wave.push(vop1(0x02, 16, vgpr(1)));
    w_wave.push(vop1(0x01, 2, 16));
    w_wave.extend(buffer_store_dword(2, 10, 12));
    w_wave.push(sopp(0x01, 0));
    {
        let _min = HostMinWave::set(16);
        let mut l = lower_native(&cs_native(&w_wave, false, [32, 1, 1], 0), Vec::new())
            .expect("wave-op CS lowers on min=16");
        assert_eq!(l.wave_size, Some(32));
        let (min_w, max_w, _) = psv0_info(&l.dxil);
        assert_eq!((min_w, max_w), (32, 32));
        validate_dxil(&mut l.dxil);
    }

    let mut w_alu = load_srv_uav();
    w_alu.push(vop2(0x1A, 10, CONST_0 + 2, 0));
    w_alu.extend(buffer_load_dword(1, 10, 8));
    w_alu.push(vop2(0x25, 2, CONST_0 + 1, 1));
    w_alu.extend(buffer_store_dword(2, 10, 12));
    w_alu.push(sopp(0x01, 0));
    {
        let _min = HostMinWave::set(16);
        let mut l = lower_native(&cs_native(&w_alu, false, [32, 1, 1], 0), Vec::new())
            .expect("pure-ALU CS lowers on min=16");
        assert_eq!(l.wave_size, None);
        let (min_w, max_w, _) = psv0_info(&l.dxil);
        assert_eq!((min_w, max_w), (0, u32::MAX));
        validate_dxil(&mut l.dxil);
    }
}
