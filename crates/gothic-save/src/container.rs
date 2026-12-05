use std::path::Path;

use crate::Result;
use crate::error::Error;
use crate::gvas;
use crate::limits::{CHUNK_SIZE, MAX_COMPRESSED_PAYLOAD, MAX_DECOMPRESSED_PAYLOAD};
use crate::oodle::Oodle;

pub const MAGIC_NUMBER: [u8; 4] = [0xc1, 0x83, 0x2a, 0x9e];

/// Header offset of the u32 "end of compressed data" field.
const DATA_END_OFF: usize = 5;

pub struct Container {
    /// Full original container data bytes
    data: Vec<u8>,

    /// Byte offset of the ASCII "Oodle" marker
    oo_str: usize,

    /// Total uncompressed size from header
    total: usize,

    /// Byte offset where the chunk table starts
    rec0: usize,

    /// *compressed* and *uncompressed* sizes per chunk
    recs: Vec<(usize, usize)>,

    /// Byte offset where the compressed chunks start
    data_start: usize,

    /// Start of trailer first byte
    data_end: usize,
}

impl Container {
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self> {
        let data = crate::io::read_capped(path.as_ref(), MAX_COMPRESSED_PAYLOAD)?;
        Self::parse(&data)
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() > MAX_COMPRESSED_PAYLOAD {
            return Err(Error::InvalidFormat(format!(
                "save file size {} exceeds limit {}",
                data.len(),
                MAX_COMPRESSED_PAYLOAD,
            )));
        }

        let oo_str = data
            .windows(5)
            .position(|w| w == b"Oodle")
            .ok_or_else(|| Error::InvalidFormat("Oodle header missing".into()))?;

        let oo_magic = oo_str + 6;
        if data.get(oo_magic..oo_magic + 4) != Some(&MAGIC_NUMBER[..]) {
            return Err(Error::InvalidFormat("Oodle magic mismatch".into()));
        }

        let total_off = oo_str
            .checked_sub(12)
            .ok_or_else(|| Error::InvalidFormat("total offset is out of bounds".into()))?;
        let total = Self::read_i64(data, total_off)?;
        let total = usize::try_from(total)
            .map_err(|_| Error::InvalidFormat("total size is negative".into()))?;
        if total > MAX_DECOMPRESSED_PAYLOAD {
            return Err(Error::DecompressedTooLarge {
                size: total,
                limit: MAX_DECOMPRESSED_PAYLOAD,
            });
        }

        let total_bytes = (total as i64).to_le_bytes();
        let copy2 = data[oo_magic..]
            .windows(8)
            .position(|w| w == total_bytes)
            .map(|i| oo_magic + i)
            .ok_or_else(|| Error::InvalidFormat("save header inconsistent".into()))?;
        let rec0 = copy2 + 8;

        let n_chunks = total.div_ceil(CHUNK_SIZE);
        let mut recs = Vec::with_capacity(n_chunks);
        let mut comp_total: usize = 0;
        let mut p = rec0;

        for _ in 0..n_chunks {
            let clen = Self::read_i64(data, p)?;
            let ulen = Self::read_i64(data, p + 8)?;

            let clen = usize::try_from(clen)
                .ok()
                .filter(|&c| c <= data.len())
                .ok_or_else(|| Error::InvalidFormat("invalid chunk size".into()))?;
            let ulen = usize::try_from(ulen)
                .ok()
                .filter(|&u| u <= CHUNK_SIZE)
                .ok_or_else(|| Error::InvalidFormat("invalid chunk size".into()))?;

            comp_total = comp_total
                .checked_add(clen)
                .ok_or_else(|| Error::InvalidFormat("compressed size overflows".into()))?;
            recs.push((clen, ulen));
            p += 16;
        }

        let data_start = p;
        let data_end = data_start
            .checked_add(comp_total)
            .ok_or_else(|| Error::InvalidFormat("data end is out of bounds".into()))?;
        if data_end > data.len() {
            return Err(Error::InvalidFormat(
                "compressed data overflows file".into(),
            ));
        }

        Ok(Self {
            data: data.to_vec(),
            oo_str,
            total,
            rec0,
            recs,
            data_start,
            data_end,
        })
    }

    pub fn file_len(&self) -> usize {
        self.data.len()
    }

    pub fn total(&self) -> usize {
        self.total
    }

    pub fn chunk_count(&self) -> usize {
        self.recs.len()
    }

    pub fn trailer(&self) -> &[u8] {
        &self.data[self.data_end..]
    }

    /// Best-effort label from the plaintext header's `m_SlotName`. Upstream reads at a
    /// fixed offset that is 5 bytes early for current saves; this walks the tag instead.
    pub fn slot_name(&self) -> Option<String> {
        let h = &self.data[..self.data_start];
        let name_at = gvas::find(h, b"\x0b\x00\x00\x00m_SlotName\x00", 0, h.len())?;
        let (_, o2) = gvas::fstr(h, name_at).ok()?;
        let (root, o3) = gvas::typename(h, o2).ok()?;
        if root != "StrProperty" {
            return None;
        }
        let (vstart, _, _) = gvas::value_end(h, o3, &root).ok()?;
        let (s, _) = gvas::fstr(h, vstart).ok()?;
        (!s.is_empty()).then_some(s)
    }

    pub fn decompress_payload(&self, oodle: &Oodle) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.total);
        let mut o = self.data_start;

        for &(clen, ulen) in &self.recs {
            let end = o
                .checked_add(clen)
                .ok_or_else(|| Error::InvalidFormat("chunk out of bounds".into()))?;
            let piece = self
                .data
                .get(o..end)
                .ok_or_else(|| Error::InvalidFormat("chunk out of bounds".into()))?;
            out.extend_from_slice(&oodle.decompress(piece, ulen)?);
            o = end;
        }

        if out.len() != self.total {
            return Err(Error::InvalidFormat("decompressed size mismatch".into()));
        }
        Ok(out)
    }

    /// Recompresses `payload` into a new save, keeping this container's header and trailer.
    pub fn rebuild(&self, oodle: &Oodle, payload: &[u8]) -> Result<Vec<u8>> {
        // An empty payload writes total == compressed total == 0, and parse then finds
        // the wrong copy of the total. Python has the same flaw.
        if payload.is_empty() {
            return Err(Error::Rebuild("payload is empty".into()));
        }
        if payload.len() > MAX_DECOMPRESSED_PAYLOAD {
            return Err(Error::DecompressedTooLarge {
                size: payload.len(),
                limit: MAX_DECOMPRESSED_PAYLOAD,
            });
        }

        let mut recs = Vec::with_capacity(payload.len().div_ceil(CHUNK_SIZE));
        let mut blob = Vec::new();
        for raw in payload.chunks(CHUNK_SIZE) {
            let comp = oodle.compress(raw)?;
            if comp.len() >= raw.len() {
                return Err(Error::Rebuild("chunk failed to compress".into()));
            }
            recs.push((comp.len(), raw.len()));
            blob.extend_from_slice(&comp);
        }

        let mut out = self.rebuild_header(&recs, payload.len())?;
        out.extend_from_slice(&blob);
        out.extend_from_slice(self.trailer());
        Ok(out)
    }

    /// Header plus chunk table for `recs`, with the 4 size fields rewritten.
    fn rebuild_header(&self, recs: &[(usize, usize)], new_total: usize) -> Result<Vec<u8>> {
        let sumcomp: usize = recs.iter().map(|&(c, _)| c).sum();
        let table_len = recs.len() * 16;
        let data_end = u32::try_from(self.rec0 + table_len + sumcomp)
            .map_err(|_| Error::Rebuild("data end offset does not fit u32".into()))?;
        let comp_total_off = self
            .rec0
            .checked_sub(16)
            .ok_or_else(|| Error::Rebuild("compressed total offset out of bounds".into()))?;

        let mut head = self.data[..self.rec0].to_vec();
        Self::write_at(&mut head, DATA_END_OFF, &data_end.to_le_bytes())?;
        Self::write_at(
            &mut head,
            self.oo_str - 12,
            &(new_total as i64).to_le_bytes(),
        )?;
        Self::write_at(&mut head, self.rec0 - 8, &(new_total as i64).to_le_bytes())?;
        Self::write_at(&mut head, comp_total_off, &(sumcomp as i64).to_le_bytes())?;

        head.reserve(table_len);
        for &(c, u) in recs {
            head.extend_from_slice(&(c as i64).to_le_bytes());
            head.extend_from_slice(&(u as i64).to_le_bytes());
        }
        Ok(head)
    }

    fn write_at(buf: &mut [u8], offset: usize, bytes: &[u8]) -> Result<()> {
        let end = offset
            .checked_add(bytes.len())
            .ok_or_else(|| Error::Rebuild("header field offset overflow".into()))?;
        buf.get_mut(offset..end)
            .ok_or_else(|| Error::Rebuild("header field out of bounds".into()))?
            .copy_from_slice(bytes);
        Ok(())
    }

    fn read_i64(data: &[u8], offset: usize) -> Result<i64> {
        let end = offset
            .checked_add(8)
            .ok_or_else(|| Error::InvalidFormat("i64 read offset overflow".into()))?;
        let bytes = data
            .get(offset..end)
            .ok_or_else(|| Error::InvalidFormat("i64 read out of bounds".into()))?;
        let arr: [u8; 8] = bytes
            .try_into()
            .map_err(|_| Error::InvalidFormat("invalid i64 byte width".into()))?;
        Ok(i64::from_le_bytes(arr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Layout: data_end u32 @5, total @9, "Oodle" @21, magic @27,
    // compressed total @31, total copy @39, chunk table @47.
    const OO_STR: usize = 21;
    const REC0: usize = 47;

    fn fake(total: i64, recs: &[(i64, i64)], blobs: &[u8], trailer: &[u8]) -> Vec<u8> {
        let sumcomp = recs.iter().fold(0i64, |acc, r| acc.wrapping_add(r.0));
        let mut d = b"GSAV\0\0\0\0\0".to_vec();
        d.extend_from_slice(&total.to_le_bytes());
        d.extend_from_slice(&[0; 4]);
        d.extend_from_slice(b"Oodle\0");
        d.extend_from_slice(&MAGIC_NUMBER);
        d.extend_from_slice(&sumcomp.to_le_bytes());
        d.extend_from_slice(&total.to_le_bytes());
        for &(c, u) in recs {
            d.extend_from_slice(&c.to_le_bytes());
            d.extend_from_slice(&u.to_le_bytes());
        }
        d.extend_from_slice(blobs);
        d.extend_from_slice(trailer);
        d
    }

    fn err_text(data: &[u8]) -> String {
        match Container::parse(data) {
            Ok(_) => panic!("expected parse to fail"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn parses_layout() {
        let data = fake(100, &[(3, 100)], b"abc", b"TRAILER");
        let c = Container::parse(&data).unwrap();
        assert_eq!(c.oo_str, OO_STR);
        assert_eq!(c.rec0, REC0);
        assert_eq!(c.total(), 100);
        assert_eq!(c.chunk_count(), 1);
        assert_eq!(c.data_start, REC0 + 16);
        assert_eq!(c.trailer(), b"TRAILER");
    }

    #[test]
    fn rejects_missing_oodle() {
        assert!(err_text(b"GSAV not a save").contains("Oodle header missing"));
    }

    #[test]
    fn rejects_bad_magic() {
        let mut data = fake(100, &[(3, 100)], b"abc", b"");
        data[OO_STR + 6] ^= 0xff;
        assert!(err_text(&data).contains("magic mismatch"));
    }

    #[test]
    fn rejects_magic_cut_off() {
        let data = fake(100, &[(3, 100)], b"abc", b"");
        assert!(err_text(&data[..OO_STR + 8]).contains("magic mismatch"));
    }

    #[test]
    fn rejects_oodle_too_close_to_start() {
        let mut data = b"Oodle\0".to_vec();
        data.extend_from_slice(&MAGIC_NUMBER);
        assert!(err_text(&data).contains("total offset"));
    }

    #[test]
    fn rejects_negative_total() {
        let data = fake(-1, &[], b"", b"");
        assert!(err_text(&data).contains("negative"));
    }

    #[test]
    fn rejects_oversized_total() {
        let data = fake(MAX_DECOMPRESSED_PAYLOAD as i64 + 1, &[], b"", b"");
        assert!(err_text(&data).contains("exceeds limit"));
    }

    #[test]
    fn rejects_truncated_chunk_table() {
        let data = fake(CHUNK_SIZE as i64 * 2, &[(3, CHUNK_SIZE as i64)], b"", b"");
        assert!(err_text(&data).contains("out of bounds"));
    }

    #[test]
    fn rejects_huge_chunk_without_overflow() {
        let data = fake(
            CHUNK_SIZE as i64 * 2,
            &[(i64::MAX, 1), (i64::MAX, 1)],
            b"",
            b"",
        );
        assert!(err_text(&data).contains("invalid chunk size"));
    }

    #[test]
    fn rejects_oversized_uncompressed_chunk() {
        let data = fake(100, &[(3, CHUNK_SIZE as i64 + 1)], b"abc", b"");
        assert!(err_text(&data).contains("invalid chunk size"));
    }

    #[test]
    fn rejects_chunks_past_end_of_file() {
        let data = fake(100, &[(50, 100)], b"abc", b"");
        assert!(err_text(&data).contains("overflows file"));
    }

    #[test]
    fn rejects_oversized_file() {
        let data = vec![0u8; MAX_COMPRESSED_PAYLOAD + 1];
        assert!(err_text(&data).contains("exceeds limit"));
    }

    #[test]
    fn rebuild_header_rewrites_size_fields() {
        let data = fake(100, &[(3, 100)], b"abc", b"");
        let c = Container::parse(&data).unwrap();
        let recs = [(40, CHUNK_SIZE), (7, 10)];
        let new_total = CHUNK_SIZE + 10;
        let head = c.rebuild_header(&recs, new_total).unwrap();

        let i64_at = |o: usize| i64::from_le_bytes(head[o..o + 8].try_into().unwrap());
        let data_end = u32::from_le_bytes(head[5..9].try_into().unwrap());
        assert_eq!(data_end as usize, REC0 + 32 + 47);
        assert_eq!(i64_at(OO_STR - 12), new_total as i64);
        assert_eq!(i64_at(REC0 - 8), new_total as i64);
        assert_eq!(i64_at(REC0 - 16), 47);
        assert_eq!(head.len(), REC0 + 32);
        assert_eq!(i64_at(REC0), 40);
        assert_eq!(i64_at(REC0 + 8), CHUNK_SIZE as i64);
        assert_eq!(i64_at(REC0 + 16), 7);
        assert_eq!(i64_at(REC0 + 24), 10);
    }

    #[test]
    fn rebuild_header_refuses_data_end_past_u32() {
        let data = fake(100, &[(3, 100)], b"abc", b"");
        let c = Container::parse(&data).unwrap();
        let err = c.rebuild_header(&[(u32::MAX as usize, 1)], 1).unwrap_err();
        assert!(err.to_string().contains("u32"));
    }
}
