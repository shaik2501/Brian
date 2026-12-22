//! `--make-icon <dir>`: renders the star character at every icon size and writes brian.ico + a contact sheet.

use crate::bubble::{render, Look};
use anyhow::Result;

pub const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

pub fn render_size(s: u32) -> tiny_skia::Pixmap {
    let mut pm = tiny_skia::Pixmap::new(s, s).unwrap();
    let mut lk = Look::default();
    if s <= 24 {
        // keep the eyes legible when tiny: bigger orb, taller eyes
        lk.orb = 1.22;
        lk.eye_h = 1.25;
    } else if s <= 48 {
        lk.orb = 1.1;
        lk.eye_h = 1.1;
    }
    render(&mut pm, &lk, s as f32 / 134.0);
    pm
}

fn png_of(pm: &tiny_skia::Pixmap) -> Result<Vec<u8>> {
    // tiny-skia is premultiplied; PNG wants straight alpha
    let mut rgba = pm.data().to_vec();
    for p in rgba.chunks_mut(4) {
        let a = p[3] as f32 / 255.0;
        if a > 0.0 {
            for c in &mut p[..3] {
                *c = ((*c as f32 / a).min(255.0)) as u8;
            }
        }
    }
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out).write_image(&rgba, pm.width(), pm.height(), image::ExtendedColorType::Rgba8)?;
    Ok(out)
}

use image::ImageEncoder;

pub fn build_ico() -> Result<Vec<u8>> {
    let imgs: Vec<(u32, Vec<u8>)> = SIZES.iter().map(|&s| Ok((s, png_of(&render_size(s))?))).collect::<Result<_>>()?;
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(imgs.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * imgs.len() as u32;
    for (s, data) in &imgs {
        out.push(if *s >= 256 { 0 } else { *s as u8 });
        out.push(if *s >= 256 { 0 } else { *s as u8 });
        out.extend_from_slice(&[0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, d) in &imgs {
        out.extend_from_slice(d);
    }
    Ok(out)
}

/// Sizes listed in an ICO directory.
pub fn ico_sizes(ico: &[u8]) -> Vec<u32> {
    let n = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    (0..n).map(|i| { let w = ico[6 + 16 * i]; if w == 0 { 256 } else { w as u32 } }).collect()
}

pub fn make(dir: &str) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let ico = build_ico()?;
    std::fs::write(format!("{dir}/brian.ico"), &ico)?;
    // contact sheet: each size on dark and light, enlarged x2 for the small ones so it can be inspected
    let pad = 16u32;
    let total_w: u32 = SIZES.iter().map(|s| s + pad).sum::<u32>() + pad;
    let mut sheet = image::RgbaImage::new(total_w, 2 * (256 + 2 * pad) + 2 * pad + 140);
    for (row, bg) in [(0u32, [0x14u8, 0x17, 0x1C]), (1, [0xF3, 0xF5, 0xF8])] {
        let y0 = row * (256 + 2 * pad);
        for y in y0..y0 + 256 + 2 * pad {
            for x in 0..total_w {
                sheet.put_pixel(x, y, image::Rgba([bg[0], bg[1], bg[2], 255]));
            }
        }
        let mut x = pad;
        for &s in &SIZES {
            composite(&mut sheet, &render_size(s), x, y0 + pad + (256 - s) / 2, bg);
            x += s + pad;
        }
    }
    // enlarged 16/20/24/32 (x4 nearest) on both backgrounds to check the eyes
    let y0 = 2 * (256 + 2 * pad);
    for y in y0..sheet.height() {
        for x in 0..total_w {
            let dark = x < total_w / 2;
            sheet.put_pixel(x, y, if dark { image::Rgba([0x14, 0x17, 0x1C, 255]) } else { image::Rgba([0xF3, 0xF5, 0xF8, 255]) });
        }
    }
    let mut x = pad;
    for (i, &s) in [16u32, 20, 24, 32].iter().enumerate() {
        let pm = render_size(s);
        for half in 0..2u32 {
            let bg = if half == 0 { [0x14u8, 0x17, 0x1C] } else { [0xF3, 0xF5, 0xF8] };
            let ox = half * (total_w / 2) + pad + [16u32, 20, 24, 32].iter().take(i).map(|q| q * 3 + 16).sum::<u32>();
            let _ = x;
            let mut tmp = image::RgbaImage::new(s, s);
            for yy in 0..s {
                for xx in 0..s {
                    tmp.put_pixel(xx, yy, image::Rgba([bg[0], bg[1], bg[2], 255]));
                }
            }
            composite(&mut tmp, &pm, 0, 0, bg);
            let big = image::imageops::resize(&tmp, s * 3, s * 3, image::imageops::FilterType::Nearest);
            image::imageops::overlay(&mut sheet, &big, ox as i64, (y0 + pad) as i64);
        }
        x += 0;
    }
    sheet.save(format!("{dir}/icon-preview.png"))?;
    println!("{dir}/brian.ico ({} bytes, sizes {:?})", ico.len(), ico_sizes(&ico));
    Ok(())
}

fn composite(dst: &mut image::RgbaImage, pm: &tiny_skia::Pixmap, ox: u32, oy: u32, bg: [u8; 3]) {
    for y in 0..pm.height() {
        for x in 0..pm.width() {
            let p = pm.pixel(x, y).unwrap();
            let a = p.alpha() as f32 / 255.0;
            let mix = |c: u8, b: u8| (c as f32 + b as f32 * (1.0 - a)).min(255.0) as u8; // premultiplied source
            if ox + x < dst.width() && oy + y < dst.height() {
                dst.put_pixel(ox + x, oy + y, image::Rgba([mix(p.red(), bg[0]), mix(p.green(), bg[1]), mix(p.blue(), bg[2]), 255]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ico_has_every_size_and_valid_png_payloads() {
        let ico = super::build_ico().unwrap();
        assert_eq!(super::ico_sizes(&ico), super::SIZES.to_vec());
        // each entry points at a PNG
        let n = super::SIZES.len();
        for i in 0..n {
            let off = u32::from_le_bytes(ico[6 + 16 * i + 12..6 + 16 * i + 16].try_into().unwrap()) as usize;
            assert_eq!(&ico[off..off + 4], &[0x89, b'P', b'N', b'G']);
        }
    }
}
