



#[derive(Default)]
pub(crate) struct AtClose {
    fills: Vec<(usize, usize, usize)>,

}

impl AtClose {
    pub(crate) fn hold(
        &mut self,
        dst: usize,
        src: usize,
        len: usize,
        from: crate::Graphics::Host::StepFrom,
    ) -> bool {
        if from != crate::Graphics::Host::StepFrom::FillTable {
            return false;
        }
        if !crate::Graphics::Regions::in_execute_read(src, len) {
            return false;
        }
        self.fills.push((dst, src, len));
        true
    }

    pub(crate) fn run(&mut self, closed: bool) {
        if self.fills.is_empty() {
            return;
        }
        let _zone = crate::Profiling::zone!("list: fills of table constant views at the close");
        for &(dst, src, len) in &self.fills {
            let read = crate::Graphics::SafeCopy::step();

            crate::Graphics::Host::copy_mapped(dst as *mut u8, src as *const u8, len, false);
            drop(read);
        }
        let _ = closed;
        self.fills.clear();
    }


    pub(crate) fn is_empty(&self) -> bool {
        self.fills.is_empty()
    }

    pub(crate) fn reuse(&mut self) {
        use crate::Graphics::Host::Reuse;
        self.fills.reuse();
    }
}

