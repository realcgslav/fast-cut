//! Drawing helpers: rounded rectangles, blurred shadows (like canvas shadowBlur).

use tiny_skia::{Color, FillRule, IntRect, Mask, MaskType, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

const K: f32 = 0.552_284_8;

/// Rectangle with top-left corner radius `r` and `r2` for the other corners.
pub fn round_rect(x: f32, y: f32, w: f32, h: f32, r: f32, r2: f32) -> Option<Path> {
    let r = r.min(h / 2.0).min(w / 2.0).max(0.0);
    let r2 = r2.min(h / 2.0).min(w / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r2, y);
    if r2 > 0.0 {
        pb.cubic_to(x + w - r2 + r2 * K, y, x + w, y + r2 - r2 * K, x + w, y + r2);
    }
    pb.line_to(x + w, y + h - r2);
    if r2 > 0.0 {
        pb.cubic_to(x + w, y + h - r2 + r2 * K, x + w - r2 + r2 * K, y + h, x + w - r2, y + h);
    }
    pb.line_to(x + r2, y + h);
    if r2 > 0.0 {
        pb.cubic_to(x + r2 - r2 * K, y + h, x, y + h - r2 + r2 * K, x, y + h - r2);
    }
    pb.line_to(x, y + r);
    if r > 0.0 {
        pb.cubic_to(x, y + r - r * K, x + r - r * K, y, x + r, y);
    }
    pb.close();
    pb.finish()
}

/// Rectangle with only the top-left corner rounded (tab corner).
pub fn brand_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    round_rect(x, y, w, h, r, 0.0)
}

/// Alpha channel blur: three box-blur passes ≈ Gaussian with deviation `sigma`.
pub fn blur_alpha(data: &mut [u8], w: usize, h: usize, sigma: f32) {
    if sigma < 0.5 || w == 0 || h == 0 {
        return;
    }
    // radii of the three boxes (Kovesi)
    let n = 3.0f32;
    let wi = ((12.0 * sigma * sigma / n) + 1.0).sqrt().floor();
    let wl = if (wi as i32) % 2 == 0 { wi - 1.0 } else { wi };
    let wu = wl + 2.0;
    let m = ((12.0 * sigma * sigma - n * wl * wl - 4.0 * n * wl - 3.0 * n) / (-4.0 * wl - 4.0)).round();
    let mut tmp = vec![0u8; data.len()];
    for i in 0..3 {
        let size = if (i as f32) < m { wl } else { wu };
        let r = ((size - 1.0) / 2.0) as usize;
        box_h(data, &mut tmp, w, h, r);
        box_v(&tmp, data, w, h, r);
    }
}

fn box_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let d = (2 * r + 1) as u32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let out = &mut dst[y * w..(y + 1) * w];
        let mut acc: u32 = 0;
        for x in 0..=r.min(w - 1) {
            acc += row[x] as u32;
        }
        for x in 0..w {
            out[x] = (acc / d) as u8;
            let add = x + r + 1;
            if add < w {
                acc += row[add] as u32;
            }
            if x >= r {
                acc -= row[x - r] as u32;
            }
        }
    }
}

fn box_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let d = (2 * r + 1) as u32;
    let mut acc = vec![0u32; w];
    for y in 0..=r.min(h - 1) {
        for x in 0..w {
            acc[x] += src[y * w + x] as u32;
        }
    }
    for y in 0..h {
        for x in 0..w {
            dst[y * w + x] = (acc[x] / d) as u8;
        }
        let add = y + r + 1;
        if add < h {
            for x in 0..w {
                acc[x] += src[add * w + x] as u32;
            }
        }
        if y >= r {
            let sub = y - r;
            for x in 0..w {
                acc[x] -= src[sub * w + x] as u32;
            }
        }
    }
}

/// Shape to draw: fill or stroke of a path.
pub enum Shape<'a> {
    Fill(&'a Path),
    Stroke(&'a Path, &'a Stroke),
}

impl Shape<'_> {
    fn bounds(&self, ts: Transform) -> Option<tiny_skia::Rect> {
        let (p, extra) = match self {
            Shape::Fill(p) => (*p, 0.0),
            Shape::Stroke(p, s) => (*p, s.width),
        };
        let b = p.clone().transform(ts)?.bounds();
        let scale = (ts.sx * ts.sx + ts.ky * ts.ky).sqrt().max((ts.kx * ts.kx + ts.sy * ts.sy).sqrt());
        let e = extra * scale;
        tiny_skia::Rect::from_ltrb(b.left() - e, b.top() - e, b.right() + e, b.bottom() + e)
    }
}

/// Shape shadow: black with opacity `alpha`, blurred (`blur` like canvas shadowBlur, device px),
/// offset by (dx, dy) device px.
pub fn draw_shadow(pm: &mut Pixmap, shape: &Shape, ts: Transform, blur: f32, dx: f32, dy: f32, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let Some(b) = shape.bounds(ts) else { return };
    let sigma = blur / 2.0;
    let pad = (sigma * 3.0).ceil() + 2.0;
    let x0 = (b.left() - pad).floor();
    let y0 = (b.top() - pad).floor();
    let w = ((b.right() + pad).ceil() - x0).max(1.0) as u32;
    let h = ((b.bottom() + pad).ceil() - y0).max(1.0) as u32;
    if w > 8192 || h > 8192 {
        return;
    }
    let Some(mut mask) = Mask::new(w, h) else { return };
    let local = ts.post_translate(-x0, -y0);
    match shape {
        Shape::Fill(p) => mask.fill_path(p, FillRule::Winding, true, local),
        Shape::Stroke(p, s) => {
            // stroke to mask: draw on a helper canvas and take its alpha
            if let Some(mut tmp) = Pixmap::new(w, h) {
                let mut paint = Paint::default();
                paint.set_color(Color::BLACK);
                paint.anti_alias = true;
                tmp.stroke_path(p, &paint, s, local, None);
                mask = Mask::from_pixmap(tmp.as_ref(), MaskType::Alpha);
            }
        }
    }
    blur_alpha(mask.data_mut(), w as usize, h as usize, sigma);
    // mask → black pixels with alpha (premultiplied: black = 0,0,0,a)
    let Some(mut sh) = Pixmap::new(w, h) else { return };
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    for (px, m) in sh.data_mut().chunks_exact_mut(4).zip(mask.data()) {
        px[3] = ((*m as u32 * a) / 255) as u8;
    }
    pm.draw_pixmap((x0 + dx).round() as i32, (y0 + dy).round() as i32, sh.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
}

pub fn color(c: crate::core::style::Rgb, alpha: f32) -> Color {
    Color::from_rgba8(c.0, c.1, c.2, (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
}

pub fn int_rect(x: i32, y: i32, w: u32, h: u32) -> Option<IntRect> {
    IntRect::from_xywh(x, y, w, h)
}

/// App mark geometry in a unit square: play triangle and the diagonal cut across it.
pub const MARK_PLAY: [(f32, f32); 3] = [(0.33, 0.24), (0.33, 0.76), (0.79, 0.5)];
pub const MARK_CUT: [(f32, f32); 2] = [(0.40, 0.86), (0.64, 0.14)];
pub const MARK_CUT_W: f32 = 0.07;
