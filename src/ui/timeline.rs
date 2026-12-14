//! Timeline: N1 captions, V2 overlays, V1 clips with thumbnails, A1 waveform. Edge trimming with snapping,
//! razor, moving overlays, reordering V1 files, wheel zoom.

use super::editor::{Editor, Tool};
use super::theme::*;
use super::widgets::{Kind, button, ic, icon_btn, icon_btn_sized};
use crate::core::project::seg_at;
use crate::media::store::{DECODE_POOL, MediaHandle, PEAKS_PER_SEC};
use egui::{Align2, Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const HEAD_W: f32 = 84.0;
const EXTRA_AUD_H: f32 = 42.0;
const RULER_H: f32 = 26.0;
const CAP_H: f32 = 30.0;
const OVL_H: f32 = 42.0;
const VID_H: f32 = 58.0;
const AUD_H: f32 = 46.0;
const GAP: f32 = 4.0;
const THUMB_H: usize = 54;

#[derive(Clone, Debug)]
enum Drag {
    Scrub,
    ClipEdge {
        k: usize,
        left: bool,
        orig: f64,
        x0: f32,
    },
    OvlMove {
        id: String,
        orig: f64,
        x0: f32,
    },
    OvlEdge {
        id: String,
        left: bool,
        start: f64,
        in_: f64,
        out: f64,
        x0: f32,
    },
    /// reordering a V1 clip (DaVinci-style drag and drop, the rest ripples)
    MoveClip {
        k: usize,
        x0: f32,
        cur: f32,
        cy: f32,
    },
    /// slip: the clip's content moves inside it (double-click and drag)
    Slip {
        k: usize,
        orig: f64,
        x0: f32,
    },
    AudMove {
        id: String,
        orig: f64,
        x0: f32,
    },
    AudEdge {
        id: String,
        left: bool,
        start: f64,
        in_: f64,
        out: f64,
        x0: f32,
    },
    /// caption on N1: move or edge
    Cap(CapDrag),
}

#[derive(Clone, Debug)]
struct CapDrag {
    /// project word indices of the caption and their times when the drag started (source time)
    idx: Vec<usize>,
    orig: Vec<crate::core::captions::Word>,
    /// words' span on the timeline at the start, and where it may go
    span: (f64, f64),
    room: (f64, f64),
    /// None = move, Some(true) = left edge, Some(false) = right edge
    edge: Option<bool>,
    x0: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Lane {
    Cap,
    /// video track above V1 (0 = V2)
    Ovl(u32),
    Vid,
    /// A1
    Main,
    /// audio track above A1 (0 = A2)
    Aud(u32),
}

pub struct TimelineState {
    pub pps: f32,
    pub scroll: f32,
    fitted: bool,
    drag: Option<Drag>,
    thumbs: HashMap<(u64, usize), TextureHandle>,
    requested: HashSet<(u64, usize)>,
    ready: Arc<Mutex<Vec<((u64, usize), ColorImage)>>>,
    blade_x: Option<f32>,
    snap_mark: Option<f32>,
    vscroll: f32,
    /// last press on a V1 clip (time, index); a second quick press arms slip
    last_press: Option<(f64, usize)>,
    slip_armed: bool,
    /// layout from the last frame: tracks (kind, y, height), left edge, scroll, px/s
    last_layout: Vec<(Lane, f32, f32)>,
    last_x: (f32, f32, f32, f32),
    /// timeline time where the caption track's context menu was opened
    cap_menu_at: f64,
    /// caption edited in place on the timeline: (caption index, text being typed, original text, focus requested)
    cap_edit: Option<(usize, String, String, bool)>,
}

impl Default for TimelineState {
    fn default() -> Self {
        TimelineState {
            pps: 40.0,
            scroll: 0.0,
            fitted: false,
            drag: None,
            thumbs: HashMap::new(),
            requested: HashSet::new(),
            ready: Arc::new(Mutex::new(vec![])),
            blade_x: None,
            snap_mark: None,
            vscroll: 0.0,
            last_press: None,
            slip_armed: false,
            last_layout: vec![],
            last_x: (0.0, 0.0, 0.0, 0.0),
            cap_menu_at: 0.0,
            cap_edit: None,
        }
    }
}

fn thumb_image(f: &crate::media::store::Frame) -> ColorImage {
    let th = THUMB_H;
    let tw = ((f.w as f32 / f.h as f32) * th as f32).round().max(1.0) as usize;
    let mut out = vec![0u8; tw * th * 4];
    for y in 0..th {
        let sy = y * f.h as usize / th;
        for x in 0..tw {
            let sx = x * f.w as usize / tw;
            let i = (sy * f.w as usize + sx) * 4;
            out[(y * tw + x) * 4..(y * tw + x) * 4 + 4].copy_from_slice(&f.rgba[i..i + 4]);
        }
    }
    ColorImage::from_rgba_unmultiplied([tw, th], &out)
}

impl TimelineState {
    pub fn fit(&mut self, width: f32, dur: f64) {
        self.pps = ((width - 40.0) / dur.max(1.0) as f32).clamp(0.5, 600.0);
        self.scroll = 0.0;
    }

    fn thumb(&mut self, ctx: &egui::Context, h: &Arc<MediaHandle>, local: f64) -> Option<egui::TextureId> {
        let n = h.frame_index(local);
        let key = (h.key, n);
        if let Some(t) = self.thumbs.get(&key) {
            return Some(t.id());
        }
        if !self.requested.contains(&key) && n < h.proxy.frames() {
            self.requested.insert(key);
            let hh = h.clone();
            let ready = self.ready.clone();
            let c = ctx.clone();
            DECODE_POOL.spawn(move || {
                if let Some(jpg) = hh.proxy.read_jpeg(n) {
                    if let Ok(f) = crate::media::store::decode_jpeg(&jpg) {
                        ready.lock().push((key, thumb_image(&f)));
                        c.request_repaint();
                    }
                }
            });
        }
        None
    }

    pub fn show(&mut self, ui: &mut Ui, ed: &mut Editor) {
        let ctx = ui.ctx().clone();
        for (k, img) in self.ready.lock().drain(..) {
            self.thumbs.insert(k, ctx.load_texture("miniatura", img, TextureOptions::LINEAR));
        }
        if self.thumbs.len() > 4000 {
            self.thumbs.clear();
            self.requested.clear();
        }
        self.toolbar(ui, ed);
        let area = ui.available_rect_before_wrap();
        let lanes_w = area.width() - HEAD_W;
        if !self.fitted && lanes_w > 100.0 && ed.map.duration > 0.0 {
            self.fit(lanes_w, ed.map.duration);
            self.fitted = true;
        }
        let dur = ed.map.duration;
        let content_w = dur as f32 * self.pps + 200.0;
        self.scroll = self.scroll.clamp(0.0, (content_w - lanes_w).max(0.0));
        let heads = Rect::from_min_size(area.min, Vec2::new(HEAD_W, area.height()));
        let body = Rect::from_min_max(egui::pos2(area.left() + HEAD_W, area.top()), area.max);
        let p = ui.painter_at(area);
        p.rect_filled(area, CornerRadius::ZERO, FIELD);

        // —— track layout (top down): N1, Vn…V2, V1, A1, A2…; scrolls vertically under the ruler
        let vt = ed.p.video_tracks.max(1);
        let na = ed.p.audio_tracks.len() as u32;
        let lanes_area = Rect::from_min_max(egui::pos2(area.left(), body.top() + RULER_H), area.max);
        let mut lanes: Vec<(Lane, f32, f32)> = vec![];
        let mut yy = body.top() + RULER_H + GAP - self.vscroll;
        let mut push = |l: Lane, h: f32, yy: &mut f32| {
            lanes.push((l, *yy, h));
            *yy += h + GAP;
        };
        push(Lane::Cap, CAP_H, &mut yy);
        for t in (0..vt).rev() {
            push(Lane::Ovl(t), OVL_H, &mut yy);
        }
        push(Lane::Vid, VID_H, &mut yy);
        push(Lane::Main, AUD_H, &mut yy);
        for k in 0..na {
            push(Lane::Aud(k), EXTRA_AUD_H, &mut yy);
        }
        let total_h = yy + self.vscroll - (body.top() + RULER_H);
        let max_v = (total_h - lanes_area.height() + 8.0).max(0.0);
        if self.vscroll > max_v {
            self.vscroll = max_v;
        }
        let lane_y = |l: Lane| lanes.iter().find(|x| x.0 == l).map(|x| (x.1, x.2)).unwrap_or((0.0, 0.0));
        let lane_at = |y: f32| lanes.iter().find(|x| y >= x.1 - GAP / 2.0 && y < x.1 + x.2 + GAP / 2.0).map(|x| x.0);
        let (y_cap, _) = lane_y(Lane::Cap);
        let (y_vid, _) = lane_y(Lane::Vid);
        let (y_aud, _) = lane_y(Lane::Main);
        let y_top_ovl = lane_y(Lane::Ovl(vt - 1)).0;
        self.last_layout = lanes.clone();
        self.last_x = (body.left(), body.right(), self.scroll, self.pps);
        let lane = |y: f32, h: f32| Rect::from_min_max(egui::pos2(body.left(), y), egui::pos2(body.right(), y + h));
        // track headers
        p.rect_filled(heads, CornerRadius::ZERO, PANEL);
        let hp = p.with_clip_rect(Rect::from_min_max(egui::pos2(heads.left(), body.top() + RULER_H), heads.max));
        let mut track_action: Option<(Lane, u8)> = None; // 0 = remove, 1 = mute, 2 = active
        for &(l, y, h) in &lanes {
            let (id, icon, col) = match l {
                Lane::Cap => ("N1".to_string(), ic::SUBTITLES, CAP_LANE),
                Lane::Ovl(t) => (format!("V{}", t + 2), ic::STACK, OVL_LANE),
                Lane::Vid => ("V1".to_string(), ic::FILM_STRIP, VID_LANE),
                Lane::Main => ("A1".to_string(), ic::WAVEFORM, AUD_LANE),
                Lane::Aud(k) => (format!("A{}", k + 2), ic::MUSIC_NOTES, AUD_LANE),
            };
            let r = Rect::from_min_size(egui::pos2(heads.left() + 6.0, y), Vec2::new(HEAD_W - 12.0, h));
            if r.bottom() < lanes_area.top() || r.top() > lanes_area.bottom() {
                continue;
            }
            let active = matches!(l, Lane::Ovl(t) if t == ed.active_vtrack) || matches!(l, Lane::Aud(k) if k == ed.active_atrack);
            hp.rect(
                r,
                CornerRadius::same(R_SM),
                col.gamma_multiply(if active { 0.6 } else { 0.32 }),
                Stroke::new(1.0, if active { ACCENT_HI } else { Color32::TRANSPARENT }),
                StrokeKind::Inside,
            );
            hp.text(egui::pos2(r.left() + 8.0, r.center().y - 7.0), Align2::LEFT_CENTER, &id, FontId::new(11.0, bold()), TEXT);
            hp.text(egui::pos2(r.left() + 8.0, r.center().y + 8.0), Align2::LEFT_CENTER, icon, FontId::proportional(13.0), DIM);
            let rr = r.intersect(lanes_area);
            let head_click = if matches!(l, Lane::Ovl(_) | Lane::Aud(_)) {
                ui.interact(rr, ui.id().with(("trh", format!("{l:?}"))), Sense::click())
                    .on_hover_text(t!("Kliknij: nowe pliki trafiają na tę ścieżkę", "Click: new files go to this track"))
                    .clicked()
            } else {
                false
            };
            // track buttons on the right: mute (audio), remove (empty track)
            let mut bx = r.right() - 14.0;
            let mut small = |icon: &str, tip: &str, on: bool, act: u8, i: usize| -> bool {
                let br = Rect::from_center_size(egui::pos2(bx, r.center().y), Vec2::splat(22.0));
                bx -= 24.0;
                if !rr.contains(br.center()) {
                    return false;
                }
                let resp = ui.interact(br, ui.id().with(("tr", format!("{l:?}"), i)), Sense::click());
                if resp.hovered() {
                    hp.rect_filled(br, CornerRadius::same(5), RAISED2);
                }
                hp.text(
                    br.center(),
                    Align2::CENTER_CENTER,
                    icon,
                    FontId::proportional(13.0),
                    if on {
                        RED
                    } else if resp.hovered() {
                        TEXT
                    } else {
                        DIM
                    },
                );
                if resp.on_hover_text(tip).clicked() {
                    track_action = Some((l, act));
                    return true;
                }
                false
            };
            match l {
                Lane::Main => {
                    small(if ed.p.main_muted { ic::SPEAKER_SLASH } else { ic::SPEAKER_HIGH }, t!("Wycisz A1", "Mute A1"), ed.p.main_muted, 1, 0);
                }
                Lane::Aud(k) => {
                    let muted = ed.p.audio_tracks.get(k as usize).is_some_and(|t| t.muted);
                    small(if muted { ic::SPEAKER_SLASH } else { ic::SPEAKER_HIGH }, t!("Wycisz ścieżkę", "Mute track"), muted, 1, 0);
                    if !ed.p.audio_clips.iter().any(|c| c.track == k) {
                        small(ic::X, t!("Usuń pustą ścieżkę", "Remove empty track"), false, 0, 1);
                    }
                }
                Lane::Ovl(t) if vt > 1 && !ed.p.overlays.iter().any(|o| o.track == t) => {
                    small(ic::X, t!("Usuń pustą ścieżkę", "Remove empty track"), false, 0, 1);
                }
                Lane::Cap => {
                    small(ic::PLUS, t!("Dodaj napis w miejscu głowicy (T)", "Add a caption at the playhead (T)"), false, 3, 0);
                }
                _ => {}
            }
            if head_click && track_action.is_none() {
                track_action = Some((l, 2));
            }
        }
        // "+" in the corner above the headers: new video and audio track
        let corner = Rect::from_min_size(heads.min, Vec2::new(HEAD_W, RULER_H));
        for (i, (label, tip)) in
            [("+V", t!("Dodaj ścieżkę wideo", "Add video track")), ("+A", t!("Dodaj ścieżkę audio", "Add audio track"))].into_iter().enumerate()
        {
            let br = Rect::from_min_size(egui::pos2(corner.left() + 6.0 + i as f32 * 37.0, corner.top() + 3.0), Vec2::new(34.0, RULER_H - 6.0));
            let resp = ui.interact(br, ui.id().with(("add-track", i)), Sense::click());
            p.rect(
                br,
                CornerRadius::same(5),
                if resp.hovered() { ACCENT.gamma_multiply(0.35) } else { RAISED2 },
                Stroke::new(1.0, if resp.hovered() { ACCENT_HI } else { LINE2 }),
                StrokeKind::Inside,
            );
            p.text(br.center(), Align2::CENTER_CENTER, label, FontId::new(11.5, bold()), if resp.hovered() { Color32::WHITE } else { TEXT });
            if resp.on_hover_text(tip).clicked() {
                if i == 0 { ed.add_video_track() } else { ed.add_audio_track() }
            }
        }
        match track_action {
            Some((Lane::Ovl(t), 0)) => ed.remove_video_track(t),
            Some((Lane::Aud(k), 0)) => ed.remove_audio_track(k),
            Some((Lane::Aud(k), 1)) => {
                if let Some(tr) = ed.p.audio_tracks.get_mut(k as usize) {
                    tr.muted = !tr.muted;
                }
                ed.update_audio();
                ed.touch();
            }
            Some((Lane::Main, 1)) => {
                ed.p.main_muted = !ed.p.main_muted;
                ed.update_audio();
                ed.touch();
            }
            Some((Lane::Cap, 3)) => {
                let h = ed.head;
                ed.add_text_caption(h);
            }
            Some((Lane::Ovl(t), 2)) => ed.active_vtrack = t,
            Some((Lane::Aud(k), 2)) => ed.active_atrack = k,
            _ => {}
        }
        let vt = ed.p.video_tracks.max(1);
        let _ = vt;
        let (pps, scroll0) = (self.pps, self.scroll);
        let x_of = |s: f64| body.left() + s as f32 * pps - scroll0 + 8.0;
        let s_of = |x: f32| ((x - body.left() - 8.0 + scroll0) / pps) as f64;
        let body_l = Rect::from_min_max(egui::pos2(body.left(), body.top() + RULER_H), body.max);
        let bp = p.with_clip_rect(body_l);
        let rp = p.with_clip_rect(body);

        // —— ruler
        let ruler = Rect::from_min_size(body.min, Vec2::new(body.width(), RULER_H));
        rp.rect_filled(ruler, CornerRadius::ZERO, PANEL);
        let step = [0.04, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0]
            .into_iter()
            .find(|s| *s as f32 * self.pps >= 70.0)
            .unwrap_or(1200.0);
        let s0 = (s_of(body.left()) / step).floor().max(0.0) * step;
        let mut s = s0;
        while s <= s_of(body.right()) && s <= dur + step {
            let x = x_of(s);
            rp.vline(x, ruler.bottom() - 8.0..=ruler.bottom(), Stroke::new(1.0, LINE2));
            let label = if step < 1.0 { format!("{:.1}", s).replace('.', ",") } else { crate::util::short_time(s) };
            rp.text(egui::pos2(x + 4.0, ruler.top() + 6.0), Align2::LEFT_TOP, label, FontId::new(10.5, mono()), FAINT);
            for k in 1..5 {
                let xx = x_of(s + step * k as f64 / 5.0);
                rp.vline(xx, ruler.bottom() - 4.0..=ruler.bottom(), Stroke::new(1.0, LINE));
            }
            s += step;
        }
        for &(l, y, h) in &lanes {
            let active = matches!(l, Lane::Ovl(t) if t == ed.active_vtrack) || matches!(l, Lane::Aud(k) if k == ed.active_atrack);
            bp.rect_filled(lane(y, h), CornerRadius::ZERO, if active { Color32::from_rgb(0x1C, 0x1B, 0x19) } else { Color32::from_rgb(0x16, 0x15, 0x14) });
        }
        let end_x = x_of(dur);
        bp.rect_filled(Rect::from_min_max(egui::pos2(end_x, ruler.bottom()), body.max), CornerRadius::ZERO, Color32::from_black_alpha(70));

        let visible = |a: f32, b: f32| b >= body.left() && a <= body.right();
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mods = ui.input(|i| i.modifiers);
        let mut hover_cursor: Option<egui::CursorIcon> = None;

        // —— background (registered before the items so it does not cover them): click and drag on the ruler scrubs
        let bg = ui.interact(Rect::from_min_max(body.min, egui::pos2(body.right(), y_cap)), ui.id().with("ruler"), Sense::click_and_drag());
        if bg.drag_started() {
            self.drag = Some(Drag::Scrub);
        }
        if bg.clicked() {
            if let Some(q) = bg.interact_pointer_pos() {
                let s = self.snap_head(ed, s_of(q.x).clamp(0.0, dur), mods.alt);
                ed.seek_seq(s);
            }
        }
        let empty = ui.interact(body_l, ui.id().with("empty"), Sense::click());
        if empty.clicked() {
            ed.clear_selection();
            if let Some(q) = empty.interact_pointer_pos() {
                match lane_at(q.y) {
                    Some(Lane::Ovl(t)) => ed.active_vtrack = t,
                    Some(Lane::Aud(k)) => ed.active_atrack = k,
                    _ => {}
                }
            }
        }

        // —— N1: captions
        // Blocks are objects: drag the body to move, the thin edge handles to retime, double-click to type.
        // Empty track: a ghost of the new caption follows the pointer; click adds it.
        let cap_lane = lane(y_cap, CAP_H).intersect(body_l);
        let cap_bg = ui.interact(cap_lane, ui.id().with("cap-bg"), Sense::click());
        if cap_bg.secondary_clicked() {
            if let Some(q) = cap_bg.interact_pointer_pos() {
                self.cap_menu_at = s_of(q.x);
            }
        }
        if self.drag.is_none() && ed.tool == Tool::Select {
            if let Some(q) = cap_bg.hover_pos() {
                if let Some((ga, gb)) = ed.free_slot(s_of(q.x)) {
                    let gr = Rect::from_min_max(egui::pos2(x_of(ga) + 0.5, y_cap + 2.0), egui::pos2(x_of(gb) - 0.5, y_cap + CAP_H - 2.0));
                    bp.rect(gr, CornerRadius::same(5), CAP_LANE.gamma_multiply(0.25), Stroke::new(1.0, CAP_LANE.gamma_multiply(0.9)), StrokeKind::Inside);
                    super::widgets::text_fit(
                        &bp.with_clip_rect(gr.shrink(2.0).intersect(body_l)),
                        egui::pos2(gr.left() + 6.0, gr.center().y),
                        Align2::LEFT_CENTER,
                        format!("{}  {}", ic::PLUS, t!("Nowy napis", "New caption")),
                        FontId::new(11.0, medium()),
                        DIM,
                        gr.width() - 10.0,
                    );
                    hover_cursor = Some(egui::CursorIcon::Copy);
                    if cap_bg.clicked() {
                        let at = s_of(q.x);
                        if let Some(n) = ed.add_text_caption(at) {
                            let t = ed.captions[n].text();
                            ed.focus_caption = None;
                            ed.editing = None;
                            self.cap_edit = Some((n, t.clone(), t, false));
                        }
                    }
                }
            }
        }
        if cap_bg.clicked() && self.cap_edit.is_none() {
            ed.clear_selection();
        }
        let menu_at = self.cap_menu_at;
        cap_bg.context_menu(|ui| {
            if ui.button(t!("Dodaj napis tutaj", "Add caption here")).clicked() {
                ed.add_text_caption(menu_at);
                ui.close();
            }
        });
        let caps: Vec<(usize, f64, f64, String, bool, bool, bool)> = ed
            .captions
            .iter()
            .enumerate()
            .map(|(i, c)| (i, c.start, c.end, c.text(), ed.is_selected(c), c.words[0].em, c.words.iter().any(|w| w.doubt)))
            .collect();
        let dragging_cap = match &self.drag {
            Some(Drag::Cap(cd)) => cd.idx.first().copied(),
            _ => None,
        };
        let mut edit_rect: Option<Rect> = None;
        for (i, a, b, text, sel, em, doubt) in caps {
            let (xa, xb) = (x_of(a), x_of(b).max(x_of(a) + 2.0));
            if !visible(xa, xb) {
                continue;
            }
            let r = Rect::from_min_max(egui::pos2(xa + 0.5, y_cap + 2.0), egui::pos2(xb - 0.5, y_cap + CAP_H - 2.0));
            let resp = ui.interact(r.intersect(body_l), ui.id().with(("cap", i)), Sense::click_and_drag());
            let active = sel || resp.hovered() || dragging_cap.is_some_and(|w| ed.captions[i].word_idx.contains(&w));
            let col = if sel {
                ACCENT
            } else if em {
                RED.gamma_multiply(0.55)
            } else {
                CAP_LANE
            };
            bp.rect(r, CornerRadius::same(5), col, Stroke::new(1.0, if sel { ACCENT_HI } else { col.gamma_multiply(1.4) }), StrokeKind::Inside);
            if doubt {
                bp.circle_filled(egui::pos2(r.right() - 5.0, r.top() + 5.0), 2.5, AMBER);
            }
            // edge handles: a thin strip inside each end, a quarter of the block at most
            let hw = (r.width() * 0.25).clamp(2.0, 7.0);
            let edge = |q: Pos2| -> Option<bool> {
                if r.width() < 10.0 {
                    None
                } else if q.x - r.left() < hw {
                    Some(true)
                } else if r.right() - q.x < hw {
                    Some(false)
                } else {
                    None
                }
            };
            if active && r.width() >= 10.0 {
                for x in [r.left() + hw / 2.0 + 0.5, r.right() - hw / 2.0 - 0.5] {
                    bp.line_segment(
                        [egui::pos2(x, r.top() + 7.0), egui::pos2(x, r.bottom() - 7.0)],
                        Stroke::new(2.0, if sel { ON_ACCENT.gamma_multiply(0.8) } else { Color32::WHITE.gamma_multiply(0.7) }),
                    );
                }
            }
            let editing_here = self.cap_edit.as_ref().is_some_and(|e| e.0 == i);
            if editing_here {
                edit_rect = Some(r);
            } else if r.width() > 18.0 {
                let pc = bp.with_clip_rect(r.shrink2(Vec2::new(hw + 2.0, 3.0)).intersect(body_l));
                super::widgets::text_fit(
                    &pc,
                    egui::pos2(r.left() + hw + 4.0, r.center().y),
                    Align2::LEFT_CENTER,
                    text,
                    FontId::new(11.5, medium()),
                    if sel { ON_ACCENT } else { Color32::WHITE },
                    r.width() - 2.0 * hw - 8.0,
                );
            }
            if let Some(q) = resp.hover_pos() {
                if ed.tool == Tool::Select {
                    hover_cursor = Some(if edge(q).is_some() { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::Grab });
                }
            }
            if resp.dragged() && dragging_cap.is_some() {
                hover_cursor = Some(egui::CursorIcon::Grabbing);
            }
            if resp.contains_pointer() && ui.input(|i| i.pointer.primary_pressed()) {
                ed.select_caption(i, mods.shift, mods.ctrl || mods.command);
                ed.scroll_to_caption = Some(i);
                let _ = a;
            }
            if resp.double_clicked() {
                let t = ed.captions[i].text();
                ed.focus_caption = None;
                ed.editing = None;
                self.cap_edit = Some((i, t.clone(), t, false));
            }
            if resp.drag_started() && ed.tool == Tool::Select {
                if let Some(q) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
                    ed.push_undo();
                    // a caption touched by hand becomes a fixed object: its words stay together and never merge
                    // with the neighbours while it moves
                    ed.pin_caption(i);
                    if let (Some(room), Some(c)) = (ed.caption_room(i), ed.captions.get(i).cloned()) {
                        let orig: Vec<_> = c.word_idx.iter().filter_map(|&k| ed.p.words.get(k).cloned()).collect();
                        let span = (c.words[0].start, c.words.last().map(|w| w.end).unwrap_or(c.end));
                        self.drag = Some(Drag::Cap(CapDrag { idx: c.word_idx.clone(), orig, span, room, edge: edge(q), x0: q.x }));
                    }
                }
            }
            resp.context_menu(|ui| {
                if !ed.captions.get(i).is_some_and(|c| ed.is_selected(c)) {
                    ed.select_caption(i, false, false);
                }
                if ui.button(t!("Edytuj tekst", "Edit text")).clicked() {
                    let t = ed.captions[i].text();
                    ed.focus_caption = None;
                    ed.editing = None;
                    self.cap_edit = Some((i, t.clone(), t, false));
                    ui.close();
                }
                if ui.button(t!("Nowy napis po tym", "New caption after this one")).clicked() {
                    if let Some(at) = ed.captions.get(i).and_then(|c| c.words.last()).map(|w| w.end) {
                        if let Some(n) = ed.add_text_caption(at) {
                            let t = ed.captions[n].text();
                            ed.focus_caption = None;
                            ed.editing = None;
                            self.cap_edit = Some((n, t.clone(), t, false));
                        }
                    }
                    ui.close();
                }
                if ui.button(t!("Usuń napis (obraz zostaje)", "Delete caption (keep the video)")).clicked() {
                    ed.delete_selected_captions();
                    ui.close();
                }
            });
        }
        // typing in place: a field over the block, at least wide enough for a few words
        if let Some((i, mut buf, orig, focused)) = self.cap_edit.take() {
            if let Some(r) = edit_rect {
                let fr = Rect::from_min_size(r.min, Vec2::new(r.width().max(200.0), r.height()));
                let mut done = false;
                let mut cancel = false;
                egui::Area::new(ui.id().with("cap-edit")).order(egui::Order::Foreground).fixed_pos(fr.min).show(&ctx, |ui| {
                    egui::Frame::NONE
                        .fill(RAISED2)
                        .stroke(Stroke::new(1.5, ACCENT_HI))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(egui::Margin::symmetric(6, 0))
                        .show(ui, |ui| {
                            let te = egui::TextEdit::singleline(&mut buf)
                                .font(FontId::new(12.5, medium()))
                                .frame(egui::Frame::NONE)
                                .desired_width(fr.width() - 12.0)
                                .min_size(Vec2::new(0.0, fr.height() - 2.0))
                                .vertical_align(egui::Align::Center);
                            let te = ui.add(te);
                            if !focused {
                                te.request_focus();
                            }
                            cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
                            done = te.lost_focus() || (focused && !te.has_focus());
                        });
                });
                if cancel {
                    // nothing to keep
                } else if done {
                    ed.commit_caption(i, &buf, &orig);
                } else {
                    self.cap_edit = Some((i, buf, orig, true));
                }
            }
        }

        // —— V2: overlays
        let snap_pts_seq = self.snap_points_seq(ed);
        let ovls = ed.p.overlays.clone();
        for o in &ovls {
            let (xa, xb) = (x_of(o.start), x_of(o.end()));
            if !visible(xa, xb) {
                continue;
            }
            let (y_ovl, _) = lane_y(Lane::Ovl(o.track.min(ed.p.video_tracks.max(1) - 1)));
            let r = Rect::from_min_max(egui::pos2(xa + 0.5, y_ovl + 2.0), egui::pos2(xb - 0.5, y_ovl + OVL_H - 2.0));
            let sel = ed.ovl_sel.contains(&o.id);
            let h = ed.handle(&o.m);
            bp.rect(
                r,
                CornerRadius::same(6),
                OVL_LANE,
                Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { Color32::WHITE } else { OVL_LANE.gamma_multiply(1.6) }),
                StrokeKind::Inside,
            );
            if let Some(h) = &h {
                let tid = if h.meta.image { None } else { self.thumb(&ctx, h, o.in_) };
                if let Some(t) = tid {
                    let tw = (OVL_H - 8.0) * h.meta.width as f32 / h.meta.height.max(1) as f32;
                    let tr = Rect::from_min_size(r.min + Vec2::new(3.0, 3.0), Vec2::new(tw.min(r.width() - 6.0).max(0.0), OVL_H - 10.0));
                    bp.with_clip_rect(r.intersect(body_l)).image(t, tr, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                }
                let name = ed.p.media.get(&o.m).map(|m| m.name.clone()).unwrap_or_default();
                let icon = if h.meta.image { ic::IMAGE } else { ic::VIDEO };
                let lx = r.left() + 8.0 + if tid.is_some() { 40.0 } else { 0.0 };
                super::widgets::text_fit(
                    &bp.with_clip_rect(r.shrink(2.0).intersect(body_l)),
                    egui::pos2(lx, r.center().y),
                    Align2::LEFT_CENTER,
                    format!("{icon} {name}"),
                    FontId::new(11.0, medium()),
                    Color32::WHITE,
                    r.right() - lx - 6.0,
                );
            }
            let id = ui.id().with(("ovl", &o.id));
            let resp = ui.interact(r.intersect(body_l), id, Sense::click_and_drag());
            let edge = |q: Pos2| -> Option<bool> {
                if (q.x - r.left()).abs() < 7.0 {
                    Some(true)
                } else if (q.x - r.right()).abs() < 7.0 {
                    Some(false)
                } else {
                    None
                }
            };
            if let Some(q) = resp.hover_pos() {
                if ed.tool == Tool::Select && edge(q).is_some() {
                    hover_cursor = Some(egui::CursorIcon::ResizeHorizontal);
                }
            }
            let pressed = resp.contains_pointer() && ui.input(|i| i.pointer.primary_pressed());
            if resp.clicked() && ed.tool == Tool::Blade {
                if let Some(q) = resp.interact_pointer_pos() {
                    ed.split_overlay_at(&o.id, s_of(q.x));
                }
            }
            // select on press (as in DaVinci); the playhead does not move
            if pressed && ed.tool == Tool::Select {
                let multi_key = mods.ctrl || mods.command || mods.shift;
                if multi_key && ed.ovl_sel.contains(&o.id) {
                    ed.ovl_sel.remove(&o.id);
                } else {
                    if !multi_key && !ed.ovl_sel.contains(&o.id) {
                        ed.clear_selection();
                    }
                    ed.ovl_sel.insert(o.id.clone());
                    ed.active_vtrack = o.track;
                }
            }
            if resp.drag_started() && ed.tool == Tool::Select {
                if let Some(q) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
                    ed.push_undo();
                    self.drag = Some(match edge(q) {
                        Some(left) => Drag::OvlEdge { id: o.id.clone(), left, start: o.start, in_: o.in_, out: o.out, x0: q.x },
                        None => Drag::OvlMove { id: o.id.clone(), orig: o.start, x0: q.x },
                    });
                }
            }
        }

        // —— V1: clips
        let fps = ed.fps();
        let clips = ed.p.clips.clone();
        let seqs = ed.map.seq.clone();
        let multi = ed.segs.len() > 1;
        for (k, c) in clips.iter().enumerate() {
            let a = seqs[k];
            let b = a + c.len();
            let (xa, xb) = (x_of(a), x_of(b));
            if !visible(xa, xb) {
                continue;
            }
            let r = Rect::from_min_max(egui::pos2(xa + 0.5, y_vid + 2.0), egui::pos2(xb - 0.5, y_vid + VID_H - 2.0));
            let sel = ed.clip_sel.contains(&k);
            let rc = r.intersect(body_l);
            bp.rect_filled(r, CornerRadius::same(6), VID_LANE);
            // thumbnails
            if let Some(seg) = seg_at(&ed.segs, (c.start + c.end) / 2.0).cloned() {
                if let Some(h) = ed.handle(&seg.m) {
                    let tw = (VID_H - 4.0) * h.meta.width as f32 / h.meta.height.max(1) as f32;
                    let tw = tw.max(16.0);
                    let mut x = r.left();
                    let pc = bp.with_clip_rect(r.shrink(1.0).intersect(body_l));
                    while x < r.right() {
                        if x + tw >= body.left() && x <= body.right() {
                            let sx = a + ((x - r.left()) / self.pps) as f64;
                            let t = c.start + (sx - a);
                            // thumbnails every half second (memory and decoding)
                            let local = ((t - seg.off) * 2.0).floor() / 2.0;
                            if let Some(tid) = self.thumb(&ctx, &h, local) {
                                pc.image(
                                    tid,
                                    Rect::from_min_size(egui::pos2(x, r.top() + 1.0), Vec2::new(tw, VID_H - 6.0)),
                                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                    Color32::from_white_alpha(225),
                                );
                            }
                        }
                        x += tw;
                    }
                    if r.width() > 60.0 && multi {
                        let name = ed.p.media.get(&seg.m).map(|m| m.name.clone()).unwrap_or_default();
                        let g = super::widgets::fit_galley(&bp, name, FontId::new(10.5, medium()), Color32::WHITE, r.width() - 20.0);
                        let lr = Rect::from_min_size(r.min + Vec2::new(4.0, 4.0), g.size() + Vec2::new(8.0, 4.0));
                        pc.rect_filled(lr, CornerRadius::same(4), Color32::from_black_alpha(160));
                        pc.galley(lr.min + Vec2::new(4.0, 2.0), g, Color32::WHITE);
                    }
                }
            }
            if c.tf.is_some() {
                bp.with_clip_rect(rc).text(
                    egui::pos2(r.right() - 6.0, r.top() + 6.0),
                    Align2::RIGHT_TOP,
                    ic::MAGNIFYING_GLASS_PLUS,
                    FontId::proportional(13.0),
                    Color32::WHITE,
                );
            }
            bp.rect_stroke(r, CornerRadius::same(6), Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { Color32::WHITE } else { LINE2 }), StrokeKind::Inside);
            let resp = ui.interact(rc, ui.id().with(("clip", k)), Sense::click_and_drag());
            let edge = |q: Pos2| -> Option<bool> {
                if (q.x - r.left()).abs() < 7.0 {
                    Some(true)
                } else if (q.x - r.right()).abs() < 7.0 {
                    Some(false)
                } else {
                    None
                }
            };
            if let Some(q) = resp.hover_pos() {
                if ed.tool == Tool::Select && edge(q).is_some() {
                    hover_cursor = Some(egui::CursorIcon::ResizeHorizontal);
                }
                if ed.tool == Tool::Blade {
                    self.blade_x = Some(q.x);
                }
            }
            let pressed = resp.contains_pointer() && ui.input(|i| i.pointer.primary_pressed());
            if resp.clicked() && ed.tool == Tool::Blade {
                if let Some(q) = resp.interact_pointer_pos() {
                    let s = s_of(q.x);
                    let s = (s * fps).round() / fps;
                    if !ed.split_clip_at_seq(s) {
                        ed.error(t!("Za blisko krawędzi klipu.", "Too close to the clip edge."));
                    }
                }
            }
            if pressed && ed.tool == Tool::Select {
                let now = ui.input(|i| i.time);
                self.slip_armed = self.last_press.is_some_and(|(t0, kk)| kk == k && now - t0 < 0.45);
                self.last_press = Some((now, k));
                {
                    ed.sel_words.clear();
                    if !(mods.ctrl || mods.shift || mods.command) && !ed.clip_sel.contains(&k) {
                        ed.clear_selection();
                    }
                    if mods.shift {
                        if let Some(anchor) = ed.clip_anchor {
                            let (lo, hi) = if anchor < k { (anchor, k) } else { (k, anchor) };
                            ed.clip_sel.extend(lo..=hi);
                        } else {
                            ed.clip_sel.insert(k);
                        }
                    } else if ed.clip_sel.contains(&k) && mods.ctrl {
                        ed.clip_sel.remove(&k);
                    } else {
                        ed.clip_sel.insert(k);
                    }
                    ed.clip_anchor = Some(k);
                    let _ = (a, b);
                }
            }
            if resp.drag_started() && ed.tool == Tool::Select {
                if let Some(q) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
                    match edge(q) {
                        Some(left) => {
                            ed.push_undo();
                            self.drag = Some(Drag::ClipEdge { k, left, orig: if left { c.start } else { c.end }, x0: q.x });
                        }
                        None if self.slip_armed => {
                            ed.push_undo();
                            self.drag = Some(Drag::Slip { k, orig: c.start, x0: q.x });
                        }
                        None => {
                            self.drag = Some(Drag::MoveClip { k, x0: q.x, cur: q.x, cy: q.y });
                        }
                    }
                }
            }
        }

        // —— A1: waveform
        let aud = lane(y_aud, AUD_H);
        let mid = aud.center().y;
        let half = AUD_H / 2.0 - 4.0;
        let mut mesh = egui::Mesh::default();
        let x_start = body.left().max(x_of(0.0));
        let x_end = body.right().min(x_of(dur));
        let mut x = x_start;
        let mut seg_hint: Option<(f64, f64, Option<Arc<Vec<u8>>>)> = None;
        while x < x_end {
            let s = s_of(x);
            if let Some(ci) = ed.map.clip_at_seq(s) {
                let t = clips[ci].start + (s - seqs[ci]);
                let need = seg_hint.as_ref().is_none_or(|(o, d, _)| t < *o || t >= o + d);
                if need {
                    seg_hint = seg_at(&ed.segs, t).map(|sg| (sg.off, sg.dur, ed.handle(&sg.m).and_then(|h| h.peaks.read().clone())));
                }
                if let Some((off, _, Some(pk))) = &seg_hint {
                    let i0 = ((t - off) * PEAKS_PER_SEC as f64) as usize;
                    let i1 = (((t - off) + 1.0 / self.pps as f64) * PEAKS_PER_SEC as f64).ceil() as usize;
                    let v = pk.get(i0..i1.max(i0 + 1).min(pk.len())).and_then(|s| s.iter().max().copied()).unwrap_or(0) as f32 / 255.0;
                    let hh = (v * half).max(0.5);
                    mesh.add_colored_rect(
                        Rect::from_min_max(egui::pos2(x, mid - hh), egui::pos2(x + 1.0, mid + hh)),
                        Color32::from_rgb(0x46, 0xE0, 0xB0).gamma_multiply(0.85),
                    );
                }
            }
            x += 1.0;
        }
        bp.rect_filled(
            Rect::from_min_max(egui::pos2(x_of(0.0), aud.top() + 2.0), egui::pos2(x_of(dur), aud.bottom() - 2.0)),
            CornerRadius::same(6),
            AUD_LANE.gamma_multiply(0.45),
        );
        bp.add(egui::Shape::mesh(mesh));
        // clip boundaries on the waveform
        for k in 1..seqs.len() {
            let xx = x_of(seqs[k]);
            bp.vline(xx, aud.top() + 2.0..=aud.bottom() - 2.0, Stroke::new(1.0, Color32::from_black_alpha(160)));
        }

        // —— A2+: music and voice-over
        let aclips = ed.p.audio_clips.clone();
        for c in &aclips {
            let (xa, xb) = (x_of(c.start), x_of(c.end()));
            if !visible(xa, xb) {
                continue;
            }
            let (ya, _) = lane_y(Lane::Aud(c.track));
            let r = Rect::from_min_max(egui::pos2(xa + 0.5, ya + 2.0), egui::pos2(xb - 0.5, ya + EXTRA_AUD_H - 2.0));
            let sel = ed.aud_sel.contains(&c.id);
            let muted = ed.p.audio_tracks.get(c.track as usize).is_some_and(|t| t.muted);
            let base = Color32::from_rgb(0x1E, 0x5C, 0x4A);
            bp.rect(
                r,
                CornerRadius::same(6),
                base.gamma_multiply(if muted { 0.4 } else { 0.8 }),
                Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { Color32::WHITE } else { base.gamma_multiply(1.6) }),
                StrokeKind::Inside,
            );
            if let Some(h) = ed.handle(&c.m) {
                if let Some(pk) = h.peaks.read().clone() {
                    let mut mesh = egui::Mesh::default();
                    let mid = r.center().y + 4.0;
                    let half = (EXTRA_AUD_H / 2.0 - 8.0) * c.volume.min(2.0) as f32 * 0.8;
                    let mut x = r.left().max(body.left());
                    while x < r.right().min(body.right()) {
                        let t = c.in_ + ((x - r.left()) / self.pps) as f64;
                        let i0 = (t * PEAKS_PER_SEC as f64) as usize;
                        let i1 = ((t + 1.0 / self.pps as f64) * PEAKS_PER_SEC as f64).ceil() as usize;
                        let v = pk.get(i0..i1.max(i0 + 1).min(pk.len())).and_then(|s| s.iter().max().copied()).unwrap_or(0) as f32 / 255.0;
                        let hh = (v * half).max(0.5);
                        mesh.add_colored_rect(
                            Rect::from_min_max(egui::pos2(x, mid - hh), egui::pos2(x + 1.0, mid + hh)),
                            Color32::from_rgb(0x46, 0xE0, 0xB0).gamma_multiply(if muted { 0.3 } else { 0.7 }),
                        );
                        x += 1.0;
                    }
                    bp.with_clip_rect(r.intersect(body_l)).add(egui::Shape::mesh(mesh));
                }
            }
            let name = ed.p.media.get(&c.m).map(|m| m.name.clone()).unwrap_or_default();
            super::widgets::text_fit(
                &bp.with_clip_rect(r.shrink(2.0).intersect(body_l)),
                egui::pos2(r.left() + 8.0, r.top() + 9.0),
                Align2::LEFT_CENTER,
                format!("{} {name}", ic::MUSIC_NOTE),
                FontId::new(10.5, medium()),
                Color32::WHITE,
                r.width() - 16.0,
            );
            let resp = ui.interact(r.intersect(body_l), ui.id().with(("aud", &c.id)), Sense::click_and_drag());
            let edge = |q: Pos2| -> Option<bool> {
                if (q.x - r.left()).abs() < 7.0 {
                    Some(true)
                } else if (q.x - r.right()).abs() < 7.0 {
                    Some(false)
                } else {
                    None
                }
            };
            if let Some(q) = resp.hover_pos() {
                if ed.tool == Tool::Select && edge(q).is_some() {
                    hover_cursor = Some(egui::CursorIcon::ResizeHorizontal);
                }
            }
            let pressed = resp.contains_pointer() && ui.input(|i| i.pointer.primary_pressed());
            if resp.clicked() && ed.tool == Tool::Blade {
                if let Some(q) = resp.interact_pointer_pos() {
                    ed.split_audio_at(&c.id, s_of(q.x));
                }
            }
            if pressed && ed.tool == Tool::Select {
                let multi_key = mods.ctrl || mods.command || mods.shift;
                if multi_key && ed.aud_sel.contains(&c.id) {
                    ed.aud_sel.remove(&c.id);
                } else {
                    if !multi_key && !ed.aud_sel.contains(&c.id) {
                        ed.clear_selection();
                    }
                    ed.aud_sel.insert(c.id.clone());
                    ed.active_atrack = c.track;
                }
            }
            if resp.drag_started() && ed.tool == Tool::Select {
                if let Some(q) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
                    ed.push_undo();
                    self.drag = Some(match edge(q) {
                        Some(left) => Drag::AudEdge { id: c.id.clone(), left, start: c.start, in_: c.in_, out: c.out, x0: q.x },
                        None => Drag::AudMove { id: c.id.clone(), orig: c.start, x0: q.x },
                    });
                }
            }
        }

        // —— dragging
        let alt = mods.alt;
        if let Some(d) = self.drag.clone() {
            let q = ui.input(|i| i.pointer.interact_pos()).or(pointer);
            let down = ui.input(|i| i.pointer.primary_down());
            if let Some(q) = q {
                match d {
                    Drag::Scrub => {
                        let s = self.snap_head(ed, s_of(q.x).clamp(0.0, dur), alt);
                        ed.seek_seq(s);
                    }
                    Drag::Cap(cd) => {
                        let d = ((q.x - cd.x0) / self.pps) as f64;
                        let (a, b) = cd.span;
                        let snap = |t: f64, this: &mut Self| -> f64 {
                            let t = (t * fps).round() / fps;
                            if !ed.snap || alt {
                                return t;
                            }
                            let tol = 8.0 / this.pps as f64;
                            let best = snap_pts_seq
                                .iter()
                                .copied()
                                .chain([ed.head])
                                .filter(|p| (p - t).abs() < tol)
                                .min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs()));
                            this.snap_mark = best.map(|p| x_of(p));
                            best.unwrap_or(t)
                        };
                        let min = 0.2;
                        let (na, nb) = match cd.edge {
                            None => {
                                let na = snap(a + d, self);
                                let na = na.clamp(cd.room.0, (cd.room.1 - (b - a)).max(cd.room.0));
                                (na, na + (b - a))
                            }
                            Some(true) => (snap(a + d, self).clamp(cd.room.0, b - min), b),
                            Some(false) => (a, snap(b + d, self).clamp(a + min, cd.room.1.max(a + min))),
                        };
                        ed.retime_words(&cd.idx, &cd.orig, cd.span, (na, nb));
                        ed.preview_at = Some(if cd.edge == Some(false) { nb - 0.5 / fps } else { na });
                        ed.preview_label = t!("Napis", "Caption");
                    }
                    Drag::ClipEdge { k, left, orig, x0 } => {
                        let mut t = orig + ((q.x - x0) / self.pps) as f64;
                        // snap to words and the playhead (source time); Alt disables
                        if ed.snap && !alt {
                            let tol = 8.0 / self.pps as f64;
                            let mut best: Option<f64> = None;
                            for w in &ed.p.words {
                                for cand in [w.start, w.end] {
                                    if (cand - t).abs() < tol && best.is_none_or(|b| (cand - t).abs() < (b - t).abs()) {
                                        best = Some(cand);
                                    }
                                }
                            }
                            if let Some(b) = best {
                                t = b;
                                self.snap_mark = Some(q.x);
                            } else {
                                self.snap_mark = None;
                            }
                        }
                        t = (t * fps).round() / fps;
                        let c = ed.p.clips[k].clone();
                        let seg = seg_at(&ed.segs, (c.start + c.end) / 2.0).cloned();
                        let (lo_b, hi_b) = seg.map(|s| (s.off, s.off + s.dur)).unwrap_or((0.0, f64::MAX));

                        let min = ed.min_clip();
                        if left {
                            ed.p.clips[k].start = t.clamp(lo_b, c.end - min);
                            let src = ed.p.clips[k].start;
                            ed.rebuild();
                            ed.preview_at = Some(ed.map.to_seq(src));
                            ed.preview_label = t!("Krawędź klipu", "Clip edge");
                        } else {
                            ed.p.clips[k].end = t.clamp(c.start + min, hi_b);
                            let src = ed.p.clips[k].end - 0.5 / fps;
                            ed.rebuild();
                            ed.preview_at = Some(ed.map.to_seq(src));
                            ed.preview_label = t!("Krawędź klipu", "Clip edge");
                        }
                        ed.touch();
                    }
                    Drag::OvlMove { id, orig, x0 } => {
                        let mut s = (orig + ((q.x - x0) / self.pps) as f64).max(0.0);
                        if let Some(o) = ed.p.overlays.iter().find(|o| o.id == id).cloned() {
                            if ed.snap && !alt {
                                let tol = 8.0 / self.pps as f64;
                                for p in snap_pts_seq.iter() {
                                    if (p - s).abs() < tol {
                                        s = *p;
                                    } else if (p - (s + o.len())).abs() < tol {
                                        s = p - o.len();
                                    }
                                }
                            }
                            s = (s * fps).round() / fps;
                            let track = match lane_at(q.y) {
                                Some(Lane::Ovl(t)) => Some(t),
                                _ => None,
                            };
                            if let Some(oo) = ed.p.overlays.iter_mut().find(|o| o.id == id) {
                                oo.start = s.max(0.0);
                                if let Some(t) = track {
                                    oo.track = t;
                                }
                            }
                            ed.sync_links();
                            ed.touch();
                        }
                    }
                    Drag::OvlEdge { id, left, start, in_, out, x0 } => {
                        let d = ((q.x - x0) / self.pps) as f64;
                        let maxlen =
                            ed.p.overlays
                                .iter()
                                .find(|o| o.id == id)
                                .and_then(|o| ed.p.media.get(&o.m))
                                .map(|m| if m.meta.image { 1e9 } else { m.meta.duration })
                                .unwrap_or(1e9);
                        let min = ed.min_clip();
                        if let Some(o) = ed.p.overlays.iter_mut().find(|o| o.id == id) {
                            if left {
                                let d = d.clamp(-in_.min(start), out - in_ - min);
                                o.start = ((start + d) * fps).round() / fps;
                                o.in_ = in_ + (o.start - start);
                            } else {
                                let mut e = start + (out - in_) + d;
                                e = (e * fps).round() / fps;
                                o.out = (in_ + (e - start)).clamp(in_ + min, maxlen);
                            }
                        }
                        ed.sync_links();
                        ed.touch();
                    }
                    Drag::MoveClip { k, x0, .. } => {
                        self.drag = Some(Drag::MoveClip { k, x0, cur: q.x, cy: q.y });
                    }
                    Drag::Slip { k, orig, x0 } => {
                        // to the right: the content moves right (an earlier part of the source)
                        let mut st = orig - ((q.x - x0) / self.pps) as f64;
                        st = (st * fps).round() / fps;
                        ed.slip_clip(k, st);
                        if let Some(sq) = ed.map.seq.get(k) {
                            ed.preview_at = Some(*sq + 0.5 / fps);
                            ed.preview_label = t!("Przesuwanie zawartości · początek klipu", "Slip · clip start");
                        }
                    }
                    Drag::AudMove { id, orig, x0 } => {
                        let mut s = (orig + ((q.x - x0) / self.pps) as f64).max(0.0);
                        if let Some(c) = ed.p.audio_clips.iter().find(|o| o.id == id).cloned() {
                            if ed.snap && !alt {
                                let tol = 8.0 / self.pps as f64;
                                for p in snap_pts_seq.iter() {
                                    if (p - s).abs() < tol {
                                        s = *p;
                                    } else if (p - (s + c.len())).abs() < tol {
                                        s = p - c.len();
                                    }
                                }
                            }
                            let track = match lane_at(q.y) {
                                Some(Lane::Aud(k)) => Some(k),
                                _ => None,
                            };
                            let ns = ((s * fps).round() / fps).max(0.0);
                            if let Some(cc) = ed.p.audio_clips.iter_mut().find(|o| o.id == id) {
                                cc.start = ns;
                                if let Some(k) = track {
                                    cc.track = k;
                                }
                            }
                            // the linked video moves together with the audio
                            if let Some(o) = ed.p.overlays.iter_mut().find(|o| o.audio_link.as_deref() == Some(id.as_str())) {
                                o.start = ns;
                            }
                            ed.sync_links();
                            ed.touch();
                        }
                    }
                    Drag::AudEdge { id, left, start, in_, out, x0 } => {
                        let d = ((q.x - x0) / self.pps) as f64;
                        let maxlen = ed.p.audio_clips.iter().find(|o| o.id == id).and_then(|o| ed.p.media.get(&o.m)).map(|m| m.meta.duration).unwrap_or(1e9);
                        if let Some(o) = ed.p.audio_clips.iter_mut().find(|o| o.id == id) {
                            if left {
                                let d = d.clamp(-in_.min(start), out - in_ - 0.05);
                                o.start = ((start + d) * fps).round() / fps;
                                o.in_ = in_ + (o.start - start);
                            } else {
                                let e = ((start + (out - in_) + d) * fps).round() / fps;
                                o.out = (in_ + (e - start)).clamp(in_ + 0.05, maxlen);
                            }
                        }
                        if let Some(c) = ed.p.audio_clips.iter().find(|o| o.id == id).cloned() {
                            if let Some(o) = ed.p.overlays.iter_mut().find(|o| o.audio_link.as_deref() == Some(id.as_str())) {
                                o.start = c.start;
                                o.in_ = c.in_;
                                o.out = c.out;
                            }
                        }
                        ed.sync_links();
                        ed.touch();
                    }
                }
            }
            if !down {
                if let Some(Drag::MoveClip { k, x0, cur, cy }) = self.drag.clone() {
                    match lane_at(cy) {
                        // dropped on a V2+ track: becomes an overlay where the clip's ghost was
                        Some(Lane::Ovl(t)) => {
                            let a = ed.map.seq.get(k).copied().unwrap_or(0.0);
                            let at = ((a + ((cur - x0) / self.pps) as f64) * fps).round() / fps;
                            ed.clip_to_overlay(k, t, at);
                        }
                        _ if (cur - x0).abs() > 4.0 => {
                            let to = self.drop_index(ed, s_of(cur));
                            let from: Vec<usize> = if ed.clip_sel.contains(&k) { ed.clip_sel.iter().copied().collect() } else { vec![k] };
                            ed.move_clips(&from, to);
                        }
                        _ => {}
                    }
                }
                // overlay dropped on V1: becomes a clip at the drop point
                if let Some(Drag::OvlMove { id, .. }) = self.drag.clone() {
                    if let Some(q) = ui.input(|i| i.pointer.latest_pos()) {
                        if lane_at(q.y) == Some(Lane::Vid) {
                            let to = self.drop_index(ed, s_of(q.x));
                            ed.overlay_to_clip(&id, to);
                        }
                    }
                }
                if matches!(self.drag, Some(Drag::OvlMove { .. }) | Some(Drag::OvlEdge { .. })) {
                    ed.sort_overlays();
                }
                self.drag = None;
                self.snap_mark = None;
                ed.preview_at = None;
            }
        }
        if let Some(Drag::MoveClip { k, x0, cur, cy }) = self.drag.clone() {
            if let Some(Lane::Ovl(t)) = lane_at(cy) {
                // ghost on a video track above V1 (the clip will become an overlay)
                let len = ed.p.clips.get(k).map(|c| c.len()).unwrap_or(0.0) as f32 * self.pps;
                let a = ed.map.seq.get(k).copied().unwrap_or(0.0);
                let (yo, _) = lane_y(Lane::Ovl(t));
                bp.rect(
                    Rect::from_min_size(egui::pos2(x_of(a) + (cur - x0), yo + 2.0), Vec2::new(len, OVL_H - 4.0)),
                    CornerRadius::same(6),
                    ACCENT.gamma_multiply(0.25),
                    Stroke::new(1.5, ACCENT_HI),
                    StrokeKind::Inside,
                );
                hover_cursor = Some(egui::CursorIcon::Grabbing);
            } else if (cur - x0).abs() > 4.0 {
                // ghost of the dragged clip and the drop point
                let len = ed.p.clips.get(k).map(|c| c.len()).unwrap_or(0.0) as f32 * self.pps;
                let a = ed.map.seq.get(k).copied().unwrap_or(0.0);
                let gx = x_of(a) + (cur - x0);
                bp.rect(
                    Rect::from_min_size(egui::pos2(gx, y_vid + 2.0), Vec2::new(len, VID_H - 4.0)),
                    CornerRadius::same(6),
                    ACCENT.gamma_multiply(0.25),
                    Stroke::new(1.5, ACCENT_HI),
                    StrokeKind::Inside,
                );
                let to = self.drop_index(ed, s_of(cur));
                let bx = x_of(if to < ed.map.seq.len() { ed.map.seq[to] } else { ed.map.duration });
                bp.vline(bx, y_vid - 4.0..=y_vid + VID_H + 4.0, Stroke::new(3.0, Color32::WHITE));
                hover_cursor = Some(egui::CursorIcon::Grabbing);
            }
        }
        if let Some(Drag::Slip { .. }) = self.drag {
            hover_cursor = Some(egui::CursorIcon::ResizeHorizontal);
        }
        if let Some(x) = self.snap_mark {
            bp.vline(x, ruler.bottom()..=body.bottom(), Stroke::new(1.0, AMBER));
        }
        if ed.tool == Tool::Blade {
            if let Some(x) = self.blade_x.filter(|_| pointer.is_some_and(|q| body.contains(q))) {
                bp.vline(x, y_top_ovl..=y_vid + VID_H, Stroke::new(1.5, RED));
            }
            hover_cursor = hover_cursor.or(Some(egui::CursorIcon::Crosshair));
        }
        self.blade_x = None;

        // —— playhead
        let hs = ed.seq_time();
        let hx = x_of(hs);
        if hx >= body.left() - 1.0 && hx <= body.right() + 1.0 {
            rp.vline(hx, ruler.top()..=body.bottom(), Stroke::new(1.5, Color32::WHITE));
            let tri = vec![
                egui::pos2(hx - 6.0, ruler.top()),
                egui::pos2(hx + 6.0, ruler.top()),
                egui::pos2(hx + 6.0, ruler.top() + 8.0),
                egui::pos2(hx, ruler.top() + 14.0),
                egui::pos2(hx - 6.0, ruler.top() + 8.0),
            ];
            rp.add(egui::Shape::convex_polygon(tri, Color32::WHITE, Stroke::NONE));
        }
        // follow the playhead during playback
        if ed.player.is_playing() && self.drag.is_none() {
            if hx > body.right() - 40.0 || hx < body.left() {
                self.scroll = (hs as f32 * self.pps - 60.0).max(0.0);
            }
        }

        // —— wheel: scroll; with Ctrl, zoom around the cursor
        if pointer.is_some_and(|q| area.contains(q)) {
            let (scroll, zoom, ctrl) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.command || i.modifiers.ctrl));
            if zoom != 1.0 || (ctrl && scroll.y != 0.0) {
                let f = if zoom != 1.0 { zoom } else { (1.0 + scroll.y * 0.003).clamp(0.5, 2.0) };
                let q = pointer.unwrap();
                let at = s_of(q.x);
                self.pps = (self.pps * f).clamp(0.3, 800.0);
                self.scroll = (at as f32 * self.pps - (q.x - body.left() - 8.0)).max(0.0);
            } else if pointer.is_some_and(|q| q.x < body.left()) || ui.input(|i| i.modifiers.shift) {
                // over the headers (or with Shift): tracks vertically
                self.vscroll = (self.vscroll - scroll.y - scroll.x).clamp(0.0, max_v);
            } else if scroll.y != 0.0 || scroll.x != 0.0 {
                self.scroll = (self.scroll - scroll.x - scroll.y).max(0.0);
            }
        }
        // vertical scrollbar for the tracks (when they do not fit)
        if max_v > 0.5 {
            let track_r = Rect::from_min_max(egui::pos2(area.right() - 8.0, lanes_area.top() + 2.0), egui::pos2(area.right() - 3.0, area.bottom() - 2.0));
            let vis = lanes_area.height() / (lanes_area.height() + max_v);
            let th = (track_r.height() * vis).max(24.0);
            let ty = track_r.top() + (track_r.height() - th) * (self.vscroll / max_v);
            let thumb = Rect::from_min_size(egui::pos2(track_r.left(), ty), Vec2::new(track_r.width(), th));
            let sr = ui.interact(track_r.expand2(Vec2::new(4.0, 0.0)), ui.id().with("vscroll"), Sense::click_and_drag());
            if sr.dragged() {
                self.vscroll = (self.vscroll + sr.drag_delta().y / (track_r.height() - th).max(1.0) * max_v).clamp(0.0, max_v);
            }
            p.rect_filled(track_r, CornerRadius::same(3), Color32::from_white_alpha(8));
            p.rect_filled(thumb, CornerRadius::same(3), if sr.hovered() || sr.dragged() { ACCENT_HI } else { LINE2 });
        }
        if let Some(c) = hover_cursor {
            ctx.set_cursor_icon(c);
        }
        ui.allocate_rect(area, Sense::hover());
    }

    /// Files dropped from the file manager onto the timeline go to the track and time under the cursor.
    pub fn drop_files(&self, ed: &mut Editor, pos: Pos2, files: Vec<PathBuf>) -> bool {
        let (left, right, scroll, pps) = self.last_x;
        if pos.x < left - HEAD_W || pos.x > right {
            return false;
        }
        let Some(lane) = self.last_layout.iter().find(|x| pos.y >= x.1 - GAP && pos.y < x.1 + x.2 + GAP).map(|x| x.0) else { return false };
        let s = (((pos.x - left - 8.0 + scroll) / pps) as f64).max(0.0);
        let (aud, rest): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|p| crate::media::ffmpeg::is_audio_path(p));
        match lane {
            Lane::Ovl(t) => {
                if !aud.is_empty() {
                    ed.add_audio_files_at(aud, ed.active_atrack, s);
                }
                if !rest.is_empty() {
                    ed.add_overlay_files_at(rest, t, s);
                }
            }
            Lane::Aud(k) => {
                let all: Vec<PathBuf> = aud.into_iter().chain(rest).collect();
                ed.add_audio_files_at(all, k, s);
            }
            _ => {
                if !aud.is_empty() {
                    ed.add_audio_files_at(aud, ed.active_atrack, s);
                }
                let (img, vid): (Vec<PathBuf>, Vec<PathBuf>) = rest.into_iter().partition(|p| crate::media::ffmpeg::is_image_path(p));
                if !vid.is_empty() {
                    ed.drop_at = Some(s);
                    ed.add_clip_files(vid);
                }
                if !img.is_empty() {
                    ed.add_overlay_files_at(img, ed.active_vtrack, s);
                }
            }
        }
        true
    }

    /// Clip drop point: the nearest boundary between clips (0…n).
    fn drop_index(&self, ed: &Editor, s: f64) -> usize {
        let n = ed.map.seq.len();
        let mut best = n;
        let mut bd = f64::INFINITY;
        for i in 0..=n {
            let b = if i < n { ed.map.seq[i] } else { ed.map.duration };
            if (b - s).abs() < bd {
                bd = (b - s).abs();
                best = i;
            }
        }
        best
    }

    /// The playhead snaps to cuts, clip ends and overlay / audio edges (8 px; Alt disables).
    fn snap_head(&self, ed: &Editor, s: f64, alt: bool) -> f64 {
        if !ed.snap || alt {
            return s;
        }
        let tol = 8.0 / self.pps as f64;
        let mut pts: Vec<f64> = ed.map.seq.clone();
        pts.push(ed.map.duration);
        for o in &ed.p.overlays {
            pts.push(o.start);
            pts.push(o.end());
        }
        for o in &ed.p.audio_clips {
            pts.push(o.start);
            pts.push(o.end());
        }
        let best = pts.into_iter().filter(|p| (p - s).abs() < tol).min_by(|a, b| (a - s).abs().total_cmp(&(b - s).abs()));
        match best {
            // at a cut: the first frame of the next clip (not the last of the previous one)
            Some(p) => p + 0.5 / ed.fps(),
            None => s,
        }
    }

    fn snap_points_seq(&self, ed: &Editor) -> Vec<f64> {
        let mut v: Vec<f64> = ed.map.seq.clone();
        v.push(ed.map.duration);
        v.push(ed.head);
        for o in &ed.p.overlays {
            v.push(o.start);
            v.push(o.end());
        }
        for o in &ed.p.audio_clips {
            v.push(o.start);
            v.push(o.end());
        }
        for c in &ed.captions {
            v.push(c.start);
        }
        v
    }

    fn toolbar(&mut self, ui: &mut Ui, ed: &mut Editor) {
        ui.horizontal(|ui| {
            ui.set_min_height(40.0);
            ui.add_space(8.0);
            let narrow = ui.available_width() < 980.0;
            if !narrow {
                ui.label(egui::RichText::new(t!("Oś czasu", "Timeline")).font(FontId::new(15.0, bold())));
            }
            ui.add_space(10.0);
            if icon_btn(ui, ic::CURSOR, t!("Zaznaczanie i przycinanie (V)", "Select and trim (V)"), ed.tool == Tool::Select).clicked() {
                ed.tool = Tool::Select;
            }
            if icon_btn(ui, ic::KNIFE, t!("Żyletka: kliknij klip, żeby go przeciąć (B)", "Razor: click a clip to split it (B)"), ed.tool == Tool::Blade)
                .clicked()
            {
                ed.tool = Tool::Blade;
            }
            sep(ui);
            if icon_btn(ui, ic::SCISSORS, t!("Przetnij w miejscu głowicy (C)", "Split at playhead (C)"), false).clicked() {
                ed.split_at_playhead();
            }
            if icon_btn(ui, ic::ARROW_LINE_RIGHT, t!("Przytnij początek klipu do głowicy (Q)", "Trim clip start to playhead (Q)"), false).clicked() {
                ed.trim_to_playhead(true);
            }
            if icon_btn(ui, ic::ARROW_LINE_LEFT, t!("Przytnij koniec klipu do głowicy (W)", "Trim clip end to playhead (W)"), false).clicked() {
                ed.trim_to_playhead(false);
            }
            let can_del = !ed.clip_sel.is_empty() || !ed.ovl_sel.is_empty() || !ed.aud_sel.is_empty() || !ed.sel_words.is_empty();
            if icon_btn_sized(ui, ic::TRASH, t!("Usuń zaznaczone (Delete)", "Delete selection (Delete)"), false, can_del).clicked() {
                ed.delete_selected();
            }
            sep(ui);
            if icon_btn(ui, ic::MAGNET, t!("Przyciąganie do słów, głowicy i krawędzi (N)", "Snap to words, playhead and edges (N)"), ed.snap).clicked() {
                ed.snap = !ed.snap;
                let v = ed.snap;
                crate::settings::update(|s| s.snap = v);
            }
            if icon_btn_sized(ui, ic::ARROW_COUNTER_CLOCKWISE, t!("Cofnij (Ctrl+Z)", "Undo (Ctrl+Z)"), false, ed.can_undo()).clicked() {
                ed.undo(false);
            }
            if icon_btn_sized(ui, ic::ARROW_CLOCKWISE, t!("Ponów (Ctrl+Shift+Z)", "Redo (Ctrl+Shift+Z)"), false, ed.can_redo()).clicked() {
                ed.undo(true);
            }
            sep(ui);
            if button(ui, ic::PLUS, if narrow { "" } else { t!("Klip", "Clip") }, Kind::Normal)
                .on_hover_text(t!("Dołóż na V1 filmy za klipem pod głowicą", "Add videos to V1 after the clip under the playhead"))
                .clicked()
            {
                if let Some(files) = pick_files(true) {
                    ed.add_clip_files(files);
                }
            }
            if button(ui, ic::STACK_PLUS, if narrow { "" } else { t!("Wstawka", "Overlay") }, Kind::Normal)
                .on_hover_text(t!("Dodaj na V2 grafikę, screen albo film w miejscu głowicy", "Add an image, screenshot or video to V2 at the playhead"))
                .clicked()
            {
                if let Some(files) = pick_files(false) {
                    ed.add_overlay_files(files);
                }
            }
            if button(ui, ic::MUSIC_NOTES_PLUS, if narrow { "" } else { t!("Dźwięk", "Audio") }, Kind::Normal)
                .on_hover_text(t!(
                    "Dodaj muzykę albo lektora na aktywną ścieżkę A2+ od głowicy",
                    "Add music or voice-over to the active A2+ track at the playhead"
                ))
                .clicked()
            {
                if let Some(files) = pick_audio() {
                    ed.add_audio_files(files);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                let w = ui.available_width() + 200.0;
                if icon_btn(ui, ic::ARROWS_IN_LINE_HORIZONTAL, t!("Pokaż całą oś czasu (Shift+Z)", "Fit timeline to window (Shift+Z)"), false).clicked() {
                    self.fit(ui.max_rect().width().max(w - 200.0) + 120.0, ed.map.duration);
                }
                if icon_btn(ui, ic::MAGNIFYING_GLASS_PLUS, t!("Powiększ (Ctrl+kółko)", "Zoom in (Ctrl+wheel)"), false).clicked() {
                    self.zoom_around_head(ed, 1.5);
                }
                let mut z = (self.pps.ln() - 0.3f32.ln()) / (800f32.ln() - 0.3f32.ln());
                let sw = (ui.available_width() - 160.0).clamp(50.0, 200.0);
                ui.spacing_mut().slider_width = sw;
                let r = ui.add(egui::Slider::new(&mut z, 0.0..=1.0).show_value(false));
                if r.changed() {
                    let at = ed.head as f32;
                    let px = at * self.pps - self.scroll;
                    self.pps = (0.3f32.ln() + z * (800f32.ln() - 0.3f32.ln())).exp();
                    self.scroll = (at * self.pps - px).max(0.0);
                }
                if icon_btn(ui, ic::MAGNIFYING_GLASS_MINUS, t!("Pomniejsz (Ctrl+kółko)", "Zoom out (Ctrl+wheel)"), false).clicked() {
                    self.zoom_around_head(ed, 1.0 / 1.5);
                }
            });
        });
    }

    pub fn zoom_around_head(&mut self, ed: &Editor, f: f32) {
        let at = ed.head as f32;
        let px = at * self.pps - self.scroll;
        self.pps = (self.pps * f).clamp(0.3, 800.0);
        self.scroll = (at * self.pps - px).max(0.0);
    }
}

fn sep(ui: &mut Ui) {
    ui.add_space(2.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, 20.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::ZERO, LINE2);
    ui.add_space(2.0);
}

pub fn pick_audio() -> Option<Vec<PathBuf>> {
    let mut d = rfd::FileDialog::new().set_title(t!("Wybierz muzykę albo nagranie lektora", "Choose music or a voice-over recording"));
    if let Some(dd) = crate::settings::get().import_dir {
        d = d.set_directory(dd);
    }
    d.add_filter(t!("Dźwięk i filmy", "Audio and video"), &["mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "mp4", "mov", "mkv"])
        .add_filter(t!("Wszystkie pliki", "All files"), &["*"])
        .pick_files()
}

pub fn pick_files(video_only: bool) -> Option<Vec<PathBuf>> {
    let dir = crate::settings::get().import_dir;
    let mut d = rfd::FileDialog::new().set_title(if video_only {
        t!("Wybierz filmy", "Choose videos")
    } else {
        t!("Wybierz grafiki albo filmy", "Choose images or videos")
    });
    if let Some(dd) = dir {
        d = d.set_directory(dd);
    }
    d = d.add_filter(t!("Filmy", "Videos"), &["mp4", "mov", "mkv", "m4v", "webm", "avi", "mts", "m2ts", "3gp"]);
    if !video_only {
        d = d.add_filter(t!("Grafiki", "Images"), &["png", "jpg", "jpeg", "webp", "gif", "bmp", "heic", "heif", "avif", "tif", "tiff"]);
    }
    d = d.add_filter(t!("Wszystkie pliki", "All files"), &["*"]);
    let files = d.pick_files()?;
    if let Some(p) = files.first().and_then(|f| f.parent()) {
        let p = p.to_path_buf();
        crate::settings::update(|s| s.import_dir = Some(p));
    }
    Some(files)
}

use std::path::PathBuf;
