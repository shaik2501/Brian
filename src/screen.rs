use anyhow::{anyhow, Result};
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage, RgbaImage};
use std::time::Instant;

pub struct Frame {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Physical-pixel rect of the captured area in virtual-desktop coordinates (may be negative).
    pub screen_x: i32,
    pub screen_y: i32,
    pub screen_w: u32,
    pub screen_h: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sel {
    /// 0-based index into `monitors()` (sorted left-to-right, then top-to-bottom).
    Index(usize),
    /// The whole virtual desktop.
    All,
}

#[derive(Clone, Debug)]
pub struct MonInfo {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub primary: bool,
}

fn sorted() -> Result<Vec<xcap::Monitor>> {
    let mut m = xcap::Monitor::all().map_err(|e| anyhow!("monitor list: {e}"))?;
    if m.is_empty() {
        return Err(anyhow!("no monitor found"));
    }
    m.sort_by_key(|m| (m.x().unwrap_or(0), m.y().unwrap_or(0)));
    Ok(m)
}

pub fn monitors() -> Result<Vec<MonInfo>> {
    Ok(sorted()?
        .iter()
        .map(|m| MonInfo {
            x: m.x().unwrap_or(0),
            y: m.y().unwrap_or(0),
            w: m.width().unwrap_or(0),
            h: m.height().unwrap_or(0),
            primary: m.is_primary().unwrap_or(false),
        })
        .collect())
}

pub fn primary_index(mons: &[MonInfo]) -> usize {
    mons.iter().position(|m| m.primary).unwrap_or(0)
}

/// Index of the monitor whose rect contains the point.
pub fn monitor_at(mons: &[MonInfo], x: i32, y: i32) -> Option<usize> {
    mons.iter().position(|m| x >= m.x && x < m.x + m.w as i32 && y >= m.y && y < m.y + m.h as i32)
}

struct Grab {
    w: u32,
    h: u32,
    x: i32,
    y: i32,
    rgba: Vec<u8>,
}

fn grab(sel: Sel) -> Result<Grab> {
    let mons = sorted()?;
    match sel {
        Sel::Index(i) => {
            let m = mons.get(i).or(mons.first()).ok_or_else(|| anyhow!("no monitor"))?;
            let img = m.capture_image().map_err(|e| anyhow!("capture: {e}"))?;
            Ok(Grab { w: img.width(), h: img.height(), x: m.x().unwrap_or(0), y: m.y().unwrap_or(0), rgba: img.into_raw() })
        }
        Sel::All => {
            let mut shots = Vec::new();
            for m in &mons {
                let img = m.capture_image().map_err(|e| anyhow!("capture: {e}"))?;
                shots.push((m.x().unwrap_or(0), m.y().unwrap_or(0), img));
            }
            let minx = shots.iter().map(|s| s.0).min().unwrap();
            let miny = shots.iter().map(|s| s.1).min().unwrap();
            let maxx = shots.iter().map(|s| s.0 + s.2.width() as i32).max().unwrap();
            let maxy = shots.iter().map(|s| s.1 + s.2.height() as i32).max().unwrap();
            let (w, h) = ((maxx - minx) as usize, (maxy - miny) as usize);
            let mut canvas = vec![0u8; w * h * 4];
            for (sx, sy, img) in &shots {
                let (iw, ih) = (img.width() as usize, img.height() as usize);
                let raw = img.as_raw();
                for row in 0..ih {
                    let dy = (*sy - miny) as usize + row;
                    let dx = (*sx - minx) as usize;
                    let dst = (dy * w + dx) * 4;
                    canvas[dst..dst + iw * 4].copy_from_slice(&raw[row * iw * 4..(row + 1) * iw * 4]);
                }
            }
            Ok(Grab { w: w as u32, h: h as u32, x: minx, y: miny, rgba: canvas })
        }
    }
}

pub fn capture(sel: Sel, max_width: u32, quality: u8) -> Result<(Frame, u128)> {
    let t = Instant::now();
    let g = grab(sel)?;
    let (sw, sh) = (g.w, g.h);
    let raw = RgbaImage::from_raw(sw, sh, g.rgba).ok_or_else(|| anyhow!("bad image buffer"))?;
    let dynimg = DynamicImage::ImageRgba8(raw);
    let resized = if sw > max_width && max_width > 0 {
        let nh = ((sh as f64) * (max_width as f64) / (sw as f64)).round().max(1.0) as u32;
        dynimg.resize_exact(max_width, nh, FilterType::Triangle)
    } else {
        dynimg
    };
    let rgb = resized.to_rgb8();
    let (w, h) = (rgb.width(), rgb.height());
    let mut out = Vec::with_capacity(200_000);
    JpegEncoder::new_with_quality(&mut out, quality.clamp(10, 100))
        .encode_image(&rgb)
        .map_err(|e| anyhow!("jpeg: {e}"))?;
    Ok((
        Frame { jpeg: out, width: w, height: h, screen_x: g.x, screen_y: g.y, screen_w: sw, screen_h: sh },
        t.elapsed().as_millis(),
    ))
}

pub const THUMB_W: usize = 64;
pub const THUMB_H: usize = 36;

/// Fast 64x36 grayscale block-averaged thumbnail of the selected monitor (no JPEG).
pub fn thumb(sel: Sel) -> Result<Vec<u8>> {
    let g = grab(sel)?;
    let (w, h) = (g.w as usize, g.h as usize);
    let raw = &g.rgba;
    let mut out = Vec::with_capacity(THUMB_W * THUMB_H);
    for ty in 0..THUMB_H {
        let y0 = ty * h / THUMB_H;
        let y1 = ((ty + 1) * h / THUMB_H).max(y0 + 1);
        for tx in 0..THUMB_W {
            let x0 = tx * w / THUMB_W;
            let x1 = ((tx + 1) * w / THUMB_W).max(x0 + 1);
            let (mut sum, mut n) = (0u32, 0u32);
            let mut y = y0;
            while y < y1 {
                let mut x = x0;
                while x < x1 {
                    let i = (y * w + x) * 4;
                    sum += (raw[i] as u32 * 77 + raw[i + 1] as u32 * 150 + raw[i + 2] as u32 * 29) >> 8;
                    n += 1;
                    x += 4;
                }
                y += 4;
            }
            out.push((sum / n.max(1)) as u8);
        }
    }
    Ok(out)
}

/// Fraction (0..1) of thumbnail pixels that differ noticeably.
pub fn thumb_diff(a: &[u8], b: &[u8]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 1.0;
    }
    let n = a.iter().zip(b).filter(|(x, y)| (**x as i32 - **y as i32).abs() > 12).count();
    n as f32 / a.len() as f32
}

/// True if any thumbnail cell changed noticeably (sensitive: catches typed text).
pub fn thumb_changed(a: &[u8], b: &[u8]) -> bool {
    a.len() != b.len() || a.iter().zip(b).any(|(x, y)| (*x as i32 - *y as i32).abs() > 8)
}
