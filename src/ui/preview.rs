//! Preview: V1 frame in the clip's framing, V2 overlay with layout and animation, captions (same renderer as export),
//! logo, dragging captions and overlays, fullscreen.

use super::editor::Editor;
use super::theme::*;
use super::widgets::{ic, icon_btn};
use crate::core::look::{Fill, Look, Tf, animate, box_geo, clip_frame};
use crate::core::project::seg_at;
use crate::core::style::logo_rect;

use crate::gfx::captions::{Canvas, Layouts, caption_rect, frame_key, render_frame};
use crate::media::store::{Frame, MediaHandle};
use egui::{Align2, Color32, ColorImage, CornerRadius, FontId, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2};
use std::collections::HashMap;
use std::sync::Arc;

pub struct Tex {
    pub tex: TextureHandle,
    pub key: (u64, usize),
}

pub struct PreviewState {
    main: Option<Tex>,
    ovl: HashMap<u32, Option<Tex>>,
    images: HashMap<String, (TextureHandle, TextureHandle)>,
    caps: Option<(TextureHandle, (u64, Option<u64>, u64, [usize; 2]))>,
    layouts: Layouts,
    layouts_gen: u64,
    logo: Option<(std::path::PathBuf, TextureHandle, f64)>,
    drag: Option<Drag>,
    pub frame_rect: Rect,
    last_click: f64,
}

#[derive(Clone, Copy)]
enum Drag {
    Caption { dx: f64, dy: f64, half: (f64, f64) },
    Item { start: Pos2, x0: f64, y0: f64, pushed: bool, c0: (f64, f64), half: (f64, f64) },
    Scale { c: Pos2, d0: f32, s0: f64 },
    Rotate { c: Pos2, a0: f32, r0: f64 },
    Guide { i: usize },
}

impl Default for PreviewState {
    fn default() -> Self {
        PreviewState {
            main: None,
            ovl: HashMap::new(),
            images: HashMap::new(),
            caps: None,
            layouts: Layouts::new(),
            layouts_gen: 0,
            logo: None,
            drag: None,
            frame_rect: Rect::NOTHING,
            last_click: 0.0,
        }
    }
}

fn color_image(f: &Frame) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([f.w as usize, f.h as usize], &f.rgba)
}

fn upload(ctx: &egui::Context, slot: &mut Option<Tex>, name: &str, key: (u64, usize), f: &Frame) -> egui::TextureId {
    match slot {
        Some(t) if t.key == key => {}
        Some(t) => {
            t.tex.set(color_image(f), TextureOptions::LINEAR);
            t.key = key;
        }
        None => {
            *slot = Some(Tex { tex: ctx.load_texture(name, color_image(f), TextureOptions::LINEAR), key });
        }
    }
    slot.as_ref().unwrap().tex.id()
}

/// Rotated rectangle as a textured mesh (uv: texture region).
fn quad(tex: egui::TextureId, center: Pos2, size: Vec2, rot_deg: f64, uv: Rect, tint: Color32) -> Mesh {
    let mut m = Mesh::with_texture(tex);
    let (s, c) = (rot_deg.to_radians() as f32).sin_cos();
    let h = size / 2.0;
    let pts = [(-h.x, -h.y, uv.left_top()), (h.x, -h.y, uv.right_top()), (h.x, h.y, uv.right_bottom()), (-h.x, h.y, uv.left_bottom())];
    for (x, y, t) in pts {
        m.vertices.push(egui::epaint::Vertex { pos: center + Vec2::new(x * c - y * s, x * s + y * c), uv: t, color: tint });
    }
    m.indices.extend([0, 1, 2, 0, 2, 3]);
    m
}

/// Box with all corners rounded, as a textured triangle fan (same shape as the export).
fn rounded_mesh(tex: egui::TextureId, center: Pos2, size: Vec2, rot_deg: f64, corner: f32, uv: Rect, tint: Color32) -> Mesh {
    if corner < 1.0 {
        return quad(tex, center, size, rot_deg, uv, tint);
    }
    let mut m = Mesh::with_texture(tex);
    let (s, c) = (rot_deg.to_radians() as f32).sin_cos();
    let h = size / 2.0;
    let r = corner.min(h.x).min(h.y);
    let mut outline: Vec<(f32, f32)> = vec![];
    // four arcs, clockwise from the top-left corner (screen y points down)
    let centres = [(-h.x + r, -h.y + r), (h.x - r, -h.y + r), (h.x - r, h.y - r), (-h.x + r, h.y - r)];
    for (q, (ox, oy)) in centres.iter().enumerate() {
        for k in 0..=8 {
            let a = std::f32::consts::PI + std::f32::consts::FRAC_PI_2 * (q as f32 + k as f32 / 8.0);
            outline.push((ox + r * a.cos(), oy + r * a.sin()));
        }
    }
    let map = |x: f32, y: f32| -> egui::epaint::Vertex {
        let u = uv.left() + (x + h.x) / size.x * uv.width();
        let v = uv.top() + (y + h.y) / size.y * uv.height();
        egui::epaint::Vertex { pos: center + Vec2::new(x * c - y * s, x * s + y * c), uv: egui::pos2(u, v), color: tint }
    };
    m.vertices.push(map(0.0, 0.0));
    for (x, y) in &outline {
        m.vertices.push(map(*x, *y));
    }
    let n = outline.len() as u32;
    for i in 0..n {
        m.indices.extend([0, 1 + i, 1 + (i + 1) % n]);
    }
    m
}

/// UV of the "cover" region (image cropped to the box's aspect ratio).
fn cover_uv(img_w: f32, img_h: f32, box_w: f32, box_h: f32) -> Rect {
    let ia = img_w / img_h;
    let ba = box_w / box_h;
    if ia > ba {
        let w = ba / ia;
        Rect::from_min_max(egui::pos2((1.0 - w) / 2.0, 0.0), egui::pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = ia / ba;
        Rect::from_min_max(egui::pos2(0.0, (1.0 - h) / 2.0), egui::pos2(1.0, (1.0 + h) / 2.0))
    }
}

fn blurred_small(f: &Frame) -> ColorImage {
    // a small image with linear filtering looks like a blur (image background in full screen)
    let tw = 40usize;
    let th = ((f.h as f32 / f.w as f32) * tw as f32).round().max(1.0) as usize;
    let mut out = vec![0u8; tw * th * 4];
    for y in 0..th {
        for x in 0..tw {
            let (x0, x1) = (x * f.w as usize / tw, ((x + 1) * f.w as usize / tw).max(x * f.w as usize / tw + 1));
            let (y0, y1) = (y * f.h as usize / th, ((y + 1) * f.h as usize / th).max(y * f.h as usize / th + 1));
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for yy in (y0..y1).step_by(2) {
                for xx in (x0..x1).step_by(2) {
                    let i = (yy * f.w as usize + xx) * 4;
                    for k in 0..4 {
                        acc[k] += f.rgba[i + k] as u32;
                    }
                    n += 1;
                }
            }
            for k in 0..3 {
                out[(y * tw + x) * 4 + k] = (acc[k] / n.max(1) * 88 / 100) as u8;
            }
            out[(y * tw + x) * 4 + 3] = 255;
        }
    }
    ColorImage::from_rgba_unmultiplied([tw, th], &out)
}

fn draw_shadow_poly(p: &egui::Painter, center: Pos2, size: Vec2, rot: f64, dy: f32, blur: f32, alpha: f32) {
    // soft shadow: several growing, translucent layers
    let steps = 6;
    for k in 0..steps {
        let t = (k as f32 + 1.0) / steps as f32;
        let grow = blur * t;
        let a = alpha * (1.0 - t) * 0.5;
        let col = Color32::from_black_alpha((a * 255.0) as u8);
        let m = quad(
            egui::TextureId::default(),
            center + Vec2::new(0.0, dy),
            size + Vec2::splat(grow * 2.0),
            rot,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(0.0, 0.0)),
            col,
        );
        p.add(Shape::mesh(m));
    }
}

impl PreviewState {
    pub fn show(&mut self, ui: &mut Ui, ed: &mut Editor) {
        let ctx = ui.ctx().clone();
        let full = ui.available_rect_before_wrap();
        let transport_h = if ed.fullscreen { 0.0 } else { 78.0 };
        let stage = Rect::from_min_max(full.min, egui::pos2(full.max.x, full.max.y - transport_h));
        let (wf, hf) = (ed.p.width as f64, ed.p.height as f64);
        let margin = if ed.fullscreen {
            0.0
        } else if crate::settings::get().rulers {
            34.0
        } else {
            18.0
        };
        let avail = stage.shrink(margin);
        let k = (avail.width() / wf as f32).min(avail.height() / hf as f32).max(0.01);
        let size = Vec2::new(wf as f32 * k, hf as f32 * k);
        let fr = Rect::from_center_size(avail.center(), size);
        self.frame_rect = fr;
        let resp = ui.allocate_rect(stage, Sense::click_and_drag());
        let painter = ui.painter_at(stage);
        painter.rect_filled(stage, CornerRadius::ZERO, if ed.fullscreen { Color32::BLACK } else { BG });
        if !ed.fullscreen {
            // frame glow
            painter.rect_filled(fr.expand(10.0), CornerRadius::same(R_LG + 4), Color32::from_black_alpha(90));
        }
        let p = painter.with_clip_rect(fr);
        p.rect_filled(fr, CornerRadius::ZERO, Color32::BLACK);
        let to_screen = |x: f64, y: f64| fr.min + Vec2::new((x * k as f64) as f32, (y * k as f64) as f32);

        let s = ed.view_time();
        let t = ed.map.to_src(s);
        let playing = ed.player.is_playing();
        let trim_view = ed.preview_at.is_some() && !playing;

        // —— V1
        let mut msg: Option<String> = None;
        let clip_tf: Option<Tf> = ed.map.clip_at_seq(s).and_then(|i| ed.p.clips[i].tf);
        if let Some(seg) = seg_at(&ed.segs, t).cloned() {
            if let Some(h) = ed.handle(&seg.m) {
                let local = t - seg.off;
                let n = h.frame_index(local);
                if playing {
                    let ahead: Vec<usize> = (n + 1..n + 16).collect();
                    h.prefetch(ahead);
                    // the next clip after a cut is also fetched ahead
                    if let Some(i) = ed.map.clip_at_seq(s) {
                        if let Some(next) = ed.p.clips.get(i + 1) {
                            let left = ed.map.seq[i] + ed.p.clips[i].len() - s;
                            if (next.start - ed.p.clips[i].end).abs() > 1e-3 && left < 1.0 {
                                if let Some(sg) = seg_at(&ed.segs, next.start).cloned() {
                                    if let Some(h2) = ed.handle(&sg.m) {
                                        let n2 = h2.frame_index(next.start - sg.off);
                                        h2.prefetch(n2..n2 + 8);
                                    }
                                }
                            }
                        }
                    }
                }
                let frame = h.cached(n).or_else(|| h.decode(n)).or_else(|| h.nearest_available(n).and_then(|m| h.decode(m)));
                match frame {
                    Some(f) => {
                        let id = upload(&ctx, &mut self.main, "v1", (h.key, n), &f);
                        let cf = clip_frame(wf, hf, h.meta.width as f64, h.meta.height as f64, clip_tf.as_ref());
                        let c = to_screen(wf / 2.0 + cf.dx, hf / 2.0 + cf.dy);
                        p.add(Shape::mesh(quad(
                            id,
                            c,
                            Vec2::new(cf.w as f32 * k, cf.h as f32 * k),
                            cf.r,
                            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        )));
                        if !h.ready() {
                            if let crate::media::store::Status::Working(x) = *h.status.read() {
                                msg = Some(tf!("Przygotowuję podgląd {}%", "Preparing preview {}%", (x * 100.0) as i32));
                            }
                        }
                    }
                    None => {
                        msg = Some(match &*h.status.read() {
                            crate::media::store::Status::Failed(e) => tf!("Nie da się odczytać pliku: {e}", "Cannot read the file: {e}"),
                            crate::media::store::Status::Working(x) => tf!("Przygotowuję podgląd {}%", "Preparing preview {}%", (x * 100.0) as i32),
                            _ => t!("Wczytuję…", "Loading…").into(),
                        });
                    }
                }
                if playing || !h.ready() {
                    ctx.request_repaint();
                }
            }
        }

        // —— V2…: overlays from all tracks, lowest first
        // (screen centre, screen size, rotation) and geometry in frame px for snapping (cx, cy, half-width, half-height)
        let mut item_box: Option<(Pos2, Vec2, f64)> = None;
        let mut item_geo: Option<(f64, f64, f64, f64)> = None;
        let rot_half = |w: f64, h: f64, r: f64| {
            let a = r.to_radians();
            ((a.cos().abs() * w + a.sin().abs() * h) / 2.0, (a.sin().abs() * w + a.cos().abs() * h) / 2.0)
        };
        let visible: Vec<crate::core::project::Overlay> = ed.overlays_at(s).into_iter().cloned().collect();
        for o in &visible {
            let Some(h) = ed.handle(&o.m) else { continue };
            if h.meta.audio_only {
                continue;
            }
            let look = o.look.unwrap_or_default().clean();
            let image = h.meta.image;
            let tex_main: Option<(egui::TextureId, f32, f32)> = if image {
                if !self.images.contains_key(&o.m) {
                    if let Some(f) = h.image.read().clone() {
                        let t1 = ctx.load_texture(format!("img-{}", o.m), color_image(&f), TextureOptions::LINEAR);
                        let t2 = ctx.load_texture(format!("imgb-{}", o.m), blurred_small(&f), TextureOptions::LINEAR);
                        self.images.insert(o.m.clone(), (t1, t2));
                    }
                }
                self.images.get(&o.m).map(|(t, _)| (t.id(), h.meta.width as f32, h.meta.height as f32))
            } else {
                let local = o.in_ + (s - o.start);
                let n = h.frame_index(local);
                if playing {
                    h.prefetch(n + 1..n + 12);
                }
                let f = h.cached(n).or_else(|| h.decode(n)).or_else(|| h.nearest_available(n).and_then(|m| h.decode(m)));
                let slot = self.ovl.entry(o.track).or_insert(None);
                f.map(|f| (upload(&ctx, slot, "v2", (h.key, n), &f), h.meta.width as f32, h.meta.height as f32))
            };
            let Some((tid, mw, mh)) = tex_main else { continue };
            let b = box_geo(wf, hf, mw as f64, mh as f64, &look, image);
            let an = animate(&look, s - o.start, o.end() - s, wf, hf, &b);
            let center = to_screen(b.cx + an.dx, b.cy + an.dy);
            let bsize = Vec2::new((b.w * an.k) as f32 * k, (b.h * an.k) as f32 * k);
            let alpha = an.alpha.clamp(0.0, 1.0) as f32;
            let tint = Color32::from_white_alpha((alpha * 255.0) as u8);
            if let Some(sh) = b.shadow {
                draw_shadow_poly(&p, center, bsize, b.r, sh.dy as f32 * k, sh.blur as f32 * k, sh.alpha as f32 * alpha);
            }
            let full_uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            match b.fill {
                Fill::Exact => {
                    p.add(Shape::mesh(rounded_mesh(tid, center, bsize, b.r, b.corner as f32 * k * an.k as f32, full_uv, tint)));
                }
                Fill::Cover => {
                    let uv = cover_uv(mw, mh, b.w as f32, b.h as f32);
                    p.add(Shape::mesh(rounded_mesh(tid, center, bsize, b.r, b.corner as f32 * k * an.k as f32, uv, tint)));
                }
                Fill::Backdrop => {
                    if let Some((_, blur)) = self.images.get(&o.m) {
                        let uv = cover_uv(mw, mh, b.w as f32, b.h as f32);
                        p.add(Shape::mesh(quad(blur.id(), center, bsize, b.r, uv, tint)));
                    }
                    let kk = (bsize.x / mw).min(bsize.y / mh);
                    p.add(Shape::mesh(quad(tid, center, Vec2::new(mw * kk, mh * kk), b.r, full_uv, tint)));
                }
            }
            if ed.ovl_sel.contains(&o.id) {
                item_box = Some((to_screen(b.cx, b.cy), Vec2::new(b.w as f32 * k, b.h as f32 * k), b.r));
                let (hw, hh) = rot_half(b.w, b.h, b.r);
                item_geo = Some((b.cx, b.cy, hw, hh));
            }
        }
        // next overlay ahead of time
        if playing {
            for nx in ed.p.overlays.iter().filter(|x| x.start > s && x.start - s < 1.0) {
                if let Some(h2) = ed.handle(&nx.m) {
                    let n2 = h2.frame_index(nx.in_);
                    h2.prefetch(n2..n2 + 6);
                }
            }
        }
        // outline of the selected V1 clip
        if item_box.is_none() && ed.clip_sel.len() == 1 {
            let i = *ed.clip_sel.iter().next().unwrap();
            if ed.map.clip_at_seq(s) == Some(i) {
                if let Some(seg) = seg_at(&ed.segs, t) {
                    if let Some(h) = ed.handle(&seg.m) {
                        let cf = clip_frame(wf, hf, h.meta.width as f64, h.meta.height as f64, clip_tf.as_ref());
                        item_box = Some((to_screen(wf / 2.0 + cf.dx, hf / 2.0 + cf.dy), Vec2::new(cf.w as f32 * k, cf.h as f32 * k), cf.r));
                        let (hw, hh) = rot_half(cf.w, cf.h, cf.r);
                        item_geo = Some((wf / 2.0 + cf.dx, hf / 2.0 + cf.dy, hw, hh));
                    }
                }
            }
        }

        // —— captions
        if self.layouts_gen != ed.cap_gen {
            self.layouts.clear();
            self.layouts_gen = ed.cap_gen;
        }
        let ppp = ctx.pixels_per_point();
        let (pw, ph) = (((fr.width() * ppp).round() as usize).clamp(2, 4096), ((fr.height() * ppp).round() as usize).clamp(2, 4096));
        let fkey = frame_key(&ed.captions, &ed.p.style, s);
        let tq = (s * 1000.0).round() as u64;
        let key = (ed.cap_gen, fkey, if fkey.is_some() { 0 } else { tq }, [pw, ph]);
        let need = self.caps.as_ref().is_none_or(|c| c.1 != key);
        if need {
            let mut pm = tiny_skia::Pixmap::new(pw as u32, ph as u32).unwrap();
            let scale = pw as f32 / wf as f32;
            // layouts are computed in frame pixels, drawn at screen scale
            {
                let mut cv = Canvas { pm: &mut pm, base: tiny_skia::Transform::from_scale(scale, scale), scale };
                let mut layouts = std::mem::take(&mut self.layouts);
                render_frame(&mut cv, wf, hf, &ed.captions, &ed.p.style, s, &mut layouts);
                self.layouts = layouts;
            }
            let img = ColorImage::from_rgba_premultiplied([pw, ph], pm.data());
            match &mut self.caps {
                Some((tex, k0)) => {
                    tex.set(img, TextureOptions::LINEAR);
                    *k0 = key;
                }
                None => self.caps = Some((ctx.load_texture("napisy", img, TextureOptions::LINEAR), key)),
            }
        }
        if let Some((tex, _)) = &self.caps {
            p.image(tex.id(), fr, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        if fkey.is_none() && !playing && ed.captions.iter().any(|_| true) {
            // caption animation when paused: one frame is enough
        }

        // —— logo (custom file from settings)
        let st = crate::settings::get();
        if ed.p.style.logo {
            if let Some(path) = st.logo_path.as_ref().filter(|p| p.is_file()) {
                if self.logo.as_ref().is_none_or(|l| &l.0 != path) {
                    self.logo = image::open(path).ok().map(|img| {
                        let img = if img.width() > 800 { img.resize(800, 800, image::imageops::FilterType::Triangle) } else { img };
                        let rgba = img.to_rgba8();
                        let ci = ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
                        (path.clone(), ctx.load_texture("logo", ci, TextureOptions::LINEAR), rgba.height() as f64 / rgba.width().max(1) as f64)
                    });
                }
                if let Some((_, tex, aspect)) = &self.logo {
                    let (lx, ly, lw, lh) = logo_rect(wf, hf, st.logo_pos, st.logo_size, *aspect);
                    let r = Rect::from_min_size(to_screen(lx, ly), Vec2::new(lw as f32 * k, lh as f32 * k));
                    p.image(
                        tex.id(),
                        r,
                        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::from_white_alpha((st.logo_opacity.clamp(0.0, 1.0) * 255.0) as u8),
                    );
                }
            }
        }

        // —— rulers and guides
        let to_frame = |q: Pos2| (((q.x - fr.left()) / k) as f64, ((q.y - fr.top()) / k) as f64);
        let guide_col = Color32::from_rgb(0x00, 0xC2, 0xFF);
        if st.rulers && !ed.fullscreen {
            self.rulers(ui, ed, fr, k, wf, hf);
        }
        for g in &ed.p.guides {
            if g.vertical {
                painter.vline(fr.left() + (g.pos * wf) as f32 * k, fr.y_range(), Stroke::new(1.0, guide_col.gamma_multiply(0.8)));
            } else {
                painter.hline(fr.x_range(), fr.top() + (g.pos * hf) as f32 * k, Stroke::new(1.0, guide_col.gamma_multiply(0.8)));
            }
        }

        // —— snapping: frame edges and centre, guides
        let mut xs = vec![0.0, wf / 2.0, wf];
        let mut ys = vec![0.0, hf / 2.0, hf];
        for g in &ed.p.guides {
            if g.vertical { xs.push(g.pos * wf) } else { ys.push(g.pos * hf) }
        }
        let tol = 8.0 / k as f64;
        let snap_axis = |c: f64, half: f64, targets: &[f64]| -> (f64, Option<f64>) {
            let mut best: Option<(f64, f64)> = None;
            for t in targets {
                for e in [c - half, c, c + half] {
                    let d = t - e;
                    if d.abs() < tol && best.is_none_or(|b| d.abs() < b.0.abs()) {
                        best = Some((d, *t));
                    }
                }
            }
            match best {
                Some((d, t)) => (c + d, Some(t)),
                None => (c, None),
            }
        };
        let mut snapped_x: Option<f64> = None;
        let mut snapped_y: Option<f64> = None;

        // —— item outline and handles (scale at the corners, rotation at the top)
        let mut corners: Vec<Pos2> = vec![];
        let mut rot_handle: Option<Pos2> = None;
        if let Some((c, sz, r)) = item_box {
            let m = quad(egui::TextureId::default(), c, sz, r, Rect::NOTHING, Color32::TRANSPARENT);
            corners = m.vertices.iter().map(|v| v.pos).collect();
            painter.add(Shape::closed_line(corners.clone(), Stroke::new(1.5, ACCENT_HI)));
            let up = Vec2::new((r.to_radians() as f32).sin(), -(r.to_radians() as f32).cos());
            let top_mid = corners[0] + (corners[1] - corners[0]) / 2.0;
            let rh = top_mid + up * 26.0;
            painter.line_segment([top_mid, rh], Stroke::new(1.5, ACCENT_HI));
            painter.circle(rh, 6.0, ACCENT, Stroke::new(1.5, Color32::WHITE));
            rot_handle = Some(rh);
            for q in &corners {
                painter.rect(
                    Rect::from_center_size(*q, Vec2::splat(10.0)),
                    CornerRadius::same(2),
                    Color32::WHITE,
                    Stroke::new(1.5, ACCENT),
                    StrokeKind::Middle,
                );
            }
        }
        let mut handle_hot = false;
        if let (Some((c, _, _)), false) = (item_box, ed.fullscreen) {
            for (i, q) in corners.iter().enumerate() {
                let hr = ui.interact(Rect::from_center_size(*q, Vec2::splat(18.0)), ui.id().with(("uchwyt", i)), Sense::drag());
                if hr.hovered() || hr.dragged() {
                    handle_hot = true;
                    ui.ctx().set_cursor_icon(if i % 2 == 0 { egui::CursorIcon::ResizeNwSe } else { egui::CursorIcon::ResizeNeSw });
                }
                if hr.drag_started() {
                    let (s0, _) = self.item_sr(ed);
                    ed.push_undo();
                    self.drag = Some(Drag::Scale { c, d0: (*q - c).length().max(1.0), s0 });
                }
                if hr.dragged() {
                    if let (Some(pp), Some(Drag::Scale { c, d0, s0 })) = (hr.interact_pointer_pos(), self.drag) {
                        let sc = (s0 * ((pp - c).length() / d0) as f64).clamp(0.2, 4.0);
                        set_item_patch(ed, (None, None, Some((sc * 100.0).round() / 100.0), None));
                    }
                }
                if hr.drag_stopped() {
                    self.drag = None;
                }
            }
            if let Some(rh) = rot_handle {
                let hr = ui.interact(Rect::from_center_size(rh, Vec2::splat(18.0)), ui.id().with("uchwyt-obrot"), Sense::drag());
                if hr.hovered() || hr.dragged() {
                    handle_hot = true;
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Alias);
                }
                if hr.drag_started() {
                    let (_, r0) = self.item_sr(ed);
                    ed.push_undo();
                    let a0 = (rh - c).angle();
                    self.drag = Some(Drag::Rotate { c, a0, r0 });
                }
                if hr.dragged() {
                    if let (Some(pp), Some(Drag::Rotate { c, a0, r0 })) = (hr.interact_pointer_pos(), self.drag) {
                        let mut r = r0 + ((pp - c).angle() - a0).to_degrees() as f64;
                        r = (r + 180.0).rem_euclid(360.0) - 180.0;
                        // snap to 0°, ±90°, 180° (Shift: every 15°)
                        if ui.input(|i| i.modifiers.shift) {
                            r = (r / 15.0).round() * 15.0;
                        } else {
                            for t in [-180.0, -90.0, 0.0, 90.0, 180.0] {
                                if (r - t).abs() < 4.0 {
                                    r = t;
                                }
                            }
                        }
                        set_item_patch(ed, (None, None, None, Some(r.round())));
                    }
                }
                if hr.drag_stopped() {
                    self.drag = None;
                }
            }
        }

        // —— dragging items and captions
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        if resp.drag_started() && !handle_hot {
            if let Some(q) = pointer {
                let (fx, fy) = to_frame(q);
                let on_item = item_box.is_some_and(|(c, sz, r)| {
                    // point inside the rotated rectangle
                    let d = q - c;
                    let a = -(r.to_radians() as f32);
                    let (sn, cs) = a.sin_cos();
                    let lx = d.x * cs - d.y * sn;
                    let ly = d.x * sn + d.y * cs;
                    lx.abs() <= sz.x / 2.0 && ly.abs() <= sz.y / 2.0
                });
                let cap = caption_rect(&ed.captions, &ed.p.style, s, wf, hf, &mut self.layouts);
                if on_item {
                    let (x0, y0) = self.item_xy(ed);
                    let g = item_geo.unwrap_or((wf / 2.0, hf / 2.0, 0.0, 0.0));
                    self.drag = Some(Drag::Item { start: q, x0, y0, pushed: false, c0: (g.0, g.1), half: (g.2, g.3) });
                } else if let Some((x, y, w, h)) = cap.filter(|(x, y, w, h)| fx >= *x && fx <= x + w && fy >= *y && fy <= y + h) {
                    let _ = (x, y);
                    self.drag = Some(Drag::Caption { dx: ed.p.style.x * wf - fx, dy: ed.p.style.y * hf - fy, half: (w / 2.0, h / 2.0) });
                }
            }
        }
        if resp.dragged() {
            let alt = ui.input(|i| i.modifiers.alt);
            if let (Some(q), Some(d)) = (pointer, self.drag) {
                match d {
                    Drag::Caption { dx, dy, half } => {
                        let (fx, fy) = to_frame(q);
                        let (mut cx, mut cy) = (fx + dx, fy + dy);
                        if !alt {
                            (cx, snapped_x) = snap_axis(cx, half.0, &xs);
                            (cy, snapped_y) = snap_axis(cy, half.1, &ys);
                        }
                        ed.p.style.x = ((cx / wf).clamp(0.02, 0.98) * 1000.0).round() / 1000.0;
                        ed.p.style.y = ((cy / hf).clamp(0.02, 0.98) * 1000.0).round() / 1000.0;
                        ed.style_changed(false);
                    }
                    Drag::Item { start, x0, y0, pushed, c0, half } => {
                        if !pushed {
                            ed.push_undo();
                            self.drag = Some(Drag::Item { start, x0, y0, pushed: true, c0, half });
                        }
                        let dv = q - start;
                        let (mut cx, mut cy) = (c0.0 + (dv.x / k) as f64, c0.1 + (dv.y / k) as f64);
                        if !alt {
                            (cx, snapped_x) = snap_axis(cx, half.0, &xs);
                            (cy, snapped_y) = snap_axis(cy, half.1, &ys);
                        }
                        let x = x0 + (cx - c0.0) / wf;
                        let y = y0 + (cy - c0.1) / hf;
                        self.set_item(ed, |l| {
                            l.0 = Some((x * 10000.0).round() / 10000.0);
                            l.1 = Some((y * 10000.0).round() / 10000.0);
                        });
                    }
                    _ => {}
                }
            }
        }
        if resp.drag_stopped() {
            self.drag = None;
        }
        if let Some(x) = snapped_x {
            painter.vline(fr.left() + x as f32 * k, fr.y_range(), Stroke::new(1.0, RED));
        }
        if let Some(y) = snapped_y {
            painter.hline(fr.x_range(), fr.top() + y as f32 * k, Stroke::new(1.0, RED));
        }
        // wheel over the selected item: scale; with Shift, rotation
        if resp.hovered() && item_box.is_some() {
            let (dy, shift) = ui.input(|i| (i.smooth_scroll_delta.y, i.modifiers.shift));
            if dy.abs() > 0.1 {
                let (s0, r0) = self.item_sr(ed);
                if shift {
                    let r = (r0 + dy as f64 * 0.25).clamp(-180.0, 180.0);
                    self.set_item(ed, |l| l.3 = Some(r.round()));
                } else {
                    let s = (s0 * (1.0 + dy as f64 * 0.002)).clamp(0.2, 4.0);
                    self.set_item(ed, |l| l.2 = Some((s * 100.0).round() / 100.0));
                }
            }
        }
        if resp.clicked() {
            let now = ui.input(|i| i.time);
            if now - self.last_click < 0.3 {
                ed.fullscreen = !ed.fullscreen;
            } else if let Some(q) = pointer {
                // clicking a visible overlay selects it (the topmost under the cursor)
                for o in visible.iter().rev() {
                    let Some(h) = ed.handle(&o.m) else { continue };
                    let look = o.look.unwrap_or_default();
                    let b = box_geo(wf, hf, h.meta.width as f64, h.meta.height as f64, &look, h.meta.image);
                    let r = Rect::from_center_size(to_screen(b.cx, b.cy), Vec2::new(b.w as f32 * k, b.h as f32 * k));
                    if r.contains(q) {
                        if !ed.ovl_sel.contains(&o.id) {
                            ed.clear_selection();
                            ed.ovl_sel.insert(o.id.clone());
                        }
                        break;
                    }
                }
            }
            self.last_click = now;
        }
        if trim_view {
            // preview of the edge being trimmed: the playhead stays, this only shows the frame
            let txt = format!("{}  {} · {}", ic::ARROWS_HORIZONTAL, ed.preview_label, crate::util::timecode(s, ed.fps()));
            let g = painter.layout_no_wrap(txt, FontId::new(T_SM, medium()), Color32::WHITE);
            let r = Rect::from_min_size(fr.left_top() + Vec2::new(10.0, 10.0), g.size() + Vec2::new(20.0, 12.0));
            painter.rect_filled(r, CornerRadius::same(R_SM), AMBER.gamma_multiply(0.85));
            painter.galley(r.min + Vec2::new(10.0, 6.0), g, Color32::BLACK);
        }
        if let Some(m) = msg {
            let g = painter.layout_no_wrap(m, FontId::new(T_BODY, medium()), TEXT);
            let r = Rect::from_center_size(fr.center(), g.size() + Vec2::new(28.0, 16.0));
            painter.rect_filled(r, CornerRadius::same(R_MD), Color32::from_black_alpha(190));
            painter.galley(r.center() - g.size() / 2.0, g, TEXT);
        }
        if !ed.fullscreen {
            let tr = Rect::from_min_max(egui::pos2(full.left(), stage.bottom()), full.max);
            self.transport(ui, ed, tr);
        } else {
            let tr = Rect::from_min_size(egui::pos2(fr.right() - 44.0, fr.top() + 10.0), Vec2::splat(34.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(tr));
            if icon_btn(&mut child, ic::CORNERS_IN, t!("Wyjdź z pełnego ekranu (F / Esc)", "Exit full screen (F / Esc)"), false).clicked() {
                ed.fullscreen = false;
            }
        }
    }

    /// Rulers above and left of the frame; dragging from a ruler creates a guide, dragging a guide
    /// out of the frame removes it, so does a double-click.
    fn rulers(&mut self, ui: &mut Ui, ed: &mut Editor, fr: Rect, k: f32, wf: f64, hf: f64) {
        let p = ui.painter().clone();
        let th = 20.0;
        let top = Rect::from_min_max(egui::pos2(fr.left(), fr.top() - th - 6.0), egui::pos2(fr.right(), fr.top() - 6.0));
        let left = Rect::from_min_max(egui::pos2(fr.left() - th - 6.0, fr.top()), egui::pos2(fr.left() - 6.0, fr.bottom()));
        for r in [top, left] {
            p.rect(r, CornerRadius::same(4), FIELD, Stroke::new(1.0, LINE), StrokeKind::Inside);
        }
        let step = [10.0, 20.0, 50.0, 100.0, 200.0, 250.0, 500.0].into_iter().find(|s| *s as f32 * k >= 46.0).unwrap_or(1000.0);
        let font = FontId::new(9.5, mono());
        let mut x = 0.0;
        while x <= wf + 0.1 {
            let sx = fr.left() + x as f32 * k;
            p.vline(sx, top.bottom() - 6.0..=top.bottom(), Stroke::new(1.0, LINE2));
            p.text(egui::pos2(sx + 3.0, top.top() + 2.0), Align2::LEFT_TOP, format!("{x:.0}"), font.clone(), FAINT);
            for m in 1..5 {
                let mx = fr.left() + (x + step * m as f64 / 5.0) as f32 * k;
                if mx < fr.right() {
                    p.vline(mx, top.bottom() - 3.0..=top.bottom(), Stroke::new(1.0, LINE));
                }
            }
            x += step;
        }
        let mut y = 0.0;
        while y <= hf + 0.1 {
            let sy = fr.top() + y as f32 * k;
            p.hline(left.right() - 6.0..=left.right(), sy, Stroke::new(1.0, LINE2));
            p.text(egui::pos2(left.left() + 2.0, sy + 2.0), Align2::LEFT_TOP, format!("{y:.0}"), font.clone(), FAINT);
            for m in 1..5 {
                let my = fr.top() + (y + step * m as f64 / 5.0) as f32 * k;
                if my < fr.bottom() {
                    p.hline(left.right() - 3.0..=left.right(), my, Stroke::new(1.0, LINE));
                }
            }
            y += step;
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        // new guide from a ruler (top → horizontal, left → vertical)
        for (r, vertical, id) in [(top, false, "linijka-g"), (left, true, "linijka-l")] {
            let resp = ui.interact(r, ui.id().with(id), Sense::drag());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(if vertical { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
            }
            if resp.drag_started() {
                ed.p.guides.push(crate::core::project::Guide { vertical, pos: 0.0 });
                self.drag = Some(Drag::Guide { i: ed.p.guides.len() - 1 });
            }
            if resp.dragged() || resp.drag_stopped() {
                self.guide_drag(ui, ed, fr, k, wf, hf, pointer, resp.drag_stopped());
            }
        }
        // moving existing guides
        let guides = ed.p.guides.clone();
        for (i, g) in guides.iter().enumerate() {
            let r = if g.vertical {
                let x = fr.left() + (g.pos * wf) as f32 * k;
                Rect::from_min_max(egui::pos2(x - 3.0, fr.top()), egui::pos2(x + 3.0, fr.bottom()))
            } else {
                let y = fr.top() + (g.pos * hf) as f32 * k;
                Rect::from_min_max(egui::pos2(fr.left(), y - 3.0), egui::pos2(fr.right(), y + 3.0))
            };
            let resp = ui.interact(r, ui.id().with(("prowadnica", i)), Sense::click_and_drag());
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(if g.vertical { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
            }
            if resp.double_clicked() {
                ed.p.guides.remove(i);
                ed.touch();
                return;
            }
            if resp.drag_started() {
                self.drag = Some(Drag::Guide { i });
            }
            if resp.dragged() || resp.drag_stopped() {
                self.guide_drag(ui, ed, fr, k, wf, hf, pointer, resp.drag_stopped());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn guide_drag(&mut self, ui: &Ui, ed: &mut Editor, fr: Rect, k: f32, wf: f64, hf: f64, pointer: Option<Pos2>, stopped: bool) {
        let Some(Drag::Guide { i }) = self.drag else { return };
        let Some(q) = pointer else { return };
        if i >= ed.p.guides.len() {
            self.drag = None;
            return;
        }
        let g = &mut ed.p.guides[i];
        let raw = if g.vertical { ((q.x - fr.left()) / k) as f64 / wf } else { ((q.y - fr.top()) / k) as f64 / hf };
        // snap a guide to the centre and to the edges
        let mut pos = raw;
        for t in [0.0, 0.5, 1.0] {
            let span = if g.vertical { wf } else { hf };
            if (pos - t).abs() * span * (k as f64) < 6.0 {
                pos = t;
            }
        }
        g.pos = pos;
        let outside = if g.vertical { q.x < fr.left() - 2.0 || q.x > fr.right() + 2.0 } else { q.y < fr.top() - 2.0 || q.y > fr.bottom() + 2.0 };
        let _ = ui;
        if stopped {
            if outside {
                ed.p.guides.remove(i);
            }
            self.drag = None;
            ed.touch();
        }
    }

    fn item_xy(&self, ed: &Editor) -> (f64, f64) {
        if let Some(id) = ed.ovl_sel.iter().next() {
            if let Some(o) = ed.p.overlays.iter().find(|o| &o.id == id) {
                let l = o.look.unwrap_or_default();
                return (l.x, l.y);
            }
        }
        if let Some(&i) = ed.clip_sel.iter().next() {
            let t = ed.p.clips[i].tf.unwrap_or_default();
            return (t.x, t.y);
        }
        (0.0, 0.0)
    }
    fn item_sr(&self, ed: &Editor) -> (f64, f64) {
        if let Some(id) = ed.ovl_sel.iter().next() {
            if let Some(o) = ed.p.overlays.iter().find(|o| &o.id == id) {
                let l = o.look.unwrap_or_default();
                return (l.s, l.r);
            }
        }
        if let Some(&i) = ed.clip_sel.iter().next() {
            let t = ed.p.clips[i].tf.unwrap_or_default();
            return (t.s, t.r);
        }
        (1.0, 0.0)
    }
    /// Changes x, y, s, r of the selected items (overlays or clips).
    fn set_item(&self, ed: &mut Editor, f: impl Fn(&mut (Option<f64>, Option<f64>, Option<f64>, Option<f64>))) {
        let mut patch = (None, None, None, None);
        f(&mut patch);
        set_item_patch(ed, patch);
    }
}

pub fn set_item_patch(ed: &mut Editor, patch: (Option<f64>, Option<f64>, Option<f64>, Option<f64>)) {
    let sel: Vec<String> = ed.ovl_sel.iter().cloned().collect();
    let mut any = false;
    for o in ed.p.overlays.iter_mut().filter(|o| sel.contains(&o.id)) {
        let image = false;
        let mut l = o.look.unwrap_or_else(|| Look::default_for(image));
        if let Some(x) = patch.0 {
            l.x = x;
        }
        if let Some(y) = patch.1 {
            l.y = y;
        }
        if let Some(s) = patch.2 {
            l.s = s;
        }
        if let Some(r) = patch.3 {
            l.r = r;
        }
        o.look = Some(l.clean());
        any = true;
    }
    if !any {
        let idx: Vec<usize> = ed.clip_sel.iter().copied().collect();
        for i in idx {
            if let Some(c) = ed.p.clips.get_mut(i) {
                let mut t = c.tf.unwrap_or_default();
                if let Some(x) = patch.0 {
                    t.x = x;
                }
                if let Some(y) = patch.1 {
                    t.y = y;
                }
                if let Some(s) = patch.2 {
                    t.s = s;
                }
                if let Some(r) = patch.3 {
                    t.r = r;
                }
                c.tf = t.clean();
                any = true;
            }
        }
        if any {
            ed.rebuild_light();
        }
    }
    if any {
        ed.touch();
    }
}

impl PreviewState {
    fn transport(&mut self, ui: &mut Ui, ed: &mut Editor, rect: Rect) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::ZERO, PANEL);
        p.hline(rect.x_range(), rect.top(), Stroke::new(1.0, LINE));
        let fps = ed.fps();
        let s = ed.seq_time();
        let dur = ed.map.duration;
        // scrubber
        let bar = Rect::from_min_max(egui::pos2(rect.left() + 16.0, rect.top() + 8.0), egui::pos2(rect.right() - 16.0, rect.top() + 22.0));
        let br = ui.interact(bar, ui.id().with("scrub"), Sense::click_and_drag());
        let track = Rect::from_center_size(bar.center(), Vec2::new(bar.width(), 4.0));
        p.rect_filled(track, CornerRadius::same(2), RAISED2);
        let k = if dur > 0.0 { (s / dur) as f32 } else { 0.0 };
        p.rect_filled(Rect::from_min_max(track.min, egui::pos2(track.left() + track.width() * k, track.max.y)), CornerRadius::same(2), ACCENT);
        if br.hovered() || br.dragged() {
            p.circle_filled(egui::pos2(track.left() + track.width() * k, track.center().y), 6.0, Color32::WHITE);
        }
        if br.dragged() || br.clicked() {
            if let Some(q) = br.interact_pointer_pos() {
                let x = ((q.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64;
                ed.seek_seq(x * dur);
            }
        }
        let row = Rect::from_min_max(egui::pos2(rect.left() + 12.0, rect.top() + 28.0), egui::pos2(rect.right() - 12.0, rect.bottom() - 6.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut child;
        // narrow preview: hide the end timecode and extras, the buttons stay centred
        let narrow = row.width() < 600.0;
        let tiny = row.width() < 400.0;
        if !tiny {
            ui.label(egui::RichText::new(crate::util::timecode(s, fps)).font(FontId::new(if narrow { 12.5 } else { 14.0 }, mono())).color(TEXT));
        }
        let mid_w = 4.0 * CTRL_H + 40.0 + 5.0 * ui.spacing().item_spacing.x;
        let left_space = (row.width() / 2.0 - mid_w / 2.0 - ui.min_rect().width()).max(0.0);
        ui.add_space(left_space);
        if icon_btn(ui, ic::SKIP_BACK, t!("Poprzedni napis (↑)", "Previous caption (↑)"), false).clicked() {
            ed.jump_caption(-1);
        }
        if icon_btn(ui, ic::CARET_LEFT, t!("Klatka wstecz (←)", "Previous frame (←)"), false).clicked() {
            ed.step_frame(-1.0);
        }
        let playing = ed.player.is_playing();
        let (r, pr) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
        ui.painter().circle_filled(r.center(), 19.0, if pr.hovered() { ACCENT_HI } else { ACCENT });
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            if playing { egui_phosphor::fill::PAUSE } else { egui_phosphor::fill::PLAY },
            FontId::new(T_LG, egui::FontFamily::Name("fill".into())),
            ON_ACCENT,
        );
        if pr.on_hover_text(t!("Odtwórz / pauza (spacja)", "Play / pause (Space)")).clicked() {
            ed.toggle_play();
        }
        if icon_btn(ui, ic::CARET_RIGHT, t!("Klatka dalej (→)", "Next frame (→)"), false).clicked() {
            ed.step_frame(1.0);
        }
        if icon_btn(ui, ic::SKIP_FORWARD, t!("Następny napis (↓)", "Next caption (↓)"), false).clicked() {
            ed.jump_caption(1);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_btn(
                ui,
                ic::CORNERS_OUT,
                t!("Podgląd na cały ekran (F, dwuklik w podgląd)", "Full-screen preview (F, or double-click the preview)"),
                ed.fullscreen,
            )
            .clicked()
            {
                ed.fullscreen = !ed.fullscreen;
            }
            let rulers = crate::settings::get().rulers;
            if icon_btn(
                ui,
                ic::RULER,
                t!(
                    "Linijki i prowadnice (R). Przeciągnij z linijki, żeby dodać prowadnicę; poza kadr albo dwuklik usuwa.",
                    "Rulers and guides (R). Drag from a ruler to add a guide; drag it off the frame or double-click to remove."
                ),
                rulers,
            )
            .clicked()
            {
                crate::settings::update(|s| s.rulers = !rulers);
            }
            if narrow {
                return;
            }
            if icon_btn(ui, ic::REPEAT, t!("Odtwarzaj w pętli zaznaczony klip albo wstawkę (L)", "Loop the selected clip or overlay (L)"), ed.looping).clicked()
            {
                ed.toggle_loop();
            }
            let mut vol = *ed.player.volume.read();
            let icon = if vol < 0.01 { ic::SPEAKER_SLASH } else { ic::SPEAKER_HIGH };
            if icon_btn(ui, icon, t!("Wycisz podgląd", "Mute preview"), false).clicked() {
                vol = if vol < 0.01 { 1.0 } else { 0.0 };
                *ed.player.volume.write() = vol;
            }
            ui.label(egui::RichText::new(crate::util::timecode(dur, fps)).font(FontId::new(T_BODY, mono())).color(DIM));
        });
    }
}

pub fn handle_of(ed: &Editor, m: &str) -> Option<Arc<MediaHandle>> {
    ed.handle(m)
}
