use crate::ShaderIr::IrCore::Reg;
use super::{Rule, Rules, Unread};

/*LDS allocation overrides in bytes keyed by (code_len, fnv1a_64).*/
pub(super) const LDS_BYTES: &[(usize, u64, u32)] = &[
    (8512, 0x425f_4f8e_ab8c_7578, 4608),
    (9728, 0x4a91_3b36_d8c4_f41d, 4608),
];

/*Per-program lowering overrides keyed by DXIL-part BLAKE3 prefix (BE u64).*/
pub(super) const RULES_TABLE: &[(u64, Rules)] = &[
    /*Mip prefilter wave swizzle under active EXEC.*/
    (
        0xcdbe_f7a4_c5a6_bfb2,
        Rules {
            swizzle_exec: true,
            unread: &[],
        },
    ),
    /*Material-layer join edges unread when layer index is negative.*/
    (
        0x1009_d116_6a92_7375,
        Rules {
            swizzle_exec: false,
            unread: &[Unread {
                join: 0x4318,
                from: 0x4314,
                regs: &[Reg::S(1), Reg::S(7)],
            }],
        },
    ),
    (
        0x49d4_2693_dffe_5a15,
        Rules {
            swizzle_exec: false,
            unread: &[Unread {
                join: 0x4320,
                from: 0x431c,
                regs: &[Reg::S(1), Reg::S(7)],
            }],
        },
    ),
    (
        0xc025_2be5_3697_3bb0,
        Rules {
            swizzle_exec: false,
            unread: &[
                Unread {
                    join: 0x4020,
                    from: 0x3fb0,
                    regs: &[Reg::S(1)],
                },
                Unread {
                    join: 0x4b98,
                    from: 0x4b18,
                    regs: &[Reg::S(1), Reg::S(6)],
                },
            ],
        },
    ),
    (
        0x3e83_7834_7ebf_d6ef,
        Rules {
            swizzle_exec: false,
            unread: &[
                Unread {
                    join: 0x4198,
                    from: 0x4128,
                    regs: &[Reg::S(1)],
                },
                Unread {
                    join: 0x4d10,
                    from: 0x4c90,
                    regs: &[Reg::S(1), Reg::S(6)],
                },
            ],
        },
    ),
    (
        0x2888_ef21_2561_3a27,
        Rules {
            swizzle_exec: false,
            unread: &[
                Unread {
                    join: 0x4168,
                    from: 0x40f8,
                    regs: &[Reg::S(1)],
                },
                Unread {
                    join: 0x4cd8,
                    from: 0x4c60,
                    regs: &[Reg::S(1)],
                },
            ],
        },
    ),
    (
        0xf2e4_d715_aed9_aaa5,
        Rules {
            swizzle_exec: false,
            unread: &[
                Unread {
                    join: 0x3be0,
                    from: 0x3b70,
                    regs: &[Reg::S(1)],
                },
                Unread {
                    join: 0x4758,
                    from: 0x4754,
                    regs: &[Reg::S(1)],
                },
            ],
        },
    ),
    (
        0x3c89_2f75_2a0e_c7b1,
        Rules {
            swizzle_exec: false,
            unread: &[
                Unread {
                    join: 0x3d20,
                    from: 0x3cb0,
                    regs: &[Reg::S(1)],
                },
                Unread {
                    join: 0x4890,
                    from: 0x4818,
                    regs: &[Reg::S(1), Reg::S(9)],
                },
            ],
        },
    ),
    (
        0xa9b1_6f07_d49b_0865,
        Rules {
            swizzle_exec: false,
            unread: &[
                Unread {
                    join: 0x3d30,
                    from: 0x3cc0,
                    regs: &[Reg::S(1)],
                },
                Unread {
                    join: 0x48a8,
                    from: 0x48a4,
                    regs: &[Reg::S(1)],
                },
            ],
        },
    ),
    (
        0x21f4_14fc_a24d_aada,
        Rules {
            swizzle_exec: false,
            unread: &[Unread {
                join: 0x2780,
                from: 0x277c,
                regs: &[Reg::S(12)],
            }],
        },
    ),
    /*Light-loop depth-bin array clear past M0 upper bound (11).*/
    (
        0x7dbc_0571_bb32_c1b7,
        Rules {
            swizzle_exec: false,
            unread: &[Unread {
                join: 0x280,
                from: 0xe4,
                regs: &[Reg::V(15), Reg::V(16), Reg::V(17), Reg::V(18)],
            }],
        },
    ),
];

/*Whole-program Wave32 translation form overrides keyed by container BLAKE3 prefix.*/
pub(super) const WHOLE_RULES: &[(u64, Rule)] = &[
    /*Tiled local and cascade shadow writers: paired lanes keep 64-lane ballots intact.*/
    (0x804b_342c_b4b9_d1e9, Rule::LanePairs),
    (0xab54_55fc_6abb_804f, Rule::LanePairs),
    (0x31d7_0320_7b51_549a, Rule::LanePairs),
    (0x1d44_a723_bdeb_bf27, Rule::LanePairs),
    (0x65de_113e_23fa_4fdd, Rule::LanePairs),
    (0x466e_c41d_3f9d_24c0, Rule::LanePairs),
    (0x56f3_bf2d_9388_e5a7, Rule::LanePairs),
    (0x240c_b516_c1af_0bc3, Rule::LanePairs),
    (0xb4b0_4272_3270_7598, Rule::LanePairs),
    (0xabd7_a221_0689_8c66, Rule::LanePairs),
    (0xd7db_5773_1ada_919b, Rule::LanePairs),
    (0x922e_1d0e_e1e1_9a85, Rule::LanePairs),
    (0xbe6c_e5d8_49d5_1127, Rule::LanePairs),
    (0x2620_6188_6907_2a85, Rule::LanePairs),
    /*Shadow masks, GI gather, irradiance cache, tiled local lights, SSR prepasses.*/
    (0x0a5e_cfee_6b79_e13b, Rule::WaveWide),
    (0xbc76_c37f_9fa3_672b, Rule::WaveWide),
    (0x12b0_005a_30bc_18a9, Rule::WaveWide),
    (0xb271_1644_ca55_66cc, Rule::WaveWide),
    (0x0903_8027_4598_5664, Rule::WaveWide),
    (0xa893_b565_f109_94b2, Rule::WaveWide),
    (0xa53a_7977_fe76_2268, Rule::WaveWide),
    (0xbe14_e72d_8636_2031, Rule::WaveWide),
    (0x6f22_5b64_1c5b_0708, Rule::WaveWide),
    (0xeb9a_057a_81d1_8c42, Rule::WaveWide),
    (0x7168_dd78_1ca7_efb9, Rule::WaveWide),
    (0xd2b1_69b8_2f67_ec5b, Rule::WaveWide),
    /*Wave-wide values with scalar-made first-lane reads.*/
    (0x2561_af95_77c4_7289, Rule::WaveWideMade),
    (0xb795_3a05_b189_dfc1, Rule::WaveWideMade),
    (0x40bc_5fd0_52ac_fdf4, Rule::WaveWideMade),
    (0xf8f7_1293_0c60_6707, Rule::WaveWideMade),
    (0x294e_7cdd_91eb_d1f1, Rule::WaveWideMade),
    (0xd3e5_b737_ea7c_c150, Rule::WaveWideMade),
    (0x55d2_bce9_1ec9_abcc, Rule::WaveWideMade),
    /*Console-branch wave-wide programs.*/
    (0xc418_3d3c_bee2_8e8e, Rule::ConsoleBranches),
    (0xe4a9_f58e_3acf_cf7b, Rule::ConsoleBranches),
    (0x1369_8681_2880_cead, Rule::ConsoleBranches),
    (0x8dd8_d739_047f_e557, Rule::ConsoleBranches),
    (0xce23_78e5_e871_1aad, Rule::ConsoleBranches),
    (0x2cc4_c197_ee29_e291, Rule::ConsoleBranches),
    /*Per-wave independent tile list reservation.*/
    (0x1aa2_47ed_3653_b616, Rule::LocalWaves),
];

/*Programs whose inactive-lane LDS reads must clamp addresses inside group memory.*/
pub(super) const IDLE_LDS_READS: &[u64] = &[
    0x3c19_6d81_eca7_ff15,
    0xacf1_4a70_f37f_b012,
    0xf798_2472_4d8e_2daf,
    0xf0aa_2b1e_7927_5592,
    0x7188_3e40_620a_567a,
    0x0a5e_cfee_6b79_e13b,
    0xbc76_c37f_9fa3_672b,
    0x12b0_005a_30bc_18a9,
    0x2cc4_c197_ee29_e291,
    0xeb9a_057a_81d1_8c42,
    0x5b2c_e592_c3a5_dd09,
    0x5dc3_b259_8662_2949,
    0x6f22_5b64_1c5b_0708,
    0x03e3_e267_83a5_799b,
    0x119e_e96f_602f_1668,
    0x5567_9a05_4764_9d0b,
    0x6474_43e8_b7b6_8415,
    0x7168_dd78_1ca7_efb9,
    0x78c0_4f8d_197a_2904,
    0x7c40_02c5_baa2_8f33,
    0x89d0_8e56_1897_d4e5,
    0xd2b1_69b8_2f67_ec5b,
    0xdd41_1d22_d78b_3625,
    0xdf3c_f10a_274e_26ca,
    0xe24d_ff38_7942_41ab,
    0xeae3_498e_6553_afa8,
    0xe798_cc38_df9d_abc0,
    0xf8f5_0ab8_5e7b_10bb,
    0xcbf9_b65f_2249_ba96,
    0xbad0_1f53_f532_48e5,
    0x3499_2f2b_65a7_89a5,
    0x6735_3810_417f_6c19,
];

/*Single-wave programs carrying wave-uniform values in VGPRs.*/
pub(super) const ALIKE_PROGRAMS: &[u64] = &[
    0x0a5d_4f90_47b3_dce4,
    0xa53a_7977_fe76_2268,
    0xbe14_e72d_8636_2031,
];

/*Multi-wave compute shaders whose LDS ordering is satisfied by their own barriers.*/
pub(super) const OWN_BARRIERS: &[(u64, u32)] = &[
    (0x6b82_bc7d_2201_6cb5, 8187),
    (0x6832_a9da_15c2_e584, 8187),
    (0x1d43_4307_d981_352a, 5123),
    (0x3b02_415f_67c6_b0d8, 5123),
];

/*Pixel shaders whose UAVs require rasterizer-ordered view declarations.*/
pub(super) const ORDERED_VIEWS: &[u64] = &[
    0x8c5a_e9ea_0f21_58eb,
    0xa766_19e2_dcb4_5652,
    0xaafc_f40b_30b9_df18,
    0xc1da_cd75_698a_5db8,
    0xc94f_f217_93ff_d81e,
    0xf029_6ce9_fbe4_81cb,
    0x09ce_e52e_3ebb_df51,
    0x1b1b_ee1a_b00a_82b5,
    0x5ac9_e776_9a54_e90c,
    0xbb3f_113d_13bd_2788,
];

/*Programs whose dynamic scalar SRV loads must stay range-checked via slot views.*/
pub(super) const BOUNDED_SCALAR_READS: &[u64] = &[
    0xfd67_a8f1_ed9d_bd52,
    0x99c7_7b68_6a2d_332c,
];

/*Programs whose stripped Wave32 forms require gone-lane guards.*/
pub(super) const STRIPPED_GONE: &[u64] = &[
    0xe75a_b410_050a_e3e0,
    0x5c62_24a6_bc3a_4066,
    0x9bdd_33d7_7fb8_ca0f,
    0xe24d_ff38_7942_41ab,
    0x78c0_4f8d_197a_2904,
    0xeae3_498e_6553_afa8,
    0x058b_0f63_79a8_e312,
    0x5b2c_e592_c3a5_dd09,
    0xa1f6_cdf8_8749_60a9,
    0xf8f5_0ab8_5e7b_10bb,
    0xdf3c_f10a_274e_26ca,
    0x92c1_2c7a_7d60_7a9a,
    0x7c40_02c5_baa2_8f33,
    0x6474_43e8_b7b6_8415,
    0x9d1d_228b_02e5_6a96,
    0x2809_db6c_31de_483d,
    0xdd41_1d22_d78b_3625,
    0xbfad_8c67_43ac_5977,
    0xe07a_678d_3f79_d4cd,
    0xe798_cc38_df9d_abc0,
    0x119e_e96f_602f_1668,
    0x1426_4103_296a_a43a,
    0x0e90_505e_ff27_4aa4,
    0x1f1f_bd86_759b_3da2,
    0xb968_8048_2a17_f632,
    0x03e3_e267_83a5_799b,
    0xd2b1_69b8_2f67_ec5b,
    0x7168_dd78_1ca7_efb9,
    0xf133_e35e_fed2_a48a,
    0x20b7_8ee1_2ecd_b57d,
    0xce79_e9eb_a7ae_0348,
    0xfa0b_d10a_35bf_ef3c,
    0x922e_1d0e_e1e1_9a85,
    0xbe6c_e5d8_49d5_1127,
    0xd7db_5773_1ada_919b,
    0xab54_55fc_6abb_804f,
    0x191e_caed_66ee_a3b1,
    0x31d7_0320_7b51_549a,
    0x56f3_bf2d_9388_e5a7,
    0x804b_342c_b4b9_d1e9,
    0xabd7_a221_0689_8c66,
    0x1d44_a723_bdeb_bf27,
    0xb4b0_4272_3270_7598,
    0x240c_b516_c1af_0bc3,
    0x466e_c41d_3f9d_24c0,
    0x65de_113e_23fa_4fdd,
    0x0c02_8454_b585_43f0,
    0xa1bf_269d_5b19_f025,
    0x5dc3_b259_8662_2949,
    0x2b17_036b_f3a1_d615,
    0xf8a6_133b_fedc_5759,
    0xb22a_16a1_7897_6e1b,
    0x89d0_8e56_1897_d4e5,
    0x5567_9a05_4764_9d0b,
    0x369c_be90_6ea7_2764,
    0xb8f3_f797_9d6b_bc50,
    0xc9da_71da_40af_2e28,
];

/*Tiled shadow programs in STRIPPED_GONE whose gone-lane guards allow open loops.*/
pub(super) const LOOPS_OPEN: &[u64] = &[
    0xd7db_5773_1ada_919b,
    0xb4b0_4272_3270_7598,
    0xabd7_a221_0689_8c66,
    0xf133_e35e_fed2_a48a,
    0x20b7_8ee1_2ecd_b57d,
    0xce79_e9eb_a7ae_0348,
    0xfa0b_d10a_35bf_ef3c,
    0x922e_1d0e_e1e1_9a85,
    0xbe6c_e5d8_49d5_1127,
];

/*Water reflection temporal resolve fallback ray-ID guard metadata.*/
pub(super) const WATER_RESOLVE_HASH: u64 = 0x9a33_a94e_2820_9a2f;
pub(super) const WATER_RADIANCE_SLOT: (u8, u32) = (1, 13 * 8);
pub(super) const WATER_RAY_ID_SLOT: (u8, u32) = (1, 6 * 8);
pub(super) const WATER_FALLBACK_OFFSETS: &[usize] = &[
    0x12244, 0x12294, 0x122d0, 0x12314, 0x1236c,
    0x1246c, 0x124bc, 0x124f8, 0x1253c, 0x12594,
];
