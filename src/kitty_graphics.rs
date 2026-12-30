//! Pixel dot charts sent through Kitty's direct graphics transport.

use std::{
    io::{self, Write},
    time::{SystemTime, UNIX_EPOCH},
};

use ratatui::{layout::Rect, style::Color};

use crate::history::History;

const PALETTE_SIZE: usize = 10;
const DOT_ROWS: usize = PALETTE_SIZE * 2;
const MAX_PIXELS: usize = 4 * 1024 * 1024;

pub struct KittyGraphics {
    cell_size: (u16, u16),
    images: [ImageSlots; 2],
}

impl KittyGraphics {
    pub fn new(cell_width: u16, cell_height: u16) -> Self {
        // Use four process-specific IDs so deletion does not affect other
        // images that the terminal might already have stored.
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos();
        let image_base = 0x8000_0000 | ((nonce ^ std::process::id().rotate_left(16)) & 0x3fff_fffc);
        let mut graphics = Self {
            cell_size: (0, 0),
            images: [ImageSlots::new(image_base), ImageSlots::new(image_base + 2)],
        };
        graphics.set_cell_size(cell_width, cell_height);
        graphics
    }

    pub fn set_cell_size(&mut self, cell_width: u16, cell_height: u16) {
        self.cell_size = (cell_width.max(1), cell_height.max(1));
    }

    pub fn update(
        &mut self,
        writer: &mut impl Write,
        bounds: [Rect; 2],
        histories: [&History; 2],
        palette: &[Color; PALETTE_SIZE],
    ) -> io::Result<()> {
        writer.write_all(b"\x1b7")?;
        let result = self.update_images(writer, bounds, histories, palette);
        // Restore the cursor even when rendering or an image upload fails.
        result.and(writer.write_all(b"\x1b8"))
    }

    pub fn clear(&mut self, writer: &mut impl Write) -> io::Result<()> {
        let [cpu, memory] = &mut self.images;
        let cpu_result = cpu.clear(writer);
        cpu_result.and(memory.clear(writer))
    }

    fn update_images(
        &mut self,
        writer: &mut impl Write,
        bounds: [Rect; 2],
        histories: [&History; 2],
        palette: &[Color; PALETTE_SIZE],
    ) -> io::Result<()> {
        for ((image, area), history) in self.images.iter_mut().zip(bounds).zip(histories) {
            if area.is_empty() || history.len() == 0 {
                image.clear(writer)?;
                continue;
            }

            let width = usize::from(area.width) * usize::from(self.cell_size.0);
            let height = usize::from(area.height) * usize::from(self.cell_size.1);
            let scale = ((width as f64 * height as f64) / MAX_PIXELS as f64)
                .sqrt()
                .ceil() as usize;
            let frame = Raster::render(
                (width / scale).max(1),
                (height / scale).max(1),
                history,
                palette,
            );
            image.replace(writer, area, &frame)?;
        }
        Ok(())
    }
}

struct ImageSlots {
    ids: [u32; 2],
    allocated: [bool; 2],
    active: Option<usize>,
}

impl ImageSlots {
    const fn new(base: u32) -> Self {
        Self {
            ids: [base, base + 1],
            allocated: [false; 2],
            active: None,
        }
    }

    fn replace(&mut self, writer: &mut impl Write, area: Rect, frame: &Raster) -> io::Result<()> {
        let previous = self.active;
        let next = previous.map_or(0, |slot| 1 - slot);
        self.delete(writer, next)?;

        let compressed = compress(&frame.pixels)?;
        write!(
            writer,
            "\x1b[{};{}H",
            u32::from(area.y) + 1,
            u32::from(area.x) + 1
        )?;
        // Track an upload before sending it so cleanup can delete a partially
        // written image too. The previous placement stays until the new one is ready.
        self.allocated[next] = true;
        send_image(writer, area, self.ids[next], frame, &compressed)?;
        self.active = Some(next);
        if let Some(old) = previous {
            self.delete(writer, old)?;
        }
        Ok(())
    }

    fn clear(&mut self, writer: &mut impl Write) -> io::Result<()> {
        let first = self.delete(writer, 0);
        first.and(self.delete(writer, 1))
    }

    fn delete(&mut self, writer: &mut impl Write, slot: usize) -> io::Result<()> {
        if self.allocated[slot] {
            write!(writer, "\x1b_Ga=d,d=I,i={},q=2\x1b\\", self.ids[slot])?;
            self.allocated[slot] = false;
            if self.active == Some(slot) {
                self.active = None;
            }
        }
        Ok(())
    }
}

struct Raster {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Raster {
    fn render(
        width: usize,
        height: usize,
        history: &History,
        palette: &[Color; PALETTE_SIZE],
    ) -> Self {
        let mut pixels = vec![0; width * height * 4];
        let rows = DOT_ROWS.min((height / 2).max(1));
        let spacing = height / rows;
        let columns = (width / spacing).max(1);
        let dot_size = (spacing * 2 / 5).clamp(1, width);
        let palette = if history.bounds.is_some() {
            [crate::history::MEMORY_COLOR; PALETTE_SIZE]
        } else {
            *palette
        };
        let palette = palette.map(|color| match color {
            Color::Rgb(r, g, b) => [r, g, b, 255],
            _ => [255; 4],
        });

        for (column, value) in history.dot_columns(columns).enumerate() {
            let lit_rows = (value.clamp(0.0, 100.0) * rows as f64 / 100.0).ceil() as usize;
            let x = centered_offset(column, width, columns, dot_size);
            for row in 0..lit_rows {
                let y = centered_offset(rows - row - 1, height, rows, dot_size);
                let color = palette[row * PALETTE_SIZE / rows];
                for line in y..y + dot_size {
                    let start = (line * width + x) * 4;
                    for pixel in pixels[start..start + dot_size * 4].as_chunks_mut::<4>().0 {
                        *pixel = color;
                    }
                }
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }
}

fn centered_offset(index: usize, length: usize, divisions: usize, dot_size: usize) -> usize {
    let start = index * length / divisions;
    let end = (index + 1) * length / divisions;
    (start + end - dot_size) / 2
}

// Use the system zlib, already provided by macOS, to keep live updates small.
#[link(name = "z")]
unsafe extern "C" {
    fn compressBound(source_len: libc::c_ulong) -> libc::c_ulong;
    fn compress2(
        dest: *mut u8,
        dest_len: *mut libc::c_ulong,
        source: *const u8,
        source_len: libc::c_ulong,
        level: libc::c_int,
    ) -> libc::c_int;
}

fn compress(pixels: &[u8]) -> io::Result<Vec<u8>> {
    let source_len = pixels.len() as libc::c_ulong;
    let mut len = unsafe { compressBound(source_len) };
    let mut compressed = vec![0; len as usize];
    let status = unsafe {
        compress2(
            compressed.as_mut_ptr(),
            &mut len,
            pixels.as_ptr(),
            source_len,
            1,
        )
    };
    if status != 0 {
        return Err(io::Error::other(format!(
            "Kitty graphics compression failed ({status})"
        )));
    }
    compressed.truncate(len as usize);
    Ok(compressed)
}

fn send_image(
    writer: &mut impl Write,
    area: Rect,
    id: u32,
    image: &Raster,
    compressed: &[u8],
) -> io::Result<()> {
    // 3,072 source bytes encode to the protocol's 4,096-byte limit. Each
    // nonfinal chunk ends on an encoding boundary and needs no padding.
    const CHUNK: usize = 3072;
    let mut encoded = [0; CHUNK * 4 / 3];
    let mut chunks = compressed.chunks(CHUNK).peekable();
    let mut first = true;
    while let Some(chunk) = chunks.next() {
        let more = u8::from(chunks.peek().is_some());
        if first {
            write!(
                writer,
                "\x1b_Ga=T,t=d,f=32,o=z,s={},v={},i={id},c={},r={},C=1,z=-1,q=2,m={more};",
                image.width, image.height, area.width, area.height,
            )?;
            first = false;
        } else {
            write!(writer, "\x1b_Gm={more},q=2;")?;
        }
        writer.write_all(encode_base64(chunk, &mut encoded))?;
        writer.write_all(b"\x1b\\")?;
    }
    Ok(())
}

fn encode_base64<'a>(input: &[u8], output: &'a mut [u8]) -> &'a [u8] {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for (source, target) in input.chunks(3).zip(output.as_chunks_mut::<4>().0) {
        let a = source[0];
        let b = source.get(1).copied().unwrap_or(0);
        let c = source.get(2).copied().unwrap_or(0);
        target[0] = ALPHABET[usize::from(a >> 2)];
        target[1] = ALPHABET[usize::from(((a & 3) << 4) | (b >> 4))];
        target[2] = if source.len() > 1 {
            ALPHABET[usize::from(((b & 15) << 2) | (c >> 6))]
        } else {
            b'='
        };
        target[3] = if source.len() > 2 {
            ALPHABET[usize::from(c & 63)]
        } else {
            b'='
        };
    }
    &output[..input.len().div_ceil(3) * 4]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette() -> [Color; PALETTE_SIZE] {
        std::array::from_fn(|band| Color::Rgb(band as u8, 0, 0))
    }

    #[test]
    fn raster_keeps_time_scale_and_solid_bands() {
        let mut history = History::default();
        history.push(100.0);
        let palette = palette();
        let image = Raster::render(240, 80, &history, &palette);
        let pixel = |x, y| &image.pixels[(y * image.width + x) * 4..][..4];
        for row in 0..DOT_ROWS {
            let y = 77 - row * 4;
            assert_eq!(pixel(1, y), [0; 4]);
            assert_eq!(pixel(237, y), [row as u8 / 2, 0, 0, 255]);
            assert_eq!(pixel(238, y), [0; 4]);
        }
    }

    #[test]
    fn transport_replaces_images_before_deleting_previous_placements() {
        let mut history = History::default();
        history.push(65.0);
        let mut graphics = KittyGraphics::new(10, 20);
        let first = graphics.images[0].ids[0];
        let second = graphics.images[0].ids[1];
        let draw = |graphics: &mut KittyGraphics, output: &mut Vec<u8>| {
            graphics.update(
                output,
                [Rect::new(2, 3, 40, 5), Rect::ZERO],
                [&history; 2],
                &palette(),
            )
        };
        let mut output = Vec::new();
        draw(&mut graphics, &mut output).unwrap();
        output.clear();
        draw(&mut graphics, &mut output).unwrap();
        let text = String::from_utf8(output.clone()).unwrap();
        assert!(text.starts_with("\x1b7\x1b[4;3H\x1b_Ga=T"));
        assert!(
            text.find(&format!("i={second},c=40")).unwrap()
                < text.find(&format!("a=d,d=I,i={first}")).unwrap()
        );
        assert!(text.ends_with("\x1b8"));
        output.clear();
        graphics.clear(&mut output).unwrap();
        assert_eq!(
            output,
            format!("\x1b_Ga=d,d=I,i={second},q=2\x1b\\").into_bytes()
        );
    }

    #[test]
    fn transport_chunks_base64_without_internal_padding() {
        let compressed = vec![0xff; 3073];
        let image = Raster {
            width: 1,
            height: 1,
            pixels: vec![],
        };
        let mut output = Vec::new();
        send_image(&mut output, Rect::new(0, 0, 1, 1), 1, &image, &compressed).unwrap();
        let output = String::from_utf8(output).unwrap();
        let mut chunks = output.split_terminator("\x1b\\");
        let (header, payload) = chunks.next().unwrap().split_once(';').unwrap();
        assert!(header.ends_with("m=1"));
        assert_eq!(payload, "/".repeat(4096));
        assert_eq!(chunks.next(), Some("\x1b_Gm=0,q=2;/w=="));
        assert_eq!(chunks.next(), None);
    }
}
