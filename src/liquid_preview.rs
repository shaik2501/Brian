//! `--liquid-preview <dir>`: contact sheet, zoom sheet, a real-speed APNG and render timings for the liquid bubble.
use crate::bubble::{render_with, Look};
use crate::liquid::Liquid;
use std::time::Instant;
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};

/// A speech-like mic level for demos and previews: phrases with syllables, quiet to loud, never looping.
pub fn speech_level(t: f32) -> f32 {
    let phrase = |a: f32, b: f32| -> f32 {
        // smooth on/off window
        let s = |x: f32| x.clamp(0.0, 1.0) * x.clamp(0.0, 1.0) * (3.0 - 2.0 * x.clamp(0.0, 1.0));
        s((t - a) / 0.12) * (1.0 - s((t - b) / 0.2))
    };
    // loudness grows over the sequence: quiet, medium, loud
    let vol = 0.12 + 0.8 * ((t - 0.5) / 3.2).clamp(0.0, 1.0);
    let syl = 0.45 + 0.55 * (std::f32::consts::TAU * 3.7 * t + 0.6 * (1.1 * t).sin()).sin().abs();
    let slow = 0.75 + 0.25 * (1.9 * t).sin();
    let on = phrase(0.5, 1.7).max(phrase(1.95, 3.1)).max(phrase(3.3, 4.5));
    (0.03 + vol * syl * slow * on).clamp(0.0, 1.0)
}

fn bg(dark: bool) -> Color {
    if dark { Color::from_rgba8(0x2A, 0x2E, 0x37, 255) } else { Color::from_rgba8(0xE9, 0xEA, 0xF0, 255) }
}

fn draw_cell(out: &mut Pixmap, cell: &mut Pixmap, liq: &Liquid, u: f32, dark: bool, x: i32, y: i32) {
    cell.fill(bg(dark));
    let mut tmp = Pixmap::new(cell.width(), cell.height()).unwrap();
    let shape = if liq.active() { Some(liq.shape(0.0, false)) } else { None };
    render_with(&mut tmp, &Look::default(), u, shape.as_ref());
    cell.draw_pixmap(0, 0, tmp.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    out.draw_pixmap(x, y, cell.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

/// Run the simulation at 4 ms steps and call `f` at each listed time (seconds from the start).
struct Sim {
    liq: Liquid,
    t: f32,
}
impl Sim {
    fn new() -> Self {
        Sim { liq: Liquid::new(), t: 0.0 }
    }
    fn run_to(&mut self, until: f32, want: bool, level: impl Fn(f32) -> f32) {
        while self.t < until - 1e-6 {
            let dt = (until - self.t).min(0.004);
            self.t += dt;
            self.liq.step(dt, want, level(self.t), false);
        }
    }
}

/// `sheet.png` (the looks of hands-free listening, light and dark) and `strip.png` (3 s of quiet listening).
pub fn standby_sheets(dir: &str) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let font = crate::overlay::load_font();
    let u = 1.5f32;
    let cell = (crate::bubble::WIN * u).ceil() as u32;
    let lab = 26u32;
    let settled = |level: f32, secs: f32, reduce: bool| {
        let mut l = Liquid::new();
        let mut t = 0.0;
        while t < secs {
            l.step(0.004, true, level, reduce);
            t += 0.004;
        }
        l
    };
    let mut half = settled(0.0, 1.0, false);
    half.m = 0.5;
    let mut working = settled(0.0, 2.6, false);
    working.turn = 1.4;
    let looks: Vec<(&str, Option<Liquid>, Look, bool)> = vec![
        ("quiet listening", Some(settled(0.0, 1.3, false)), Look::default(), false),
        ("speaking softly", Some(settled(0.25, 1.5, false)), Look { orb: 1.025, ..Default::default() }, false),
        ("speaking loudly", Some(settled(0.95, 1.8, false)), Look { orb: 1.095, ..Default::default() }, false),
        ("working, listening", Some(working), Look { look: (2.8, 1.0), ..Default::default() }, false),
        ("melt halfway", Some(half), Look::default(), false),
        ("reduced motion", Some(settled(0.0, 1.0, true)), Look::default(), true),
        ("idle star", None, Look::default(), false),
    ];
    let mut cellpm = Pixmap::new(cell, cell).unwrap();
    let mut tmp = Pixmap::new(cell, cell).unwrap();
    let mut put = |out: &mut Pixmap, liq: Option<&Liquid>, lk: &Look, reduce: bool, dark: bool, x: u32, y: u32, name: &str| {
        cellpm.fill(bg(dark));
        let shape = liq.map(|l| l.shape(0.0, reduce));
        render_with(&mut tmp, lk, u, shape.as_ref());
        cellpm.draw_pixmap(0, 0, tmp.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        out.draw_pixmap(x as i32, y as i32, cellpm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        if let Some(f) = &font {
            crate::bubble::draw_text(out, f, name, x as f32 + 8.0, (y + cell) as f32 + 4.0, 16.0);
        }
    };
    let grey = Color::from_rgba8(0x3D, 0x3D, 0x3D, 255);
    let mut sheet = Pixmap::new(cell * looks.len() as u32, (cell + lab) * 2).unwrap();
    sheet.fill(grey);
    for (row, dark) in [false, true].into_iter().enumerate() {
        for (i, (name, liq, lk, reduce)) in looks.iter().enumerate() {
            put(&mut sheet, liq.as_ref(), lk, *reduce, dark, i as u32 * cell, row as u32 * (cell + lab), name);
        }
    }
    sheet.save_png(format!("{dir}/sheet.png")).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut strip = Pixmap::new(cell * 6, (cell + lab) * 2).unwrap();
    strip.fill(grey);
    let mut liq = settled(0.0, 1.0, false);
    for i in 0..12u32 {
        put(&mut strip, Some(&liq), &Look::default(), false, i >= 6, (i % 6) * cell, (i / 6) * (cell + lab), &format!("quiet {:.2} s", i as f32 * 0.25));
        for _ in 0..5 {
            liq.step(0.05, true, 0.0, false);
        }
    }
    strip.save_png(format!("{dir}/strip.png")).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    /// `BUBBLE_SHEET_DIR=<dir> cargo test -- --ignored standby_sheets_to_a_folder`
    #[test]
    #[ignore]
    fn standby_sheets_to_a_folder() {
        let dir = std::env::var("BUBBLE_SHEET_DIR").expect("BUBBLE_SHEET_DIR");
        super::standby_sheets(&dir).unwrap();
    }
}

pub fn run(dir: &str) -> anyhow::Result<()> {
    standby_sheets(dir)?;
    let font = crate::overlay::load_font();
    let label = |out: &mut Pixmap, s: &str, x: f32, y: f32| {
        if let Some(f) = &font {
            crate::bubble::draw_text(out, f, s, x, y, 14.0);
        }
    };

    // ---- contact sheet ----
    let u = 1.0f32;
    let cell = (crate::bubble::WIN * u).ceil() as u32;
    let lab = 22u32;
    let cols = 8u32;
    let rows_per_bg = 3u32;
    let (sw, sh) = (cell * cols, (cell + lab) * rows_per_bg * 2);
    let mut sheet = Pixmap::new(sw, sh).unwrap();
    sheet.fill(Color::from_rgba8(0x3D, 0x3D, 0x3D, 255));
    let mut cellpm = Pixmap::new(cell, cell).unwrap();
    let in_ms = [0.0f32, 40.0, 80.0, 120.0, 170.0, 230.0, 300.0, 420.0];
    let out_ms = [0.0f32, 50.0, 100.0, 150.0, 210.0, 280.0, 360.0, 480.0];
    for (bi, dark) in [true, false].into_iter().enumerate() {
        let y0 = bi as u32 * rows_per_bg * (cell + lab);
        // row 1: key down (quiet mic)
        let mut s = Sim::new();
        for (i, ms) in in_ms.iter().enumerate() {
            s.run_to(ms / 1000.0, true, |_| 0.05);
            let (x, y) = (i as u32 * cell, y0);
            draw_cell(&mut sheet, &mut cellpm, &s.liq, u, dark, x as i32, y as i32);
            label(&mut sheet, &format!("in {} ms  m={:.2}", *ms as i32, s.liq.m), x as f32 + 6.0, (y + cell) as f32 + 3.0);
        }
        // row 2: listening quiet / medium / loud, two moments each, plus two more loud ones
        let mut cells: Vec<(String, f32, f32)> = Vec::new(); // label, level, extra seconds
        for (name, lv) in [("quiet", 0.05f32), ("medium", 0.4), ("loud", 0.9)] {
            cells.push((format!("{name}"), lv, 0.0));
            cells.push((format!("{name} +0.45 s"), lv, 0.45));
        }
        cells.push(("loud +0.9 s".into(), 0.9, 0.9));
        cells.push(("loud +1.4 s".into(), 0.9, 1.4));
        for (i, (name, lv, extra)) in cells.iter().enumerate() {
            let mut s = Sim::new();
            // jittery mic around the level so the smoothing shows
            let level = |t: f32| (lv * (0.8 + 0.2 * (t * 23.0).sin())).clamp(0.0, 1.0);
            s.run_to(1.6 + extra, true, level);
            let (x, y) = (i as u32 * cell, y0 + cell + lab);
            draw_cell(&mut sheet, &mut cellpm, &s.liq, u, dark, x as i32, y as i32);
            label(&mut sheet, &format!("listening {name}"), x as f32 + 6.0, (y + cell) as f32 + 3.0);
        }
        // row 3: key up from a quiet and then loud state
        let mut s = Sim::new();
        s.run_to(1.5, true, |_| 0.3);
        let t_up = s.t;
        for (i, ms) in out_ms.iter().enumerate() {
            s.run_to(t_up + ms / 1000.0, false, |_| 0.0);
            let (x, y) = (i as u32 * cell, y0 + 2 * (cell + lab));
            draw_cell(&mut sheet, &mut cellpm, &s.liq, u, dark, x as i32, y as i32);
            label(&mut sheet, &format!("out {} ms  m={:.2}", *ms as i32, s.liq.m), x as f32 + 6.0, (y + cell) as f32 + 3.0);
        }
    }
    sheet.save_png(format!("{dir}/liquid-contact-sheet.png")).map_err(|e| anyhow::anyhow!("{e}"))?;

    // ---- zoom sheet: the in-between frames, big ----
    let zu = 2.5f32;
    let zc = (crate::bubble::WIN * zu).ceil() as u32;
    let mut zoom = Pixmap::new(zc * 4, (zc + lab) * 2).unwrap();
    let mut zcell = Pixmap::new(zc, zc).unwrap();
    for (row, dark) in [true, false].into_iter().enumerate() {
        let mut s = Sim::new();
        for (i, ms) in [50.0f32, 90.0, 140.0, 200.0].iter().enumerate() {
            s.run_to(ms / 1000.0, true, |_| 0.05);
            draw_cell(&mut zoom, &mut zcell, &s.liq, zu, dark, (i as u32 * zc) as i32, (row as u32 * (zc + lab)) as i32);
        }
    }
    zoom.save_png(format!("{dir}/liquid-zoom-in.png")).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut zoom2 = Pixmap::new(zc * 4, (zc + lab) * 2).unwrap();
    for (row, lv) in [0.1f32, 0.9].into_iter().enumerate() {
        let mut s = Sim::new();
        for (i, at) in [1.2f32, 1.8, 2.4, 3.0].iter().enumerate() {
            s.run_to(*at, true, |t| (lv * (0.8 + 0.2 * (t * 23.0).sin())).clamp(0.0, 1.0));
            draw_cell(&mut zoom2, &mut zcell, &s.liq, zu, true, (i as u32 * zc) as i32, (row as u32 * (zc + lab)) as i32);
        }
    }
    zoom2.save_png(format!("{dir}/liquid-zoom-listening.png")).map_err(|e| anyhow::anyhow!("{e}"))?;

    // ---- APNG at real speed (30 fps), driven by the speech-like level ----
    let fps = 30.0f32;
    let total = 6.2f32;
    let key_down = 0.25f32;
    let key_up = 4.9f32;
    let nframes = (total * fps) as u32;
    let gu = 1.0f32;
    let gs = (crate::bubble::WIN * gu).ceil() as u32;
    let path = format!("{dir}/liquid-sequence.apng");
    {
        let file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        let mut enc = png::Encoder::new(file, gs, gs);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_animated(nframes, 0)?;
        enc.set_frame_delay(1, fps as u16)?;
        let mut w = enc.write_header()?;
        let mut s = Sim::new();
        let mut frame = Pixmap::new(gs, gs).unwrap();
        let mut tmp = Pixmap::new(gs, gs).unwrap();
        for f in 0..nframes {
            let t = f as f32 / fps;
            let want = t >= key_down && t < key_up;
            s.run_to(t, want, |tt| speech_level(tt - key_down));
            frame.fill(bg(true));
            let shape = if s.liq.active() { Some(s.liq.shape(0.0, false)) } else { None };
            render_with(&mut tmp, &Look::default(), gu, shape.as_ref());
            frame.draw_pixmap(0, 0, tmp.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            w.write_image_data(frame.data())?;
        }
        w.finish()?;
    }

    // ---- timings: render + copy into the window bitmap, at 60 fps pacing, 100 % and 200 % ----
    let mut report = String::new();
    for (name, bu) in [("100%", 1.0f32), ("200%", 2.0)] {
        let size = (crate::bubble::WIN * bu).ceil() as u32;
        let mut pm = Pixmap::new(size, size).unwrap();
        let mut dst = vec![0u8; (size * size * 4) as usize];
        let mut s = Sim::new();
        let mut times: Vec<f64> = Vec::new();
        for f in 0..900 {
            let t = f as f32 / 60.0;
            let want = t < 12.0;
            s.run_to(t, want, |tt| speech_level(tt % 5.0));
            let t0 = Instant::now();
            let shape = if s.liq.active() { Some(s.liq.shape(0.0, false)) } else { None };
            render_with(&mut pm, &Look::default(), bu, shape.as_ref());
            for (d, p) in dst.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
                d[0] = p[2];
                d[1] = p[1];
                d[2] = p[0];
                d[3] = p[3];
            }
            std::hint::black_box(&dst);
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let avg = times.iter().sum::<f64>() / times.len() as f64;
        let p99 = times[(times.len() as f64 * 0.99) as usize];
        report.push_str(&format!("{name}: render per frame avg {avg:.2} ms, p99 {p99:.2} ms, max {:.2} ms ({} frames)\n", times[times.len() - 1], times.len()));
    }
    std::fs::write(format!("{dir}/liquid-timings.txt"), &report)?;
    print!("{report}");
    println!("wrote {dir}/liquid-contact-sheet.png, liquid-zoom-in.png, liquid-zoom-listening.png, liquid-sequence.apng, liquid-timings.txt");
    Ok(())
}
