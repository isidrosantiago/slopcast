//! The station logo: a PNG read as RGBA and scaled to the menu's size.
//!
//! Read: 8-bit grey, grey + alpha, RGB and RGBA images, palette and grey
//! images of 1, 2, 4 or 8 bits, not interlaced (what image editors and the
//! creator app write). Anything else is refused with the reason.

/// The size the game draws station logos at.
pub const SIZE: u32 = 256;

/// RGBA pixels, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// Decodes a PNG file's bytes.
pub fn decode_png(bytes: &[u8]) -> Result<Rgba, String> {
    if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("not a PNG file".into());
    }
    let mut at = 8;
    let (mut width, mut height, mut colour, mut depth) = (0u32, 0u32, 255u8, 8u8);
    let mut palette: Vec<[u8; 4]> = Vec::new();
    let mut idat = Vec::new();
    while at + 8 <= bytes.len() {
        let len = be32(&bytes[at..]) as usize;
        let kind = &bytes[at + 4..at + 8];
        let data = bytes.get(at + 8..at + 8 + len).ok_or("the file is cut short")?;
        match kind {
            b"IHDR" if len >= 13 => {
                width = be32(data);
                height = be32(&data[4..]);
                let interlace = data[12];
                depth = data[8];
                colour = data[9];
                let low = matches!(depth, 1 | 2 | 4) && matches!(colour, 0 | 3);
                if depth != 8 && !low {
                    return Err(format!("{depth}-bit colour is not read (save as 8-bit)"));
                }
                if interlace != 0 {
                    return Err("interlaced PNGs are not read".into());
                }
                if width == 0 || height == 0 || width > 4096 || height > 4096 {
                    return Err(format!("{width}x{height} is not a usable size (at most 4096)"));
                }
            }
            b"PLTE" => palette = data.chunks_exact(3).map(|c| [c[0], c[1], c[2], 255]).collect(),
            b"tRNS" if colour == 3 => {
                for (p, &a) in palette.iter_mut().zip(data) {
                    p[3] = a;
                }
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len;
    }
    let channels = match colour {
        0 | 3 => 1,
        4 => 2,
        2 => 3,
        6 => 4,
        255 => return Err("no image header".into()),
        c => return Err(format!("colour type {c} is not read")),
    };
    if idat.is_empty() {
        return Err("no image data".into());
    }
    if colour == 3 && palette.is_empty() {
        return Err("a palette image without its palette".into());
    }
    // Bytes per row, and the filters' distance to the pixel on the left
    // (a whole byte for packed samples).
    let stride = (width as usize * channels * usize::from(depth)).div_ceil(8);
    let bpp = (channels * usize::from(depth) / 8).max(1);
    let mut raw = vec![0u8; (stride + 1) * height as usize];
    let (out, rc) = zlib_rs::decompress_slice(&mut raw, &idat, zlib_rs::InflateConfig::default());
    if rc != zlib_rs::ReturnCode::Ok || out.len() != raw.len() {
        return Err(format!("the image data cannot be unpacked ({rc:?})"));
    }
    // Undo each row's filter (the PNG specification's five).
    let mut prev = vec![0u8; stride];
    let mut rows = vec![0u8; stride * height as usize];
    for y in 0..height as usize {
        let line = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        let (filter, src) = (line[0], &line[1..]);
        let row = &mut rows[y * stride..(y + 1) * stride];
        for x in 0..stride {
            let a = if x >= bpp { row[x - bpp] } else { 0 };
            let b = prev[x];
            let c = if x >= bpp { prev[x - bpp] } else { 0 };
            let add = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => {
                    let p = i16::from(a) + i16::from(b) - i16::from(c);
                    let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                f => return Err(format!("row filter {f} is not valid")),
            };
            row[x] = src[x].wrapping_add(add);
        }
        prev.copy_from_slice(row);
    }
    if depth < 8 {
        // Unpack to one byte per sample (a grey level scaled to 0..255).
        let per = 8 / usize::from(depth);
        let max = (1u16 << depth) - 1;
        let mut unpacked = Vec::with_capacity(width as usize * height as usize);
        for row in rows.chunks_exact(stride) {
            for x in 0..width as usize {
                let shift = 8 - usize::from(depth) * (x % per + 1);
                let v = u16::from(row[x / per] >> shift) & max;
                unpacked.push(if colour == 0 { (v * 255 / max) as u8 } else { v as u8 });
            }
        }
        rows = unpacked;
    }
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for p in rows.chunks_exact(channels) {
        let rgba = match colour {
            0 => [p[0], p[0], p[0], 255],
            4 => [p[0], p[0], p[0], p[1]],
            2 => [p[0], p[1], p[2], 255],
            3 => *palette.get(usize::from(p[0])).unwrap_or(&[0, 0, 0, 0]),
            _ => [p[0], p[1], p[2], p[3]],
        };
        pixels.extend_from_slice(&rgba);
    }
    Ok(Rgba { width, height, pixels })
}

/// `image` scaled to `SIZE` x `SIZE`: each output pixel the average of the
/// source pixels it covers (a non-square image is stretched; the creator
/// app crops to a square first).
pub fn to_menu_size(image: &Rgba) -> Rgba {
    let (w, h) = (image.width as usize, image.height as usize);
    let n = SIZE as usize;
    let mut pixels = vec![0u8; n * n * 4];
    for oy in 0..n {
        let (y0, y1) = (oy * h / n, ((oy + 1) * h).div_ceil(n).max(oy * h / n + 1).min(h));
        for ox in 0..n {
            let (x0, x1) = (ox * w / n, ((ox + 1) * w).div_ceil(n).max(ox * w / n + 1).min(w));
            let mut sum = [0u32; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = &image.pixels[(y * w + x) * 4..][..4];
                    // Colour weighted by alpha, so transparent edges do not
                    // darken what they border.
                    let a = u32::from(p[3]);
                    for c in 0..3 {
                        sum[c] += u32::from(p[c]) * a;
                    }
                    sum[3] += a;
                }
            }
            let count = ((y1 - y0) * (x1 - x0)) as u32;
            let o = &mut pixels[(oy * n + ox) * 4..][..4];
            for c in 0..3 {
                o[c] = if sum[3] == 0 { 0 } else { (sum[c] / sum[3]) as u8 };
            }
            o[3] = (sum[3] / count) as u8;
        }
    }
    Rgba { width: SIZE, height: SIZE, pixels }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG of `pixels` (RGBA, filter 0 rows), stored uncompressed.
    pub(crate) fn png(width: u32, height: u32, colour: u8, channels: usize, data: &[u8]) -> Vec<u8> {
        fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&[0; 4]); // the CRC is not checked
        }
        let mut raw = Vec::new();
        for row in data.chunks_exact(width as usize * channels) {
            raw.push(0);
            raw.extend_from_slice(row);
        }
        // zlib "stored" blocks: header, then blocks of at most 65535 bytes.
        let mut z = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
        for (i, b) in blocks.iter().enumerate() {
            z.push(u8::from(i + 1 == blocks.len()));
            z.extend_from_slice(&(b.len() as u16).to_le_bytes());
            z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
            z.extend_from_slice(b);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for &x in &raw {
            a = (a + u32::from(x)) % 65521;
            b = (b + a) % 65521;
        }
        z.extend_from_slice(&(b << 16 | a).to_be_bytes());
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, colour, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &z);
        chunk(&mut out, b"IEND", &[]);
        out
    }

    #[test]
    fn rgba_and_rgb_read() {
        let rgba = decode_png(&png(2, 1, 6, 4, &[255, 0, 0, 255, 0, 0, 255, 128])).unwrap();
        assert_eq!((rgba.width, rgba.height), (2, 1));
        assert_eq!(rgba.pixels, vec![255, 0, 0, 255, 0, 0, 255, 128]);
        let rgb = decode_png(&png(1, 1, 2, 3, &[1, 2, 3])).unwrap();
        assert_eq!(rgb.pixels, vec![1, 2, 3, 255]);
        let grey = decode_png(&png(1, 1, 0, 1, &[9])).unwrap();
        assert_eq!(grey.pixels, vec![9, 9, 9, 255]);
    }

    #[test]
    fn other_files_are_refused_with_a_reason() {
        assert!(decode_png(b"GIF89a").unwrap_err().contains("not a PNG"));
        let mut sixteen = png(1, 1, 2, 3, &[1, 2, 3]);
        sixteen[8 + 8 + 8] = 16; // IHDR's depth byte
        assert!(decode_png(&sixteen).unwrap_err().contains("16-bit"));
    }

    #[test]
    fn scaling_keeps_colours_and_fills_the_menu_size() {
        // 512x512 half red (left), half blue: the left half of the result is red.
        let mut data = Vec::new();
        for _ in 0..512 {
            for x in 0..512 {
                data.extend_from_slice(if x < 256 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
            }
        }
        let big = decode_png(&png(512, 512, 6, 4, &data)).unwrap();
        let s = to_menu_size(&big);
        assert_eq!((s.width, s.height, s.pixels.len()), (256, 256, 256 * 256 * 4));
        assert_eq!(&s.pixels[0..4], &[255, 0, 0, 255]);
        assert_eq!(&s.pixels[255 * 4..256 * 4], &[0, 0, 255, 255]);
        // A small one is enlarged.
        let small = Rgba { width: 1, height: 1, pixels: vec![10, 20, 30, 255] };
        assert!(to_menu_size(&small).pixels.chunks_exact(4).all(|p| p == [10, 20, 30, 255]));
    }
}
