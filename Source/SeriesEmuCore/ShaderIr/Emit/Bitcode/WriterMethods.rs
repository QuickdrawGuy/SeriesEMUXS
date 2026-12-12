use super::*;

impl Writer {
    pub(in crate::ShaderIr::Emit::Bitcode) fn with_capacity(words: usize) -> Self {
        Self {
            words: Vec::with_capacity(words),
            cur: 0,
            bits: 0,
            stack: Vec::with_capacity(4),
        }
    }
    pub(in crate::ShaderIr::Emit::Bitcode) fn width(&self) -> u32 {
        self.stack.last().map_or(2, |b| b.0)
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn emit(&mut self, v: u64, width: u32) {
        debug_assert!(width == 64 || v >> width == 0);
        self.cur |= v << self.bits;
        self.bits += width;
        while self.bits >= 32 {
            self.words.push(self.cur as u32);
            self.cur >>= 32;
            self.bits -= 32;
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn vbr(&mut self, mut v: u64, width: u32) {
        let hi = 1u64 << (width - 1);
        while v >= hi {
            self.emit(v & (hi - 1) | hi, width);
            v >>= width - 1;
        }
        self.emit(v, width);
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn align(&mut self) {
        if self.bits > 0 {
            self.words.push(self.cur as u32);
            self.cur = 0;
            self.bits = 0;
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.emit(u64::from(x), 8);
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn enter(&mut self, id: u64, width: u32) {
        self.emit(1, self.width());
        self.vbr(id, 8);
        self.vbr(u64::from(width), 4);
        self.align();
        self.words.push(0);
        self.stack.push((width, self.words.len()));
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn exit(&mut self) {
        self.emit(0, self.width());
        self.align();
        let (_, start) = self.stack.pop().expect("open block");
        self.words[start - 1] = (self.words.len() - start) as u32;
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn record(&mut self, code: u64, ops: &[u64]) {
        self.emit(3, self.width());
        self.vbr(code, 6);
        self.vbr(ops.len() as u64, 6);
        for &o in ops {
            self.vbr(o, 6);
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn record_str(&mut self, code: u64, s: &str) {
        self.emit(3, self.width());
        self.vbr(code, 6);
        self.vbr(s.len() as u64, 6);
        for b in s.bytes() {
            self.vbr(u64::from(b), 6);
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn record_id_str(&mut self, code: u64, id: u64, s: &str) {
        self.emit(3, self.width());
        self.vbr(code, 6);
        self.vbr(1 + s.len() as u64, 6);
        self.vbr(id, 6);
        for b in s.bytes() {
            self.vbr(u64::from(b), 6);
        }
    }

    pub(in crate::ShaderIr::Emit::Bitcode) fn finish(mut self) -> Vec<u8> {
        self.align();
        let mut out = Vec::with_capacity(self.words.len() * 4);
        for &w in &self.words {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out
    }
}
