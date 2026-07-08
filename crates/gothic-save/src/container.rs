use crate::error::Error;
use crate::limits::MAX_SAVE_SIZE;
use crate::limits::MAX_DECOMPRESSED_PAYLOAD;
use crate::limits::CHUNK_SIZE;
use crate::oodle::Oodle;
use crate::Result;


pub const MAGIC_NUMBER: [u8; 4] = [0xc1, 0x83, 0x2a, 0x9e]; // "Oodle"

pub struct Container {
    /// Full original container data bytes
    data: Vec<u8>,

    /// Byte offset of the ASCII "Oodle" marker
    oo_str: usize,

    /// Total uncompressed size from header
    total: i64,

    /// Byte offset where the chunk table starts
    rec0: usize,

    /// *compressed* and *uncompressed* sizes per chunk
    recs: Vec<(i64, i64)>,

    /// Byte offset where the compressed chunks start
    data_start: usize,

    /// Start of trailer first byte
    data_end: usize,
}

impl Container {
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() > MAX_SAVE_SIZE {
            return Err(Error::InvalidFormat(format!(
                "save file size {} exceeds limit {}",
                data.len(),
                MAX_SAVE_SIZE,
            )));
        }

        let oo_str = data
            .windows(5)
            .position(|w| w == b"Oodle")
            .ok_or_else(|| Error::InvalidFormat("Oodle header missing".into()))?;

        let oo_magic = oo_str + 6;

        if oo_magic + 4 > data.len() || &data[oo_magic..oo_magic + 4] != MAGIC_NUMBER {
            return Err(Error::InvalidFormat("...magic mismatch".into()));
        }

        let total_off = oo_str.checked_sub(12).ok_or_else(|| Error::InvalidFormat("total offset is out of bounds".into()))?;
        let total = i64::from_le_bytes(data[total_off..total_off + 8].try_into().unwrap());

        if total < 0 {
            return Err(Error::InvalidFormat("total size is negative".into()));
        }

        if total as usize > MAX_DECOMPRESSED_PAYLOAD {
            return Err(Error::DecompressedTooLarge { size: total as usize, limit: MAX_DECOMPRESSED_PAYLOAD });
        }

        let total_bytes = total.to_le_bytes();
        let copy2 = data[oo_magic..]
            .windows(8)
            .position(|w| w == total_bytes)
            .map(|i| oo_magic + i)
            .ok_or_else(|| Error::InvalidFormat("save header inconsistent".into()))?;
        let rec0 = copy2 + 8;
        let total_usize = total as usize;
        let n_full = total_usize / CHUNK_SIZE;
        let rem = total_usize % CHUNK_SIZE;
        let n_chunks = n_full + if rem > 0 { 1 } else { 0 };
        let mut recs = Vec::with_capacity(n_chunks);
        let mut p = rec0;

        for _ in 0..n_chunks {
            if p + 16 > data.len() {
                return Err(Error::InvalidFormat("chunk table overflows file".into()));
            }

            let clen = Self::read_i64(&data, p)?;
            let ulen = Self::read_i64(&data, p + 8)?;

            if clen < 0 || ulen < 0 || ulen as usize > CHUNK_SIZE {
                return Err(Error::InvalidFormat("invalid chunk size".into()));
            }

            recs.push((clen, ulen));
            p += 16;
        }

        let data_start = p;
        let comp_total: i64 = recs.iter().map(|(c, _)| c).sum();
        let data_end = data_start
            .checked_add(comp_total as usize)
            .ok_or_else(|| Error::InvalidFormat("data end is out of bounds".into()))?;
        if data_end > data.len() {
            return Err(Error::InvalidFormat("compressed data overflows file".into()));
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

    pub fn decompress_payload(container: &Container, oodle: &Oodle) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(container.total as usize);
        let mut o = container.data_start;
    
        for (clen, ulen) in &container.recs {
            let clen = *clen as usize;
            let ulen = *ulen as usize;
            let end = o.checked_add(clen).ok_or_else(|| Error::InvalidFormat("chunk out of bounds".into()))?;
            if end > container.data.len() {
                return Err(Error::InvalidFormat("chunk out of bounds".into()));
            }
            let piece = oodle.decompress(&container.data[o..end], ulen)?;
            out.extend_from_slice(&piece);
            o = end;
        }
    
        if out.len() != container.total as usize {
            return Err(Error::InvalidFormat("decompressed size mismatch".into()));
        }
        Ok(out)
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