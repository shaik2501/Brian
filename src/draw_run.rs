//! Drawing a planned picture on a `Board` (the real Paint window, or a pretend one in tests): calibrate the brush,
//! choose colours, paint the strokes, read the canvas back and redo what was lost, stop honestly.
use crate::draw::{self, Colour, Rect, Score, Style};
use image::{Rgb, RgbImage};
use std::time::Instant;

/// Why drawing ended early.
#[derive(Clone, Debug, PartialEq)]
pub enum Halt {
    Stopped,
    /// the user said something new while Brian drew
    NewInstruction,
    /// the window moved, was covered or left the front
    Changed(String),
    Failed(String),
}

impl Halt {
    pub fn words(&self) -> String {
        match self {
            Halt::Stopped => "stopped by the user".into(),
            Halt::NewInstruction => "the user gave a new instruction".into(),
            Halt::Changed(w) | Halt::Failed(w) => w.clone(),
        }
    }
}

/// The drawing app. All points are pixels of the canvas (0, 0 = its top left).
pub trait Board {
    /// Before anything is done: same window, in front, same place, the user not at the mouse or keyboard.
    fn ready(&mut self) -> Result<(), Halt>;
    /// 0 = the brush, 1 = the pencil.
    fn select_tool(&mut self, n: u32) -> bool;
    fn set_size(&mut self, units: u32) -> Result<(), String>;
    /// `palette`: the nearest of the app's own colours instead of the exact one. Returns the colour chosen.
    fn set_colour(&mut self, c: Colour, palette: bool) -> Result<Colour, String>;
    /// One press, move along the points, release. false: the user's mouse or keyboard cut it short.
    fn stroke(&mut self, pts: &[(i32, i32)]) -> Result<bool, Halt>;
    /// The canvas as it is now.
    fn capture(&mut self) -> Result<RgbImage, Halt>;
    fn undo(&mut self) -> Result<(), Halt>;
    fn progress(&mut self, percent: u32);
    /// Screen pixels a stroke is wide with that brush size, when the app is known without a test stroke.
    fn brush_px(&self, _units: u32) -> Option<f32> {
        None
    }
}

pub struct Report {
    pub score: Score,
    pub strokes: usize,
    pub redone: usize,
    pub secs: u64,
    pub notes: Vec<String>,
    pub halt: Option<Halt>,
}

impl Report {
    /// What the model is told.
    pub fn words(&self) -> String {
        let notes = if self.notes.is_empty() { String::new() } else { format!(" {}.", self.notes.join(". ")) };
        let head = match &self.halt {
            None => "Drawing finished".to_string(),
            Some(h) => format!("NOT finished ({}): only part is drawn", h.words()),
        };
        format!(
            "{head}: {} strokes in {} s. Likeness to the picture (compared by Brian): {:.2} of 1, mean colour difference {:.0}.{notes} Look at the screenshot and say honestly how it went: it is a brush painting made with strokes, never call it perfect.",
            self.strokes, self.secs, self.score.ssim, self.score.delta_e
        )
    }
}

/// The height of the paint at column `x` of the canvas.
fn thickness(img: &RgbImage, x: i32, y: i32) -> u32 {
    let painted = |yy: i32| yy >= 0 && (yy as u32) < img.height() && img.get_pixel(x as u32, yy as u32).0.iter().any(|v| *v < 225);
    if !painted(y) && !painted(y + 1) && !painted(y - 1) {
        return 0;
    }
    ((y - 60)..(y + 60)).filter(|yy| painted(*yy)).count() as u32
}

const PROBE: u32 = 20;
const MAX_UNITS: u32 = 40;

/// How wide the brush paints: screen pixels per size unit, or a fixed width when the size cannot be set.
enum Width {
    PerUnit(f32),
    /// (size, pixels) of every size
    Table(Vec<(u32, f32)>),
    Fixed(u32),
}

impl Width {
    fn px(&self, want: f32) -> u32 {
        match self {
            Width::PerUnit(k) => ((want / k).round().clamp(1.0, MAX_UNITS as f32) * k).round().max(1.0) as u32,
            Width::Table(t) => t.iter().min_by(|a, b| (a.1 - want).abs().total_cmp(&(b.1 - want).abs())).map_or(1, |e| e.1.round().max(1.0) as u32),
            Width::Fixed(w) => *w,
        }
    }
    fn units(&self, px: u32) -> Option<u32> {
        match self {
            Width::PerUnit(k) => Some((px as f32 / k).round().clamp(1.0, MAX_UNITS as f32) as u32),
            Width::Table(t) => t.iter().min_by(|a, b| (a.1 - px as f32).abs().total_cmp(&(b.1 - px as f32).abs())).map(|e| e.0),
            Width::Fixed(_) => None,
        }
    }
}

/// One short stroke, measured and undone.
fn probe(b: &mut dyn Board, size: (i32, i32)) -> Result<u32, Halt> {
    let (cx, cy) = (size.0 / 2, size.1 / 2);
    b.ready()?;
    if !b.stroke(&[(cx - 30, cy), (cx + 30, cy)])? {
        return Err(Halt::Failed("the mouse was moved while Brian tried the brush".into()));
    }
    let t = thickness(&b.capture()?, cx, cy);
    if t == 0 {
        return Err(Halt::Failed("the app did not paint a test stroke (is the brush or pencil selected?)".into()));
    }
    b.ready()?;
    b.undo()?;
    if thickness(&b.capture()?, cx, cy) != 0 {
        return Err(Halt::Failed("the test stroke could not be undone".into()));
    }
    Ok(t)
}

fn calibrate(b: &mut dyn Board, size: (i32, i32), notes: &mut Vec<String>) -> Result<Width, Halt> {
    // a known brush on a resized canvas: no test stroke, because undoing it could undo the new size
    if b.brush_px(PROBE).is_some() {
        for tool in [0u32, 0, 1] {
            b.ready()?;
            if b.select_tool(tool) && (b.set_size(PROBE).is_ok() || b.set_size(PROBE).is_ok()) {
                notes.push(format!("Painted with the {}", if tool == 0 { "brush" } else { "pencil" }));
                return Ok(Width::Table((1..=MAX_UNITS).filter_map(|u| Some((u, b.brush_px(u)?))).collect()));
            }
        }
        return Err(Halt::Failed("Paint's brush could not be chosen or its size set; call draw_picture again with an empty canvas".into()));
    }
    let mut fixed = None;
    for tool in [0u32, 1] {
        b.ready()?;
        if !b.select_tool(tool) {
            continue;
        }
        if b.set_size(PROBE).is_ok() {
            let t = probe(b, size)?;
            if t >= 8 {
                return Ok(Width::PerUnit(t as f32 / PROBE as f32));
            }
            fixed = Some(t);
        }
    }
    notes.push("The brush size could not be set".into());
    Ok(Width::Fixed(match fixed {
        Some(t) => t,
        None => probe(b, size)?,
    }))
}

/// Which strokes are not on the canvas, and whether something else than white is where they should be.
fn missing(shot: &RgbImage, strokes: &[(u32, Vec<(i32, i32)>)], colour: Colour, expect: &RgbImage) -> (Vec<usize>, usize) {
    let want = draw::lab(colour);
    let (mut lost, mut other) = (Vec::new(), 0);
    for (n, (_, pts)) in strokes.iter().enumerate() {
        let (mut seen, mut bad, mut foreign) = (0, 0, 0);
        for s in pts.windows(2) {
            for t in [0.2f32, 0.4, 0.5, 0.6, 0.8] {
                let x = (s[0].0 as f32 + (s[1].0 - s[0].0) as f32 * t).round() as i32;
                let y = (s[0].1 as f32 + (s[1].1 - s[0].1) as f32 * t).round() as i32;
                if x < 0 || y < 0 || x as u32 >= shot.width() || y as u32 >= shot.height() || expect.get_pixel(x as u32, y as u32).0 != colour {
                    continue;
                }
                let p = shot.get_pixel(x as u32, y as u32).0;
                seen += 1;
                if draw::delta(draw::lab(p), want) > 16.0 {
                    bad += 1;
                    if p.iter().any(|v| *v < 240) {
                        foreign += 1;
                    }
                }
            }
        }
        if seen > 0 && bad * 2 > seen {
            lost.push(n);
            if foreign * 2 > bad {
                other += 1;
            }
        }
    }
    (lost, other)
}

struct Run<'a> {
    b: &'a mut dyn Board,
    canvas: (i32, i32),
    off: (i32, i32),
    width: Width,
    done_ms: u64,
    total_ms: u64,
    shown: u32,
    drawn: usize,
    redone: usize,
    started: Instant,
    budget: u64,
}

impl Run<'_> {
    fn strokes(&mut self, list: &[(u32, Vec<(i32, i32)>)], count: bool) -> Result<(), Halt> {
        let mut size = None;
        for (w, pts) in list {
            // every point is inside the canvas, or nothing more is drawn
            if pts.iter().any(|p| p.0 < 0 || p.1 < 0 || p.0 >= self.canvas.0 || p.1 >= self.canvas.1) {
                return Err(Halt::Failed("a stroke would have left the canvas".into()));
            }
            if self.started.elapsed().as_millis() as u64 > self.budget * 3 / 2 {
                return Err(Halt::Failed("the drawing took too long".into()));
            }
            self.b.ready()?;
            if size != Some(*w) {
                if let Some(u) = self.width.units(*w) {
                    self.b.set_size(u).map_err(Halt::Failed)?;
                }
                size = Some(*w);
            }
            // cut short by the user: ready() waits for them, then the same stroke again
            let mut tries = 0;
            while !self.b.stroke(pts)? {
                tries += 1;
                if tries > 20 {
                    return Err(Halt::Failed("the mouse kept being used".into()));
                }
                self.b.ready()?;
            }
            if count {
                self.drawn += 1;
                self.done_ms += draw::stroke_ms(&draw::Stroke { pts: pts.clone() });
                let pct = (self.done_ms * 100 / self.total_ms.max(1)).min(99) as u32;
                if pct >= self.shown + 5 {
                    self.shown = pct;
                    self.b.progress(pct);
                }
            }
        }
        Ok(())
    }
}

/// Draw `picture` on the empty canvas of `size` pixels.
pub fn draw_on(b: &mut dyn Board, size: (i32, i32), picture: &RgbImage, style: Style, budget: u64) -> Report {
    let started = Instant::now();
    let place = draw::fit(picture.dimensions(), Rect { x: 0, y: 0, w: size.0, h: size.1 });
    let target = draw::resize(picture, place.w as u32, place.h as u32);
    let mut report = Report { score: Score { ssim: 0.0, delta_e: 100.0 }, strokes: 0, redone: 0, secs: 0, notes: Vec::new(), halt: None };
    let mut notes = Vec::new();
    let mut counts = (0, 0);
    let halt = (|| -> Result<(), Halt> {
        b.progress(0);
        // black for the test strokes, whatever was chosen before
        b.ready()?;
        let exact = b.set_colour([0, 0, 0], false).is_ok() || b.set_colour([0, 0, 0], true).is_ok();
        let width = calibrate(b, size, &mut notes)?;
        // never a sketch when colour was asked for: say what is missing instead
        if style == Style::Colour && !exact {
            return Err(Halt::Failed("no colour could be chosen in this app; try again, or call draw_picture with style sketch if one colour is enough".into()));
        }
        if style == Style::Colour && matches!(width, Width::Fixed(_)) {
            return Err(Halt::Failed("the brush size could not be set in this app; try again, or call draw_picture with style sketch".into()));
        }
        let brush = |want: f32| width.px(want);
        let plan = draw::plan(&target, style, budget, &brush);
        let mut run = Run { b: &mut *b, canvas: size, off: (place.x, place.y), width, done_ms: 0, total_ms: plan.layers.iter().flat_map(|l| &l.passes).flat_map(|p| &p.strokes).map(draw::stroke_ms).sum(), shown: 0, drawn: 0, redone: 0, started, budget };
        let mut expect = draw::blank(size.0 as u32, size.1 as u32);
        let mut palette = false;
        let result = (|| -> Result<(), Halt> {
            for layer in &plan.layers {
                let mut list: Vec<(u32, Vec<(i32, i32)>)> = layer.passes.iter().flat_map(|p| p.strokes.iter().map(|s| (p.width, s.pts.iter().map(|q| (q.0 + run.off.0, q.1 + run.off.1)).collect()))).collect();
                run.b.ready()?;
                let mut colour = layer.colour;
                if style == Style::Colour {
                    colour = match (!palette).then(|| run.b.set_colour(layer.colour, false)) {
                        Some(Ok(c)) => c,
                        _ => {
                            let c = run.b.set_colour(layer.colour, true).map_err(Halt::Failed)?;
                            if !palette {
                                palette = true;
                                notes.push("Exact colours could not be chosen, so the nearest colours of the app's palette were used".into());
                            }
                            c
                        }
                    };
                }
                if colour == draw::WHITE && run.drawn == 0 {
                    continue;
                }
                for (w, pts) in &list {
                    draw::paint_line(&mut expect, pts, *w, colour);
                }
                run.strokes(&list, true)?;
                // read back, and draw what was lost once more
                let shot = run.b.capture()?;
                let (lost, other) = missing(&shot, &list, colour, &expect);
                if lost.is_empty() {
                    continue;
                }
                if lost.len() * 10 > list.len() * 7 && list.len() > 3 {
                    if other * 2 > lost.len() && !palette && style == Style::Colour {
                        let c = run.b.set_colour(colour, true).map_err(Halt::Failed)?;
                        palette = true;
                        notes.push("Exact colours did not take, so the app's palette was used".into());
                        for (w, pts) in &list {
                            draw::paint_line(&mut expect, pts, *w, c);
                        }
                    } else if other == 0 {
                        return Err(Halt::Failed("the app did not take the strokes".into()));
                    }
                }
                list = lost.iter().map(|i| list[*i].clone()).collect();
                run.redone += list.len();
                run.strokes(&list, false)?;
            }
            Ok(())
        })();
        counts = (run.drawn, run.redone);
        // the likeness of what is there, also after an early end
        if let Ok(shot) = run.b.capture() {
            if shot.width() as i32 >= place.x + place.w && shot.height() as i32 >= place.y + place.h {
                let part = image::imageops::crop_imm(&shot, place.x as u32, place.y as u32, place.w as u32, place.h as u32).to_image();
                report.score = draw::similarity(&target, &part);
            }
        }
        result
    })()
    .err();
    (report.strokes, report.redone) = counts;
    report.notes = notes;
    report.halt = halt;
    report.secs = started.elapsed().as_secs();
    let _ = Rgb([0u8; 3]);
    report
}

#[cfg(test)]
#[path = "draw_run_tests.rs"]
mod tests;
