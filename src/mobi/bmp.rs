//! Convert BMP images to PNG.
//!
//! Old Mobipocket books often embed BMP pictures, which EPUB does not accept
//! without a fallback. The common uncompressed kinds are re-encoded as PNG;
//! anything else (RLE, unusual headers) is left as it is.

use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};
use std::io::Write;

/// Largest picture converted, in pixels. A 6,000 x 6,000 scan fits.
const MAX_PIXELS: usize = 40_000_000;

fn u16le(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as u32)
}

fn u32le(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut crc = Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
}

/// Re-encode an uncompressed BMP as an 8-bit RGB PNG. `None` if the file is
/// not a kind this understands or is damaged.
pub(super) fn to_png(bmp: &[u8]) -> Option<Vec<u8>> {
    if !bmp.starts_with(b"BM") {
        return None;
    }
    let pixels_at = u32le(bmp, 10)? as usize;
    let header = u32le(bmp, 14)? as usize;
    // BITMAPINFOHEADER and its V4/V5 extensions share this layout.
    if header < 40 {
        return None;
    }
    let width = u32le(bmp, 18)? as i32;
    let raw_height = u32le(bmp, 22)? as i32;
    let bpp = u16le(bmp, 28)?;
    let compression = u32le(bmp, 30)?;
    // 0 is uncompressed; 3 (bit fields) is accepted for the standard 32-bit layout only.
    if compression != 0 && !(compression == 3 && bpp == 32) {
        return None;
    }
    let top_down = raw_height < 0;
    let (w, h) = (usize::try_from(width).ok()?, raw_height.unsigned_abs() as usize);
    if w == 0 || h == 0 || w.checked_mul(h)? > MAX_PIXELS {
        return None;
    }
    let palette: Vec<[u8; 3]> = if bpp <= 8 {
        let stated = u32le(bmp, 46)? as usize;
        let start = 14 + header;
        // Zero means "all colours for this depth", but never more than fit
        // between the header and the pixel data.
        let room = pixels_at.checked_sub(start)? / 4;
        let count = if stated == 0 { 1usize << bpp } else { stated.min(256) }.min(room);
        (0..count)
            .map(|i| {
                let e = bmp.get(start + 4 * i..start + 4 * i + 3)?;
                Some([e[2], e[1], e[0]]) // stored blue, green, red
            })
            .collect::<Option<_>>()?
    } else {
        Vec::new()
    };
    let stride = (w.checked_mul(bpp as usize)?.checked_add(31)? / 32) * 4;
    let needed = stride.checked_mul(h)?;
    let data = bmp.get(pixels_at..pixels_at.checked_add(needed)?)?;

    // PNG scanlines: a filter byte (0 = none) then RGB triples, top row first.
    let mut raw = Vec::with_capacity((w * 3 + 1) * h);
    for y in 0..h {
        let row = if top_down { y } else { h - 1 - y };
        let line = &data[row * stride..(row + 1) * stride];
        raw.push(0);
        for x in 0..w {
            let rgb = match bpp {
                1 => {
                    let bit = (line[x / 8] >> (7 - x % 8)) & 1;
                    *palette.get(bit as usize)?
                }
                4 => {
                    let nibble = if x % 2 == 0 { line[x / 2] >> 4 } else { line[x / 2] & 0x0f };
                    *palette.get(nibble as usize)?
                }
                8 => *palette.get(line[x] as usize)?,
                16 => {
                    // 5 bits each of red, green, blue.
                    let v = u16::from_le_bytes([line[2 * x], line[2 * x + 1]]);
                    let scale = |c: u16| ((c & 0x1f) as u32 * 255 / 31) as u8;
                    [scale(v >> 10), scale(v >> 5), scale(v)]
                }
                24 => [line[3 * x + 2], line[3 * x + 1], line[3 * x]],
                32 => [line[4 * x + 2], line[4 * x + 1], line[4 * x]],
                _ => return None,
            };
            raw.extend_from_slice(&rgb);
        }
    }

    let mut png = Vec::with_capacity(raw.len() / 4 + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8 bits per channel, RGB, no interlace
    chunk(&mut png, b"IHDR", &ihdr);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).ok()?;
    chunk(&mut png, b"IDAT", &encoder.finish().ok()?);
    chunk(&mut png, b"IEND", &[]);
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::ZlibDecoder;
    use std::io::Read;

    /// Build a BMP with a 40-byte header. `rows` are given top row first.
    fn bmp(width: i32, height: i32, bpp: u16, palette: &[[u8; 3]], rows: &[Vec<u8>]) -> Vec<u8> {
        let stride = ((width as usize * bpp as usize + 31) / 32) * 4;
        let pixels_at = 14 + 40 + 4 * palette.len();
        let mut out = b"BM".to_vec();
        out.extend_from_slice(&((pixels_at + stride * rows.len()) as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(pixels_at as u32).to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&bpp.to_le_bytes());
        out.extend_from_slice(&[0; 16]);
        out.extend_from_slice(&(palette.len() as u32).to_le_bytes()); // colours used
        out.extend_from_slice(&[0; 4]);
        for rgb in palette {
            out.extend_from_slice(&[rgb[2], rgb[1], rgb[0], 0]);
        }
        // A positive height stores the bottom row first.
        let order: Vec<&Vec<u8>> = if height > 0 { rows.iter().rev().collect() } else { rows.iter().collect() };
        for row in order {
            let mut line = row.clone();
            line.resize(stride, 0);
            out.extend_from_slice(&line);
        }
        out
    }

    /// Decode a PNG written by `to_png` back to (width, height, RGB rows).
    fn decode(png: &[u8]) -> (u32, u32, Vec<Vec<u8>>) {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let mut pos = 8;
        let (mut w, mut h, mut idat) = (0, 0, Vec::new());
        while pos < png.len() {
            let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
            let kind = &png[pos + 4..pos + 8];
            let data = &png[pos + 8..pos + 8 + len];
            let mut crc = Crc::new();
            crc.update(kind);
            crc.update(data);
            let stored = u32::from_be_bytes(png[pos + 8 + len..pos + 12 + len].try_into().unwrap());
            assert_eq!(crc.sum(), stored, "bad checksum in {:?}", String::from_utf8_lossy(kind));
            match kind {
                b"IHDR" => {
                    w = u32::from_be_bytes(data[0..4].try_into().unwrap());
                    h = u32::from_be_bytes(data[4..8].try_into().unwrap());
                    assert_eq!(&data[8..13], &[8, 2, 0, 0, 0]);
                }
                b"IDAT" => idat.extend_from_slice(data),
                _ => {}
            }
            pos += 12 + len;
        }
        let mut raw = Vec::new();
        ZlibDecoder::new(&idat[..]).read_to_end(&mut raw).unwrap();
        let line = 1 + 3 * w as usize;
        assert_eq!(raw.len(), line * h as usize);
        let rows = raw.chunks(line).map(|l| { assert_eq!(l[0], 0); l[1..].to_vec() }).collect();
        (w, h, rows)
    }

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];

    #[test]
    fn true_colour_rows_are_flipped_and_reordered() {
        // 3 x 2, 24-bit, stored bottom-up as blue-green-red with row padding.
        let top = vec![0, 0, 255, 0, 255, 0, 255, 0, 0]; // red, green, blue
        let bottom = vec![255, 0, 0, 255, 0, 0, 255, 0, 0]; // blue, blue, blue
        let (w, h, rows) = decode(&to_png(&bmp(3, 2, 24, &[], &[top, bottom])).unwrap());
        assert_eq!((w, h), (3, 2));
        assert_eq!(rows[0], [RED, GREEN, BLUE].concat());
        assert_eq!(rows[1], [BLUE, BLUE, BLUE].concat());
    }

    #[test]
    fn palette_images_of_each_depth_decode() {
        let palette = [RED, GREEN, BLUE, [9, 8, 7]];
        // 8-bit, top-down (negative height).
        let (_, _, rows) = decode(&to_png(&bmp(3, -2, 8, &palette, &[vec![0, 1, 2], vec![3, 3, 0]])).unwrap());
        assert_eq!(rows[0], [RED, GREEN, BLUE].concat());
        assert_eq!(rows[1], [[9, 8, 7], [9, 8, 7], RED].concat());
        // 4-bit: two pixels per byte.
        let (_, _, rows) = decode(&to_png(&bmp(3, 1, 4, &palette, &[vec![0x01, 0x20]])).unwrap());
        assert_eq!(rows[0], [RED, GREEN, BLUE].concat());
        // 1-bit: eight pixels per byte, first pixel in the top bit.
        let (w, _, rows) = decode(&to_png(&bmp(10, 1, 1, &palette[..2], &[vec![0b1010_0000, 0b0100_0000]])).unwrap());
        assert_eq!(w, 10);
        assert_eq!(&rows[0][..12], &[GREEN, RED, GREEN, RED].concat()[..]);
        assert_eq!(&rows[0][24..30], &[RED, GREEN].concat()[..]);
    }

    #[test]
    fn unsupported_or_damaged_files_are_left_alone() {
        let good = bmp(2, 2, 24, &[], &[vec![0; 6], vec![0; 6]]);
        assert!(to_png(&good).is_some());
        assert!(to_png(&good[..good.len() - 1]).is_none()); // pixel data cut short
        assert!(to_png(b"BM").is_none());
        let mut rle = good.clone();
        rle[30] = 1; // RLE8 compression
        assert!(to_png(&rle).is_none());
        let mut huge = good.clone();
        huge[18..22].copy_from_slice(&100_000i32.to_le_bytes());
        huge[22..26].copy_from_slice(&100_000i32.to_le_bytes());
        assert!(to_png(&huge).is_none());
        // A palette index with no palette entry.
        assert!(to_png(&bmp(1, 1, 8, &[RED], &[vec![5]])).is_none());
        // Every prefix of a valid file gives None or a PNG, never a panic.
        let small = bmp(3, -2, 8, &[RED, GREEN], &[vec![0, 1, 0], vec![1, 1, 0]]);
        for cut in 0..small.len() {
            let _ = to_png(&small[..cut]);
        }
    }
}
