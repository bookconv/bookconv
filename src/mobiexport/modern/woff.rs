//! Unwrap web fonts into the sfnt format used by KF8 FONT records.

use flate2::{Decompress, FlushDecompress, Status};
use std::io;

const HEADER: usize = 44;
const WOFF2_HEADER: usize = 48;
const ENTRY: usize = 20;
const SFNT_HEADER: usize = 12;
const SFNT_ENTRY: usize = 16;

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn decompress_brotli(bytes: &[u8], size: usize, limit: usize) -> io::Result<Vec<u8>> {
    use brotli_decompressor::{BrotliDecompressStream, BrotliResult, BrotliState, StandardAlloc};

    if size > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "WOFF2 tables exceed the size limit",
        ));
    }
    let mut output = Vec::new();
    output.try_reserve_exact(size).map_err(io::Error::other)?;
    output.resize(size, 0);
    let mut available_in = bytes.len();
    let mut input_offset = 0;
    let mut available_out = output.len();
    let mut output_offset = 0;
    let mut total_out = 0;
    let mut state = BrotliState::new(
        StandardAlloc::default(),
        StandardAlloc::default(),
        StandardAlloc::default(),
    );
    let status = BrotliDecompressStream(
        &mut available_in,
        &mut input_offset,
        bytes,
        &mut available_out,
        &mut output_offset,
        &mut output,
        &mut total_out,
        &mut state,
    );
    if !matches!(status, BrotliResult::ResultSuccess) || output_offset != size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid WOFF2 table data",
        ));
    }
    Ok(output)
}

pub(super) fn unpack(bytes: &[u8], limit: usize) -> Option<Vec<u8>> {
    let flavor = bytes.get(4..8)?;
    if !matches!(flavor, b"OTTO" | b"\0\x01\0\0" | b"true")
        || read_u32(bytes, 8)? as usize != bytes.len()
        || read_u16(bytes, 14)? != 0
    {
        return None;
    }
    let count = read_u16(bytes, 12)? as usize;
    let size = read_u32(bytes, 16)? as usize;
    let directory_end = SFNT_HEADER + count * SFNT_ENTRY;
    if count == 0 || count > 4095 || size < directory_end || size > limit {
        return None;
    }
    match bytes.get(..4)? {
        b"wOF2" if bytes.len() >= WOFF2_HEADER => {
            // The header size is advisory for transformed glyph tables. Check the
            // reconstructed size as well before charging it to the resource budget.
            let sfnt = wuff::decompress_woff2_with_limit(bytes, limit, &mut |data, size| {
                Ok(decompress_brotli(data, size, limit)?)
            })
            .ok()?;
            return (sfnt.starts_with(flavor) && (directory_end..=limit).contains(&sfnt.len()))
                .then_some(sfnt);
        }
        b"wOFF" => {}
        _ => return None,
    }
    let tables_end = HEADER + count * ENTRY;
    let directory = bytes.get(HEADER..tables_end)?;
    let search_power = count.ilog2();
    let search_range = SFNT_ENTRY << search_power;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(flavor);
    for field in [
        count,
        search_range,
        search_power as usize,
        count * SFNT_ENTRY - search_range,
    ] {
        out.extend_from_slice(&(field as u16).to_be_bytes());
    }
    out.resize(directory_end, 0);

    let mut last_tag = None;
    let mut head_adjustment = None;
    for (index, entry) in directory.chunks_exact(ENTRY).enumerate() {
        let tag = &entry[..4];
        if last_tag.is_some_and(|previous| previous >= tag) {
            return None;
        }
        last_tag = Some(tag);
        let offset = read_u32(entry, 4)? as usize;
        let compressed = read_u32(entry, 8)? as usize;
        let length = read_u32(entry, 12)? as usize;
        let expected_checksum = read_u32(entry, 16)?;
        let start = out.len();
        let end = start.checked_add(length)?;
        let padded_end = end.checked_add(3)? & !3;
        if offset < tables_end || offset % 4 != 0 || compressed > length || padded_end > size {
            return None;
        }
        let data = bytes.get(offset..offset.checked_add(compressed)?)?;
        if compressed == length {
            out.extend_from_slice(data);
        } else {
            let mut decoder = Decompress::new(true);
            out.resize(end + 1, 0);
            let status = decoder
                .decompress(data, &mut out[start..], FlushDecompress::Finish)
                .ok()?;
            if status != Status::StreamEnd
                || decoder.total_in() != compressed as u64
                || decoder.total_out() != length as u64
            {
                return None;
            }
            out.truncate(end);
        }
        if tag == b"head" {
            out.get_mut(start + 8..start + 12)?.fill(0);
            head_adjustment = Some(start + 8);
        }
        if checksum(&out[start..]) != expected_checksum {
            return None;
        }
        out.resize(padded_end, 0);
        let record = SFNT_HEADER + index * SFNT_ENTRY;
        out[record..record + 4].copy_from_slice(tag);
        out[record + 4..record + 8].copy_from_slice(&expected_checksum.to_be_bytes());
        out[record + 8..record + 12].copy_from_slice(&(start as u32).to_be_bytes());
        out[record + 12..record + 16].copy_from_slice(&(length as u32).to_be_bytes());
    }
    if out.len() != size {
        return None;
    }
    let adjust = head_adjustment?;
    let value = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out[adjust..adjust + 4].copy_from_slice(&value.to_be_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{checksum, decompress_brotli, unpack};

    #[test]
    fn brotli_output_obeys_the_callers_size_limit() {
        // Brotli encoding of the ASCII text "font table".
        let data = [
            139, 4, 128, 102, 111, 110, 116, 32, 116, 97, 98, 108, 101, 3,
        ];
        assert_eq!(decompress_brotli(&data, 10, 10).unwrap(), b"font table");
        assert!(decompress_brotli(&data, 10, 9).is_err());
        assert!(decompress_brotli(&data, 9, 10).is_err());
    }

    #[test]
    fn woff2_reconstruction_obeys_the_callers_size_limit() {
        // The WOFF2 equivalent of the project's authored TrueType test font.
        let font = include_bytes!("../../../tests/fixtures/bookconv-fixture.woff2");
        let reference = unpack(font, 4096).unwrap();
        let reconstructed =
            wuff::decompress_woff2_with_limit(font, reference.len(), &mut |data, size| {
                Ok(decompress_brotli(data, size, reference.len())?)
            })
            .unwrap();
        assert_eq!(reconstructed, reference);

        let limit = reference.len() - 1;
        let mut decoded = false;
        let rejected = wuff::decompress_woff2_with_limit(font, limit, &mut |data, size| {
            let tables = decompress_brotli(data, size, limit)?;
            decoded = true;
            Ok(tables)
        });
        assert!(decoded);
        assert!(rejected.is_err());
    }

    #[test]
    fn validates_font_size_and_recalculates_sfnt_checksum() {
        let mut woff = vec![0; 76];
        woff[..8].copy_from_slice(b"wOFFOTTO");
        woff[8..12].copy_from_slice(&76u32.to_be_bytes());
        woff[12..14].copy_from_slice(&1u16.to_be_bytes());
        woff[16..20].copy_from_slice(&40u32.to_be_bytes());
        woff[44..48].copy_from_slice(b"head");
        for (slot, value) in [(48, 64u32), (52, 12), (56, 12), (60, 1), (64, 1)] {
            woff[slot..slot + 4].copy_from_slice(&value.to_be_bytes());
        }
        let sfnt = unpack(&woff, 40).expect("valid one-table wrapper");
        assert_eq!(checksum(&sfnt), 0xB1B0_AFBA);
        assert_eq!(&sfnt[28..36], &woff[64..72]);
        assert!(unpack(&woff, 39).is_none());
        woff[56..60].copy_from_slice(&13u32.to_be_bytes());
        assert!(unpack(&woff, 40).is_none());
    }
}
