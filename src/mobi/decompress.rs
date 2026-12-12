//! PalmDOC (LZ77) and HUFF/CDIC text decompression.

use super::{u16be, u32be};
use anyhow::{bail, Result};

/// Decompress one PalmDOC record, appending to `out`.
pub fn palmdoc(data: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        i += 1;
        match c {
            1..=8 => {
                let end = (i + c as usize).min(data.len());
                out.extend_from_slice(&data[i..end]);
                i = end;
            }
            0 | 9..=0x7f => out.push(c),
            0xc0..=0xff => {
                out.push(b' ');
                out.push(c ^ 0x80);
            }
            0x80..=0xbf => {
                if i >= data.len() {
                    break;
                }
                let pair = ((c as usize) << 8) | data[i] as usize;
                i += 1;
                let dist = (pair >> 3) & 0x7ff;
                let len = (pair & 7) + 3;
                if dist == 0 || dist > out.len() {
                    continue; // corrupt back-reference
                }
                let start = out.len() - dist;
                for k in 0..len {
                    let b = out[start + k];
                    out.push(b);
                }
            }
        }
    }
}

pub struct HuffCdic {
    dict1: Vec<(u32, bool, u64)>,
    mincode: [u64; 33],
    maxcode: [u64; 33],
    dictionary: Vec<(Vec<u8>, bool)>,
}

impl HuffCdic {
    pub fn new(huff: &[u8]) -> Result<Self> {
        if huff.get(0..8) != Some(b"HUFF\x00\x00\x00\x18") {
            bail!("compressed text dictionary (HUFF) is missing or corrupt");
        }
        let off1 = u32be(huff, 8)? as usize;
        let off2 = u32be(huff, 12)? as usize;
        let mut dict1 = Vec::with_capacity(256);
        for i in 0..256 {
            let v = u32be(huff, off1 + 4 * i)?;
            let codelen = v & 0x1f;
            let term = v & 0x80 != 0;
            if codelen == 0 {
                bail!("compressed text dictionary (HUFF) is corrupt");
            }
            let maxcode = (((v >> 8) as u64 + 1) << (32 - codelen)) - 1;
            dict1.push((codelen, term, maxcode));
        }
        let mut mincode = [0u64; 33];
        let mut maxcode = [0u64; 33];
        for len in 1..=32usize {
            let lo = u32be(huff, off2 + 8 * (len - 1))? as u64;
            let hi = u32be(huff, off2 + 8 * (len - 1) + 4)? as u64;
            mincode[len] = lo << (32 - len);
            maxcode[len] = ((hi + 1) << (32 - len)) - 1;
        }
        Ok(HuffCdic {
            dict1,
            mincode,
            maxcode,
            dictionary: Vec::new(),
        })
    }

    pub fn add_cdic(&mut self, cdic: &[u8]) -> Result<()> {
        if cdic.get(0..8) != Some(b"CDIC\x00\x00\x00\x10") {
            bail!("compressed text dictionary (CDIC) is missing or corrupt");
        }
        let phrases = u32be(cdic, 8)? as usize;
        let bits = u32be(cdic, 12)?;
        if bits > 24 {
            bail!("compressed text dictionary (CDIC) is corrupt");
        }
        let n = (1usize << bits).min(phrases.saturating_sub(self.dictionary.len()));
        for i in 0..n {
            let off = u16be(cdic, 16 + 2 * i)? as usize;
            let blen = u16be(cdic, 16 + off)? as usize;
            let start = 18 + off;
            let end = start + (blen & 0x7fff);
            let Some(slice) = cdic.get(start..end) else {
                bail!("compressed text dictionary (CDIC) is corrupt");
            };
            self.dictionary.push((slice.to_vec(), blen & 0x8000 != 0));
        }
        Ok(())
    }

    pub fn unpack(&mut self, data: &[u8], out: &mut Vec<u8>) -> Result<()> {
        self.unpack_depth(data, out, 0)
    }

    fn unpack_depth(&mut self, data: &[u8], out: &mut Vec<u8>, depth: u32) -> Result<()> {
        if depth > 32 {
            bail!("compressed text is corrupt (dictionary loop)");
        }
        let mut bitsleft = data.len() as i64 * 8;
        let mut padded = data.to_vec();
        padded.extend_from_slice(&[0u8; 8]);
        let read = |pos: usize| -> Option<u64> {
            padded
                .get(pos..pos + 8)
                .map(|b| u64::from_be_bytes(b.try_into().unwrap()))
        };
        let mut pos = 0usize;
        let Some(mut x) = read(pos) else { return Ok(()) };
        let mut n: i32 = 32;
        loop {
            if n <= 0 {
                pos += 4;
                match read(pos) {
                    Some(v) => x = v,
                    None => break,
                }
                n += 32;
            }
            let code = (x >> n) & 0xffff_ffff;
            let (mut codelen, term, mut maxcode) = self.dict1[(code >> 24) as usize];
            if !term {
                while code < self.mincode[codelen as usize] {
                    codelen += 1;
                    if codelen > 32 {
                        bail!("compressed text is corrupt");
                    }
                }
                maxcode = self.maxcode[codelen as usize];
            }
            n -= codelen as i32;
            bitsleft -= codelen as i64;
            if bitsleft < 0 {
                break;
            }
            let r = (maxcode.wrapping_sub(code) >> (32 - codelen)) as usize;
            if r >= self.dictionary.len() {
                bail!("compressed text is corrupt");
            }
            if !self.dictionary[r].1 {
                let raw = std::mem::take(&mut self.dictionary[r].0);
                let mut expanded = Vec::new();
                self.unpack_depth(&raw, &mut expanded, depth + 1)?;
                self.dictionary[r] = (expanded, true);
            }
            out.extend_from_slice(&self.dictionary[r].0);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palmdoc_literals_backrefs_and_space_pairs() {
        // "abc", then copy 3 bytes from 3 back, then space+'a', then a 2-byte literal run.
        let data = [b'a', b'b', b'c', 0x80, 0x18, 0xe1, 2, 0xc3, 0xa9];
        let mut out = Vec::new();
        palmdoc(&data, &mut out);
        assert_eq!(out, b"abcabc a\xc3\xa9");
    }

    #[test]
    fn palmdoc_survives_garbage() {
        let mut out = Vec::new();
        palmdoc(&[0x80], &mut out);
        palmdoc(&[0xbf, 0xff, 8, 1], &mut out);
        assert!(out.len() < 16);
    }
}
