use std::collections::BTreeSet;

use super::{Fields, Inst, Lower, Operand, Reg, Role, RootType, Source};
use crate::ShaderIr::Fx::FxSet;
use crate::ShaderIr::IrCore::Value;

impl<'a> Lower<'a> {
    pub(super) fn table_place(&self, src: &Source) -> Option<(u8, u32)> {
        let Source::Loaded { load, first } = src else {
            return None;
        };
        let a = self.scalar.get(load)?;
        let rp = self.x.native.layout.get(a.param)?;
        (rp.root == RootType::Table && a.dynamic.is_none())
            .then(|| (rp.slot, a.offset / 4 + u32::from(*first)))
    }

    pub(super) fn read_only_as_halves(&self, value: Value) -> bool {
        let p = self.x.p;
        let r = &self.readers;
        let mut used = false;
        let mut seen = FxSet::default();
        seen.insert(value);
        let mut todo = vec![value];
        while let Some(value) = todo.pop() {
            for &phi in r.phis_of(value) {
                if seen.insert(phi) {
                    todo.push(phi);
                }
            }
            for &(b, idx) in r.insts_of(value) {
                let (b, idx) = (b as usize, idx as usize);
                let i = &p.blocks[b].insts[idx];
                let mut operands: Option<Vec<Reg>> = None;
                let mut regs = [Reg::Scc; 8];
                let mut regs_len = 0usize;
                let mut regs_heap: Option<Vec<Reg>> = None;
                for &(reg, rv) in &i.reads {
                    if rv != value {
                        continue;
                    }
                    let is_operand = !matches!(reg, Reg::V(_))
                        || i.write(reg).is_none()
                        || operands
                            .get_or_insert_with(|| crate::ShaderIr::IrCore::operand_reads(p, i))
                            .contains(&reg);
                    if !is_operand {
                        continue;
                    }
                    if let Some(h) = &mut regs_heap {
                        h.push(reg);
                    } else if regs_len < regs.len() {
                        regs[regs_len] = reg;
                        regs_len += 1;
                    } else {
                        let mut h = regs.to_vec();
                        h.push(reg);
                        regs_heap = Some(h);
                    }
                }
                let regs_slice = regs_heap.as_deref().unwrap_or(&regs[..regs_len]);
                if regs_slice.is_empty() {
                    continue;
                }
                used = true;
                let Fields::Valu(v) = &i.fields else {
                    return false;
                };
                match i.name() {
                    "v_cvt_f32_f16" => {}
                    "v_fma_mix_f32" | "v_fma_mixlo_f16" | "v_fma_mixhi_f16" => {
                        let whole = v.src.iter().enumerate().any(|(k, op)| {
                            matches!(*op, Operand::Vector { reg, .. } if regs_slice.contains(&Reg::V(reg)))
                                && v.opsel_hi >> k & 1 == 0
                        });
                        if whole {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
        }
        used
    }

    pub(super) fn format_load_read_as_halves(&self, inst: &Inst) -> bool {
        let Fields::Buffer {
            data: Some(Operand::Vector { reg, .. }),
            ..
        } = inst.fields
        else {
            return false;
        };
        let count = match inst.name().strip_prefix("buffer_load_format_") {
            Some("x") => 1,
            Some("xy") => 2,
            Some("xyz") => 3,
            Some("xyzw") => 4,
            _ => return false,
        };
        (0..count).all(|k| {
            inst.write(Reg::V(reg + k))
                .is_some_and(|v| self.read_only_as_halves(v))
        })
    }

    pub(super) fn moves_halves(&self, inst: &Inst) -> bool {
        let name = inst.name();
        (name.starts_with("buffer_") && name.contains("_format_d16_"))
            || self.format_load_read_as_halves(inst)
    }

    pub(super) fn places_read_as_halves(&self) -> BTreeSet<(u8, u32)> {
        let mut halves = BTreeSet::new();
        let mut other = BTreeSet::new();
        for d in &self.x.res.descriptors {
            if d.role == Role::Sampler {
                continue;
            }
            let inst = self
                .x
                .p
                .blocks
                .get(d.site.0)
                .and_then(|b| b.insts.get(d.site.1));
            let half = matches!(d.source, Source::Loaded { .. })
                && inst.is_some_and(|i| self.moves_halves(i));
            for leaf in d.source.leaves() {
                if let Some(place) = self.table_place(leaf) {
                    if half {
                        halves.insert(place);
                    } else {
                        other.insert(place);
                    }
                }
            }
        }
        halves.retain(|p| !other.contains(p));
        halves
    }

    pub(super) fn half_place(&self, src: &Source, inst: &Inst) -> Option<(u8, u32)> {
        self.table_place(src)
            .filter(|p| self.halves_only.contains(p) && self.moves_halves(inst))
    }
}

