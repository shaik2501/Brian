//! Offscreen UI renderer for `--ui-preview`: runs egui headless and rasterizes its triangles on the CPU.
//! No window is created and the desktop is never captured.

use egui::epaint::{ImageDelta, Primitive, TextureId};
use egui::{Color32, Pos2, RawInput, Rect, Vec2};
use std::collections::HashMap;

struct Tex {
    w: usize,
    h: usize,
    px: Vec<Color32>,
}

pub struct Renderer {
    pub ctx: egui::Context,
    textures: HashMap<TextureId, Tex>,
}

impl Renderer {
    pub fn new() -> Renderer {
        let ctx = egui::Context::default();
        crate::view::apply_theme(&ctx);
        Renderer { ctx, textures: HashMap::new() }
    }

    fn apply(&mut self, set: Vec<(TextureId, ImageDelta)>) {
        for (id, d) in set {
            let egui::ImageData::Color(img) = &d.image;
            let [w, h] = img.size();
            match d.pos {
                None => {
                    self.textures.insert(id, Tex { w, h, px: img.pixels().to_vec() });
                }
                Some([x0, y0]) => {
                    if let Some(t) = self.textures.get_mut(&id) {
                        for y in 0..h {
                            for x in 0..w {
                                if x0 + x < t.w && y0 + y < t.h {
                                    t.px[(y0 + y) * t.w + x0 + x] = img.pixels()[y * w + x];
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Render `ui_fn` into a w x h (logical points) image at `ppp` pixels per point.
    pub fn render(&mut self, w: f32, h: f32, ppp: f32, mut ui_fn: impl FnMut(&mut egui::Ui)) -> image::RgbaImage {
        let mut last = None;
        for pass in 0..4 {
            let mut raw = RawInput::default();
            raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h)));
            raw.time = Some(10.0 + pass as f64 * 0.5);
            let vp = raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
            vp.native_pixels_per_point = Some(ppp);
            let mut out = self.ctx.run_ui(raw, |ui| ui_fn(ui));
            self.apply(out.textures_delta.set.iter().flat_map(|(id, v)| v.iter().map(move |d| (*id, d.clone()))).collect());
            // taken: egui asserts (debug builds) that no update is dropped unhandled
            out.textures_delta.clear();
            last = Some(out);
        }
        let out = last.unwrap();
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let (pw, ph) = ((w * ppp).ceil() as usize, (h * ppp).ceil() as usize);
        let bg = crate::view::pal::BG();
        let mut fb = vec![[bg.r() as f32 / 255.0, bg.g() as f32 / 255.0, bg.b() as f32 / 255.0, 1.0f32]; pw * ph];
        for cp in &prims {
            let Primitive::Mesh(mesh) = &cp.primitive else { continue };
            let Some(tex) = self.textures.get(&mesh.texture_id) else { continue };
            let clip = (
                (cp.clip_rect.min.x * ppp).floor().max(0.0) as i32,
                (cp.clip_rect.min.y * ppp).floor().max(0.0) as i32,
                (cp.clip_rect.max.x * ppp).ceil().min(pw as f32) as i32,
                (cp.clip_rect.max.y * ppp).ceil().min(ph as f32) as i32,
            );
            for tri in mesh.indices.chunks_exact(3) {
                let v = [mesh.vertices[tri[0] as usize], mesh.vertices[tri[1] as usize], mesh.vertices[tri[2] as usize]];
                let p = [v[0].pos * ppp, v[1].pos * ppp, v[2].pos * ppp];
                let area = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[2].x - p[0].x) * (p[1].y - p[0].y);
                if area.abs() < 1e-6 {
                    continue;
                }
                let minx = (p.iter().map(|q| q.x).fold(f32::MAX, f32::min).floor() as i32).max(clip.0);
                let maxx = (p.iter().map(|q| q.x).fold(f32::MIN, f32::max).ceil() as i32).min(clip.2);
                let miny = (p.iter().map(|q| q.y).fold(f32::MAX, f32::min).floor() as i32).max(clip.1);
                let maxy = (p.iter().map(|q| q.y).fold(f32::MIN, f32::max).ceil() as i32).min(clip.3);
                for y in miny..maxy {
                    for x in minx..maxx {
                        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                        let w0 = ((p[1].x - cx) * (p[2].y - cy) - (p[2].x - cx) * (p[1].y - cy)) / area;
                        let w1 = ((p[2].x - cx) * (p[0].y - cy) - (p[0].x - cx) * (p[2].y - cy)) / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                            continue;
                        }
                        let u = w0 * v[0].uv.x + w1 * v[1].uv.x + w2 * v[2].uv.x;
                        let vv = w0 * v[0].uv.y + w1 * v[1].uv.y + w2 * v[2].uv.y;
                        let col = |f: fn(&Color32) -> u8| (w0 * f(&v[0].color) as f32 + w1 * f(&v[1].color) as f32 + w2 * f(&v[2].color) as f32) / 255.0;
                        let vc = [col(|c| c.r()), col(|c| c.g()), col(|c| c.b()), col(|c| c.a())];
                        let t = sample(tex, u, vv);
                        let s = [t[0] * vc[0], t[1] * vc[1], t[2] * vc[2], t[3] * vc[3]];
                        let d = &mut fb[y as usize * pw + x as usize];
                        let k = 1.0 - s[3];
                        for i in 0..4 {
                            d[i] = s[i] + d[i] * k;
                        }
                    }
                }
            }
        }
        let mut img = image::RgbaImage::new(pw as u32, ph as u32);
        for (i, px) in fb.iter().enumerate() {
            let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            img.put_pixel((i % pw) as u32, (i / pw) as u32, image::Rgba([c(px[0]), c(px[1]), c(px[2]), 255]));
        }
        img
    }
}

fn sample(t: &Tex, u: f32, v: f32) -> [f32; 4] {
    let x = (u * t.w as f32 - 0.5).clamp(0.0, t.w as f32 - 1.0);
    let y = (v * t.h as f32 - 0.5).clamp(0.0, t.h as f32 - 1.0);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(t.w - 1), (y0 + 1).min(t.h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let g = |xx: usize, yy: usize| {
        let c = t.px[yy * t.w + xx];
        [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, c.a() as f32 / 255.0]
    };
    let (a, b, c, d) = (g(x0, y0), g(x1, y0), g(x0, y1), g(x1, y1));
    let mut o = [0.0; 4];
    for i in 0..4 {
        o[i] = (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy;
    }
    o
}
