//! Inspector: caption style, highlights, branding, line splitting; look of the selected overlay or the clip framing.

use super::editor::Editor;
use super::preview::set_item_patch;
use super::theme::*;
use super::widgets::{Kind, button, color_button, combo, ic, muted, number, prop_row, section, section_r, segmented, slider, switch};
use crate::core::clips::ZoomMode;
use crate::core::look::{Entry, Exit, Fit, Layout, Look, box_geo};
use crate::core::style::{Preset, Rgb, Style};
use crate::gfx::fonts::FONT_DEFS;
use egui::{Align2, Color32, CornerRadius, FontId, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

pub fn show(ui: &mut Ui, ed: &mut Editor) {
    super::widgets::panel_head(ui, t!("Inspektor", "Inspector"), None, |_| {});
    let out = egui::ScrollArea::vertical().id_salt("insp").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        selection(ui, ed);
        item(ui, ed);
        audio_item(ui, ed);
        style_sections(ui, ed);
        ui.add_space(20.0);
    });
    super::widgets::scroll_fades(ui, &out, PANEL);
}

fn opt_color(c: Rgb) -> Option<Color32> {
    Some(c32(c))
}

fn color_prop(ui: &mut Ui, ed: &mut Editor, label: &str, id: &str, get: fn(&crate::core::style::Style) -> Rgb, set: fn(&mut crate::core::style::Style, Rgb)) {
    prop_row(ui, label, |ui| {
        let mut c = opt_color(get(&ed.p.style));
        let (ch, _) = color_button(ui, id, &mut c, false);
        if ch {
            if let Some(c) = c {
                set(&mut ed.p.style, rgb(c));
                ed.style_changed(false);
            }
        }
    });
}

fn selection(ui: &mut Ui, ed: &mut Editor) {
    let caps = ed.selected_captions();
    if caps.is_empty() {
        return;
    }
    let n = caps.len();
    let first = ed.captions[caps[0]].words[0].clone();
    egui::Frame::NONE
        .fill(ACCENT.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, ACCENT.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(R_MD))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tf!(
                        "Zaznaczone: {n} {}",
                        "Selected: {n} {}",
                        if crate::i18n::pl() {
                            crate::util::plural(n, "napis", "napisy", "napisów")
                        } else if n == 1 {
                            "caption"
                        } else {
                            "captions"
                        }
                    ))
                    .font(FontId::new(T_BODY, bold())),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if super::widgets::icon_btn(ui, ic::X, t!("Odznacz (Esc)", "Deselect (Esc)"), false).clicked() {
                        ed.clear_selection();
                    }
                });
            });
            let all_em = caps.iter().all(|&i| ed.captions[i].words[0].em);
            if super::widgets::button_ex(
                ui,
                ic::STAR,
                if all_em { t!("Zdejmij wyróżnienie", "Remove highlight") } else { t!("Wyróżnij (S)", "Highlight (S)") },
                if all_em { Kind::Normal } else { Kind::Primary },
                true,
                true,
            )
            .clicked()
            {
                ed.toggle_emphasis();
            }
            prop_row(ui, t!("Kolor", "Color"), |ui| {
                let mut c = first.cs.as_ref().and_then(|c| c.color.as_deref()).and_then(Rgb::parse).map(c32);
                let (ch, commit) = color_button(ui, "selcolor", &mut c, true);
                if ch {
                    ed.set_sel_style(Some(c.map(|c| rgb(c).hex())), None, commit);
                }
            });
            prop_row(ui, t!("Wielkość", "Size"), |ui| {
                let mut s = first.cs.as_ref().and_then(|c| c.scale).unwrap_or(1.0);
                let (ch, done) = slider(ui, &mut s, 0.6..=2.0, 0.05, |v| dec(format!("{v:.2}×")));
                if ch || done {
                    ed.set_sel_style(None, Some(if (s - 1.0).abs() < 1e-6 { None } else { Some(s) }), done && !ch);
                    if done {
                        ed.regroup();
                    }
                }
            });
            if button(ui, ic::ARROW_COUNTER_CLOCKWISE, t!("Przywróć styl globalny", "Restore global style"), Kind::Ghost).clicked() {
                ed.reset_sel_style();
            }
        });
    ui.add_space(8.0);
}

fn item(ui: &mut Ui, ed: &mut Editor) {
    let ovl = ed.ovl_sel.iter().next().cloned().and_then(|id| ed.p.overlays.iter().find(|o| o.id == id).cloned());
    let clip = if ovl.is_none() { ed.clip_sel.iter().next().copied() } else { None };
    if ovl.is_none() && clip.is_none() {
        return;
    }
    let landscape = ed.p.landscape();
    let title = match &ovl {
        Some(o) => tf!("Wstawka · {}", "Overlay · {}", ed.p.media.get(&o.m).map(|m| m.name.clone()).unwrap_or_default()),
        None => tf!("Klip V1 · {}", "Clip V1 · {}", ed.clip_sel.len()),
    };
    egui::Frame::NONE.fill(RAISED).stroke(Stroke::new(1.0, LINE2)).corner_radius(CornerRadius::same(R_MD)).inner_margin(egui::Margin::same(10)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new(title).font(FontId::new(T_BODY, bold()))).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "", t!("Gotowe", "Done"), Kind::Ghost).clicked() {
                        ed.clip_sel.clear();
                        ed.ovl_sel.clear();
                    }
                    if super::widgets::icon_btn(ui, ic::ARROW_COUNTER_CLOCKWISE, t!("Przywróć domyślne", "Reset to defaults"), false).clicked() {
                        ed.push_undo();
                        let sel: Vec<String> = ed.ovl_sel.iter().cloned().collect();
                        for o in ed.p.overlays.iter_mut().filter(|o| sel.contains(&o.id)) {
                            let image = ed.p.media.get(&o.m).is_some_and(|m| m.meta.image);
                            o.look = Some(Look::default_for(image));
                        }
                        let cs: Vec<usize> = ed.clip_sel.iter().copied().collect();
                        for i in cs {
                            if let Some(c) = ed.p.clips.get_mut(i) {
                                c.tf = None;
                            }
                        }
                        ed.rebuild();
                        ed.touch();
                    }
                });
            });
            if let Some(o) = &ovl {
                let image = ed.p.media.get(&o.m).is_some_and(|m| m.meta.image);
                let meta = ed.p.media.get(&o.m).map(|m| (m.meta.width as f64, m.meta.height as f64)).unwrap_or((16.0, 9.0));
                let look = o.look.unwrap_or_else(|| Look::default_for(image));
                // layout tiles
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                    for u in Layout::ALL {
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(54.0, 70.0), Sense::click());
                        let selected = look.uklad == u;
                        ui.painter().rect(
                            r,
                            CornerRadius::same(R_SM),
                            if selected { ACCENT.gamma_multiply(0.2) } else { RAISED2 },
                            Stroke::new(
                                1.0,
                                if selected {
                                    ACCENT_HI
                                } else if resp.hovered() {
                                    LINE2
                                } else {
                                    LINE
                                },
                            ),
                            StrokeKind::Inside,
                        );
                        let fr = egui::Rect::from_center_size(
                            r.center() - Vec2::new(0.0, 8.0),
                            if landscape { Vec2::new(40.0, 22.5) } else { Vec2::new(22.0, 39.0) },
                        );
                        ui.painter().rect_filled(fr, CornerRadius::same(2), LINE2);
                        let b = box_geo(fr.width() as f64, fr.height() as f64, meta.0, meta.1, &Look::preset(u), image);
                        let br = egui::Rect::from_center_size(fr.min + Vec2::new(b.cx as f32, b.cy as f32), Vec2::new(b.w as f32, b.h as f32)).intersect(fr);
                        ui.painter().rect_filled(br, CornerRadius::same(2), if selected { ACCENT_HI } else { DIM });
                        super::widgets::text_fit(
                            ui.painter(),
                            egui::pos2(r.center().x, r.bottom() - 8.0),
                            Align2::CENTER_CENTER,
                            u.name(landscape),
                            FontId::new(9.5, medium()),
                            if selected { TEXT } else { DIM },
                            r.width() - 6.0,
                        );
                        let resp = resp.on_hover_text(u.name(landscape));
                        if resp.clicked() {
                            ed.push_undo();
                            if let Some(x) = ed.p.overlays.iter_mut().find(|x| x.id == o.id) {
                                x.look = Some(Look { najazd: look.najazd, ..Look::preset(u) });
                            }
                            ed.touch();
                        }
                    }
                });
                let mut l = look;
                let mut changed = false;
                prop_row(ui, t!("Skala", "Scale"), |ui| {
                    let (c, _) = slider(ui, &mut l.s, 0.3..=3.0, 0.01, |v| dec(format!("{v:.2}×")));
                    changed |= c;
                });
                prop_row(ui, t!("Obrót", "Rotation"), |ui| {
                    let (c, _) = slider(ui, &mut l.r, -180.0..=180.0, 1.0, |v| format!("{v:.0}°"));
                    changed |= c;
                });
                prop_row(ui, t!("Cień", "Shadow"), |ui| changed |= switch(ui, &mut l.cien).changed());
                prop_row(ui, t!("Wejście", "In"), |ui| {
                    combo(ui, "wej", l.wejscie.name()).show_ui(ui, |ui| {
                        for e in Entry::ALL {
                            if ui.selectable_label(l.wejscie == e, e.name()).clicked() {
                                l.wejscie = e;
                                changed = true;
                            }
                        }
                    });
                });
                prop_row(ui, t!("Wyjście", "Out"), |ui| {
                    combo(ui, "wyj", l.wyjscie.name()).show_ui(ui, |ui| {
                        for e in Exit::ALL {
                            if ui.selectable_label(l.wyjscie == e, e.name()).clicked() {
                                l.wyjscie = e;
                                changed = true;
                            }
                        }
                    });
                });
                if image {
                    prop_row(ui, t!("Powolny najazd", "Slow push-in"), |ui| changed |= switch(ui, &mut l.najazd).changed());
                }
                if changed {
                    if let Some(x) = ed.p.overlays.iter_mut().find(|x| x.id == o.id) {
                        x.look = Some(l.clean());
                    }
                    ed.touch();
                }
            } else if let Some(k) = clip {
                let tf = ed.p.clips[k].tf.unwrap_or_default();
                let mut t = tf;
                let mut changed = false;
                prop_row(ui, t!("Skala", "Scale"), |ui| {
                    let (c, _) = slider(ui, &mut t.s, 0.3..=3.0, 0.01, |v| dec(format!("{v:.2}×")));
                    changed |= c;
                });
                prop_row(ui, t!("Obrót", "Rotation"), |ui| {
                    let (c, _) = slider(ui, &mut t.r, -180.0..=180.0, 1.0, |v| format!("{v:.0}°"));
                    changed |= c;
                });
                prop_row(ui, t!("Dopasowanie", "Fit"), |ui| {
                    combo(ui, "dop", t.dop.name()).show_ui(ui, |ui| {
                        for f in [Fit::Wypelnij, Fit::Zmiesc] {
                            if ui.selectable_label(t.dop == f, f.name()).clicked() {
                                t.dop = f;
                                changed = true;
                            }
                        }
                    });
                });
                if changed {
                    let sel: Vec<usize> = ed.clip_sel.iter().copied().collect();
                    for i in sel {
                        if let Some(c) = ed.p.clips.get_mut(i) {
                            let mut x = c.tf.unwrap_or_default();
                            x.s = t.s;
                            x.r = t.r;
                            x.dop = t.dop;
                            c.tf = x.clean();
                        }
                    }
                    ed.rebuild();
                    ed.touch();
                }
            }
            ui.label(muted(t!(
                "Przeciągnij na podglądzie, żeby przesunąć. Kółko skaluje, z Shift obraca.",
                "Drag in the preview to move. Scroll to scale, Shift+scroll to rotate."
            )));
            ui.horizontal_wrapped(|ui| {
                if button(ui, ic::ALIGN_CENTER_HORIZONTAL, t!("Wyśrodkuj", "Center"), Kind::Ghost).clicked() {
                    ed.push_undo();
                    set_item_patch(ed, (Some(0.0), Some(0.0), None, None));
                }
                if button(ui, ic::ARROW_COUNTER_CLOCKWISE, t!("Przywróć", "Reset"), Kind::Ghost).clicked() {
                    ed.push_undo();
                    set_item_patch(ed, (Some(0.0), Some(0.0), Some(1.0), Some(0.0)));
                }
                if button(
                    ui,
                    ic::REPEAT,
                    if ed.looping { t!("Zatrzymaj pętlę", "Stop loop") } else { t!("Odtwórz w pętli", "Play in a loop") },
                    if ed.looping { Kind::Primary } else { Kind::Ghost },
                )
                .clicked()
                {
                    ed.toggle_loop();
                }
            });
            if clip.is_some() {
                ui.add_space(6.0);
                ui.label(section_label(t!("AUTO-ZBLIŻENIA", "AUTO ZOOM")));
                let modes = [t!("Po cięciach", "After cuts"), t!("Co kilka sekund", "Every few seconds"), t!("Losowo", "Random")];
                let cur = match ed.p.zoom.mode {
                    ZoomMode::Naprzemian => 0,
                    ZoomMode::Co => 1,
                    ZoomMode::Losowo => 2,
                };
                if let Some(i) = segmented(ui, &modes, cur) {
                    ed.p.zoom.mode = [ZoomMode::Naprzemian, ZoomMode::Co, ZoomMode::Losowo][i];
                    ed.p.zoom.n = match i {
                        0 => 2,
                        1 => 6,
                        _ => 3,
                    };
                    ed.touch();
                }
                let (label, range, unit) = match ed.p.zoom.mode {
                    ZoomMode::Naprzemian => (t!("Co który", "Every nth"), 2.0..=6.0, ""),
                    ZoomMode::Co => (t!("Co ile sekund", "Every (seconds)"), 3.0..=20.0, " s"),
                    ZoomMode::Losowo => (t!("Ile zbliżeń", "Number of zooms"), 1.0..=12.0, ""),
                };
                prop_row(ui, label, |ui| {
                    let mut v = ed.p.zoom.n as f64;
                    if slider(ui, &mut v, range, 1.0, |v| format!("{v:.0}{unit}")).0 {
                        ed.p.zoom.n = v as u32;
                        ed.touch();
                    }
                });
                prop_row(ui, t!("Siła", "Strength"), |ui| {
                    let mut v = ed.p.zoom.strength;
                    if slider(ui, &mut v, 1.05..=1.3, 0.01, |v| dec(format!("{v:.2}×"))).0 {
                        ed.p.zoom.strength = v;
                        ed.touch();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if button(ui, ic::MAGNIFYING_GLASS_PLUS, t!("Zastosuj", "Apply"), Kind::Primary).clicked() {
                        ed.apply_zooms(true, false);
                    }
                    if ed.p.zoom.mode == ZoomMode::Losowo && button(ui, ic::SHUFFLE, t!("Losuj jeszcze raz", "Shuffle again"), Kind::Normal).clicked() {
                        ed.apply_zooms(true, true);
                    }
                    if button(ui, ic::MAGNIFYING_GLASS_MINUS, t!("Zdejmij", "Remove"), Kind::Ghost).clicked() {
                        ed.apply_zooms(false, false);
                    }
                });
            }
        },
    );
    ui.add_space(8.0);
}

/// Selected audio clip (A2+) and track volumes.
fn audio_item(ui: &mut Ui, ed: &mut Editor) {
    let Some(id) = ed.aud_sel.iter().next().cloned() else { return };
    let Some(c) = ed.p.audio_clips.iter().find(|c| c.id == id).cloned() else { return };
    let name = ed.p.media.get(&c.m).map(|m| m.name.clone()).unwrap_or_default();
    egui::Frame::NONE.fill(RAISED).stroke(Stroke::new(1.0, LINE2)).corner_radius(CornerRadius::same(R_MD)).inner_margin(egui::Margin::same(10)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new(format!("{} A{} · {name}", ic::MUSIC_NOTES, c.track + 2)).font(FontId::new(T_BODY, bold()))).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if button(ui, "", t!("Gotowe", "Done"), Kind::Ghost).clicked() {
                        ed.aud_sel.clear();
                    }
                    if super::widgets::icon_btn(ui, ic::ARROW_COUNTER_CLOCKWISE, t!("Przywróć domyślne", "Reset to defaults"), false).clicked() {
                        if let Some(x) = ed.p.audio_clips.iter_mut().find(|x| x.id == id) {
                            x.volume = 1.0;
                        }
                        ed.update_audio();
                        ed.touch();
                    }
                });
            });
            prop_row(ui, t!("Głośność klipu", "Clip volume"), |ui| {
                let mut v = c.volume * 100.0;
                let (ch, _) = slider(ui, &mut v, 0.0..=200.0, 1.0, |v| format!("{v:.0}%"));
                if ch {
                    if let Some(x) = ed.p.audio_clips.iter_mut().find(|x| x.id == id) {
                        x.volume = v / 100.0;
                    }
                    ed.update_audio();
                    ed.touch();
                }
            });
            let ti = c.track as usize;
            if let Some(tr) = ed.p.audio_tracks.get(ti).cloned() {
                prop_row(ui, &tf!("Ścieżka A{}", "Track A{}", ti + 2), |ui| {
                    let mut v = tr.volume * 100.0;
                    if slider(ui, &mut v, 0.0..=200.0, 1.0, |v| format!("{v:.0}%")).0 {
                        ed.p.audio_tracks[ti].volume = v / 100.0;
                        ed.update_audio();
                        ed.touch();
                    }
                });
            }
        },
    );
    ui.add_space(8.0);
}

fn style_sections(ui: &mut Ui, ed: &mut Editor) {
    let (_, r) = section_r(ui, "anim", t!("Animacja", "Animation"), None, true, |ui| {
        let w = (ui.available_width() - 8.0) / 2.0;
        egui::Grid::new("presets").spacing(Vec2::splat(8.0)).show(ui, |ui| {
            for (i, pr) in Preset::ALL.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 58.0), Sense::click());
                let sel = ed.p.style.preset == *pr;
                let p = ui.painter();
                p.rect(
                    r,
                    CornerRadius::same(R_MD),
                    if sel {
                        ACCENT.gamma_multiply(0.18)
                    } else if resp.hovered() {
                        RAISED2
                    } else {
                        RAISED
                    },
                    Stroke::new(1.0, if sel { ACCENT_HI } else { LINE }),
                    StrokeKind::Inside,
                );
                // small preview of the look
                let sample = egui::Rect::from_min_size(r.min + Vec2::new(10.0, 10.0), Vec2::new(r.width() - 20.0, 22.0));
                match pr {
                    Preset::Box => {
                        let b = egui::Rect::from_min_size(sample.min, Vec2::new(42.0, 20.0));
                        p.rect_filled(b, CornerRadius { nw: 9, ne: 0, sw: 0, se: 0 }, c32(ed.p.style.box_color));
                        p.text(b.center(), Align2::CENTER_CENTER, t!("TAK", "THIS"), FontId::new(11.0, bold()), Color32::WHITE);
                        p.text(egui::pos2(b.right() + 6.0, b.center().y), Align2::LEFT_CENTER, t!("MÓWI", "WORD"), FontId::new(11.0, bold()), Color32::WHITE);
                    }
                    Preset::Karaoke => {
                        p.text(
                            sample.left_center(),
                            Align2::LEFT_CENTER,
                            "KARA",
                            FontId::new(12.0, bold()),
                            crate::ui::theme::c32(crate::core::style::CAPTION_CREAM),
                        );
                        p.text(sample.left_center() + Vec2::new(36.0, 0.0), Align2::LEFT_CENTER, "OKE", FontId::new(12.0, bold()), Color32::WHITE);
                    }
                    Preset::Clean => {
                        p.text(sample.left_center(), Align2::LEFT_CENTER, t!("Czysty", "Clean"), FontId::new(12.0, medium()), Color32::WHITE);
                        p.text(
                            sample.left_center() + Vec2::new(44.0, 0.0),
                            Align2::LEFT_CENTER,
                            t!("tekst", "text"),
                            FontId::new(12.0, medium()),
                            Color32::from_white_alpha(110),
                        );
                    }
                    _ => {
                        let hl = match pr {
                            Preset::Pop | Preset::Bounce => RED,
                            _ => ACCENT_HI,
                        };
                        p.text(sample.left_center(), Align2::LEFT_CENTER, t!("SŁOWO", "WORD"), FontId::new(12.0, bold()), hl);
                        p.text(sample.left_center() + Vec2::new(46.0, 0.0), Align2::LEFT_CENTER, t!("PO", "BY"), FontId::new(12.0, bold()), Color32::WHITE);
                    }
                }
                super::widgets::text_fit(
                    p,
                    egui::pos2(r.left() + 10.0, r.bottom() - 12.0),
                    Align2::LEFT_CENTER,
                    pr.label(),
                    FontId::new(12.0, medium()),
                    if sel { TEXT } else { DIM },
                    r.width() - 20.0,
                );
                if resp.on_hover_text(pr.hint()).clicked() && !sel {
                    pr.apply_defaults(&mut ed.p.style);
                    ed.style_changed(true);
                }
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    });
    if r {
        Preset::Box.apply_defaults(&mut ed.p.style);
        ed.style_changed(true);
    }
    let (_, r) = section_r(ui, "text", t!("Tekst", "Text"), None, true, |ui| {
        prop_row(ui, t!("Krój", "Font"), |ui| {
            let cur = FONT_DEFS.iter().find(|f| f.id == ed.p.style.font).map(|f| f.label).unwrap_or("Jost");
            combo(ui, "font", cur).show_ui(ui, |ui| {
                for f in FONT_DEFS.iter() {
                    if ui.selectable_label(ed.p.style.font == f.id, f.label).clicked() {
                        ed.p.style.font = f.id.into();
                        ed.style_changed(false);
                    }
                }
            });
        });
        prop_row(ui, t!("Wielkość", "Size"), |ui| {
            if slider(ui, &mut ed.p.style.size, 0.04..=0.15, 0.001, |v| format!("{:.0}", v * 1000.0)).0 {
                ed.style_changed(false);
            }
        });
        prop_row(ui, t!("Wielkie litery", "Uppercase"), |ui| {
            if switch(ui, &mut ed.p.style.uppercase).changed() {
                ed.style_changed(false);
            }
        });
        prop_row(ui, t!("Pozycja", "Position"), |ui| {
            if super::widgets::icon_btn(ui, ic::ALIGN_CENTER_HORIZONTAL, t!("Wyśrodkuj w poziomie", "Center horizontally"), false).clicked() {
                ed.p.style.x = 0.5;
                ed.style_changed(false);
            }
            let w = (super::widgets::ctrl_w(ui) - CTRL_H - 12.0) / 2.0;
            let mut y = ed.p.style.y * 100.0;
            if number(ui, w, egui::DragValue::new(&mut y).range(5.0..=95.0).speed(0.2).prefix("Y ").suffix(" %").max_decimals(1)).changed() {
                ed.p.style.y = y / 100.0;
                ed.style_changed(false);
            }
            let mut x = ed.p.style.x * 100.0;
            if number(ui, w, egui::DragValue::new(&mut x).range(5.0..=95.0).speed(0.2).prefix("X ").suffix(" %").max_decimals(1)).changed() {
                ed.p.style.x = x / 100.0;
                ed.style_changed(false);
            }
        });
    });
    if r {
        let d = Style::default();
        ed.p.style.font = d.font;
        ed.p.style.size = d.size;
        ed.p.style.uppercase = d.uppercase;
        ed.p.style.x = 0.5;
        ed.p.style.y = if ed.p.landscape() { 0.84 } else { 0.72 };
        ed.style_changed(false);
    }
    let (_, r) = section_r(ui, "colors", t!("Kolory i obrys", "Colors and outline"), None, true, |ui| {
        color_prop(ui, ed, t!("Tekst", "Text"), "c-text", |s| s.color, |s, c| s.color = c);
        color_prop(ui, ed, t!("Mówione słowo", "Spoken word"), "c-hl", |s| s.highlight, |s, c| s.highlight = c);
        if ed.p.style.preset == Preset::Box {
            color_prop(ui, ed, t!("Ramka", "Box"), "c-box", |s| s.box_color, |s, c| s.box_color = c);
            prop_row(ui, t!("Ramka marki", "Tab corner"), |ui| {
                if switch(ui, &mut ed.p.style.marka)
                    .on_hover_text(t!("Bez przechyłu, zaokrąglony tylko lewy górny róg", "No slant, only the top-left corner rounded"))
                    .changed()
                {
                    ed.style_changed(false);
                }
            });
        }
        color_prop(ui, ed, t!("Obrys", "Outline"), "c-stroke", |s| s.stroke, |s, c| s.stroke = c);
        prop_row(ui, t!("Grubość obrysu", "Outline width"), |ui| {
            if slider(ui, &mut ed.p.style.stroke_width, 0.0..=0.3, 0.01, |v| format!("{:.0}", v * 100.0)).0 {
                ed.style_changed(false);
            }
        });
        prop_row(ui, t!("Cień", "Shadow"), |ui| {
            if slider(ui, &mut ed.p.style.shadow, 0.0..=1.0, 0.05, |v| format!("{:.0}%", v * 100.0)).0 {
                ed.style_changed(false);
            }
        });
    });
    let n_em = ed.captions.iter().filter(|c| c.words[0].em).count();
    if r {
        let d = Style::default();
        let st = &mut ed.p.style;
        (st.color, st.highlight, st.stroke, st.stroke_width, st.shadow, st.box_color, st.marka) =
            (d.color, d.highlight, d.stroke, d.stroke_width, d.shadow, d.box_color, d.marka);
        let preset = st.preset;
        let (font, size, upper) = (st.font.clone(), st.size, st.uppercase);
        preset.apply_defaults(st);
        (st.font, st.size, st.uppercase) = (font, size, upper);
        ed.style_changed(false);
    }
    let (_, r) = section_r(ui, "emph", t!("Wyróżnione napisy", "Highlighted captions"), (n_em > 0).then(|| n_em.to_string()), true, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(muted(t!("Zaznacz napisy na liście lub osi i naciśnij", "Select captions in the list or on the timeline and press")));
            super::widgets::kbd(ui, "S");
        });
        color_prop(ui, ed, t!("Tekst", "Text"), "e-text", |s| s.emph.color, |s, c| s.emph.color = c);
        color_prop(ui, ed, t!("Mówione słowo", "Spoken word"), "e-hl", |s| s.emph.highlight, |s, c| s.emph.highlight = c);
        prop_row(ui, t!("Powiększenie", "Enlargement"), |ui| {
            if slider(ui, &mut ed.p.style.emph.scale, 1.0..=2.0, 0.05, |v| dec(format!("{v:.2}×"))).0 {
                ed.style_changed(false);
            }
        });
        prop_row(ui, t!("Krój", "Font"), |ui| {
            let cur = FONT_DEFS.iter().find(|f| f.id == ed.p.style.emph.font).map(|f| f.label).unwrap_or(t!("Jak główny", "Same as main"));
            combo(ui, "efont", cur).show_ui(ui, |ui| {
                if ui.selectable_label(ed.p.style.emph.font.is_empty(), t!("Jak główny", "Same as main")).clicked() {
                    ed.p.style.emph.font.clear();
                    ed.style_changed(false);
                }
                for f in FONT_DEFS.iter() {
                    if ui.selectable_label(ed.p.style.emph.font == f.id, f.label).clicked() {
                        ed.p.style.emph.font = f.id.into();
                        ed.style_changed(false);
                    }
                }
            });
        });
        if n_em > 0 && button(ui, ic::SKIP_FORWARD, t!("Pokaż następny wyróżniony", "Show next highlighted"), Kind::Ghost).clicked() {
            let s = ed.seq_time();
            let next = ed
                .captions
                .iter()
                .enumerate()
                .filter(|(_, c)| c.words[0].em)
                .map(|(i, c)| (i, c.start))
                .find(|(_, x)| *x > s + 0.05)
                .or_else(|| ed.captions.iter().enumerate().find(|(_, c)| c.words[0].em).map(|(i, c)| (i, c.start)));
            if let Some((i, x)) = next {
                ed.seek_seq(x + 0.001);
                ed.scroll_to_caption = Some((i, super::editor::CaptionScroll::Center));
            }
        }
    });
    if r {
        ed.p.style.emph = crate::core::style::Emph::default();
        ed.style_changed(false);
    }
    let st = crate::settings::get();
    let has_logo = st.logo_path.as_ref().is_some_and(|p| p.is_file());
    let has_outro = st.outro_path.as_ref().is_some_and(|p| p.is_file());
    let (_, r) = section_r(ui, "oprawa", t!("Oprawa", "Branding"), None, true, |ui| {
        prop_row(ui, "Logo", |ui| {
            if has_logo {
                if switch(ui, &mut ed.p.style.logo).changed() {
                    ed.touch();
                }
            } else {
                ui.add_enabled(false, egui::Label::new(muted(t!("brak pliku", "no file"))));
            }
        });
        prop_row(ui, t!("Tyłówka", "End card"), |ui| {
            if has_outro {
                if switch(ui, &mut ed.p.style.outro).changed() {
                    ed.touch();
                }
            } else {
                ui.add_enabled(false, egui::Label::new(muted(t!("brak pliku", "no file"))));
            }
        });
        if !has_logo || !has_outro {
            ui.label(muted(tf!("{} Logo i tyłówkę wgrywasz w Ustawieniach aplikacji.", "{} Upload the logo and end card in the app Settings.", ic::INFO)));
        }
    });
    if r {
        ed.p.style.logo = false;
        ed.p.style.outro = false;
        ed.touch();
    }
    let (_, r) = section_r(ui, "timing", t!("Podział i czas", "Splitting and timing"), None, true, |ui| {
        prop_row(ui, t!("Słów na napis", "Words per caption"), |ui| {
            let mut v = ed.p.style.max_words as f64;
            if slider(ui, &mut v, 1.0..=6.0, 1.0, |v| format!("{v:.0}")).0 {
                ed.p.style.max_words = v as usize;
                ed.style_changed(true);
            }
        });
        prop_row(ui, t!("Znaków na napis", "Characters per caption"), |ui| {
            let mut v = ed.p.style.max_chars as f64;
            if slider(ui, &mut v, 8.0..=40.0, 1.0, |v| format!("{v:.0}")).0 {
                ed.p.style.max_chars = v as usize;
                ed.style_changed(true);
            }
        });
        prop_row(ui, t!("Przesunięcie", "Offset"), |ui| {
            if slider(ui, &mut ed.p.style.offset, -0.5..=0.5, 0.01, |v| dec(format!("{v:+.2} s"))).0 {
                ed.style_changed(false);
            }
        });
    });
    if r {
        let d = Style::default();
        ed.p.style.max_words = d.max_words;
        ed.p.style.max_chars = d.max_chars;
        ed.p.style.offset = d.offset;
        ed.style_changed(true);
    }
    section(ui, "format", t!("Projekt", "Project"), None, |ui| {
        ui.label(muted(dec(tf!(
            "Kadr {}×{} · {:.2} kl./s · {} {}",
            "Frame {}×{} · {:.2} fps · {} {}",
            ed.p.width,
            ed.p.height,
            ed.fps(),
            ed.p.tape.len(),
            if crate::i18n::pl() {
                crate::util::plural(ed.p.tape.len(), "plik", "pliki", "plików")
            } else if ed.p.tape.len() == 1 {
                "file"
            } else {
                "files"
            }
        ))));
    });
}

/// Decimal comma in Polish, point in English.
fn dec(s: String) -> String {
    if crate::i18n::pl() { s.replace('.', ",") } else { s }
}
