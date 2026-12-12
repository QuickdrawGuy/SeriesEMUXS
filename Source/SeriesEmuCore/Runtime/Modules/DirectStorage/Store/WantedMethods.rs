use super::*;

impl Wanted<'_> {
    pub(crate) fn get(&self) -> Option<Stored> {
        if STATE.load(Relaxed) != READY {
            UNREADY.fetch_add(1, Relaxed);
            return None;
        }
        let store = STORE.get()?;
        let hash = self.key.hash();
        let Some(loc) = store
            .index
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&hash)
            .copied()
        else {
            MISSES.fetch_add(1, Relaxed);
            return None;
        };
        match self.read(store, loc) {
            Ok(stored) => {
                HITS.fetch_add(1, Relaxed);
                HIT_BYTES.fetch_add(u64::from(loc.len), Relaxed);
                Some(stored)
            }
            Err(Unread::NoReader) => {
                UNREADY.fetch_add(1, Relaxed);
                None
            }
            Err(Unread::Bad) => {
                BAD.fetch_add(1, Relaxed);
                let mut index = store.index.write().unwrap_or_else(|e| e.into_inner());
                if index.get(&hash) == Some(&loc) {
                    index.remove(&hash);
                }
                None
            }
        }
    }

    pub(in crate::Runtime::Modules::DirectStorage::Store) fn read(&self, store: &Store, loc: Loc) -> Result<Stored, Unread> {
        thread_local! {
            static READER: std::cell::OnceCell<Option<std::fs::File>> = const { std::cell::OnceCell::new() };
        }
        let mut record = vec![0u8; loc.record_len() as usize];
        let read = READER.with(|reader| {
            let file = reader.get_or_init(|| {
                OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .open(&store.data)
                    .ok()
            });
            file.as_ref()
                .map(|f| read_all_at(f, &mut record, loc.offset).is_ok())
        });
        let Some(read) = read else {
            return Err(Unread::NoReader);
        };
        let start = RECORD_HEAD + loc.path_len as usize;
        let ok = read
            && record[..4] == RECORD_MAGIC.to_le_bytes()
            && record[4..8] == loc.path_len.to_le_bytes()
            && record[8..RECORD_HEAD] == self.key.0
            && record[RECORD_HEAD..start] == *self.file.path.as_bytes()
            && zlib_rs::crc32::crc32(0, &record[start..]) == loc.crc;
        if ok {
            Ok(Stored { record, start })
        } else {
            Err(Unread::Bad)
        }
    }

    pub(crate) fn keep(&self, bytes: &[u8]) -> Option<Kept> {
        if !WRITING.load(Relaxed) || STATE.load(Relaxed) == FAILED {
            return None;
        }
        if FULL.load(Relaxed) {
            OVER_CAP.fetch_add(1, Relaxed);
            return None;
        }
        let n = bytes.len() as u64;
        if PENDING.fetch_add(n, Relaxed) + n > queue_bytes() {
            PENDING.fetch_sub(n, Relaxed);
            DROPPED.fetch_add(1, Relaxed);
            return None;
        }
        Some(Kept(bytes.to_vec()))
    }

    pub(crate) fn put(self, bytes: Kept) {
        let Some(store) = STORE.get() else { return };
        let entry = Entry {
            key: self.key,
            path: self.file.path.clone(),
            bytes,
        };
        store
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(entry);
        store.wake.notify_one();
    }

    pub(crate) fn checked(&self, request: &Request, stored: &[u8], decoded: Option<&[u8]>) {
        CHECKED.fetch_add(1, Relaxed);
        if decoded == Some(stored) {
            return;
        }
        let n = DIFFERENT.fetch_add(1, Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            let first = decoded.map(|d| d.iter().zip(stored).position(|(a, b)| a != b));
            tracing::warn!(
                mismatches = n,
                path = &*self.file.path,
                offset = request.offset,
                source_size = request.source_size,
                destination_size = request.destination_size,
                options = format_args!("{:#x}", request.options),
                stored = stored.len(),
                decoded = ?decoded.map(<[u8]>::len),
                first_difference = ?first,
                "dstorage store: a stored result differs from its decode"
            );
        }
    }
}

#[cfg(test)]
pub(in crate::Runtime::Modules::DirectStorage::Store) mod Tests {
    use super::*;

    #[test]
    fn queue_bytes_scales_with_host_ram() {
        const GIB: u64 = 1 << 30;
        assert_eq!(queue_bytes_for_ram(16 * GIB), 64 << 20);
        assert_eq!(queue_bytes_for_ram(19 * GIB), 64 << 20);
        assert_eq!(queue_bytes_for_ram(20 * GIB), 128 << 20);
        assert_eq!(queue_bytes_for_ram(32 * GIB), 128 << 20);
        assert_eq!(queue_bytes_for_ram(43 * GIB), 128 << 20);
        assert_eq!(queue_bytes_for_ram(44 * GIB), 256 << 20);
        assert_eq!(queue_bytes_for_ram(64 * GIB), 256 << 20);
        assert_eq!(queue_bytes_for_ram(0), 256 << 20);
    }
}
