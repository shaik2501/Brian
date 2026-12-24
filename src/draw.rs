//! Turning a remembered picture into brush strokes. Pure code, no desktop: the planner paints into an in-memory
//! canvas that behaves like Paint (round brush of a given width, strokes in order, opaque colours), so that what it
//! plans and what it expects to see are the same thing. All stroke points are pixels of the placed picture.
use image::{Rgb, RgbImage};

pub type Colour = [u8; 3];
pub const WHITE: Colour = [255, 255, 255];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Colour,
    Sketch,
}

#[derive(Clone, Debug)]
pub struct Stroke {
    pub pts: Vec<(i32, i32)>,
}

/// Strokes of one colour and one brush width.
#[derive(Clone, Debug)]
pub struct Pass {
    pub width: u32,
    pub strokes: Vec<Stroke>,
}

/// Everything painted in one colour: the colour is chosen once.
#[derive(Clone, Debug)]
pub struct Layer {
    pub colour: Colour,
    pub passes: Vec<Pass>,
}

pub struct Plan {
    pub layers: Vec<Layer>,
    pub est_ms: u64,
    /// what the canvas should look like at the end
    pub expect: RgbImage,
}

impl Plan {
    pub fn strokes(&self) -> usize {
        self.layers.iter().flat_map(|l| &l.passes).map(|p| p.strokes.len()).sum()
    }
}

// ---- pacing: the drawing code waits exactly these times, so the estimate is made from them ----

/// Distance between two mouse points of one stroke (screen pixels).
pub const POINT_PX: i32 = 12;
/// Wait after each mouse point.
pub const POINT_MS: u64 = 3;
/// Waits around the button press and release of one stroke, together.
pub const STROKE_MS: u64 = 12;
/// Choosing an exact colour in Paint's dialog, and checking the layer afterwards.
pub const COLOUR_MS: u64 = 3000;
pub const WIDTH_MS: u64 = 400;
/// The longest the drawing itself may take.
pub const BUDGET_MS: u64 = 170_000;

pub fn stroke_ms(s: &Stroke) -> u64 {
    let points: i32 = s.pts.windows(2).map(|w| ((w[1].0 - w[0].0).abs().max((w[1].1 - w[0].1).abs()) + POINT_PX - 1) / POINT_PX).sum();
    // the real sleeps overshoot a little
    STROKE_MS + points.max(1) as u64 * POINT_MS + 3
}

fn estimate(layers: &[Layer]) -> u64 {
    layers.iter().map(|l| COLOUR_MS + l.passes.iter().map(|p| WIDTH_MS + p.strokes.iter().map(stroke_ms).sum::<u64>()).sum::<u64>()).sum()
}

// ---- pictures ----

fn close(a: &[u8; 3], b: &[u8; 3], t: i32) -> bool {
    (0..3).all(|i| (a[i] as i32 - b[i] as i32).abs() <= t)
}

/// Cut even borders (a frame, the page around a picture) from all four sides.
pub fn trim_borders(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let (mut l, mut t, mut r, mut b) = (0u32, 0u32, w, h);
    // one line is border when nearly all of it has one colour
    let even = |pts: Vec<[u8; 3]>| -> Option<[u8; 3]> {
        let mid = pts[pts.len() / 2];
        (pts.iter().filter(|p| close(p, &mid, 14)).count() * 100 >= pts.len() * 98).then_some(mid)
    };
    loop {
        let before = (l, t, r, b);
        if b - t > 24 && even((l..r).map(|x| img.get_pixel(x, t).0).collect()).is_some() {
            t += 1;
        }
        if b - t > 24 && even((l..r).map(|x| img.get_pixel(x, b - 1).0).collect()).is_some() {
            b -= 1;
        }
        if r - l > 24 && even((t..b).map(|y| img.get_pixel(l, y).0).collect()).is_some() {
            l += 1;
        }
        if r - l > 24 && even((t..b).map(|y| img.get_pixel(r - 1, y).0).collect()).is_some() {
            r -= 1;
        }
        if before == (l, t, r, b) {
            break;
        }
    }
    image::imageops::crop_imm(img, l, t, r - l, b - t).to_image()
}

/// Where a picture goes on a canvas: proportions kept, centred, with a small margin.
pub fn fit(pic: (u32, u32), area: Rect) -> Rect {
    let margin = (area.w.min(area.h) / 30).max(8);
    let (aw, ah) = ((area.w - 2 * margin).max(1) as f64, (area.h - 2 * margin).max(1) as f64);
    let k = (aw / pic.0.max(1) as f64).min(ah / pic.1.max(1) as f64);
    let (w, h) = (((pic.0 as f64 * k).floor() as i32).max(1), ((pic.1 as f64 * k).floor() as i32).max(1));
    Rect { x: area.x + (area.w - w) / 2, y: area.y + (area.h - h) / 2, w, h }
}

pub fn resize(img: &RgbImage, w: u32, h: u32) -> RgbImage {
    image::imageops::resize(img, w, h, image::imageops::FilterType::CatmullRom)
}

pub fn lab(c: Colour) -> [f32; 3] {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (lin(c[0]), lin(c[1]), lin(c[2]));
    let f = |t: f32| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
    let y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
    let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

pub fn delta(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn luma(c: [u8; 3]) -> f32 {
    0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32
}

// ---- similarity ----

#[derive(Clone, Copy, Debug)]
pub struct Score {
    /// structural similarity of the brightness, 0 to 1, on pictures at half size (as seen from a normal distance)
    pub ssim: f32,
    /// mean colour difference (CIE76; 2 is hardly visible, 50 is another colour)
    pub delta_e: f32,
}

fn half(img: &RgbImage) -> RgbImage {
    let (w, h) = ((img.width() / 2).max(8), (img.height() / 2).max(8));
    image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle)
}

pub fn similarity(a: &RgbImage, b: &RgbImage) -> Score {
    let (a, b) = (half(a), half(&if a.dimensions() == b.dimensions() { b.clone() } else { resize(b, a.width(), a.height()) }));
    let (w, h) = a.dimensions();
    let (mut sum, mut n) = (0f64, 0usize);
    for y0 in (0..h.saturating_sub(7)).step_by(4) {
        for x0 in (0..w.saturating_sub(7)).step_by(4) {
            let (mut ma, mut mb, mut aa, mut bb, mut ab) = (0f64, 0f64, 0f64, 0f64, 0f64);
            for y in y0..y0 + 8 {
                for x in x0..x0 + 8 {
                    let (p, q) = (luma(a.get_pixel(x, y).0) as f64, luma(b.get_pixel(x, y).0) as f64);
                    ma += p;
                    mb += q;
                    aa += p * p;
                    bb += q * q;
                    ab += p * q;
                }
            }
            let (ma, mb) = (ma / 64.0, mb / 64.0);
            let (va, vb, cov) = (aa / 64.0 - ma * ma, bb / 64.0 - mb * mb, ab / 64.0 - ma * mb);
            let (c1, c2) = (6.5025, 58.5225);
            sum += ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            n += 1;
        }
    }
    let de: f64 = a.pixels().zip(b.pixels()).map(|(p, q)| delta(lab(p.0), lab(q.0)) as f64).sum::<f64>() / (w * h) as f64;
    Score { ssim: (sum / n.max(1) as f64) as f32, delta_e: de as f32 }
}

// ---- the canvas in memory ----

/// Paint a polyline with a round brush, the way Paint does: every pixel whose centre is within half the width.
pub fn paint_line(img: &mut RgbImage, pts: &[(i32, i32)], width: u32, c: Colour) {
    let r = (width as f32 / 2.0).max(0.5);
    let ri = r.ceil() as i32;
    let (w, h) = (img.width() as i32, img.height() as i32);
    let one = [pts.first().copied().unwrap_or((0, 0)); 2];
    let segs: Vec<[(i32, i32); 2]> = if pts.len() < 2 { vec![one] } else { pts.windows(2).map(|s| [s[0], s[1]]).collect() };
    if pts.is_empty() {
        return;
    }
    for [a, b] in segs {
        let (dx, dy) = ((b.0 - a.0) as f32, (b.1 - a.1) as f32);
        let len2 = dx * dx + dy * dy;
        for y in (a.1.min(b.1) - ri).max(0)..=(a.1.max(b.1) + ri).min(h - 1) {
            for x in (a.0.min(b.0) - ri).max(0)..=(a.0.max(b.0) + ri).min(w - 1) {
                let (px, py) = ((x - a.0) as f32, (y - a.1) as f32);
                let t = if len2 > 0.0 { ((px * dx + py * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                if (px - t * dx).powi(2) + (py - t * dy).powi(2) <= r * r {
                    img.put_pixel(x as u32, y as u32, Rgb(c));
                }
            }
        }
    }
}

pub fn blank(w: u32, h: u32) -> RgbImage {
    RgbImage::from_pixel(w, h, Rgb(WHITE))
}

// ---- colours ----

fn median3(img: &RgbImage) -> RgbImage {
    let (w, h) = (img.width() as i32, img.height() as i32);
    RgbImage::from_fn(w as u32, h as u32, |x, y| {
        let mut v = [[0u8; 9]; 3];
        let mut n = 0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let p = img.get_pixel((x as i32 + dx).clamp(0, w - 1) as u32, (y as i32 + dy).clamp(0, h - 1) as u32);
                for c in 0..3 {
                    v[c][n] = p.0[c];
                }
                n += 1;
            }
        }
        Rgb([0, 1, 2].map(|c| {
            v[c].sort_unstable();
            v[c][4]
        }))
    })
}

/// k-means in Lab, without dithering. Pixels where the picture changes (eyes, edges) count more, so that small
/// details keep a colour of their own. Returns the colours and each pixel's colour number.
fn quantise(img: &RgbImage, k: usize) -> (Vec<Colour>, Vec<u8>) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let labs: Vec<[f32; 3]> = img.pixels().map(|p| lab(p.0)).collect();
    let step = (w * h / 12_000).max(1) | 1;
    let sample: Vec<(usize, f32)> = (0..w * h)
        .step_by(step)
        .map(|i| {
            let j = if i + 3 < w * h { i + 3 } else { i };
            let down = if i + 3 * w < w * h { i + 3 * w } else { i };
            (i, 1.0 + (delta(labs[i], labs[j]).max(delta(labs[i], labs[down])) / 8.0).min(4.0))
        })
        .collect();
    // farthest-point seeds: the same picture always gives the same plan
    let mean = sample.iter().fold([0f32; 3], |a, s| [a[0] + labs[s.0][0], a[1] + labs[s.0][1], a[2] + labs[s.0][2]]).map(|v| v / sample.len() as f32);
    let mut centres = vec![mean];
    let mut near: Vec<f32> = sample.iter().map(|s| delta(labs[s.0], mean)).collect();
    while centres.len() < k {
        let best = (0..sample.len()).max_by(|a, b| (near[*a].powi(2) * sample[*a].1).total_cmp(&(near[*b].powi(2) * sample[*b].1))).unwrap_or(0);
        if near[best] < 1.0 {
            break;
        }
        let c = labs[sample[best].0];
        centres.push(c);
        for (i, s) in sample.iter().enumerate() {
            near[i] = near[i].min(delta(labs[s.0], c));
        }
    }
    let nearest = |c: &[[f32; 3]], p: [f32; 3]| (0..c.len()).min_by(|a, b| delta(c[*a], p).total_cmp(&delta(c[*b], p))).unwrap_or(0);
    let mut sums = vec![[0f64; 7]; centres.len()];
    for _ in 0..12 {
        sums = vec![[0f64; 7]; centres.len()];
        for (i, weight) in &sample {
            let n = nearest(&centres, labs[*i]);
            let p = img.get_pixel((*i % w) as u32, (*i / w) as u32).0;
            for c in 0..3 {
                sums[n][c] += (labs[*i][c] * weight) as f64;
                sums[n][3 + c] += (p[c] as f32 * weight) as f64;
            }
            sums[n][6] += *weight as f64;
        }
        for (n, s) in sums.iter().enumerate() {
            if s[6] > 0.0 {
                centres[n] = [0, 1, 2].map(|c| (s[c] / s[6]) as f32);
            }
        }
    }
    let mut colours: Vec<Colour> = sums.iter().map(|s| if s[6] > 0.0 { [3, 4, 5].map(|c| (s[c] / s[6]).round() as u8) } else { WHITE }).collect();
    // near-white is the paper itself
    for c in colours.iter_mut() {
        if close(c, &WHITE, 10) {
            *c = WHITE;
        }
    }
    let final_lab: Vec<[f32; 3]> = colours.iter().map(|c| lab(*c)).collect();
    let labels = labs.iter().map(|p| nearest(&final_lab, *p) as u8).collect();
    (colours, labels)
}

/// Small specks take the colour around them; a small spot that stands out strongly (a glint, a pupil) stays.
fn merge_specks(labels: &mut [u8], colours: &[Colour], w: usize, h: usize, min: usize) {
    let labs: Vec<[f32; 3]> = colours.iter().map(|c| lab(*c)).collect();
    let mut seen = vec![false; w * h];
    let mut part = Vec::new();
    let mut around = vec![0usize; colours.len()];
    for start in 0..w * h {
        if seen[start] {
            continue;
        }
        let l = labels[start];
        seen[start] = true;
        part.clear();
        part.push(start);
        around.iter_mut().for_each(|a| *a = 0);
        let mut i = 0;
        while i < part.len() {
            let p = part[i];
            i += 1;
            let (x, y) = (p % w, p / w);
            for q in [(x > 0).then(|| p - 1), (x + 1 < w).then(|| p + 1), (y > 0).then(|| p - w), (y + 1 < h).then(|| p + w)].into_iter().flatten() {
                if labels[q] != l {
                    around[labels[q] as usize] += 1;
                } else if !seen[q] {
                    seen[q] = true;
                    part.push(q);
                }
            }
        }
        if part.len() >= min {
            continue;
        }
        let Some(to) = (0..colours.len()).filter(|c| around[*c] > 0).max_by_key(|c| around[*c]) else { continue };
        if part.len() >= min / 3 && delta(labs[l as usize], labs[to]) > 28.0 {
            continue;
        }
        for p in &part {
            labels[*p] = to as u8;
        }
    }
}

// ---- runs ----

/// The four directions strokes can run in.
pub const DIRS: [(i32, i32); 4] = [(1, 0), (1, -1), (1, 1), (0, 1)];

/// Distance from each pixel to the nearest pixel outside the mask (chamfer 3-4, in thirds of a pixel).
fn distances(mask: &[bool], w: usize, h: usize) -> Vec<u32> {
    let mut d: Vec<u32> = mask.iter().map(|m| if *m { u32::MAX / 2 } else { 0 }).collect();
    let pass = |d: &mut Vec<u32>, x: usize, y: usize, s: i64| {
        let i = y * w + x;
        for (dx, dy, c) in [(-1i64, 0i64, 3), (-1, -1, 4), (0, -1, 3), (1, -1, 4)] {
            let (nx, ny) = (x as i64 + dx * s, y as i64 + dy * s);
            // the edge of the picture is not a wall: the margin around it is free
            if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                d[i] = d[i].min(d[ny as usize * w + nx as usize] + c);
            }
        }
    };
    for y in 0..h {
        for x in 0..w {
            pass(&mut d, x, y, 1);
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            pass(&mut d, x, y, -1);
        }
    }
    d
}

/// The pixels of every scan line of one direction, `gap` pixels apart.
fn scan_lines(w: i32, h: i32, dir: (i32, i32), gap: f32) -> Vec<Vec<(i32, i32)>> {
    // the line a pixel is on: the value of n below is the same along the direction
    let n = |x: i32, y: i32| x * -dir.1 + y * dir.0;
    let corners = [n(0, 0), n(w - 1, 0), n(0, h - 1), n(w - 1, h - 1)];
    let (lo, hi) = (*corners.iter().min().unwrap(), *corners.iter().max().unwrap());
    let step = ((gap * if dir.0 != 0 && dir.1 != 0 { 1.414 } else { 1.0 }).floor() as i32).max(1);
    let mut wanted: Vec<i32> = (lo..=hi).step_by(step as usize).collect();
    if wanted.last() != Some(&hi) {
        wanted.push(hi);
    }
    wanted
        .into_iter()
        .map(|line| {
            let mut v = Vec::new();
            if dir.0 == 0 {
                let x = -line;
                if x >= 0 && x < w {
                    v.extend((0..h).map(|y| (x, y)));
                }
            } else {
                for x in 0..w {
                    let y = (line + x * dir.1) / dir.0;
                    if y >= 0 && y < h {
                        v.push((x, y));
                    }
                }
            }
            v
        })
        .filter(|v| !v.is_empty())
        .collect()
}

struct Sheet {
    canvas: RgbImage,
    w: i32,
    h: i32,
}

impl Sheet {
    /// Straight strokes of width `width` that paint pixels of `need` while the brush stays in `allowed`
    /// (`tight`: the whole brush must be inside, else only its centre).
    #[allow(clippy::too_many_arguments)]
    fn runs(&mut self, need: &[bool], dist: &[u32], colour: Colour, width: u32, dir: (i32, i32), tight: bool, out: &mut Vec<Stroke>) {
        let (w, h) = (self.w, self.h);
        let r = width as f32 / 2.0;
        let room = if tight { (r * 3.0) as u32 } else { 1 };
        let normal = if dir.0 != 0 && dir.1 != 0 { (-dir.1, dir.0) } else { (dir.1.abs(), dir.0.abs()) };
        let reach = if dir.0 != 0 && dir.1 != 0 { (r * 0.707) as i32 } else { r as i32 };
        let gap = if width <= 3 { (width.max(2) - 1) as f32 } else { width as f32 * 0.75 };
        // how many wanted pixels a brush at this place would still paint
        let useful = |sheet: &Sheet, x: i32, y: i32| {
            (-reach..=reach)
                .filter(|o| {
                    let (px, py) = (x + normal.0 * o, y + normal.1 * o);
                    px >= 0 && py >= 0 && px < w && py < h && need[(py * w + px) as usize] && sheet.canvas.get_pixel(px as u32, py as u32).0 != colour
                })
                .count()
        };
        let least = if tight { (width * width / 3) as usize } else { 1 };
        for line in scan_lines(w, h, dir, gap) {
            let mut i = 0;
            while i < line.len() {
                // one stretch the brush fits in
                let fits = |p: (i32, i32)| dist[(p.1 * w + p.0) as usize] >= room;
                if !fits(line[i]) {
                    i += 1;
                    continue;
                }
                let mut j = i;
                while j < line.len() && fits(line[j]) {
                    j += 1;
                }
                // inside it, from one wanted place to the next while the holes are short
                let marks: Vec<(usize, usize)> = (i..j).filter_map(|k| Some((k, useful(self, line[k].0, line[k].1))).filter(|m| m.1 > 0)).collect();
                let mut a = 0;
                while a < marks.len() {
                    let (mut b, mut gain) = (a, marks[a].1);
                    while b + 1 < marks.len() && marks[b + 1].0 - marks[b].0 <= (width as usize * 3).max(8) {
                        b += 1;
                        gain += marks[b].1;
                    }
                    if gain >= least {
                        let pts = vec![line[marks[a].0], line[marks[b].0]];
                        paint_line(&mut self.canvas, &pts, width, colour);
                        out.push(Stroke { pts });
                    }
                    a = b + 1;
                }
                i = j;
            }
        }
    }
}

// ---- lines ----

fn blur(v: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let r = (sigma * 2.5).ceil() as i64;
    let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let total: f32 = k.iter().sum();
    let run = |src: &[f32], dx: i64, dy: i64| {
        let mut out = vec![0f32; w * h];
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let mut s = 0.0;
                for (n, weight) in k.iter().enumerate() {
                    let o = n as i64 - r;
                    let (px, py) = ((x + o * dx).clamp(0, w as i64 - 1), (y + o * dy).clamp(0, h as i64 - 1));
                    s += src[py as usize * w + px as usize] * weight;
                }
                out[y as usize * w + x as usize] = s / total;
            }
        }
        out
    };
    run(&run(v, 1, 0), 0, 1)
}

/// Where the picture has a dark line or the dark side of an edge.
fn dark_lines(img: &RgbImage, sigma: f32, threshold: f32) -> Vec<bool> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let l: Vec<f32> = img.pixels().map(|p| luma(p.0)).collect();
    let (a, b) = (blur(&l, w, h, sigma), blur(&l, w, h, sigma * 2.2));
    (0..w * h).map(|i| a[i] - b[i] < -threshold).collect()
}

/// Zhang-Suen: a mask becomes lines one pixel wide.
fn thin(mask: &mut [bool], w: usize, h: usize) {
    loop {
        let mut changed = false;
        for phase in 0..2 {
            let mut gone = Vec::new();
            for y in 1..h.saturating_sub(1) {
                for x in 1..w.saturating_sub(1) {
                    let i = y * w + x;
                    if !mask[i] {
                        continue;
                    }
                    let p = [mask[i - w], mask[i - w + 1], mask[i + 1], mask[i + w + 1], mask[i + w], mask[i + w - 1], mask[i - 1], mask[i - w - 1]];
                    let n = p.iter().filter(|b| **b).count();
                    let turns = (0..8).filter(|k| !p[*k] && p[(*k + 1) % 8]).count();
                    let side = if phase == 0 { !(p[0] && p[2] && p[4]) && !(p[2] && p[4] && p[6]) } else { !(p[0] && p[2] && p[6]) && !(p[0] && p[4] && p[6]) };
                    if (2..=6).contains(&n) && turns == 1 && side {
                        gone.push(i);
                    }
                }
            }
            changed |= !gone.is_empty();
            for i in gone {
                mask[i] = false;
            }
        }
        if !changed {
            break;
        }
    }
}

/// Douglas-Peucker.
fn simplify(pts: &[(i32, i32)], tol: f32) -> Vec<(i32, i32)> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let (dx, dy) = ((b.0 - a.0) as f32, (b.1 - a.1) as f32);
    let len = (dx * dx + dy * dy).sqrt();
    let off = |p: (i32, i32)| {
        let (px, py) = ((p.0 - a.0) as f32, (p.1 - a.1) as f32);
        if len > 0.0 { (px * dy - py * dx).abs() / len } else { (px * px + py * py).sqrt() }
    };
    let far = (1..pts.len() - 1).max_by(|i, j| off(pts[*i]).total_cmp(&off(pts[*j]))).unwrap_or(1);
    if off(pts[far]) <= tol {
        return vec![a, b];
    }
    let mut v = simplify(&pts[..=far], tol);
    v.pop();
    v.extend(simplify(&pts[far..], tol));
    v
}

/// Lines one pixel wide followed into strokes; very short ones are left out.
fn trace(mut mask: Vec<bool>, w: usize, h: usize, shortest: usize) -> Vec<Stroke> {
    thin(&mut mask, w, h);
    let around = |mask: &[bool], p: (i32, i32)| {
        [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, 1), (-1, -1), (1, -1)].iter().map(|d| (p.0 + d.0, p.1 + d.1)).find(|q| q.0 >= 0 && q.1 >= 0 && q.0 < w as i32 && q.1 < h as i32 && mask[q.1 as usize * w + q.0 as usize])
    };
    let mut out = Vec::new();
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if !mask[y as usize * w + x as usize] {
                continue;
            }
            mask[y as usize * w + x as usize] = false;
            let mut chain = vec![(x, y)];
            // both ways from the first pixel
            for _ in 0..2 {
                while let Some(q) = around(&mask, *chain.last().unwrap()) {
                    mask[q.1 as usize * w + q.0 as usize] = false;
                    chain.push(q);
                }
                chain.reverse();
            }
            if chain.len() >= shortest {
                out.push(Stroke { pts: simplify(&chain, 1.0) });
            }
        }
    }
    out
}

// ---- the plan ----

#[derive(Clone, Copy, Debug)]
struct Detail {
    colours: usize,
    speck: usize,
    /// thick, middle and thin brush for a picture 500 pixels on its short side
    widths: [f32; 3],
}

const LEVELS: [Detail; 5] = [
    Detail { colours: 14, speck: 10, widths: [22.0, 9.0, 3.0] },
    Detail { colours: 12, speck: 18, widths: [24.0, 10.0, 3.5] },
    Detail { colours: 12, speck: 36, widths: [26.0, 11.0, 4.5] },
    Detail { colours: 10, speck: 70, widths: [30.0, 13.0, 6.0] },
    Detail { colours: 10, speck: 150, widths: [34.0, 16.0, 8.0] },
];

/// The brush the planner may ask for, turned into one the app has (screen pixels).
pub type Brush<'a> = &'a dyn Fn(f32) -> u32;

fn colour_plan(target: &RgbImage, level: &Detail, dir: (i32, i32), brush: Brush) -> (Vec<Layer>, RgbImage) {
    let (w, h) = (target.width() as usize, target.height() as usize);
    let scale = (w.min(h) as f32 / 500.0).clamp(0.5, 2.0);
    let smooth = median3(target);
    let (colours, mut labels) = quantise(&smooth, level.colours);
    merge_specks(&mut labels, &colours, w, h, ((level.speck as f32 * scale * scale) as usize).max(4));
    let mut area = vec![0usize; colours.len()];
    labels.iter().for_each(|l| area[*l as usize] += 1);
    // large areas first, dark ones (eyes, mouth, outlines) after everything else
    let mut order: Vec<usize> = (0..colours.len()).filter(|c| area[*c] > 0).collect();
    order.sort_by_key(|c| (luma(colours[*c]) < 75.0, usize::MAX - area[*c]));
    let mut rank = vec![0usize; colours.len()];
    order.iter().enumerate().for_each(|(i, c)| rank[*c] = i);

    let mut sheet = Sheet { canvas: blank(w as u32, h as u32), w: w as i32, h: h as i32 };
    let mut layers = Vec::new();
    for (i, c) in order.iter().enumerate() {
        let colour = colours[*c];
        let need: Vec<bool> = labels.iter().map(|l| *l as usize == *c).collect();
        // painting over what comes later does no harm
        let allowed: Vec<bool> = labels.iter().map(|l| rank[*l as usize] >= i).collect();
        let dist = distances(&allowed, w, h);
        let mut passes: Vec<Pass> = Vec::new();
        for (n, want) in level.widths.iter().enumerate() {
            let width = brush(want * scale).max(1);
            let last = n == level.widths.len() - 1;
            let mut strokes = Vec::new();
            sheet.runs(&need, &dist, colour, width, dir, !last, &mut strokes);
            if last {
                // what the slanted or straight lines missed, the other way round
                sheet.runs(&need, &dist, colour, width, if dir.1 == 0 { (0, 1) } else { (1, 0) }, false, &mut strokes);
            }
            if !strokes.is_empty() {
                match passes.iter_mut().find(|p| p.width == width) {
                    Some(p) => p.strokes.extend(strokes),
                    None => passes.push(Pass { width, strokes }),
                }
            }
        }
        if !passes.is_empty() {
            layers.push(Layer { colour, passes });
        }
    }
    // the fine dark lines of the picture, last of all, in its darkest colour
    if let Some(dark) = order.iter().map(|c| colours[*c]).min_by(|a, b| luma(*a).total_cmp(&luma(*b))).filter(|c| luma(*c) < 110.0) {
        let mut mask = dark_lines(target, 1.0 * scale.max(1.0), 9.0);
        let labs: Vec<[f32; 3]> = target.pixels().map(|p| lab(p.0)).collect();
        // only where the source itself is about as dark as that colour
        mask.iter_mut().zip(&labs).for_each(|(m, p)| *m &= p[0] < lab(dark)[0] + 14.0);
        let strokes = trace(mask, w, h, (9.0 * scale) as usize + 3);
        if !strokes.is_empty() {
            let width = brush(2.0 * scale).max(1);
            for s in &strokes {
                paint_line(&mut sheet.canvas, &s.pts, width, dark);
            }
            layers.push(Layer { colour: dark, passes: vec![Pass { width, strokes }] });
        }
    }
    (layers, sheet.canvas)
}

fn sketch_plan(target: &RgbImage, detail: f32, ink: Colour, brush: Brush) -> (Vec<Layer>, RgbImage) {
    let (w, h) = (target.width() as usize, target.height() as usize);
    let scale = (w.min(h) as f32 / 500.0).clamp(0.5, 2.0);
    let smooth = median3(target);
    let width = brush(2.5 * scale).max(1);
    let mut strokes = trace(dark_lines(&smooth, 1.2 * scale.max(1.0), 3.5 * detail), w, h, (8.0 * scale * detail) as usize + 3);
    // shade: hatching, closer where the picture is darker
    let l = blur(&smooth.pixels().map(|p| luma(p.0)).collect::<Vec<_>>(), w, h, 3.0 * scale);
    let mut canvas = blank(w as u32, h as u32);
    for (below, gap, dir) in [(165.0f32, 9.0f32, (1, -1)), (105.0, 9.0, (1, 1)), (55.0, 6.0, (1, 0))] {
        for line in scan_lines(w as i32, h as i32, dir, gap * scale * detail) {
            let mut start: Option<usize> = None;
            for i in 0..=line.len() {
                let inside = i < line.len() && l[line[i].1 as usize * w + line[i].0 as usize] < below;
                match (inside, start) {
                    (true, None) => start = Some(i),
                    (false, Some(a)) => {
                        if i - a >= 6 {
                            strokes.push(Stroke { pts: vec![line[a], line[i - 1]] });
                        }
                        start = None;
                    }
                    _ => {}
                }
            }
        }
    }
    for s in &strokes {
        paint_line(&mut canvas, &s.pts, width, ink);
    }
    let layers = if strokes.is_empty() { Vec::new() } else { vec![Layer { colour: ink, passes: vec![Pass { width, strokes }] }] };
    (layers, canvas)
}

/// The strokes that draw `target` (already at the size it takes on the canvas) within `budget_ms`: less detail
/// until the estimate fits. In colour, the direction of the strokes is the one that looks most like the picture.
pub fn plan(target: &RgbImage, style: Style, budget_ms: u64, brush: Brush) -> Plan {
    let done = |(layers, expect): (Vec<Layer>, RgbImage)| Plan { est_ms: estimate(&layers), layers, expect };
    if style == Style::Sketch {
        let mut p = done(sketch_plan(target, 1.0, [0, 0, 0], brush));
        for detail in [1.5f32, 2.2, 3.2, 5.0] {
            if p.est_ms <= budget_ms {
                break;
            }
            p = done(sketch_plan(target, detail, [0, 0, 0], brush));
        }
        return cut(p, budget_ms);
    }
    let mut chosen: Option<(f32, (i32, i32), Plan)> = None;
    let mut dir = DIRS[0];
    for level in &LEVELS {
        let try_dirs: &[(i32, i32)] = if chosen.is_none() { &DIRS } else { std::slice::from_ref(&dir) };
        let mut best: Option<(f32, (i32, i32), Plan)> = None;
        for d in try_dirs {
            let p = done(colour_plan(target, level, *d, brush));
            // likeness for the time: a minute of drawing is worth a hundredth
            let value = similarity(target, &p.expect).ssim - p.est_ms as f32 / 6_000_000.0;
            if best.as_ref().is_none_or(|b| value > b.0) {
                best = Some((value, *d, p));
            }
        }
        let best = best.expect("one direction at least");
        dir = best.1;
        let fits = best.2.est_ms <= budget_ms;
        chosen = Some(best);
        if fits {
            break;
        }
    }
    cut(chosen.expect("one level at least").2, budget_ms)
}

/// The last guard of the time: if even the coarsest plan is too long, its final strokes are left out.
fn cut(mut p: Plan, budget_ms: u64) -> Plan {
    if p.est_ms <= budget_ms {
        return p;
    }
    let mut spent = 0u64;
    for l in &mut p.layers {
        spent += COLOUR_MS;
        for pass in &mut l.passes {
            spent += WIDTH_MS;
            pass.strokes.retain(|s| {
                spent += stroke_ms(s);
                spent <= budget_ms
            });
        }
        l.passes.retain(|x| !x.strokes.is_empty());
    }
    p.layers.retain(|l| !l.passes.is_empty());
    p.est_ms = estimate(&p.layers);
    let mut canvas = blank(p.expect.width(), p.expect.height());
    for l in &p.layers {
        for pass in &l.passes {
            for s in &pass.strokes {
                paint_line(&mut canvas, &s.pts, pass.width, l.colour);
            }
        }
    }
    p.expect = canvas;
    p
}

// ---- finding the canvas in a picture of the window ----

fn is_white(p: [u8; 3]) -> bool {
    p[0] >= 254 && p[1] >= 254 && p[2] >= 254
}

/// The largest rectangle of pure white inside `within` (checked on every second pixel).
pub fn largest_white(img: &RgbImage, within: Rect) -> Option<Rect> {
    let (x0, y0) = (within.x.max(0), within.y.max(0));
    let (x1, y1) = ((within.x + within.w).min(img.width() as i32), (within.y + within.h).min(img.height() as i32));
    let (cols, rows) = (((x1 - x0) / 2).max(0) as usize, ((y1 - y0) / 2).max(0) as usize);
    if cols == 0 || rows == 0 {
        return None;
    }
    let mut heights = vec![0usize; cols];
    let mut best: (usize, Rect) = (0, Rect { x: 0, y: 0, w: 0, h: 0 });
    for row in 0..rows {
        for (col, height) in heights.iter_mut().enumerate() {
            let p = img.get_pixel((x0 + col as i32 * 2) as u32, (y0 + row as i32 * 2) as u32).0;
            *height = if is_white(p) { *height + 1 } else { 0 };
        }
        let mut stack: Vec<usize> = Vec::new();
        for col in 0..=cols {
            let here = heights.get(col).copied().unwrap_or(0);
            while let Some(&top) = stack.last() {
                if heights[top] <= here {
                    break;
                }
                stack.pop();
                let left = stack.last().map_or(0, |l| l + 1);
                let area = heights[top] * (col - left);
                if area > best.0 {
                    best = (area, Rect { x: x0 + left as i32 * 2, y: y0 + (row + 1 - heights[top]) as i32 * 2, w: (col - left) as i32 * 2 - 1, h: heights[top] as i32 * 2 - 1 });
                }
            }
            stack.push(col);
        }
    }
    (best.1.w >= 120 && best.1.h >= 120).then_some(best.1)
}

/// The part of `r` that holds paint: the share of pixels that differ from the most common colour, and that colour.
pub fn painted_share(img: &RgbImage, r: Rect) -> (f32, Colour) {
    let mut count: std::collections::HashMap<Colour, usize> = std::collections::HashMap::new();
    let pts: Vec<Colour> = (r.y.max(0)..(r.y + r.h).min(img.height() as i32)).flat_map(|y| (r.x.max(0)..(r.x + r.w).min(img.width() as i32)).map(move |x| (x, y))).map(|(x, y)| img.get_pixel(x as u32, y as u32).0).collect();
    pts.iter().for_each(|p| *count.entry(*p).or_default() += 1);
    let Some((&main, _)) = count.iter().max_by_key(|c| c.1) else { return (1.0, [0; 3]) };
    let other = pts.iter().filter(|p| !close(p, &main, 3)).count();
    (other as f32 / pts.len() as f32, main)
}

/// Is the white rectangle `r` the whole canvas? A canvas lies on one even, not white, surround. A white patch
/// inside a drawing is bordered by the drawing itself.
pub fn surround_is_even(img: &RgbImage, r: Rect) -> bool {
    let out = 7;
    let sides: [Vec<(i32, i32)>; 4] = [
        (r.x..r.x + r.w).step_by(3).map(|x| (x, r.y - out)).collect(),
        (r.x..r.x + r.w).step_by(3).map(|x| (x, r.y + r.h + out)).collect(),
        (r.y..r.y + r.h).step_by(3).map(|y| (r.x - out, y)).collect(),
        (r.y..r.y + r.h).step_by(3).map(|y| (r.x + r.w + out, y)).collect(),
    ];
    let mut mids: Vec<Colour> = Vec::new();
    for side in &sides {
        let px: Vec<Colour> = side.iter().filter(|p| p.0 >= 0 && p.1 >= 0 && p.0 < img.width() as i32 && p.1 < img.height() as i32).map(|p| img.get_pixel(p.0 as u32, p.1 as u32).0).collect();
        // a side at the very edge of the window: nothing to see there
        if px.is_empty() {
            continue;
        }
        let mut reds: Vec<Colour> = px.clone();
        reds.sort_by_key(|c| luma(*c) as u32);
        let mid = reds[reds.len() / 2];
        if is_white(mid) || px.iter().filter(|p| close(p, &mid, 8)).count() * 100 < px.len() * 85 {
            return false;
        }
        mids.push(mid);
    }
    mids.len() >= 3 && mids.iter().all(|m| close(m, &mids[0], 28))
}

#[cfg(test)]
#[path = "draw_tests.rs"]
pub(crate) mod tests;
