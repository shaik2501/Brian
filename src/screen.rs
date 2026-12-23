use anyhow::{anyhow, Result};
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage, RgbaImage};
use std::time::Instant;

#[derive(Clone)]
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
    let watched = match sel {
        Sel::Index(i) if crate::watch::watching().is_some() => monitors()?.get(i).and_then(|m| crate::watch::latest((m.x, m.y, m.x + m.w as i32, m.y + m.h as i32)).map(|(w, h, rgba)| Grab { w, h, x: m.x, y: m.y, rgba })),
        _ => None,
    };
    let g = match watched {
        Some(g) => g,
        None => grab(sel)?,
    };
    Ok((encode(g.x, g.y, g.w, g.h, g.rgba, max_width, quality)?, t.elapsed().as_millis()))
}

/// The picture the model gets, from the pixels of a screen whose top left is at (x, y).
pub fn encode(x: i32, y: i32, sw: u32, sh: u32, rgba: Vec<u8>, max_width: u32, quality: u8) -> Result<Frame> {
    let raw = RgbaImage::from_raw(sw, sh, rgba).ok_or_else(|| anyhow!("bad image buffer"))?;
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
    Ok(Frame { jpeg: out, width: w, height: h, screen_x: x, screen_y: y, screen_w: sw, screen_h: sh })
}

/// The pixels of `r` out of a grab whose top left is at `origin` (screens left of or above the primary are negative).
fn crop_rgba(origin: (i32, i32), w: u32, h: u32, rgba: &[u8], r: (i32, i32, i32, i32)) -> Option<RgbaImage> {
    let (l, t) = ((r.0 - origin.0).clamp(0, w as i32) as usize, (r.1 - origin.1).clamp(0, h as i32) as usize);
    let (rr, b) = ((r.2 - origin.0).clamp(0, w as i32) as usize, (r.3 - origin.1).clamp(0, h as i32) as usize);
    if rr <= l || b <= t {
        return None;
    }
    let mut out = Vec::with_capacity((rr - l) * (b - t) * 4);
    for y in t..b {
        out.extend_from_slice(&rgba[(y * w as usize + l) * 4..(y * w as usize + rr) * 4]);
    }
    RgbaImage::from_raw((rr - l) as u32, (b - t) as u32, out)
}

/// A full-resolution picture of a rectangle of the desktop (left, top, right, bottom in physical pixels).
pub fn region(r: (i32, i32, i32, i32)) -> Result<RgbaImage> {
    let mons = monitors()?;
    // one screen is grabbed when the rectangle lies on it, else the whole desktop
    let sel = mons.iter().position(|m| r.0 >= m.x && r.1 >= m.y && r.2 <= m.x + m.w as i32 && r.3 <= m.y + m.h as i32).map_or(Sel::All, Sel::Index);
    let g = grab(sel)?;
    crop_rgba((g.x, g.y), g.w, g.h, &g.rgba, r).ok_or_else(|| anyhow!("that area is not on a screen"))
}

#[cfg(test)]
mod region_tests {
    use super::*;

    #[test]
    fn a_region_of_a_screen_with_negative_coordinates() {
        let (w, h) = (8u32, 4u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % w) as u8, (i / w) as u8, 0, 255]).collect();
        let img = crop_rgba((-8, -4), w, h, &rgba, (-6, -3, -3, -1)).unwrap();
        assert_eq!(img.dimensions(), (3, 2));
        assert_eq!(img.get_pixel(0, 0).0, [2, 1, 0, 255]);
        assert_eq!(img.get_pixel(2, 1).0, [4, 2, 0, 255]);
        assert!(crop_rgba((-8, -4), w, h, &rgba, (10, 10, 20, 20)).is_none());
    }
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

/// A full-resolution grayscale copy of a region of the screen (the work window), for noticing small changes.
#[derive(Clone)]
pub struct Fine {
    pub w: usize,
    pub h: usize,
    pub luma: Vec<u8>,
}

/// Grab `region` (screen pixels: left, top, right, bottom; None = the whole selection) at full resolution.
pub fn fine(sel: Sel, region: Option<(i32, i32, i32, i32)>) -> Result<Fine> {
    let g = grab(sel)?;
    let (gw, gh) = (g.w as i32, g.h as i32);
    let (l, t, r, b) = match region {
        Some((l, t, r, b)) => ((l - g.x).clamp(0, gw), (t - g.y).clamp(0, gh), (r - g.x).clamp(0, gw), (b - g.y).clamp(0, gh)),
        None => (0, 0, gw, gh),
    };
    let (l, t, r, b) = if r - l < 8 || b - t < 8 { (0, 0, gw, gh) } else { (l, t, r, b) };
    let (w, h) = ((r - l) as usize, (b - t) as usize);
    let mut luma = Vec::with_capacity(w * h);
    for y in t..b {
        let row = (y as usize * g.w as usize + l as usize) * 4;
        for x in 0..w {
            let i = row + x * 4;
            luma.push(((g.rgba[i] as u32 * 77 + g.rgba[i + 1] as u32 * 150 + g.rgba[i + 2] as u32 * 29) >> 8) as u8);
        }
    }
    Ok(Fine { w, h, luma })
}

/// Did something real change between two grabs of the same region? Every pixel is compared. A thin blinking caret
/// (a line only a few pixels wide) is not a change; a 13 px tick or a 14 px change of text is.
pub fn fine_changed(a: &Fine, b: &Fine) -> bool {
    if a.w != b.w || a.h != b.h || a.luma.len() != b.luma.len() {
        return true;
    }
    let (mut minx, mut miny, mut maxx, mut maxy, mut n) = (usize::MAX, usize::MAX, 0usize, 0usize, 0usize);
    for y in 0..a.h {
        let row = y * a.w;
        for x in 0..a.w {
            if (a.luma[row + x] as i32 - b.luma[row + x] as i32).abs() > 24 {
                n += 1;
                minx = minx.min(x);
                maxx = maxx.max(x);
                miny = miny.min(y);
                maxy = maxy.max(y);
            }
        }
    }
    n >= 10 && maxx + 1 - minx >= 5 && maxy + 1 - miny >= 5
}

#[cfg(test)]
mod fine_tests {
    use super::*;

    fn blank(w: usize, h: usize) -> Fine {
        Fine { w, h, luma: vec![235; w * h] }
    }

    fn draw(f: &mut Fine, x0: usize, y0: usize, w: usize, h: usize, v: u8) {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                f.luma[y * f.w + x] = v;
            }
        }
    }

    /// OFF -> ON: the knob moves inside a 14 x 13 switch (the pill is drawn in both states)
    fn switch(f: &mut Fine, x: usize, y: usize, on: bool) {
        draw(f, x, y, 14, 13, 150);
        if on { draw(f, x + 7, y + 2, 5, 9, 20) } else { draw(f, x + 2, y + 2, 5, 9, 20) }
    }

    #[test]
    fn a_14_by_13_px_change_is_noticed_at_every_position() {
        for off in 0..100usize {
            let (x, y) = (30 + off * 7 % 331, 20 + off * 13 % 233);
            let (mut a, mut b) = (blank(400, 300), blank(400, 300));
            switch(&mut a, x, y, false);
            switch(&mut b, x, y, true);
            assert!(fine_changed(&a, &b), "switch at ({x},{y})");
        }
    }

    #[test]
    fn a_13_by_13_px_tick_is_noticed_at_every_position() {
        for off in 0..100usize {
            let (x, y) = (10 + off * 11 % 367, 15 + off * 7 % 261);
            let (mut a, mut b) = (blank(400, 300), blank(400, 300));
            for f in [&mut a, &mut b] {
                draw(f, x, y, 13, 1, 90);
                draw(f, x, y + 12, 13, 1, 90);
                draw(f, x, y, 1, 13, 90);
                draw(f, x + 12, y, 1, 13, 90);
            }
            // the tick mark: two short diagonal strokes, about 20 px
            for i in 0..4 {
                b.luma[(y + 6 + i) * 400 + x + 3 + i] = 20;
                b.luma[(y + 9 - i) * 400 + x + 6 + i + 1] = 20;
                b.luma[(y + 7 + i) * 400 + x + 3 + i] = 20;
            }
            for i in 0..4 {
                b.luma[(y + 6 - i) * 400 + x + 10 - i + 1] = 20;
                b.luma[(y + 7 - i) * 400 + x + 10 - i + 1] = 20;
            }
            assert!(fine_changed(&a, &b), "tick at ({x},{y})");
        }
    }

    #[test]
    fn a_blinking_caret_2_by_18_px_is_not_a_change() {
        for off in 0..100usize {
            let (x, y) = (5 + off * 13 % 380, 5 + off * 17 % 270);
            let (a, mut b) = (blank(400, 300), blank(400, 300));
            draw(&mut b, x, y, 2, 18, 20);
            assert!(!fine_changed(&a, &b), "caret at ({x},{y})");
        }
    }

    #[test]
    fn identical_grabs_and_different_sizes() {
        assert!(!fine_changed(&blank(50, 50), &blank(50, 50)));
        assert!(fine_changed(&blank(50, 50), &blank(60, 50)));
    }
}
