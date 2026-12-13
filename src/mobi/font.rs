//! Decode FONT records embedded in otherwise DRM-free Kindle books.

use super::u32be;
use crate::publication::Resource;
use flate2::read::ZlibDecoder;
use std::borrow::Cow;
use std::io::Read;

/// `budget` is the most bytes the decoded font may take.
pub(super) fn read(record: &[u8], number: usize, budget: usize) -> Option<Resource> {
    if !record.starts_with(b"FONT") {
        return None;
    }
    let size = u32be(record, 4).ok()? as usize;
    let flags = u32be(record, 8).ok()?;
    let start = u32be(record, 12).ok()? as usize;
    if size == 0 || size > budget.min(50 * 1024 * 1024) || start < 24 || flags & !3 != 0 {
        return None;
    }
    let mut payload = Cow::Borrowed(record.get(start..)?);
    if flags & 2 != 0 {
        let key_len = u32be(record, 16).ok()? as usize;
        let key_start = u32be(record, 20).ok()? as usize;
        if key_len == 0 || key_start < 24 {
            return None;
        }
        let key = record[..start].get(key_start..key_start.checked_add(key_len)?)?;
        // The format masks the first 1040 bytes with a key stored in the record.
        for (byte, mask) in payload
            .to_mut()
            .iter_mut()
            .take(1040)
            .zip(key.iter().cycle())
        {
            *byte ^= mask;
        }
    }
    let data = if flags & 1 != 0 {
        let mut data = Vec::new();
        ZlibDecoder::new(payload.as_ref())
            .take(size as u64 + 1)
            .read_to_end(&mut data)
            .ok()?;
        if data.len() != size {
            return None;
        }
        data
    } else {
        payload.get(..size)?.to_vec()
    };
    let (ext, media_type) = match data.get(..4)? {
        b"OTTO" => ("otf", "font/otf"),
        b"\x00\x01\x00\x00" | b"true" => ("ttf", "font/ttf"),
        _ => return None,
    };
    Some(Resource {
        name: format!("fonts/font{number:04}.{ext}"),
        media_type,
        data,
        cover: false,
    })
}
