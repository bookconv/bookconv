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

/// No dictionary phrase legitimately expands beyond this.
const MAX_PHRASE: usize = 1 << 20;
/// Total memory the expanded dictionary may use. Real dictionaries expand to
/// well under a megabyte.
const MAX_DICTIONARY: usize = 64 << 20;

/// One dictionary phrase. Phrases point into the CDIC records instead of
/// copying them, so a table of many offsets to the same bytes costs nothing.
enum Phrase {
    /// Literal text: bytes `start..end` of CDIC record `cdic`.
    Literal { cdic: usize, start: usize, end: usize },
    /// Compressed text at the same kind of location, not yet expanded.
    Packed { cdic: usize, start: usize, end: usize },
    /// Being expanded right now (seeing it again means the dictionary loops).
    Expanding,
    Expanded(Vec<u8>),
}

pub struct HuffCdic {
    dict1: Vec<(u32, bool, u64)>,
    mincode: [u64; 33],
    maxcode: [u64; 33],
    cdics: Vec<Vec<u8>>,
    dictionary: Vec<Phrase>,
    expanded_total: usize,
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
            cdics: Vec::new(),
            dictionary: Vec::new(),
            expanded_total: 0,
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
            if end > cdic.len() {
                bail!("compressed text dictionary (CDIC) is corrupt");
            }
            let cdic = self.cdics.len();
            self.dictionary.push(if blen & 0x8000 != 0 {
                Phrase::Literal { cdic, start, end }
            } else {
                Phrase::Packed { cdic, start, end }
            });
        }
        self.cdics.push(cdic.to_vec());
        Ok(())
    }

    /// Bytes held for the dictionary: the CDIC records plus expanded phrases.
    #[cfg(test)]
    fn retained_bytes(&self) -> usize {
        self.cdics.iter().map(Vec::len).sum::<usize>() + self.expanded_total
    }

    /// Decompress one text record, appending to `out`. `limit` is the most
    /// this one record may add; the caller also enforces a whole-book budget.
    pub fn unpack(&mut self, data: &[u8], out: &mut Vec<u8>, limit: usize) -> Result<()> {
        self.unpack_depth(data, out, 0, limit)
    }

    fn unpack_depth(
        &mut self,
        data: &[u8],
        out: &mut Vec<u8>,
        depth: u32,
        limit: usize,
    ) -> Result<()> {
        if depth > 32 {
            bail!("compressed text is corrupt (dictionary loop)");
        }
        let start_len = out.len();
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
            if let Phrase::Packed { cdic, start, end } = self.dictionary[r] {
                let raw = self.cdics[cdic][start..end].to_vec();
                self.dictionary[r] = Phrase::Expanding;
                let mut expanded = Vec::new();
                self.unpack_depth(&raw, &mut expanded, depth + 1, MAX_PHRASE)?;
                self.expanded_total += expanded.len();
                if self.expanded_total > MAX_DICTIONARY {
                    bail!("compressed text dictionary is corrupt (it expands without limit)");
                }
                self.dictionary[r] = Phrase::Expanded(expanded);
            }
            match &self.dictionary[r] {
                Phrase::Literal { cdic, start, end } => {
                    out.extend_from_slice(&self.cdics[*cdic][*start..*end])
                }
                Phrase::Expanded(bytes) => out.extend_from_slice(bytes),
                Phrase::Expanding => bail!("compressed text is corrupt (dictionary loop)"),
                Phrase::Packed { .. } => unreachable!("packed phrases are expanded above"),
            }
            if out.len() - start_len > limit {
                bail!("compressed text is corrupt (it expands beyond what the format allows)");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn palmdoc_literals_backrefs_and_space_pairs() {
        // "abc", then copy 3 bytes from 3 back, then space+'a', then a 2-byte literal run.
        let data = [b'a', b'b', b'c', 0x80, 0x18, 0xe1, 2, 0xc3, 0xa9];
        let mut out = Vec::new();
        palmdoc(&data, &mut out);
        assert_eq!(out, b"abcabc a\xc3\xa9");
    }

    /// A HUFF table where every byte is a terminal 8-bit code and code value v
    /// selects dictionary phrase 255 - v.
    fn byte_coded_reader() -> HuffCdic {
        HuffCdic::new(&byte_coded_huff()).unwrap()
    }

    /// The HUFF record for `byte_coded_reader`.
    pub(crate) fn byte_coded_huff() -> Vec<u8> {
        let mut huff = Vec::new();
        huff.extend_from_slice(b"HUFF\x00\x00\x00\x18");
        huff.extend_from_slice(&24u32.to_be_bytes());
        huff.extend_from_slice(&(24u32 + 1024).to_be_bytes());
        huff.extend_from_slice(&[0u8; 8]);
        for _ in 0..256u32 {
            huff.extend_from_slice(&((255u32 << 8) | 0x80 | 8).to_be_bytes());
        }
        for _ in 0..32 {
            huff.extend_from_slice(&0u32.to_be_bytes());
            huff.extend_from_slice(&0xffff_ffffu32.to_be_bytes());
        }
        huff
    }

    /// Phrases given as (bytes, is_literal); a non-literal phrase is itself compressed.
    pub(crate) fn cdic(phrases: &[(Vec<u8>, bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"CDIC\x00\x00\x00\x10");
        out.extend_from_slice(&(phrases.len() as u32).to_be_bytes());
        out.extend_from_slice(&8u32.to_be_bytes());
        let table = 2 * phrases.len();
        let mut body = Vec::new();
        for (bytes, literal) in phrases {
            out.extend_from_slice(&((table + body.len()) as u16).to_be_bytes());
            let flag = if *literal { 0x8000u16 } else { 0 };
            body.extend_from_slice(&(flag | bytes.len() as u16).to_be_bytes());
            body.extend_from_slice(bytes);
        }
        out.extend_from_slice(&body);
        out
    }

    /// Each phrase is two copies of the next, so size doubles per level: 24
    /// levels of a 4-byte literal would be 64 MB. The chain is shorter than the
    /// recursion limit, so only the size cap can stop it.
    #[test]
    fn doubling_dictionary_is_stopped_by_the_size_cap() {
        let levels = 24u32;
        let mut phrases = Vec::new();
        for r in 0..levels {
            if r + 1 < levels {
                let code = (255 - (r + 1)) as u8;
                phrases.push((vec![code, code], false));
            } else {
                phrases.push((b"boom".to_vec(), true));
            }
        }
        let mut reader = byte_coded_reader();
        reader.add_cdic(&cdic(&phrases)).unwrap();
        let mut out = Vec::new();
        let err = reader.unpack(&[255u8], &mut out, 1 << 16).unwrap_err();
        assert!(err.to_string().contains("expands beyond"), "{err}");
        assert!(out.len() <= 2 * MAX_PHRASE);
    }

    /// One byte of input selecting a phrase just under the phrase cap must
    /// still be refused by the per-record limit the caller passes in.
    #[test]
    fn a_single_record_cannot_exceed_its_limit() {
        let big = vec![b'x'; 32_000];
        // Phrase 0 is 30 references to phrase 1 (the 32,000-byte literal): 960,000 bytes.
        let phrases = vec![(vec![254u8; 30], false), (big, true)];
        let mut reader = byte_coded_reader();
        reader.add_cdic(&cdic(&phrases)).unwrap();
        let mut out = Vec::new();
        assert!(reader.unpack(&[255u8], &mut out, 1 << 16).is_err());

        // The same record is fine when the caller allows that much.
        let mut reader = byte_coded_reader();
        reader.add_cdic(&cdic(&phrases)).unwrap();
        let mut out = Vec::new();
        reader.unpack(&[255u8], &mut out, 1 << 20).unwrap();
        assert_eq!(out.len(), 960_000);
    }

    /// A table of thousands of offsets that all point at the same phrase must
    /// not be copied thousands of times.
    #[test]
    fn many_offsets_to_one_phrase_cost_no_extra_memory() {
        let n = 30_000usize;
        let phrase_len = 5_000usize;
        let mut record = Vec::new();
        record.extend_from_slice(b"CDIC\x00\x00\x00\x10");
        record.extend_from_slice(&(n as u32).to_be_bytes());
        record.extend_from_slice(&15u32.to_be_bytes());
        let offset = (2 * n) as u16; // every entry points just past the table
        for _ in 0..n {
            record.extend_from_slice(&offset.to_be_bytes());
        }
        record.extend_from_slice(&(0x8000u16 | phrase_len as u16).to_be_bytes());
        record.extend_from_slice(&vec![b'z'; phrase_len]);

        let mut reader = byte_coded_reader();
        reader.add_cdic(&record).unwrap();
        assert_eq!(reader.dictionary.len(), n);
        // One copy of the record, not 30,000 copies of the phrase (150 MB).
        assert!(reader.retained_bytes() < 2 * record.len(), "{}", reader.retained_bytes());
        let mut out = Vec::new();
        reader.unpack(&[255u8], &mut out, 1 << 16).unwrap();
        assert_eq!(out.len(), phrase_len);
    }

    #[test]
    fn a_phrase_that_refers_to_itself_is_refused() {
        // Phrase 0 is compressed and decodes to a reference to phrase 0.
        let mut reader = byte_coded_reader();
        reader.add_cdic(&cdic(&[(vec![255u8], false)])).unwrap();
        let mut out = Vec::new();
        let err = reader.unpack(&[255u8], &mut out, 1 << 16).unwrap_err();
        assert!(err.to_string().contains("loop"), "{err}");
    }

    #[test]
    fn palmdoc_survives_garbage() {
        let mut out = Vec::new();
        palmdoc(&[0x80], &mut out);
        palmdoc(&[0xbf, 0xff, 8, 1], &mut out);
        assert!(out.len() < 16);
    }
}
