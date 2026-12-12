use super::*;

pub(in crate::ShaderIr::Gfx10::Sp3) fn valu(name: &str, v: &Valu, encoding: Encoding) -> String {
    let bit = |mask: u8, i: usize| mask >> i & 1 != 0;
    let mix = name.starts_with("v_fma_mix");
    let src = |i: usize| {
        let o = v.src[i];
        let mut s = o.to_string();
        if let Some(sdwa) = v.sdwa
            && bit(sdwa.sext, i)
        {
            s = format!("sext({s})");
        }
        if encoding == Encoding::Vop3p {
            if mix {
                if bit(v.opsel_hi, i) {
                    s = format!("{}({s})", if bit(v.opsel, i) { "sel_hi" } else { "sel_lo" });
                }
                if bit(v.neg_hi, i) {
                    s = format!("abs({s})");
                }
                if bit(v.neg, i) {
                    s = format!("-{s}");
                }
            } else {
                if bit(v.neg, i) && bit(v.neg_hi, i) {
                    s = format!("-{s}");
                }
                match (bit(v.opsel, i), bit(v.opsel_hi, i)) {
                    (false, true) => {}
                    (false, false) => s = format!("sel_lo({s})"),
                    (true, true) => s = format!("sel_hi({s})"),
                    (true, false) => s = format!("sel_hi_lo({s})"),
                }
            }
        } else {
            if bit(v.abs, i) {
                s = format!("abs({s})");
            }
            if bit(v.neg, i) {
                s = format!("-{s}");
            }

            if bit(v.opsel, i) && !name.starts_with("v_permlane") {
                s = format!("sel_hi({s})");
            }
        }
        s
    };
    let mut ops: Vec<String> = v
        .dst
        .iter()
        .chain(&v.carry)
        .map(|o| o.to_string())
        .collect();
    let mut order: Vec<usize> = (0..v.src.len()).collect();
    if name.starts_with("v_interp_") && order.len() > 1 {
        order.swap(0, 1);
    }
    ops.extend(order.into_iter().map(src));
    let mut out = ops.join(", ");
    let mut suffix = |s: &str| {
        out.push(' ');
        out.push_str(s);
    };
    if let Some(Operand::Attr { high: true, .. }) = v.src.first() {
        suffix("high");
    }
    let omod = ["", "mul:2", "mul:4", "div:2"][usize::from(v.omod & 3)];
    if name.starts_with("v_permlane") {
        if v.opsel & 1 != 0 {
            suffix("fi:1");
        }
        if v.opsel & 2 != 0 {
            suffix("bound_ctrl:1");
        }
    }
    if let Some(sdwa) = v.sdwa {
        if v.clamp {
            suffix("clamp");
        }
        if !omod.is_empty() {
            suffix(omod);
        }
        let sel = [
            "BYTE_0", "BYTE_1", "BYTE_2", "BYTE_3", "WORD_0", "WORD_1", "DWORD", "?",
        ];
        if sdwa.dst_sel != 6 {
            suffix(&format!("dst_sel:{}", sel[usize::from(sdwa.dst_sel & 7)]));
        }
        if sdwa.dst_unused != 0 {
            let unused = ["UNUSED_PAD", "UNUSED_SEXT", "UNUSED_PRESERVE", "?"];
            suffix(&format!(
                "dst_unused:{}",
                unused[usize::from(sdwa.dst_unused & 3)]
            ));
        }
        for (i, s) in sdwa.src_sel.iter().enumerate() {
            if *s != 6 {
                suffix(&format!("src{i}_sel:{}", sel[usize::from(s & 7)]));
            }
        }
    } else {
        if !omod.is_empty() {
            suffix(omod);
        }
        if v.clamp {
            suffix("clamp");
        }
    }
    match v.dpp {
        Some(Dpp::Row {
            ctrl,
            row_mask,
            bank_mask,
            bound_ctrl,
            fi,
        }) => {
            suffix(&match ctrl {
                0x000..=0x0FF => format!(
                    "quad_perm:[{},{},{},{}]",
                    ctrl & 3,
                    ctrl >> 2 & 3,
                    ctrl >> 4 & 3,
                    ctrl >> 6 & 3
                ),
                0x101..=0x10F => format!("row_shl:{}", ctrl & 0xF),
                0x111..=0x11F => format!("row_shr:{}", ctrl & 0xF),
                0x121..=0x12F => format!("row_ror:{}", ctrl & 0xF),
                0x140 => "row_mirror".into(),
                0x141 => "row_half_mirror".into(),
                0x150..=0x15F => format!("row_share:{}", ctrl & 0xF),
                0x160..=0x16F => format!("row_xmask:{}", ctrl & 0xF),
                _ => format!("dpp_ctrl:0x{ctrl:x}"),
            });
            if row_mask != 0xF {
                suffix(&format!("row_mask:0x{row_mask:x}"));
            }
            if bank_mask != 0xF {
                suffix(&format!("bank_mask:0x{bank_mask:x}"));
            }
            if bound_ctrl {
                suffix("bound_ctrl:1");
            }
            if fi {
                suffix("fi:1");
            }
        }
        Some(Dpp::Lanes { sel, fi }) => {
            let lanes: Vec<String> = (0..8).map(|i| (sel >> (3 * i) & 7).to_string()).collect();
            suffix(&format!("dpp8:[{}]", lanes.join(",")));
            if fi {
                suffix("fi:1");
            }
        }
        None => {}
    }
    out
}
