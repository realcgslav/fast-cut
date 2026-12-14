//! Caption renderer: the same code draws the preview and the export frames (tiny-skia), so the video looks like the preview.

use super::fonts::FONTS;
use super::paint::{Shape, brand_rect, color, draw_shadow, paint, round_rect};
use crate::core::captions::{Caption, caption_at, is_sticky, is_unit};
use crate::core::style::{Preset, Rgb, Style};
use std::collections::HashMap;
use tiny_skia::{FillRule, LineCap, LineJoin, Mask, PathBuilder, Pixmap, Stroke, Transform};

const OUT_DUR: f64 = 0.1;

/// Style of a particular caption: main ← highlight ← the caption's own style.
pub fn caption_style(style: &Style, cap: &Caption) -> Style {
    let Some(w) = cap.words.first() else { return style.clone() };
    if !w.em && w.cs.is_none() {
        return style.clone();
    }
    let mut st = style.clone();
    if w.em {
        let e = &style.emph;
        st.color = e.color;
        st.highlight = e.highlight;
        st.size = style.size * e.scale;
        if !e.font.is_empty() {
            st.font = e.font.clone();
        }
    }
    if let Some(cs) = &w.cs {
        if let Some(c) = cs.color.as_deref().and_then(Rgb::parse) {
            st.color = c;
        }
        if let Some(s) = cs.scale {
            st.size = style.size * s;
        }
    }
    st
}

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}
fn ramp(t: f64, start: f64, dur: f64) -> f64 {
    clamp01((t - start) / dur)
}
fn ease_out_cubic(x: f64) -> f64 {
    1.0 - (1.0 - x).powi(3)
}
fn ease_out_back(x: f64, k: f64) -> f64 {
    1.0 + (k + 1.0) * (x - 1.0).powi(3) + k * (x - 1.0).powi(2)
}
fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

fn activation(cap: &Caption, i: usize, t: f64) -> f64 {
    let d = 0.07;
    let a = ramp(t, cap.words[i].start, d);
    match cap.words.get(i + 1) {
        Some(n) => a * (1.0 - ramp(t, n.start, d)),
        None => a,
    }
}
fn active_index(cap: &Caption, t: f64) -> usize {
    let mut a = 0;
    for (i, w) in cap.words.iter().enumerate() {
        if t >= w.start {
            a = i;
        }
    }
    a
}

#[derive(Clone, Debug)]
pub struct WordL {
    pub line: usize,
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
}

#[derive(Clone, Debug)]
pub struct CapLayout {
    pub px: f64,
    pub font: usize,
    pub width: f64,
    pub height: f64,
    pub words: Vec<WordL>,
}

pub fn layout_caption(cap: &Caption, st: &Style, w_: f64) -> CapLayout {
    let font = FONTS.index(&st.font);
    let max_w = st.max_width * w_;
    let texts: Vec<String> = cap.words.iter().map(|w| if st.uppercase { w.text.to_uppercase() } else { w.text.clone() }).collect();
    let mut px = st.size * w_;
    let measure = |size: f64| -> (Vec<f64>, f64) {
        let space = FONTS.space(font) as f64 * size * 0.9 + size * (st.stroke_width * 1.6 + 0.08);
        (texts.iter().map(|s| FONTS.word(font, s).advance as f64 * size).collect(), space)
    };
    let line_w = |ws: &[f64], sp: f64, a: usize, b: usize| ws[a..b].iter().sum::<f64>() + sp * (b - a).saturating_sub(1) as f64;
    let split = |ws: &[f64], sp: f64| -> Vec<(usize, usize)> {
        let n = ws.len();
        if n == 1 || line_w(ws, sp, 0, n) <= max_w {
            return vec![(0, n)];
        }
        let mut best: Option<(f64, f64, usize)> = None;
        for k in 1..n {
            let (w1, w2) = (line_w(ws, sp, 0, k), line_w(ws, sp, k, n));
            let pen = if is_sticky(&cap.words[k - 1]) || is_unit(&cap.words[k]) { 1e6 } else { 0.0 };
            let cost = w1.max(w2) + pen + if w1 > w2 { 1.0 } else { 0.0 };
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, w1.max(w2), k));
            }
        }
        let (_, mx, k) = best.unwrap();
        if mx <= max_w || n < 3 {
            return vec![(0, k), (k, n)];
        }
        let mut lines = vec![];
        let mut a = 0;
        let mut b = 1;
        while b <= n {
            if b == n || line_w(ws, sp, a, b + 1) > max_w {
                let mut e = b;
                while e - a > 1 && (is_sticky(&cap.words[e - 1]) || (e < n && is_unit(&cap.words[e]))) {
                    e -= 1;
                }
                lines.push((a, e));
                a = e;
                b = e;
                if a >= n {
                    break;
                }
            }
            b += 1;
        }
        lines
    };
    let (mut widths, mut space) = measure(px);
    let lines = split(&widths, space);
    let mut widest = lines.iter().map(|&(a, b)| line_w(&widths, space, a, b)).fold(0.0, f64::max);
    if widest > max_w {
        px *= max_w / widest;
        (widths, space) = measure(px);
        widest = lines.iter().map(|&(a, b)| line_w(&widths, space, a, b)).fold(0.0, f64::max);
    }
    let lh = px * st.line_height;
    let nl = lines.len();
    let mut words = vec![WordL { line: 0, text: String::new(), x: 0.0, y: 0.0, w: 0.0 }; texts.len()];
    for (li, &(a, b)) in lines.iter().enumerate() {
        let lw = line_w(&widths, space, a, b);
        let y = (li as f64 - (nl as f64 - 1.0) / 2.0) * lh;
        let mut x = -lw / 2.0;
        for i in a..b {
            words[i] = WordL { line: li, text: texts[i].clone(), x: x + widths[i] / 2.0, y, w: widths[i] };
            x += widths[i] + space;
        }
    }
    CapLayout { px, font, width: widest, height: lh * nl as f64, words }
}

/// Options for drawing one word.
#[derive(Clone, Copy)]
struct WordOpts {
    cx: f64,
    cy: f64,
    block_scale: f64,
    block_dy: f64,
    dy: f64,
    scale: f64,
    rotate: f64,
    alpha: f64,
    fill: Rgb,
    sweep: Option<(f64, Rgb)>,
}

impl WordOpts {
    fn new(cx: f64, cy: f64, alpha: f64, fill: Rgb) -> Self {
        WordOpts { cx, cy, block_scale: 1.0, block_dy: 0.0, dy: 0.0, scale: 1.0, rotate: 0.0, alpha, fill, sweep: None }
    }
}

/// Caption canvas: device pixmap = (frame − origin) × scale.
pub struct Canvas<'a> {
    pub pm: &'a mut Pixmap,
    pub base: Transform,
    pub scale: f32,
}

fn draw_word(cv: &mut Canvas, l: &CapLayout, st: &Style, word: &WordL, o: WordOpts) {
    let shape = FONTS.word(l.font, &word.text);
    let Some(path) = shape.path.as_ref() else { return };
    let px = l.px as f32;
    let s = (o.block_scale * o.scale) as f32;
    let word_ts = cv
        .base
        .pre_translate((o.cx + word.x * o.block_scale) as f32, (o.cy + (word.y + o.dy) * o.block_scale + o.block_dy) as f32)
        .pre_scale(s, s)
        .pre_concat(Transform::from_rotate(o.rotate.to_degrees() as f32));
    let text_ts = word_ts.pre_translate(-(word.w as f32) / 2.0, 0.0).pre_scale(px, px);
    let alpha = o.alpha as f32;
    let sw = (st.stroke_width * l.px) as f32;
    let stroke = Stroke { width: sw * 2.0 / px, line_join: LineJoin::Round, line_cap: LineCap::Round, miter_limit: 2.0, dash: None };
    let shadow = st.shadow as f32;
    let dev = cv.scale * s;
    let stroke_paint = paint(color(st.stroke, alpha));
    let fill_paint = paint(color(o.fill, alpha));
    if shadow > 0.0 {
        let blur = px * 0.18 * dev;
        let dy = px * 0.06 * dev;
        if sw > 0.0 {
            draw_shadow(cv.pm, &Shape::Stroke(path, &stroke), text_ts, blur, 0.0, dy, shadow * alpha);
            cv.pm.stroke_path(path, &stroke_paint, &stroke, text_ts, None);
        } else {
            draw_shadow(cv.pm, &Shape::Fill(path), text_ts, blur, 0.0, dy, shadow * alpha);
            cv.pm.fill_path(path, &fill_paint, FillRule::Winding, text_ts, None);
        }
    }
    if sw > 0.0 {
        cv.pm.stroke_path(path, &stroke_paint, &stroke, text_ts, None);
    }
    cv.pm.fill_path(path, &fill_paint, FillRule::Winding, text_ts, None);
    if let Some((sweep, hl)) = o.sweep {
        if sweep > 0.0 {
            let w = word.w as f32;
            let r = tiny_skia::Rect::from_xywh(-w / 2.0 - px, -px, (w + px * 0.04) * sweep as f32 + px, px * 2.0);
            if let (Some(r), Some(mut mask)) = (r, Mask::new(cv.pm.width(), cv.pm.height())) {
                mask.fill_path(&PathBuilder::from_rect(r), FillRule::Winding, true, word_ts);
                cv.pm.fill_path(path, &paint(color(hl, alpha)), FillRule::Winding, text_ts, Some(&mask));
            }
        }
    }
}

fn draw_caption(cv: &mut Canvas, l: &CapLayout, cap: &Caption, t: f64, st: &Style, cx: f64, cy: f64, alpha: f64) {
    let mix = |a: f64| Rgb::mix(st.color, st.highlight, a);
    match st.preset {
        Preset::Pop => {
            let p = ramp(t, cap.start, 0.22);
            let bs = lerp(0.72, 1.0, ease_out_back(p, 2.2));
            for i in 0..cap.words.len() {
                let a = activation(cap, i, t);
                let mut o = WordOpts::new(cx, cy, alpha * clamp01(p * 2.5), mix(a));
                o.block_scale = bs;
                o.scale = 1.0 + 0.13 * ease_out_cubic(a);
                draw_word(cv, l, st, &l.words[i], o);
            }
        }
        Preset::Box => {
            let p = ease_out_cubic(ramp(t, cap.start, 0.18));
            let bs = lerp(0.88, 1.0, p);
            let al = alpha * p;
            let ai = active_index(cap, t);
            let cur = &l.words[ai];
            let prev = ai.checked_sub(1).map(|k| &l.words[k]);
            let q = ease_out_cubic(ramp(t, cap.words[ai].start, 0.14));
            let (pad_x, pad_y) = (l.px * 0.2, l.px * 0.1);
            let (bx, bw, by, bsc) = match prev {
                Some(pv) if pv.line == cur.line => (lerp(pv.x, cur.x, q), lerp(pv.w, cur.w, q), cur.y, 1.0),
                _ => (cur.x, cur.w, cur.y, lerp(0.5, 1.0, ease_out_back(q, 2.0))),
            };
            let box_scale = 1.0 + 0.06 * q;
            let k = (bs * bsc * box_scale) as f32;
            let mut ts = cv.base.pre_translate((cx + bx * bs) as f32, (cy + by * bs) as f32).pre_scale(k, k);
            if !st.marka {
                ts = ts.pre_concat(Transform::from_rotate((-0.025f64).to_degrees() as f32));
            }
            let h = l.px + pad_y * 2.0;
            let rad = l.px * if st.marka { 0.5 } else { 0.24 };
            let (x, y, w) = ((-bw / 2.0 - pad_x) as f32, (-h / 2.0 - l.px * 0.02) as f32, (bw + pad_x * 2.0) as f32);
            let path = if st.marka { brand_rect(x, y, w, h as f32, rad as f32) } else { round_rect(x, y, w, h as f32, rad as f32, rad as f32) };
            if let Some(path) = path {
                if st.shadow > 0.0 {
                    let dev = cv.scale;
                    draw_shadow(cv.pm, &Shape::Fill(&path), ts, (l.px * 0.2) as f32 * dev, 0.0, (l.px * 0.06) as f32 * dev, (st.shadow * 0.7 * al) as f32);
                }
                cv.pm.fill_path(&path, &paint(color(st.box_color, al as f32)), FillRule::Winding, ts, None);
            }
            for i in 0..cap.words.len() {
                let a = activation(cap, i, t);
                let mut o = WordOpts::new(cx, cy, al, mix(a));
                o.block_scale = bs;
                o.scale = 1.0 + 0.06 * a;
                draw_word(cv, l, st, &l.words[i], o);
            }
        }
        Preset::Wordpop => {
            for (i, w) in cap.words.iter().enumerate() {
                if t < w.start {
                    continue;
                }
                let p = ramp(t, w.start, 0.2);
                let a = activation(cap, i, t);
                let mut o = WordOpts::new(cx, cy, alpha * clamp01(p * 3.0), mix(a));
                o.scale = lerp(0.35, 1.0, ease_out_back(p, 2.6)) * (1.0 + 0.08 * a);
                o.dy = lerp(l.px * 0.22, 0.0, ease_out_cubic(p));
                draw_word(cv, l, st, &l.words[i], o);
            }
        }
        Preset::Karaoke => {
            let p = ease_out_cubic(ramp(t, cap.start, 0.2));
            for (i, w) in cap.words.iter().enumerate() {
                let dur = (w.end - w.start).max(0.08);
                let mut o = WordOpts::new(cx, cy, alpha * p, st.color);
                o.block_dy = lerp(l.px * 0.35, 0.0, p);
                o.sweep = Some((clamp01((t - w.start) / dur), st.highlight));
                o.scale = 1.0 + 0.05 * activation(cap, i, t);
                draw_word(cv, l, st, &l.words[i], o);
            }
        }
        Preset::Bounce => {
            let p = ramp(t, cap.start, 0.2);
            let bs = lerp(1.18, 1.0, ease_out_cubic(p));
            for (i, w) in cap.words.iter().enumerate() {
                let a = activation(cap, i, t);
                let j = ramp(t, w.start, 0.26);
                let jump = if j > 0.0 && j < 1.0 { -(std::f64::consts::PI * j).sin() * l.px * 0.2 } else { 0.0 };
                let mut o = WordOpts::new(cx, cy, alpha * clamp01(p * 2.0), mix(a));
                o.block_scale = bs;
                o.dy = jump;
                o.scale = 1.0 + 0.1 * a;
                o.rotate = if jump != 0.0 { (std::f64::consts::PI * j).sin() * 0.05 * if i % 2 == 1 { 1.0 } else { -1.0 } } else { 0.0 };
                draw_word(cv, l, st, &l.words[i], o);
            }
        }
        Preset::Clean => {
            let p = ease_out_cubic(ramp(t, cap.start, 0.2));
            for (i, w) in cap.words.iter().enumerate() {
                let spoken = ramp(t, w.start, 0.1);
                let a = activation(cap, i, t);
                let mut o = WordOpts::new(cx, cy, alpha * p * lerp(0.45, 1.0, spoken), mix(a));
                o.block_dy = lerp(l.px * 0.25, 0.0, p);
                draw_word(cv, l, st, &l.words[i], o);
            }
        }
    }
}

/// Cache of caption layouts (invalidated by the owner when captions or style change).
pub type Layouts = HashMap<usize, CapLayout>;

/// Draws the captions at time `t` (source time). Returns the index of the caption drawn.
pub fn render_frame(cv: &mut Canvas, w_: f64, h_: f64, caps: &[Caption], style: &Style, t: f64, layouts: &mut Layouts) -> Option<usize> {
    let tt = t - style.offset;
    let idx = caption_at(caps, tt)?;
    let cap = &caps[idx];
    let st = caption_style(style, cap);
    let l = layouts.entry(idx).or_insert_with(|| layout_caption(cap, &st, w_));
    let contiguous = caps.get(idx + 1).is_some_and(|n| n.start - cap.end < 0.001);
    let alpha = if contiguous { 1.0 } else { clamp01((cap.end - tt) / OUT_DUR) };
    let l = l.clone();
    draw_caption(cv, &l, cap, tt, &st, style.x * w_, style.y * h_, alpha);
    Some(idx)
}

/// Like `render_frame`, but with ready layouts (export: many threads read the same layouts).
pub fn render_frame_pre(cv: &mut Canvas, w_: f64, h_: f64, caps: &[Caption], style: &Style, t: f64, layouts: &[CapLayout]) -> Option<usize> {
    let tt = t - style.offset;
    let idx = caption_at(caps, tt)?;
    let cap = &caps[idx];
    let st = caption_style(style, cap);
    let contiguous = caps.get(idx + 1).is_some_and(|n| n.start - cap.end < 0.001);
    let alpha = if contiguous { 1.0 } else { clamp01((cap.end - tt) / OUT_DUR) };
    draw_caption(cv, &layouts[idx], cap, tt, &st, style.x * w_, style.y * h_, alpha);
    Some(idx)
}

pub fn all_layouts(caps: &[Caption], style: &Style, w_: f64) -> Vec<CapLayout> {
    use rayon::prelude::*;
    caps.par_iter().map(|c| layout_caption(c, &caption_style(style, c), w_)).collect()
}

/// Static frame key: same key ⇒ same image (export does not redraw).
pub fn frame_key(caps: &[Caption], style: &Style, t: f64) -> Option<u64> {
    let tt = t - style.offset;
    let Some(idx) = caption_at(caps, tt) else { return Some(u64::MAX) };
    let cap = &caps[idx];
    if tt - cap.start < style.preset.in_dur() + 0.02 || cap.end - tt < OUT_DUR + 0.02 {
        return None;
    }
    for w in &cap.words {
        if tt >= w.start - 0.01 && tt < w.start + 0.3 {
            return None;
        }
        if style.preset.continuous() && tt >= w.start && tt <= w.end + 0.01 {
            return None;
        }
    }
    Some(((idx as u64) << 16) | active_index(cap, tt) as u64)
}

/// Rectangle (frame px) that holds all captions with room for animations.
pub fn captions_bounds(caps: &[Caption], style: &Style, w_: f64, h_: f64) -> Option<(u32, u32, u32, u32)> {
    if caps.is_empty() {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let (cx, cy) = (style.x * w_, style.y * h_);
    for cap in caps {
        let l = layout_caption(cap, &caption_style(style, cap), w_);
        let pad = l.px * 0.9 + l.px * style.stroke_width;
        let hw = l.width / 2.0 * 1.2 + pad;
        let hh = l.height / 2.0 * 1.2 + pad;
        x0 = x0.min(cx - hw);
        x1 = x1.max(cx + hw);
        y0 = y0.min(cy - hh);
        y1 = y1.max(cy + hh);
    }
    let ev = |v: f64| (v / 2.0).floor() * 2.0;
    let x0 = ev(x0.floor().max(0.0));
    let y0 = ev(y0.floor().max(0.0));
    let x1 = w_.min(x1.ceil());
    let y1 = h_.min(y1.ceil());
    let (w, h) = (ev(x1 - x0), ev(y1 - y0));
    (w > 0.0 && h > 0.0).then_some((x0 as u32, y0 as u32, w as u32, h as u32))
}

/// Rectangle of the caption at time t in frame px (for dragging on the preview).
pub fn caption_rect(caps: &[Caption], style: &Style, t: f64, w_: f64, h_: f64, layouts: &mut Layouts) -> Option<(f64, f64, f64, f64)> {
    let idx = caption_at(caps, t - style.offset)?;
    let cap = &caps[idx];
    let l = layouts.entry(idx).or_insert_with(|| layout_caption(cap, &caption_style(style, cap), w_));
    let pad = l.px * 0.3;
    Some((style.x * w_ - l.width / 2.0 - pad, style.y * h_ - l.height / 2.0 - pad, l.width + pad * 2.0, l.height + pad * 2.0))
}
