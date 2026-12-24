//! The run on a pretend Paint.
use super::*;
use crate::draw::tests::portrait;

struct Fake {
    canvas: RgbImage,
    before: RgbImage,
    colour: Colour,
    units: u32,
    px_per_unit: f32,
    /// every n-th stroke is lost
    lose: usize,
    count: usize,
    /// end with this after so many strokes
    halt_after: Option<(usize, Halt)>,
    exact_fails: bool,
    progress: Vec<u32>,
}

impl Fake {
    fn new(w: u32, h: u32) -> Fake {
        Fake { canvas: draw::blank(w, h), before: draw::blank(w, h), colour: [0, 0, 0], units: 4, px_per_unit: 1.0, lose: 0, count: 0, halt_after: None, exact_fails: false, progress: Vec::new() }
    }
}

impl Board for Fake {
    fn ready(&mut self) -> Result<(), Halt> {
        match &self.halt_after {
            Some((n, h)) if self.count >= *n => Err(h.clone()),
            _ => Ok(()),
        }
    }
    fn select_tool(&mut self, _n: u32) -> bool {
        true
    }
    fn set_size(&mut self, units: u32) -> Result<(), String> {
        self.units = units;
        Ok(())
    }
    fn set_colour(&mut self, c: Colour, palette: bool) -> Result<Colour, String> {
        if self.exact_fails && !palette {
            return Err("no dialog".into());
        }
        self.colour = c;
        Ok(c)
    }
    fn stroke(&mut self, pts: &[(i32, i32)]) -> Result<bool, Halt> {
        let (w, h) = (self.canvas.width() as i32, self.canvas.height() as i32);
        assert!(pts.iter().all(|p| p.0 >= 0 && p.1 >= 0 && p.0 < w && p.1 < h), "a point outside the canvas");
        self.count += 1;
        self.before = self.canvas.clone();
        if self.lose == 0 || self.count % self.lose != 0 {
            draw::paint_line(&mut self.canvas, pts, (self.units as f32 * self.px_per_unit).round() as u32, self.colour);
        }
        Ok(true)
    }
    fn capture(&mut self) -> Result<RgbImage, Halt> {
        Ok(self.canvas.clone())
    }
    fn undo(&mut self) -> Result<(), Halt> {
        self.canvas = self.before.clone();
        Ok(())
    }
    fn progress(&mut self, p: u32) {
        self.progress.push(p);
    }
}

#[test]
fn the_picture_is_drawn_and_lost_strokes_are_drawn_again() {
    let pic = portrait(300, 440);
    let mut f = Fake::new(900, 620);
    f.lose = 17;
    let r = draw_on(&mut f, (900, 620), &pic, Style::Colour, draw::BUDGET_MS);
    println!("DRAW run: ssim {:.3} dE {:.1}, {} strokes, {} redone", r.score.ssim, r.score.delta_e, r.strokes, r.redone);
    assert_eq!(r.halt, None, "{:?}", r.notes);
    assert!(r.redone > 0 && r.score.ssim > 0.75, "{}", r.score.ssim);
    assert!(f.progress.len() > 3 && f.progress.windows(2).all(|w| w[0] <= w[1]));
    // nothing outside the placed picture
    assert!(f.canvas.get_pixel(2, 2).0 == draw::WHITE && f.canvas.get_pixel(897, 617).0 == draw::WHITE);
}

#[test]
fn a_moved_window_or_stop_ends_it_and_says_so() {
    for h in [Halt::Stopped, Halt::Changed("the window moved".into())] {
        let mut f = Fake::new(700, 500);
        f.halt_after = Some((40, h.clone()));
        let r = draw_on(&mut f, (700, 500), &portrait(200, 290), Style::Colour, draw::BUDGET_MS);
        assert_eq!(r.halt, Some(h));
        assert_eq!(f.count, 40, "no stroke after it");
        assert!(r.words().starts_with("NOT finished"));
    }
}

#[test]
fn without_exact_colours_it_is_a_sketch_and_says_so() {
    let mut f = Fake::new(700, 500);
    f.exact_fails = true;
    let r = draw_on(&mut f, (700, 500), &portrait(200, 290), Style::Colour, draw::BUDGET_MS);
    // the palette still works for black, so colour goes on with the palette
    assert_eq!(r.halt, None);
    assert!(r.words().contains("palette"), "{}", r.words());
}
