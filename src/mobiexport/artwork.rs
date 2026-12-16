//! Transcode WebP artwork to PNG while keeping animated frames and color profiles.

use image::{metadata::Orientation, DynamicImage, RgbImage, RgbaImage};
use image_webp::{LoopCount, WebPDecoder};
use std::borrow::Cow;
use std::io::{self, Cursor, Write};

const FRAME_LIMIT: usize = 32 << 20;
const DECODE_LIMIT: usize = 256 << 20;

pub(super) struct ArtworkBudget(usize);

impl Default for ArtworkBudget {
    fn default() -> Self {
        Self(DECODE_LIMIT)
    }
}

struct LimitedPng {
    data: Vec<u8>,
    max_bytes: usize,
}

impl Write for LimitedPng {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.max_bytes - self.data.len() {
            return Err(io::Error::other(
                "PNG exceeds the Kindle artwork size limit",
            ));
        }
        self.data.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn frame_delay(milliseconds: u32) -> (u16, u16) {
    let (mut a, mut b) = (milliseconds, 1000);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let numerator = milliseconds / a;
    if let Ok(numerator) = u16::try_from(numerator) {
        (numerator, (1000 / a) as u16)
    } else {
        // WebP permits intervals of nearly five hours. Round to seconds only
        // when the exact fraction cannot fit in an APNG frame header.
        (((milliseconds + 500) / 1000) as u16, 1)
    }
}

fn chunks(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let (header, rest) = data.split_at_checked(8)?;
        let len = u32::from_le_bytes(header[4..].try_into().ok()?) as usize;
        let content = rest.get(..len)?;
        data = rest.get(len.checked_add(len % 2)?..)?;
        Some((&header[..4], content))
    })
}

struct Frame<'a> {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    delay: u32,
    dispose: bool,
    replace: bool,
    payload: &'a [u8],
}

impl<'a> Frame<'a> {
    fn parse(data: &'a [u8], width: usize, height: usize) -> Option<Self> {
        let value = |start| {
            let &[a, b, c] = data.get(start..start + 3)? else {
                return None;
            };
            Some(u32::from_le_bytes([a, b, c, 0]))
        };
        let frame = Self {
            x: value(0)? as usize * 2,
            y: value(3)? as usize * 2,
            width: value(6)? as usize + 1,
            height: value(9)? as usize + 1,
            delay: value(12)?,
            dispose: data.get(15)? & 1 != 0,
            replace: data[15] & 2 != 0,
            payload: data.get(16..)?,
        };
        (frame.x + frame.width <= width && frame.y + frame.height <= height).then_some(frame)
    }

    fn rows<'b>(&self, canvas: &'b mut [u8], width: usize) -> impl Iterator<Item = &'b mut [u8]> {
        let rect = self.x * 4..(self.x + self.width) * 4;
        canvas
            .chunks_exact_mut(width * 4)
            .skip(self.y)
            .take(self.height)
            .map(move |row| &mut row[rect.clone()])
    }

    fn draw(&self, canvas: &mut [u8], width: usize) -> Option<()> {
        // Decode the image subchunks as a still WebP. Alpha-coded VP8 frames
        // need the extended header that belongs to their frame dimensions.
        let extended = chunks(self.payload).any(|(tag, _)| tag == b"ALPH");
        let mut riff = Vec::with_capacity(self.payload.len() + 30);
        riff.extend_from_slice(b"RIFF");
        let length = u32::try_from(self.payload.len() + if extended { 22 } else { 4 }).ok()?;
        riff.extend_from_slice(&length.to_le_bytes());
        riff.extend_from_slice(b"WEBP");
        if extended {
            riff.extend_from_slice(b"VP8X\x0a\0\0\0\x10\0\0\0");
            for size in [self.width, self.height] {
                riff.extend_from_slice(&((size - 1) as u32).to_le_bytes()[..3]);
            }
        }
        riff.extend_from_slice(self.payload);
        let mut decoder = WebPDecoder::new(Cursor::new(riff)).ok()?;
        decoder.set_memory_limit(FRAME_LIMIT);
        if decoder.dimensions() != (self.width as u32, self.height as u32) {
            return None;
        }
        let channels = if decoder.has_alpha() { 4 } else { 3 };
        let mut pixels = vec![0; decoder.output_buffer_size()?];
        decoder.read_image(&mut pixels).ok()?;
        for (row, pixels) in self
            .rows(canvas, width)
            .zip(pixels.chunks_exact(self.width * channels))
        {
            for (dst, src) in row.as_chunks_mut::<4>().0.iter_mut().zip(pixels.chunks_exact(channels)) {
                if channels == 3 {
                    dst[..3].copy_from_slice(src);
                    dst[3] = 255;
                } else if self.replace || src[3] == 255 {
                    dst.copy_from_slice(src);
                } else if src[3] != 0 {
                    let alpha = u32::from(src[3]);
                    let behind = u32::from(dst[3]) * (256 - alpha) / 256;
                    for channel in 0..3 {
                        dst[channel] = ((u32::from(src[channel]) * alpha
                            + u32::from(dst[channel]) * behind)
                            / (alpha + behind)) as u8;
                    }
                    dst[3] = (alpha + behind) as u8;
                }
            }
        }
        Some(())
    }
}

fn write_frame<W: Write>(
    writer: &mut png::Writer<W>,
    pixels: &mut Vec<u8>,
    width: u32,
    height: u32,
    rgba: bool,
    orientation: Orientation,
) -> Option<()> {
    if orientation == Orientation::NoTransforms {
        writer.write_image_data(pixels).ok()?;
    } else {
        let buffer = std::mem::take(pixels);
        let mut image = if rgba {
            DynamicImage::ImageRgba8(RgbaImage::from_raw(width, height, buffer)?)
        } else {
            DynamicImage::ImageRgb8(RgbImage::from_raw(width, height, buffer)?)
        };
        image.apply_orientation(orientation);
        writer.write_image_data(image.as_bytes()).ok()?;
        *pixels = image.into_bytes();
    }
    Some(())
}

impl ArtworkBudget {
    pub(super) fn webp_png(&mut self, bytes: &[u8], max_bytes: usize) -> Option<Vec<u8>> {
        let mut decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
        decoder.set_memory_limit(FRAME_LIMIT);
        let (width, height) = decoder.dimensions();
        let rgba = decoder.has_alpha();
        let frames = decoder.num_frames();
        let frame_size = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if frame_size > FRAME_LIMIT {
            return None;
        }
        self.0 = self
            .0
            .checked_sub(frame_size.checked_mul(frames.max(1) as usize)?)?;
        let orientation = decoder
            .exif_metadata()
            .ok()
            .flatten()
            .as_deref()
            .and_then(|exif| {
                Orientation::from_exif_chunk(exif.strip_prefix(b"Exif\0\0").unwrap_or(exif))
            })
            .unwrap_or(Orientation::NoTransforms);
        let rotated = matches!(
            orientation,
            Orientation::Rotate90
                | Orientation::Rotate270
                | Orientation::Rotate90FlipH
                | Orientation::Rotate270FlipH
        );
        let mut info = if rotated {
            png::Info::with_size(height, width)
        } else {
            png::Info::with_size(width, height)
        };
        info.color_type = if rgba {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        };
        info.icc_profile = decoder.icc_profile().ok()?.map(Cow::Owned);
        let mut output = LimitedPng {
            data: Vec::new(),
            max_bytes,
        };
        let mut encoder = png::Encoder::with_info(&mut output, info).ok()?;
        if decoder.is_animated() {
            let plays = match decoder.loop_count() {
                LoopCount::Forever => 0,
                LoopCount::Times(count) => u32::from(count.get()),
            };
            encoder.set_animated(frames, plays).ok()?;
            encoder.set_blend_op(png::BlendOp::Source).ok()?;
        }
        let mut writer = encoder.write_header().ok()?;
        let mut pixels = vec![0; decoder.output_buffer_size()?];
        if decoder.is_animated() {
            let mut canvas = vec![0; frame_size];
            let mut count = 0;
            let stride = width as usize;
            for (tag, content) in chunks(bytes.get(12..)?) {
                if tag != b"ANMF" {
                    continue;
                }
                let frame = Frame::parse(content, stride, height as usize)?;
                frame.draw(&mut canvas, stride)?;
                let channels = if rgba { 4 } else { 3 };
                for (out, src) in pixels
                    .chunks_exact_mut(channels)
                    .zip(canvas.as_chunks::<4>().0)
                {
                    out.copy_from_slice(&src[..channels]);
                }
                let (num, den) = frame_delay(frame.delay);
                writer.set_frame_delay(num, den).ok()?;
                write_frame(&mut writer, &mut pixels, width, height, rgba, orientation)?;
                if frame.dispose {
                    for row in frame.rows(&mut canvas, stride) {
                        row.fill(0);
                    }
                }
                count += 1;
            }
            if count != frames {
                return None;
            }
        } else {
            decoder.read_image(&mut pixels).ok()?;
            write_frame(&mut writer, &mut pixels, width, height, rgba, orientation)?;
        }
        writer.finish().ok()?;
        Some(output.data)
    }
}
