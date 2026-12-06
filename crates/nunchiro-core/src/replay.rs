//! Bounded 1 MiB byte replay window: keeps the newest 32 KiB hot uncompressed and compresses older 32 KiB chunks in memory.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

pub const REPLAY_BYTES: usize = 1024 * 1024;
pub(crate) const CHUNK_BYTES: usize = 32 * 1024;
const MFLIMIT: usize = 12;
const LASTLITERALS: usize = 5;
const MINMATCH: usize = 4;
const HASH_BITS: usize = 12;
const HASH_SIZE: usize = 1 << HASH_BITS;

fn push_len(out: &mut Vec<u8>, mut extra: usize) {
    while extra >= 255 {
        out.push(255);
        extra -= 255;
    }
    out.push(extra as u8);
}

fn emit_seq(out: &mut Vec<u8>, lits: &[u8], matched: Option<(u16, usize)>) {
    let lit_low = lits.len().min(15) as u8;
    let ml_code = matched.map_or(0, |(_, len)| len - MINMATCH);
    let ml_low = matched.map_or(0, |_| ml_code.min(15) as u8);
    out.push((lit_low << 4) | ml_low);
    if lits.len() >= 15 {
        push_len(out, lits.len() - 15);
    }
    out.extend_from_slice(lits);
    if let Some((offset, _)) = matched {
        out.extend_from_slice(&offset.to_le_bytes());
        if ml_code >= 15 {
            push_len(out, ml_code - 15);
        }
    }
}

pub(crate) fn lz4_compress(src: &[u8]) -> Vec<u8> {
    if src.is_empty() {
        return Vec::new();
    }
    assert!(src.len() <= CHUNK_BYTES);
    let mut out = Vec::with_capacity(src.len() / 2 + 16);
    let mut table = [u16::MAX; HASH_SIZE];
    let mut anchor = 0usize;
    let mut ip = 0usize;
    let mflimit = src.len().saturating_sub(MFLIMIT);
    let match_limit = src.len().saturating_sub(LASTLITERALS);
    while ip < mflimit {
        let seq = u32::from_le_bytes([src[ip], src[ip + 1], src[ip + 2], src[ip + 3]]);
        let h = (seq.wrapping_mul(2_654_435_761) >> (32 - HASH_BITS)) as usize;
        let cand = table[h];
        table[h] = ip as u16;
        if cand == u16::MAX {
            ip += 1;
            continue;
        }
        let mut m = cand as usize;
        if src[m..m + MINMATCH] != src[ip..ip + MINMATCH] {
            ip += 1;
            continue;
        }
        while ip > anchor && m > 0 && src[ip - 1] == src[m - 1] {
            ip -= 1;
            m -= 1;
        }
        let mut len = MINMATCH;
        while ip + len < match_limit && src[m + len] == src[ip + len] {
            len += 1;
        }
        emit_seq(&mut out, &src[anchor..ip], Some(((ip - m) as u16, len)));
        ip += len;
        anchor = ip;
    }
    emit_seq(&mut out, &src[anchor..], None);
    out
}

fn read_ext(src: &[u8], i: &mut usize, base: usize) -> usize {
    let mut len = base;
    if base == 15 {
        loop {
            let b = src[*i];
            *i += 1;
            len += b as usize;
            if b != 255 {
                break;
            }
        }
    }
    len
}

pub(crate) fn lz4_decompress(src: &[u8], raw_len: usize) -> Vec<u8> {
    if raw_len == 0 || src.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(raw_len);
    let mut i = 0usize;
    while i < src.len() {
        let token = src[i];
        i += 1;
        let lit_len = read_ext(src, &mut i, (token >> 4) as usize);
        out.extend_from_slice(&src[i..i + lit_len]);
        i += lit_len;
        if i == src.len() {
            break;
        }
        let offset = u16::from_le_bytes([src[i], src[i + 1]]) as usize;
        i += 2;
        assert!(offset > 0 && offset <= out.len(), "invalid lz4 offset");
        let match_len = read_ext(src, &mut i, (token & 0x0F) as usize) + MINMATCH;
        if offset >= match_len {
            let prev = out.len();
            let start = prev - offset;
            out.resize(prev + match_len, 0);
            out.copy_within(start..start + match_len, prev);
        } else {
            for _ in 0..match_len {
                let b = out[out.len() - offset];
                out.push(b);
            }
        }
    }
    out
}

struct ColdChunk {
    raw_len: usize,
    skip: usize,
    compressed: bool,
    data: Box<[u8]>,
}
impl ColdChunk {
    fn from_slice(raw: &[u8]) -> Self {
        let comp = lz4_compress(raw);
        if comp.len() < raw.len() {
            Self {
                raw_len: raw.len(),
                skip: 0,
                compressed: true,
                data: comp.into_boxed_slice(),
            }
        } else {
            Self {
                raw_len: raw.len(),
                skip: 0,
                compressed: false,
                data: raw.to_vec().into_boxed_slice(),
            }
        }
    }
    fn live_len(&self) -> usize {
        self.raw_len - self.skip
    }
    fn drop_prefix(&mut self, n: usize) {
        self.skip += n;
        if !self.compressed && self.skip > 0 {
            self.data = self.data[self.skip..].to_vec().into_boxed_slice();
            self.raw_len -= self.skip;
            self.skip = 0;
        }
    }
    fn copy_range(&self, dst: &mut Vec<u8>, live_offset: usize, take: usize) {
        let start = self.skip + live_offset;
        if !self.compressed {
            dst.extend_from_slice(&self.data[start..start + take]);
        } else {
            let raw = lz4_decompress(&self.data, self.raw_len);
            dst.extend_from_slice(&raw[start..start + take]);
        }
    }
}

/// v1a-27: see `Pty::tail`.
pub struct Tail(pub(crate) Arc<Mutex<Replay>>);
impl Tail {
    pub fn end(&self) -> u64 {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).end
    }
}

#[derive(Default)]
pub(crate) struct Replay {
    cold: VecDeque<ColdChunk>,
    cold_live: usize,
    // Keep up to `CHUNK_BYTES` uncompressed in a bounded buffer so live reads avoid decompression.
    hot: Vec<u8>,
    pub(crate) end: u64,
}
impl Replay {
    fn len(&self) -> usize {
        self.cold_live + self.hot.len()
    }
    #[cfg(test)]
    pub(crate) fn memory_bytes(&self) -> usize {
        self.hot.capacity() + self.cold.iter().map(|c| c.data.len()).sum::<usize>()
    }
    fn trim(&mut self) {
        let mut excess = self.len().saturating_sub(REPLAY_BYTES);
        while excess > 0 {
            let Some(front) = self.cold.front_mut() else {
                break;
            };
            let live = front.live_len();
            if live <= excess {
                excess -= live;
                self.cold_live -= live;
                self.cold.pop_front();
            } else {
                front.drop_prefix(excess);
                self.cold_live -= excess;
                excess = 0;
            }
        }
    }
    pub(crate) fn push(&mut self, data: &[u8]) {
        self.end += data.len() as u64;
        if data.is_empty() {
            return;
        }
        let mut slice = &data[data.len().saturating_sub(REPLAY_BYTES)..];
        if slice.len() == REPLAY_BYTES {
            self.cold.clear();
            self.cold_live = 0;
            self.hot.clear();
            while slice.len() > CHUNK_BYTES {
                self.cold
                    .push_back(ColdChunk::from_slice(&slice[..CHUNK_BYTES]));
                self.cold_live += CHUNK_BYTES;
                slice = &slice[CHUNK_BYTES..];
            }
            if self.hot.capacity() < CHUNK_BYTES {
                self.hot.reserve_exact(CHUNK_BYTES - self.hot.len());
            }
            self.hot.extend_from_slice(slice);
            return;
        }
        if self.hot.capacity() < CHUNK_BYTES {
            self.hot.reserve_exact(CHUNK_BYTES - self.hot.len());
        }
        while self.hot.len() + slice.len() > CHUNK_BYTES {
            if self.hot.is_empty() && slice.len() >= CHUNK_BYTES {
                self.cold
                    .push_back(ColdChunk::from_slice(&slice[..CHUNK_BYTES]));
                self.cold_live += CHUNK_BYTES;
                slice = &slice[CHUNK_BYTES..];
            } else {
                let need = CHUNK_BYTES - self.hot.len();
                self.hot.extend_from_slice(&slice[..need]);
                self.cold.push_back(ColdChunk::from_slice(&self.hot));
                self.cold_live += CHUNK_BYTES;
                self.hot.clear();
                slice = &slice[need..];
            }
        }
        self.hot.extend_from_slice(slice);
        self.trim();
    }
    /// V2-1b: the ring's bytes and end cursor, as a holder hands them to a reattaching core.
    pub(crate) fn parts(&self) -> (Vec<u8>, u64) {
        let mut out = Vec::with_capacity(self.len());
        for chunk in &self.cold {
            chunk.copy_range(&mut out, 0, chunk.live_len());
        }
        out.extend_from_slice(&self.hot);
        (out, self.end)
    }
    pub(crate) fn from_parts(bytes: Vec<u8>, end: u64) -> Self {
        let mut replay = Self::default();
        replay.push(&bytes);
        replay.end = end;
        replay
    }
    pub(crate) fn read_at_most(&self, after: u64, max: usize) -> Result<crate::api::Reply, String> {
        if after > self.end {
            return Err("output cursor is ahead of session".into());
        }
        let first = self.end - self.len() as u64;
        let start = after.max(first);
        let mut remaining = ((self.end - start) as usize).min(max);
        let mut data = Vec::with_capacity(remaining);
        let hot_start = self.end - self.hot.len() as u64;
        if start < hot_start && remaining > 0 {
            let mut pos = first;
            for chunk in &self.cold {
                if remaining == 0 {
                    break;
                }
                let live = chunk.live_len() as u64;
                let chunk_end = pos + live;
                if chunk_end > start {
                    let live_offset = start.saturating_sub(pos) as usize;
                    let avail = chunk.live_len() - live_offset;
                    let take = avail.min(remaining);
                    chunk.copy_range(&mut data, live_offset, take);
                    remaining -= take;
                }
                pos = chunk_end;
            }
        }
        if remaining > 0 {
            let hot_off = start.saturating_sub(hot_start) as usize;
            let take = (self.hot.len() - hot_off).min(remaining);
            data.extend_from_slice(&self.hot[hot_off..hot_off + take]);
        }
        Ok(crate::api::Reply::Output {
            data,
            start,
            end: self.end,
            truncated: after < first,
        })
    }
}

/// v1a-40: a stopped session's replay restored from its scrollback file.
pub struct Saved(Arc<Mutex<Replay>>);
impl Saved {
    pub fn new(bytes: Vec<u8>) -> Self {
        // The file keeps no cursor: a full window had older output dropped, so it starts one byte in and a read
        // from 0 reports `truncated`. shortcut: output of exactly REPLAY_BYTES with nothing dropped reads as
        // truncated too; store the end cursor if a client ever needs cursors stable across a restart.
        let dropped = (bytes.len() >= REPLAY_BYTES) as u64;
        let mut replay = Replay::default();
        replay.push(&bytes);
        replay.end = bytes.len().min(REPLAY_BYTES) as u64 + dropped;
        Self(Arc::new(Mutex::new(replay)))
    }
    pub fn read(&self, after: u64) -> Result<crate::api::Reply, String> {
        let r = self.0.lock().unwrap_or_else(|e| e.into_inner());
        r.read_at_most(after, usize::MAX)
    }
    pub fn tail(&self) -> Tail {
        Tail(self.0.clone())
    }
    pub fn bytes(&self) -> Vec<u8> {
        let r = self.0.lock().unwrap_or_else(|e| e.into_inner());
        r.parts().0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ansi_sample(bytes: usize) -> Vec<u8> {
        let frame = b"\x1b[38;5;244m\xe2\x9d\xaf reply ok #12\x1b[0m\r\n\
            \x1b[2K\x1b[1G\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\
            \xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\r\n\
            ok\r\n  Haiku 5.5 | 0 tokens\r\n";
        let mut out = Vec::with_capacity(bytes);
        let mut k = 0usize;
        while out.len() < bytes {
            out.extend_from_slice(frame);
            out.extend_from_slice(format!("[turn {k:04}]\r\n").as_bytes());
            k += 1;
        }
        out.truncate(bytes);
        out
    }

    fn lcg(bytes: usize) -> Vec<u8> {
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        (0..bytes)
            .map(|_| {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (s >> 56) as u8
            })
            .collect()
    }

    #[test]
    fn lz4_roundtrip_edges() {
        for raw in [
            vec![],
            vec![42],
            b"abcd".to_vec(),
            b"aaaaaaaaaaaaa".to_vec(),
            vec![b'x'; CHUNK_BYTES],
            ansi_sample(CHUNK_BYTES),
            lcg(CHUNK_BYTES),
        ] {
            let comp = lz4_compress(&raw);
            let back = lz4_decompress(&comp, raw.len());
            assert_eq!(back, raw, "roundtrip failed for len {}", raw.len());
        }
    }

    #[test]
    fn full_tui_replay_compresses_well_below_bound() {
        let mut replay = Replay::default();
        let sample = ansi_sample(REPLAY_BYTES + 123_456);
        for chunk in sample.chunks(4096) {
            replay.push(chunk);
        }
        let mem = replay.memory_bytes();
        assert!(
            mem <= 160 * 1024,
            "expected compressed 1 MiB TUI replay <= 160 KiB, got {mem} bytes"
        );
        let (parts, end) = replay.parts();
        assert_eq!(end, sample.len() as u64);
        assert_eq!(parts, sample[sample.len() - REPLAY_BYTES..]);
    }

    #[test]
    fn incompressible_replay_respects_bound_and_slice_trim() {
        let mut replay = Replay::default();
        let noise = lcg(REPLAY_BYTES + CHUNK_BYTES + 500);
        for chunk in noise.chunks(7777) {
            replay.push(chunk);
        }
        assert!(replay.memory_bytes() <= REPLAY_BYTES + CHUNK_BYTES);
        let (parts, end) = replay.parts();
        assert_eq!(end, noise.len() as u64);
        assert_eq!(parts, noise[noise.len() - REPLAY_BYTES..]);
    }

    #[test]
    fn read_at_most_matches_exact_ranges_across_trimmed_cold_and_hot() {
        let mut replay = Replay::default();
        let data = ansi_sample(REPLAY_BYTES + CHUNK_BYTES + 12345);
        for chunk in data.chunks(1500) {
            replay.push(chunk);
        }
        let first = (data.len() - REPLAY_BYTES) as u64;
        let expected = &data[data.len() - REPLAY_BYTES..];

        assert!(replay.read_at_most(data.len() as u64 + 1, 10).is_err());

        for (after, max) in [
            (0, usize::MAX),
            (first, 100),
            (first + 100, CHUNK_BYTES + 50),
            (data.len() as u64 - 5000, 10000),
            (data.len() as u64, 100),
        ] {
            let crate::api::Reply::Output {
                data: got,
                start,
                end,
                truncated,
            } = replay.read_at_most(after, max).unwrap()
            else {
                panic!()
            };
            assert_eq!(truncated, after < first);
            assert_eq!(start, after.max(first));
            assert_eq!(end, data.len() as u64);
            let rel = (start - first) as usize;
            let want_end = (rel + max).min(expected.len());
            assert_eq!(got, &expected[rel..want_end], "after={after} max={max}");
        }
    }

    #[test]
    fn from_parts_and_saved_preserve_cursors() {
        let sample = ansi_sample(CHUNK_BYTES * 3 + 777);
        let r = Replay::from_parts(sample.clone(), sample.len() as u64);
        assert_eq!(r.parts(), (sample.clone(), sample.len() as u64));

        let saved_short = Saved::new(sample.clone());
        assert_eq!(saved_short.bytes(), sample);
        let crate::api::Reply::Output { truncated, .. } = saved_short.read(0).unwrap() else {
            panic!()
        };
        assert!(!truncated);

        let full = ansi_sample(REPLAY_BYTES);
        let saved_full = Saved::new(full.clone());
        assert_eq!(saved_full.bytes(), full);
        let crate::api::Reply::Output {
            truncated,
            start,
            end,
            ..
        } = saved_full.read(0).unwrap()
        else {
            panic!()
        };
        assert!(truncated);
        assert_eq!((start, end), (1, REPLAY_BYTES as u64 + 1));
    }
}
