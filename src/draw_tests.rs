//! Planner tests on pictures made by code. The sheets (source | planned canvas) go to the folder in
//! BRIAN_DRAW_SHEETS when it is set.
use super::*;

fn shade(c: Colour, k: f32) -> Colour {
    [0, 1, 2].map(|i| (c[i] as f32 * k).clamp(0.0, 255.0) as u8)
}

fn mix(a: Colour, b: Colour, t: f32) -> Colour {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| (a[i] as f32 * (1.0 - t) + b[i] as f32 * t) as u8)
}

fn ellipse(img: &mut RgbImage, c: (f32, f32), r: (f32, f32), paint: impl Fn(f32, f32) -> Colour) {
    for y in (c.1 - r.1).max(0.0) as u32..((c.1 + r.1) as u32 + 1).min(img.height()) {
        for x in (c.0 - r.0).max(0.0) as u32..((c.0 + r.0) as u32 + 1).min(img.width()) {
            let (dx, dy) = ((x as f32 - c.0) / r.0, (y as f32 - c.1) / r.1);
            if dx * dx + dy * dy <= 1.0 {
                img.put_pixel(x, y, Rgb(paint(dx, dy)));
            }
        }
    }
}

/// A painted portrait in the old manner: hazy landscape, dark hair and dress, a shaded face with eyes, nose and
/// mouth, folded hands.
pub(crate) fn portrait(w: u32, h: u32) -> RgbImage {
    let k = w as f32 / 400.0;
    let mut img = RgbImage::from_fn(w, h, |x, y| {
        let (x, y) = (x as f32 / k, y as f32 / k);
        let sky = mix([150, 170, 150], [196, 190, 150], y / 220.0);
        let hill = 210.0 + 28.0 * (x / 45.0).sin() + 14.0 * (x / 17.0).sin();
        let near = 310.0 + 20.0 * (x / 60.0).cos();
        Rgb(if y > near { mix([104, 84, 48], [62, 50, 32], (y - near) / 200.0) } else if y > hill { mix([108, 122, 104], [120, 104, 66], (y - hill) / 110.0) } else { sky })
    });
    let e = |img: &mut RgbImage, cx: f32, cy: f32, rx: f32, ry: f32, c: Colour| ellipse(img, (cx * k, cy * k), (rx * k, ry * k), |_, _| c);
    // hair and veil, dress
    e(&mut img, 200.0, 225.0, 108.0, 150.0, [46, 30, 20]);
    e(&mut img, 200.0, 590.0, 185.0, 280.0, [34, 28, 24]);
    e(&mut img, 130.0, 500.0, 70.0, 120.0, [72, 46, 26]);
    e(&mut img, 280.0, 500.0, 70.0, 120.0, [60, 40, 24]);
    // neck and chest
    e(&mut img, 200.0, 300.0, 38.0, 70.0, [172, 130, 84]);
    e(&mut img, 200.0, 380.0, 80.0, 48.0, [200, 158, 104]);
    let skin: Colour = [214, 172, 114];
    ellipse(&mut img, (200.0 * k, 205.0 * k), (72.0 * k, 96.0 * k), |dx, dy| shade(skin, 1.08 - 0.30 * ((dx + 0.35).powi(2) + (dy + 0.25).powi(2)).min(1.0)));
    for (cx, side) in [(170.0, -1.0f32), (232.0, 1.0)] {
        e(&mut img, cx, 172.0, 22.0, 4.0, [120, 84, 52]);
        e(&mut img, cx, 187.0, 17.0, 9.0, [120, 82, 52]);
        e(&mut img, cx, 188.0, 14.0, 6.5, [226, 208, 172]);
        e(&mut img, cx + side * -1.0, 188.0, 6.5, 6.5, [78, 48, 24]);
        e(&mut img, cx + side * -1.0, 188.0, 3.2, 3.2, [18, 12, 8]);
        e(&mut img, cx + side * -1.0 - 2.0, 186.0, 1.6, 1.6, [240, 232, 210]);
    }
    // nose, mouth
    e(&mut img, 208.0, 214.0, 5.0, 24.0, [182, 136, 88]);
    e(&mut img, 196.0, 240.0, 6.0, 3.0, [126, 82, 52]);
    e(&mut img, 212.0, 240.0, 5.0, 3.0, [126, 82, 52]);
    e(&mut img, 202.0, 264.0, 27.0, 7.0, [164, 90, 66]);
    e(&mut img, 202.0, 262.0, 27.0, 2.0, [92, 46, 34]);
    e(&mut img, 176.0, 259.0, 5.0, 3.0, [128, 82, 52]);
    e(&mut img, 229.0, 259.0, 5.0, 3.0, [128, 82, 52]);
    // hands
    e(&mut img, 190.0, 520.0, 72.0, 30.0, [198, 154, 98]);
    e(&mut img, 232.0, 500.0, 56.0, 22.0, [212, 170, 112]);
    for i in 0..4 {
        let x = 214.0 + i as f32 * 14.0;
        paint_line(&mut img, &[((x * k) as i32, (492.0 * k) as i32), (((x + 30.0) * k) as i32, (518.0 * k) as i32)], (3.0 * k) as u32, [134, 98, 62]);
    }
    img
}

fn gradients(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        Rgb(if v < 0.5 { mix([20, 60, 160], [250, 180, 60], u) } else { mix([10, 10, 10], [245, 245, 245], u) })
    })
}

fn line_art(w: u32, h: u32) -> RgbImage {
    let mut img = blank(w, h);
    let (cx, cy, r) = (w as f32 / 2.0, h as f32 / 2.5, w as f32 / 3.0);
    let circle: Vec<(i32, i32)> = (0..=64).map(|i| (i as f32 / 64.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| ((cx + r * c) as i32, (cy + r * s) as i32)).collect();
    paint_line(&mut img, &circle, 4, [0, 0, 0]);
    for dx in [-0.35f32, 0.35] {
        paint_line(&mut img, &[((cx + dx * r) as i32, (cy - 0.25 * r) as i32)], 18, [0, 0, 0]);
    }
    let smile: Vec<(i32, i32)> = (0..=20).map(|i| i as f32 / 20.0 * 2.0 - 1.0).map(|t| ((cx + t * r * 0.5) as i32, (cy + r * 0.55 - t * t * r * 0.25) as i32)).collect();
    paint_line(&mut img, &smile, 4, [0, 0, 0]);
    paint_line(&mut img, &[(20, h as i32 - 40), (w as i32 / 2, h as i32 - 120), (w as i32 - 20, h as i32 - 40), (20, h as i32 - 40)], 3, [200, 30, 40]);
    img
}

fn noisy_photo(w: u32, h: u32) -> RgbImage {
    let mut seed = 0x2545F491u32;
    let mut img = RgbImage::from_fn(w, h, |x, y| Rgb(if y < h * 55 / 100 { mix([90, 150, 220], [200, 220, 240], y as f32 / h as f32 * 1.8) } else { mix([70, 130, 50], [40, 70, 30], x as f32 / w as f32) }));
    ellipse(&mut img, (w as f32 * 0.72, h as f32 * 0.18), (40.0, 40.0), |_, _| [250, 220, 90]);
    ellipse(&mut img, (w as f32 * 0.3, h as f32 * 0.5), (60.0, 90.0), |_, _| [36, 90, 40]);
    for y in h * 62 / 100..h * 85 / 100 {
        for x in w / 2..w * 82 / 100 {
            img.put_pixel(x, y, Rgb([170, 60, 45]));
        }
    }
    for p in img.pixels_mut() {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let n = (seed % 41) as i32 - 20;
        p.0 = p.0.map(|v| (v as i32 + n).clamp(0, 255) as u8);
    }
    img
}

fn sheet(name: &str, source: &RgbImage, result: &RgbImage) {
    let Ok(dir) = std::env::var("BRIAN_DRAW_SHEETS") else { return };
    let (w, h) = source.dimensions();
    let mut out = RgbImage::from_pixel(w * 2 + 30, h + 20, Rgb([90, 90, 90]));
    image::imageops::overlay(&mut out, source, 10, 10);
    image::imageops::overlay(&mut out, result, w as i64 + 20, 10);
    std::fs::create_dir_all(&dir).unwrap();
    out.save(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
}

fn any_brush(want: f32) -> u32 {
    want.round().max(1.0) as u32
}

fn inside(p: &Plan) -> bool {
    let (w, h) = (p.expect.width() as i32, p.expect.height() as i32);
    p.layers.iter().flat_map(|l| &l.passes).flat_map(|x| &x.strokes).flat_map(|s| &s.pts).all(|q| q.0 >= 0 && q.1 >= 0 && q.0 < w && q.1 < h)
}

/// The plan carried out on a fresh canvas, in order: what Paint would show.
fn replay(p: &Plan) -> RgbImage {
    let mut c = blank(p.expect.width(), p.expect.height());
    for l in &p.layers {
        for pass in &l.passes {
            for s in &pass.strokes {
                paint_line(&mut c, &s.pts, pass.width, l.colour);
            }
        }
    }
    c
}

fn run(name: &str, img: &RgbImage, style: Style, least: f32, most_de: f32) {
    let t = std::time::Instant::now();
    let p = plan(img, style, BUDGET_MS, &any_brush);
    let s = similarity(img, &p.expect);
    println!("DRAW {name}: {}x{} ssim {:.3} dE {:.1} drawing {:.0} s, {} strokes, {} colours (planned in {:.1} s)", img.width(), img.height(), s.ssim, s.delta_e, p.est_ms as f32 / 1000.0, p.strokes(), p.layers.len(), t.elapsed().as_secs_f32());
    sheet(name, img, &p.expect);
    assert!(inside(&p), "{name}: a stroke leaves the picture");
    assert!(p.est_ms <= BUDGET_MS, "{name}: {} ms", p.est_ms);
    assert!(replay(&p) == p.expect, "{name}: the expected canvas is what the strokes paint");
    assert!(s.ssim >= least && s.delta_e <= most_de, "{name}: ssim {} dE {}", s.ssim, s.delta_e);
}

#[test]
fn a_portrait_is_recognisable_and_in_time() {
    run("portrait", &portrait(420, 620), Style::Colour, 0.80, 6.0);
}

#[test]
fn a_large_portrait_keeps_the_time_budget() {
    run("portrait_large", &portrait(640, 940), Style::Colour, 0.78, 7.0);
}

#[test]
fn gradients_line_art_and_a_noisy_photo() {
    run("gradients", &gradients(480, 360), Style::Colour, 0.80, 8.0);
    run("line_art", &line_art(420, 480), Style::Colour, 0.75, 4.0);
    run("noisy_photo", &noisy_photo(560, 420), Style::Colour, 0.20, 14.0);
}

#[test]
fn a_sketch_is_one_colour() {
    let img = portrait(420, 620);
    let p = plan(&img, Style::Sketch, BUDGET_MS, &any_brush);
    println!("DRAW sketch: drawing {:.0} s, {} strokes, ssim {:.3}", p.est_ms as f32 / 1000.0, p.strokes(), similarity(&img, &p.expect).ssim);
    sheet("portrait_sketch", &img, &p.expect);
    assert_eq!(p.layers.len(), 1);
    assert!(inside(&p) && p.est_ms <= BUDGET_MS && p.strokes() > 50);
}

#[test]
fn a_short_budget_lowers_the_detail() {
    let img = portrait(420, 620);
    for budget in [60_000u64, 30_000] {
        let p = plan(&img, Style::Colour, budget, &any_brush);
        println!("DRAW budget {budget}: {} ms, ssim {:.3}", p.est_ms, similarity(&img, &p.expect).ssim);
        assert!(p.est_ms <= budget && p.strokes() > 0 && replay(&p) == p.expect);
    }
}

#[test]
fn borders_are_trimmed_and_the_picture_is_centred_with_its_proportions() {
    let mut framed = RgbImage::from_pixel(300, 400, Rgb([240, 240, 240]));
    image::imageops::overlay(&mut framed, &portrait(200, 300), 37, 61);
    let t = trim_borders(&framed);
    assert!(t.width().abs_diff(200) <= 2 && t.height().abs_diff(300) <= 2, "{:?}", t.dimensions());
    assert_eq!(trim_borders(&blank(100, 100)).dimensions(), (24, 24), "an empty picture stops at the smallest size");
    let area = Rect { x: 100, y: 200, w: 1000, h: 600 };
    let r = fit((200, 300), area);
    assert!((r.w * 3 - r.h * 2).abs() <= 3 && r.h < 600 && r.h > 540, "{r:?}");
    assert!(r.x > area.x && r.y > area.y && r.x + r.w < area.x + area.w && r.y + r.h < area.y + area.h);
    assert!((r.x - area.x - (area.x + area.w - r.x - r.w)).abs() <= 1, "centred");
}

#[test]
fn the_canvas_is_found_by_its_white_and_a_used_one_is_told_apart() {
    let mut window = RgbImage::from_pixel(900, 700, Rgb([230, 232, 238]));
    for y in 0..90 {
        for x in 0..900 {
            window.put_pixel(x, y, Rgb([249, 249, 249]));
        }
    }
    for y in 150..600 {
        for x in 120..780 {
            window.put_pixel(x, y, Rgb(WHITE));
        }
    }
    let all = Rect { x: 0, y: 0, w: 900, h: 700 };
    let r = largest_white(&window, all).unwrap();
    assert!((r.x - 120).abs() <= 2 && (r.y - 150).abs() <= 2 && (r.w - 660).abs() <= 3 && (r.h - 450).abs() <= 3, "{r:?}");
    assert!(surround_is_even(&window, r));
    assert_eq!(painted_share(&window, r).0, 0.0);
    // something is drawn: the largest white patch is bordered by the drawing
    paint_line(&mut window, &[(400, 151), (400, 598)], 14, [200, 0, 0]);
    paint_line(&mut window, &[(122, 300), (400, 420)], 14, [0, 90, 0]);
    let patch = largest_white(&window, all).unwrap();
    assert!(!surround_is_even(&window, patch), "{patch:?}");
    assert!(painted_share(&window, r).0 > 0.01);
}
