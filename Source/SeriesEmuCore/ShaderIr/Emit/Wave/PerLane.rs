use super::*;

pub(in crate::ShaderIr::Emit::Wave) fn per_lane(lanes: &[Sym], all: u64) -> Option<Shape> {
    let first = lanes[0];
    let own = |l: usize, s: Sym| match s {
        Sym::Red {
            op: None,
            src,
            mask,
            ident,
            lanes,
        } if lanes == 1 << l => Some((src, mask, ident)),
        _ => None,
    };
    if let Some(m) = own(0, first)
        && lanes.iter().enumerate().all(|(l, &s)| own(l, s) == Some(m))
    {
        return Some(Shape::Masked(m.0, m.1, m.2));
    }
    if lanes.iter().all(|&s| s == first) {
        return match first {
            Sym::K(k) => Some(Shape::K(k)),
            Sym::Uni(x) | Sym::Own(x) => Some(Shape::Value(x)),
            Sym::Red {
                op: Some(op),
                src,
                mask,
                ident,
                lanes,
            } if lanes == all => Some(Shape::Active(op, src, mask, ident)),
            Sym::Red64F {
                lo,
                hi,
                mask,
                lanes,
                high,
            } if lanes == all => Some(Shape::ActiveF64(lo, hi, mask, high)),
            _ => None,
        };
    }

    let mut meta: Option<(Value, Value, u32, bool)> = None;
    let mut op_found: Option<Op> = None;
    for (l, &s) in lanes.iter().enumerate() {
        let below = (1u64 << l) - 1;
        let (op, src, mask, ident, set) = match s {
            Sym::Red {
                op,
                src,
                mask,
                ident,
                lanes,
            } => (op, src, mask, ident, lanes),

            Sym::K(_) if l == 0 => continue,
            _ => return None,
        };
        let inclusive = set == below | (1u64 << l);
        if !inclusive && set != below {
            return None;
        }
        if l == 0 && !inclusive {
            return None;
        }
        if op.is_none() && set.count_ones() != 1 {
            return None;
        }
        let lane_meta = (src, mask, ident, inclusive);
        match meta {
            None => meta = Some(lane_meta),
            Some(prev) if prev == lane_meta => {}
            _ => return None,
        }
        if let Some(o) = op {
            match op_found {
                None => op_found = Some(o),
                Some(prev) if prev == o => {}
                _ => return None,
            }
        }
    }
    let (src, mask, ident, inclusive) = meta?;
    let op = op_found?;
    if !op.identity(ident) {
        return None;
    }
    match lanes[0] {
        Sym::K(k) if !inclusive && k == ident => {}
        Sym::Red { .. } if inclusive => {}
        _ => return None,
    }
    Some(Shape::Prefix(op, src, mask, ident, inclusive))
}

#[cfg(test)]
pub(in crate::ShaderIr::Emit::Wave) mod Tests {
    use super::{Shape, sections};
    use crate::ShaderIr::IrCore::{self, Reg};

    #[test]
    fn v_add_f16_inline_float_constants_decode_as_f16_not_zero() {
        let build = |src0: u32| -> (IrCore::Program, super::Section, IrCore::Value) {
            let words = [
                0xBE80_0000 | (20 << 16) | (0x3D << 8) | 193,
                (0x32 << 25) | (1 << 17) | src0,
                0xBE80_0000 | (126 << 16) | (0x03 << 8) | 20,
                0xBF81_0000,
            ];
            let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let p = IrCore::build(&code, false, 4).expect("ir::build");
            let v1 = p.blocks[0].insts[1].write(Reg::V(1)).expect("v1 write");
            let mut secs = sections(&p, 0);
            let sec = secs.remove(&0).expect("whole-wave section");
            (p, sec, v1)
        };

        let (_p0, sec0, v1_0) = build(128);
        assert!(matches!(sec0.shapes.get(&v1_0), Some(Shape::Value(_))));

        for c in 240..=248u32 {
            let (_p, sec, v1) = build(c);
            assert!(
                !matches!(sec.shapes.get(&v1), Some(Shape::Value(_))),
                "inline float const {c} in v_add_f16 must not collapse as zero identity"
            );
        }
    }
}
