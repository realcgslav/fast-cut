//! Custom controls: icon buttons, switches, sliders with a value, colour picker, section headers.

use super::theme::*;
use egui::{Align2, Color32, CornerRadius, FontId, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, Widget};

pub use egui_phosphor::regular as ic;

/// Single-line text, truncated with an ellipsis to `max_w`.
pub fn fit_galley(p: &egui::Painter, text: impl Into<String>, font: FontId, color: Color32, max_w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(1.0));
    p.layout_job(job)
}

/// Draws text truncated with an ellipsis; `align` as in Painter::text. Returns the width.
pub fn text_fit(p: &egui::Painter, pos: egui::Pos2, align: Align2, text: impl Into<String>, font: FontId, color: Color32, max_w: f32) -> f32 {
    let g = fit_galley(p, text, font, color, max_w);
    let r = align.anchor_size(pos, g.size());
    let w = g.size().x;
    p.galley(r.min, g, color);
    w
}

/// Width of controls in property rows (depends on the panel width).
pub fn ctrl_w(ui: &Ui) -> f32 {
    ui.data(|d| d.get_temp::<f32>(egui::Id::new("ctrl_w"))).unwrap_or(CTRL_W)
}

pub fn icon_text(icon: &str, size: f32) -> RichText {
    RichText::new(icon).size(size)
}

/// Square icon button (optionally pressed).
pub fn icon_btn(ui: &mut Ui, icon: &str, tip: &str, active: bool) -> Response {
    icon_btn_sized(ui, icon, tip, active, true)
}

pub fn icon_btn_sized(ui: &mut Ui, icon: &str, tip: &str, active: bool, enabled: bool) -> Response {
    let size = Vec2::splat(CTRL_H);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered() && enabled;
        let bg = if active {
            ACCENT.gamma_multiply(0.28)
        } else if hovered {
            RAISED2
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(R_SM), bg);
        if active {
            ui.painter().rect_stroke(rect, CornerRadius::same(R_SM), Stroke::new(1.0, ACCENT.gamma_multiply(0.7)), StrokeKind::Inside);
        }
        let col = if !enabled {
            FAINT
        } else if active {
            ACCENT_HI
        } else if hovered {
            Color32::WHITE
        } else {
            DIM
        };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, FontId::proportional(17.0), col);
    }
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Normal,
    Ghost,
    Danger,
}

/// Button with an icon and text.
pub fn button(ui: &mut Ui, icon: &str, text: &str, kind: Kind) -> Response {
    button_ex(ui, icon, text, kind, true, false)
}

pub fn button_ex(ui: &mut Ui, icon: &str, text: &str, kind: Kind, enabled: bool, wide: bool) -> Response {
    let font = FontId::new(13.5, medium());
    let label = if icon.is_empty() {
        text.to_string()
    } else if text.is_empty() {
        icon.to_string()
    } else {
        format!("{icon}  {text}")
    };
    let galley = ui.painter().layout_no_wrap(label, font, Color32::WHITE);
    let pad = Vec2::new(12.0, 0.0);
    let mut size = Vec2::new(galley.size().x + pad.x * 2.0, CTRL_H);
    if wide {
        size.x = ui.available_width();
    }
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        let h = resp.hovered() && enabled;
        let pressed = resp.is_pointer_button_down_on() && enabled;
        let (bg, fg, stroke) = match kind {
            Kind::Primary => (
                if pressed {
                    BRAND
                } else if h {
                    ACCENT_HI
                } else {
                    ACCENT
                },
                Color32::WHITE,
                Color32::TRANSPARENT,
            ),
            Kind::Normal => (if h { Color32::from_rgb(0x2C, 0x2C, 0x44) } else { RAISED2 }, TEXT, LINE2),
            Kind::Ghost => (if h { RAISED2 } else { Color32::TRANSPARENT }, if h { TEXT } else { DIM }, Color32::TRANSPARENT),
            Kind::Danger => (if h { RED } else { RED.gamma_multiply(0.18) }, if h { Color32::WHITE } else { RED }, Color32::TRANSPARENT),
        };
        let (bg, fg) = if enabled { (bg, fg) } else { (RAISED, FAINT) };
        let r = CornerRadius::same(R_SM);
        ui.painter().rect(rect, r, bg, Stroke::new(1.0, stroke), StrokeKind::Inside);
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, fg);
    }
    resp
}

/// Toggle switch.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let size = Vec2::new(36.0, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let bg = lerp_color(RAISED2, ACCENT, t);
    ui.painter().rect(rect, CornerRadius::same(10), bg, Stroke::new(1.0, lerp_color(LINE2, ACCENT_HI, t)), StrokeKind::Inside);
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 7.0, Color32::WHITE);
    resp
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Property row: label on the left, control on the right.
pub fn prop_row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.set_min_height(CTRL_H + 2.0);
        let avail = ui.available_width();
        // the control gets up to 62% of the width, the label the rest (truncated with an ellipsis)
        let cw = CTRL_W.min((avail * 0.62).max(90.0));
        ui.data_mut(|d| d.insert_temp(egui::Id::new("ctrl_w"), cw));
        let w = (avail - cw - 8.0).max(30.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
        let lw = text_fit(ui.painter(), rect.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(12.5), DIM, w - 4.0);
        let full = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(12.5), DIM).size().x;
        if full > lw + 1.0 {
            resp.on_hover_text(label);
        }
        let r = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add).inner;
        ui.data_mut(|d| d.remove::<f32>(egui::Id::new("ctrl_w")));
        r
    })
    .inner
}

/// Slider with a value; returns (changed while dragging, released).
pub fn slider(ui: &mut Ui, v: &mut f64, range: std::ops::RangeInclusive<f64>, step: f64, fmt: impl Fn(f64) -> String) -> (bool, bool) {
    let (lo, hi) = (*range.start(), *range.end());
    let w = ctrl_w(ui).min(ui.available_width().max(60.0));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, CTRL_H), Sense::click_and_drag());
    let val_w = if w < 130.0 { 42.0 } else { 50.0 };
    let track = egui::Rect::from_min_max(egui::pos2(rect.left() + 4.0, rect.center().y - 2.0), egui::pos2(rect.right() - val_w - 8.0, rect.center().y + 2.0));
    let mut changed = false;
    if resp.dragged() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let k = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64;
            let mut nv = lo + (hi - lo) * k;
            if step > 0.0 {
                nv = (nv / step).round() * step;
            }
            nv = nv.clamp(lo, hi);
            if (nv - *v).abs() > 1e-9 {
                *v = nv;
                changed = true;
            }
        }
    }
    // no mouse-wheel handling: scrolling the panel must not change the value under the cursor
    let k = ((*v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(2), RAISED2);
    let fill = egui::Rect::from_min_max(track.min, egui::pos2(track.left() + track.width() * k, track.max.y));
    p.rect_filled(fill, CornerRadius::same(2), ACCENT);
    let knob = egui::pos2(track.left() + track.width() * k, track.center().y);
    let hot = resp.hovered() || resp.dragged();
    if hot {
        p.circle_filled(knob, 10.0, ACCENT.gamma_multiply(0.25));
    }
    p.circle_filled(knob, 6.5, Color32::WHITE);
    let vr = egui::Rect::from_min_max(egui::pos2(rect.right() - val_w, rect.top() + 3.0), egui::pos2(rect.right(), rect.bottom() - 3.0));
    p.rect(vr, CornerRadius::same(R_SM), FIELD, Stroke::new(1.0, LINE), StrokeKind::Inside);
    p.text(vr.center(), Align2::CENTER_CENTER, fmt(*v), FontId::new(12.0, medium()), if hot { TEXT } else { DIM });
    (changed, resp.drag_stopped() || resp.clicked() || (changed && !resp.dragged()))
}

/// Colour swatch that opens the picker (palette, HEX, full picker). Returns (changed, committed).
pub fn color_button(ui: &mut Ui, id: &str, color: &mut Option<Color32>, allow_none: bool) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ctrl_w(ui).min(ui.available_width().max(60.0)), CTRL_H), Sense::click());
    let p = ui.painter();
    let r = CornerRadius::same(R_SM);
    p.rect(rect, r, FIELD, Stroke::new(1.0, if resp.hovered() { ACCENT.gamma_multiply(0.8) } else { LINE }), StrokeKind::Inside);
    let sw = egui::Rect::from_min_size(rect.min + Vec2::new(5.0, 5.0), Vec2::new(rect.width() * 0.0 + 20.0, 20.0));
    let hex = match color {
        Some(c) => format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b()),
        None => t!("Domyślny", "Default").into(),
    };
    text_fit(p, egui::pos2(sw.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, hex, FontId::new(12.5, mono()), TEXT, rect.right() - sw.right() - 30.0);
    match color {
        Some(c) => {
            p.rect_filled(sw, CornerRadius::same(4), *c);
            p.rect_stroke(sw, CornerRadius::same(4), Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
        }
        None => {
            p.rect_stroke(sw, CornerRadius::same(4), Stroke::new(1.0, DIM), StrokeKind::Inside);
            p.line_segment([sw.left_bottom(), sw.right_top()], Stroke::new(1.0, RED));
        }
    }
    p.text(egui::pos2(rect.right() - 10.0, rect.center().y), Align2::CENTER_CENTER, ic::CARET_DOWN, FontId::proportional(12.0), DIM);
    let pid = egui::Id::new(("color", id));
    let mut changed = false;
    let mut commit = false;
    let popup = egui::Popup::from_toggle_button_response(&resp).id(pid).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    popup.show(|ui| {
        ui.set_width(236.0);
        ui.spacing_mut().item_spacing = Vec2::splat(6.0);
        egui::Grid::new(("sw", id)).spacing(Vec2::splat(6.0)).show(ui, |ui| {
            for (i, c) in SWATCHES.iter().enumerate() {
                let (r, s) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                ui.painter().rect_filled(r, CornerRadius::same(6), *c);
                let selected = color.is_some_and(|x| x == *c);
                ui.painter().rect_stroke(
                    r,
                    CornerRadius::same(6),
                    Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { Color32::WHITE } else { Color32::from_white_alpha(30) }),
                    StrokeKind::Outside,
                );
                if s.clicked() {
                    *color = Some(*c);
                    changed = true;
                    commit = true;
                }
                if i % 7 == 6 {
                    ui.end_row();
                }
            }
        });
        ui.horizontal(|ui| {
            let mut c = color.unwrap_or(Color32::WHITE);
            let r = egui::widgets::color_picker::color_edit_button_srgba(ui, &mut c, egui::widgets::color_picker::Alpha::Opaque);
            if r.changed() {
                *color = Some(c);
                changed = true;
                commit = true;
            }
            let mut hex = color.map(|c| format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())).unwrap_or_default();
            let te = egui::TextEdit::singleline(&mut hex).desired_width(84.0).font(FontId::monospace(13.0)).ui(ui);
            if te.changed() {
                if let Some(rgb) = crate::core::style::Rgb::parse(&hex) {
                    *color = Some(c32(rgb));
                    changed = true;
                    commit = true;
                }
            }
            if allow_none && button(ui, "", t!("Domyślny", "Default"), Kind::Ghost).clicked() {
                *color = None;
                changed = true;
                commit = true;
            }
        });
    });
    (changed, commit)
}

/// Header of a collapsible inspector section.
pub fn section<R>(ui: &mut Ui, id: &str, title: &str, badge: Option<String>, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    section_r(ui, id, title, badge, false, add).0
}

/// Section with a "restore defaults" icon in the header. Returns (content, reset clicked).
pub fn section_r<R>(ui: &mut Ui, id: &str, title: &str, badge: Option<String>, resettable: bool, add: impl FnOnce(&mut Ui) -> R) -> (Option<R>, bool) {
    let open_id = ui.make_persistent_id(("sect", id));
    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(open_id, true));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
    // reset is registered after the header, so it gets the click first
    let mut reset = false;
    let reset_rect = egui::Rect::from_center_size(egui::pos2(rect.right() - 14.0, rect.center().y), Vec2::splat(24.0));
    if resettable {
        let rr = ui.interact(reset_rect, ui.id().with(("reset", id)), Sense::click());
        if rr.hovered() {
            ui.painter().rect_filled(reset_rect, CornerRadius::same(R_SM), RAISED2);
        }
        ui.painter().text(
            reset_rect.center(),
            Align2::CENTER_CENTER,
            ic::ARROW_COUNTER_CLOCKWISE,
            FontId::proportional(13.0),
            if rr.hovered() { ACCENT_HI } else { FAINT },
        );
        reset = rr.on_hover_text(t!("Przywróć domyślne", "Reset to defaults")).clicked();
    }
    if resp.clicked() && !reset {
        open = !open;
        ui.data_mut(|d| d.insert_persisted(open_id, open));
    }
    let t = ui.ctx().animate_bool_responsive(open_id, open);
    let p = ui.painter();
    let chev = egui::pos2(rect.left() + 8.0, rect.center().y);
    p.text(chev, Align2::CENTER_CENTER, if t > 0.5 { ic::CARET_DOWN } else { ic::CARET_RIGHT }, FontId::proportional(12.0), DIM);
    let right_pad = if resettable { 34.0 } else { 0.0 };
    text_fit(
        p,
        egui::pos2(rect.left() + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        title.to_uppercase(),
        FontId::new(11.5, bold()),
        if resp.hovered() { TEXT } else { DIM },
        rect.width() - 70.0 - right_pad,
    );
    if let Some(b) = badge {
        let g = p.layout_no_wrap(b, FontId::new(11.0, medium()), ACCENT_HI);
        let r = egui::Rect::from_min_size(egui::pos2(rect.right() - g.size().x - 14.0 - right_pad, rect.center().y - 9.0), Vec2::new(g.size().x + 12.0, 18.0));
        p.rect_filled(r, CornerRadius::same(9), ACCENT.gamma_multiply(0.2));
        p.galley(r.center() - g.size() / 2.0, g, ACCENT_HI);
    }
    let out = if open {
        let r = egui::Frame::NONE.inner_margin(egui::Margin { left: 6, right: 4, top: 2, bottom: 10 }).show(ui, add).inner;
        Some(r)
    } else {
        None
    };
    ui.add_space(2.0);
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, LINE));
    ui.add_space(6.0);
    (out, reset)
}

/// Panel header (title + count + tools on the right).
pub fn panel_head(ui: &mut Ui, title: &str, badge: Option<String>, tools: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(36.0);
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(title).font(FontId::new(15.0, bold())).color(TEXT)).truncate());
        if let Some(b) = badge {
            ui.label(RichText::new(b).font(FontId::new(11.5, medium())).color(DIM));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), tools);
    });
}

/// Choice pills (segmented control). Returns the new index after a click.
pub fn segmented(ui: &mut Ui, items: &[&str], selected: usize) -> Option<usize> {
    let mut out = None;
    let font = FontId::new(12.5, medium());
    let gal: Vec<_> = items.iter().map(|s| ui.painter().layout_no_wrap(s.to_string(), font.clone(), TEXT)).collect();
    let full = ui.available_width().max(40.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(full, CTRL_H + 2.0), Sense::hover());
    ui.painter().rect(rect, CornerRadius::same(R_SM + 1), FIELD, Stroke::new(1.0, LINE), StrokeKind::Inside);
    let mut x = rect.left() + 2.0;
    // equal widths, but when the text does not fit — proportional to the text lengths
    let inner = full - 4.0;
    let n = gal.len() as f32;
    let need: Vec<f32> = gal.iter().map(|g| g.size().x + 16.0).collect();
    let equal_ok = need.iter().all(|w| *w <= inner / n);
    let total_need: f32 = need.iter().sum();
    let widths: Vec<f32> = if equal_ok { vec![inner / n; gal.len()] } else { need.iter().map(|w| w / total_need * inner).collect() };
    for (i, _g) in gal.into_iter().enumerate() {
        let w = widths[i];
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.top() + 2.0), Vec2::new(w, CTRL_H - 2.0));
        let resp = ui.interact(r, ui.id().with(("seg", i, items[0])), Sense::click());
        if i == selected {
            ui.painter().rect_filled(r, CornerRadius::same(R_SM), ACCENT);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(R_SM), RAISED2);
        }
        let col = if i == selected { Color32::WHITE } else { DIM };
        let full_w = need[i] - 16.0;
        text_fit(ui.painter(), r.center(), Align2::CENTER_CENTER, items[i], font.clone(), col, w - 8.0);
        if full_w > w - 8.0 {
            let _ = resp.clone().on_hover_text(items[i]);
        }
        if resp.clicked() {
            out = Some(i);
        }
        x += w;
    }
    out
}

pub fn kbd(ui: &mut Ui, text: &str) {
    let g = ui.painter().layout_no_wrap(text.to_string(), FontId::new(11.5, medium()), TEXT);
    let (r, _) = ui.allocate_exact_size(g.size() + Vec2::new(12.0, 6.0), Sense::hover());
    ui.painter().rect(r, CornerRadius::same(5), RAISED2, Stroke::new(1.0, LINE2), StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, TEXT);
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(DIM).size(12.5)
}

/// Drop-down list with the fixed control width and height.
pub fn combo(ui: &Ui, id: &str, selected: impl Into<egui::WidgetText>) -> egui::ComboBox {
    egui::ComboBox::from_id_salt(id.to_string()).selected_text(selected).width(ctrl_w(ui) - 8.0).height(360.0).truncate()
}

/// Number field of a fixed size.
pub fn number(ui: &mut Ui, w: f32, dv: egui::DragValue) -> Response {
    ui.add_sized([w, CTRL_H], dv)
}

/// Fade at the edges of a scroll area when something is hidden there (instead of a hard cut).
pub fn scroll_fades<R>(ui: &Ui, out: &egui::scroll_area::ScrollAreaOutput<R>, bg: Color32) {
    let r = out.inner_rect;
    let off = out.state.offset.y;
    let hidden_below = out.content_size.y - off - r.height();
    let h = 28.0;
    let p = ui.painter().with_clip_rect(r);
    let grad = |top: f32, bottom: f32, a_top: u8, a_bot: u8| {
        let mut m = egui::Mesh::default();
        let c = |a: u8| {
            Color32::from_rgba_premultiplied(
                ((bg.r() as u32 * a as u32) / 255) as u8,
                ((bg.g() as u32 * a as u32) / 255) as u8,
                ((bg.b() as u32 * a as u32) / 255) as u8,
                a,
            )
        };
        m.colored_vertex(egui::pos2(r.left(), top), c(a_top));
        m.colored_vertex(egui::pos2(r.right(), top), c(a_top));
        m.colored_vertex(egui::pos2(r.right(), bottom), c(a_bot));
        m.colored_vertex(egui::pos2(r.left(), bottom), c(a_bot));
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        m
    };
    if off > 1.0 {
        p.add(egui::Shape::mesh(grad(r.top(), r.top() + h * (off / h).min(1.0), 255, 0)));
    }
    if hidden_below > 1.0 {
        p.add(egui::Shape::mesh(grad(r.bottom() - h * (hidden_below / h).min(1.0), r.bottom(), 0, 255)));
    }
}
