//! Captions panel: list for corrections (virtualised), find and replace, numbers as digits, text-based editing,
//! transcription.

use super::editor::{CaptionScroll, Editor};
use super::theme::*;
use super::widgets::{Kind, button, button_ex, ic, icon_btn, muted, switch};
use egui::{Align2, Color32, CornerRadius, FontId, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, Widget};

const ROW_H: f32 = 46.0;

/// (code, Polish name, English name)
const LANGS: [(&str, &str, &str); 8] = [
    ("pl", "polski", "Polish"),
    ("", "wykryj automatycznie", "detect automatically"),
    ("en", "angielski", "English"),
    ("de", "niemiecki", "German"),
    ("uk", "ukraiński", "Ukrainian"),
    ("es", "hiszpański", "Spanish"),
    ("fr", "francuski", "French"),
    ("it", "włoski", "Italian"),
];

fn lang_name(l: &(&'static str, &'static str, &'static str)) -> &'static str {
    t!(l.1, l.2)
}

pub fn show(ui: &mut Ui, ed: &mut Editor) {
    let n = ed.captions.len();
    let doubts = ed.doubt_count();
    super::widgets::panel_head(ui, t!("Napisy", "Captions"), (n > 0).then(|| n.to_string()), |ui| {
        if n > 0 && icon_btn(ui, ic::PLUS, t!("Nowy napis w miejscu głowicy (T)", "New caption at the playhead (T)"), false).clicked() {
            let h = ed.head;
            ed.add_caption_and_edit(h);
        }
        if !ed.p.words.is_empty() && icon_btn(ui, ic::ARROWS_CLOCKWISE, t!("Rozpoznaj mowę ponownie", "Transcribe again"), ed.show_transcribe).clicked() {
            ed.show_transcribe = !ed.show_transcribe;
        }
        if !ed.p.words.is_empty()
            && icon_btn(
                ui,
                ic::NUMBER_SQUARE_ONE,
                t!("Zamień liczebniki na cyfry: „dwa tysiące złotych” → „2000 zł”", "Convert Polish number words to digits: „dwa tysiące złotych” → „2000 zł”"),
                false,
            )
            .clicked()
        {
            ed.digits();
        }
        if icon_btn(ui, ic::MAGNIFYING_GLASS, t!("Znajdź i zamień (Ctrl+F)", "Find and replace (Ctrl+F)"), ed.find_open).clicked() {
            ed.find_open = !ed.find_open;
        }
        if doubts > 0 {
            let r = icon_btn(
                ui,
                ic::WARNING_CIRCLE,
                &tf!("Pokaż tylko napisy do sprawdzenia ({doubts})", "Show only captions to review ({doubts})"),
                ed.doubt_only,
            );
            if r.clicked() {
                ed.doubt_only = !ed.doubt_only;
            }
        }
    });
    if ed.find_open {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(ic::MAGNIFYING_GLASS).color(DIM));
                egui::TextEdit::singleline(&mut ed.find).hint_text(t!("Znajdź", "Find")).desired_width(ui.available_width()).ui(ui);
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(ic::SWAP).color(DIM));
                let r =
                    egui::TextEdit::singleline(&mut ed.replace).hint_text(t!("Zamień na", "Replace with")).desired_width(ui.available_width() - 130.0).ui(ui);
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if button(ui, "", t!("Zamień wszędzie", "Replace all"), Kind::Normal).clicked() || enter {
                    ed.replace_all();
                }
            });
        });
    }
    let new_files = ed.untranscribed();
    if !new_files.is_empty() && ed.transcribing.is_none() {
        card(ui, |ui| {
            let secs = ed.transcribe_seconds(Some(&new_files));
            ui.label(muted(tf!(
                "Części montażu na V1 nie mają napisów ({}).",
                "Parts of the edit on V1 have no captions ({}).",
                crate::util::short_time(secs)
            )));
            if button(ui, ic::WAVEFORM, t!("Rozpoznaj brakujące", "Transcribe missing parts"), Kind::Primary).clicked() {
                ed.start_transcribe(Some(new_files.clone()));
            }
        });
    }
    if ed.show_transcribe || ed.transcribing.is_some() {
        transcribe_card(ui, ed);
    }

    // —— list
    // the footer's height as measured in the last frame (its buttons wrap to a second row with a narrow panel)
    let foot_id = egui::Id::new("caplist-foot-h");
    let foot_h = if n == 0 { 0.0 } else { ui.data(|d| d.get_temp::<f32>(foot_id)).unwrap_or(92.0) };
    let list_h = (ui.available_height() - foot_h).max(80.0);
    let rows: Vec<usize> = if ed.doubt_only { (0..n).filter(|&i| ed.captions[i].words.iter().any(|w| w.doubt)).collect() } else { (0..n).collect() };
    let active = ed.caption_under_head();
    let playing = ed.player.is_playing();
    let mut sa = egui::ScrollArea::vertical().id_salt("caplist").max_height(list_h).auto_shrink([false, false]);
    // Scrolls only on request from elsewhere (timeline, keys, playback), never because of a click in the list.
    let target = ed.scroll_to_caption.take().or(if playing { active.map(|a| (a, CaptionScroll::Reveal)) } else { None });
    if let Some((t, mode)) = target {
        if let Some(pos) = rows.iter().position(|&r| r == t) {
            let off = ui.data(|d| d.get_temp::<f32>(egui::Id::new("caplist-off"))).unwrap_or(0.0);
            let y = pos as f32 * ROW_H;
            let max_off = (rows.len() as f32 * ROW_H - list_h).max(0.0);
            let to = match mode {
                CaptionScroll::Center => Some(y + ROW_H / 2.0 - list_h / 2.0),
                CaptionScroll::Reveal if y < off || y + ROW_H > off + list_h => Some(y - list_h / 3.0),
                CaptionScroll::Reveal => None,
            };
            if let Some(to) = to {
                sa = sa.vertical_scroll_offset(to.clamp(0.0, max_off));
            }
        }
    }
    if rows.is_empty() && ed.transcribing.is_none() && !ed.show_transcribe {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(ic::SUBTITLES).size(34.0).color(FAINT));
            ui.label(muted(if ed.doubt_only {
                t!("Nie ma napisów do sprawdzenia.", "No captions to review.")
            } else {
                t!("Brak napisów. Rozpoznaj mowę albo dodaj napis ręcznie.", "No captions yet. Transcribe the audio or add a caption by hand.")
            }));
            if !ed.doubt_only {
                ui.add_space(4.0);
                // without an API key, adding by hand is the way to go
                let has_key = !crate::settings::get().elevenlabs_key.trim().is_empty();
                let (tk, ak) = if has_key { (Kind::Primary, Kind::Normal) } else { (Kind::Normal, Kind::Primary) };
                if button(ui, ic::PLUS, t!("Dodaj napis", "Add caption"), ak).on_hover_text(t!("W miejscu głowicy (T)", "At the playhead (T)")).clicked() {
                    let h = ed.head;
                    ed.add_caption_and_edit(h);
                }
                if button(ui, ic::WAVEFORM, t!("Rozpoznaj mowę", "Transcribe"), tk).clicked() {
                    ed.show_transcribe = true;
                }
            }
        });
        ui.add_space(list_h - 150.0);
    } else {
        // rows sit edge to edge: show_rows must count the same pitch as the rows are drawn with, otherwise
        // every scroll change shifts the rows against the offsets computed above
        let spacing = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        let out = sa.show_rows(ui, ROW_H, rows.len(), |ui, range| {
            let mut row_rects = vec![];
            for ri in range {
                // a row may delete, split or merge captions: the remaining rows are stale until the next frame
                if ed.captions.len() != n {
                    break;
                }
                let r = caption_row(ui, ed, rows[ri], active == Some(rows[ri]));
                row_rects.push((rows[ri], r));
            }
            if ed.captions.len() == n {
                insert_button(ui, ed, &row_rects);
            } else {
                ui.ctx().request_repaint();
            }
        });
        ui.spacing_mut().item_spacing.y = spacing;
        ui.data_mut(|d| d.insert_temp(egui::Id::new("caplist-off"), out.state.offset.y));
        #[cfg(test)]
        ui.data_mut(|d| d.insert_temp(egui::Id::new("caplist-clip"), out.inner_rect));
        super::widgets::scroll_fades(ui, &out, PANEL);
    }

    // —— text-based editing (only once there is text)
    if n == 0 {
        return;
    }
    let foot_top = ui.cursor().top();
    ui.add_space(4.0);
    let sel = ed.selected_captions().len();
    ui.horizontal_wrapped(|ui| {
        ui.add_space(6.0);
        if !ed.p.words.is_empty()
            && button(ui, ic::SCISSORS, t!("Skróć pauzy", "Shorten pauses"), Kind::Normal)
                .on_hover_text(t!("Wytnij ciszę dłuższą niż pół sekundy między słowami", "Cut silences longer than half a second between words"))
                .clicked()
        {
            ed.shorten_pauses();
        }
        if sel > 0
            && button(ui, ic::SCISSORS, &tf!("Wytnij z filmu ({sel})", "Cut from video ({sel})"), Kind::Danger)
                .on_hover_text(t!("Zaznaczone napisy wylatują z filmu razem z obrazem", "Selected captions are cut from the video together with the picture"))
                .clicked()
        {
            ed.cut_selected_captions();
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_space(8.0);
        ui.label(muted(t!("Wpisz", "Type")));
        super::widgets::kbd(ui, "|");
        ui.label(muted(t!("żeby podzielić napis ·", "to split a caption ·")));
        super::widgets::kbd(ui, "?");
        ui.label(muted(t!("skróty", "shortcuts")));
    });
    let h = ui.cursor().top() - foot_top + ui.spacing().item_spacing.y;
    if (h - foot_h).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(foot_id, h));
        ui.ctx().request_repaint();
    }
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(RAISED)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(R_MD))
        .inner_margin(egui::Margin::same(12))
        .outer_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
}

fn transcribe_card(ui: &mut Ui, ed: &mut Editor) {
    card(ui, |ui| {
        ui.label(RichText::new(t!("Rozpoznaj mowę", "Transcribe")).font(FontId::new(15.0, bold())));
        ui.label(muted(t!(
            "ElevenLabs Scribe v3 zapisze każde słowo z czasem. Potem tylko poprawiasz literówki.",
            "ElevenLabs Scribe v3 transcribes every word with its timing. You only fix typos afterwards."
        )));
        if let Some(j) = &ed.transcribing {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tf!("Rozpoznaję mowę… {} s", "Transcribing… {} s", j.started.elapsed().as_secs()));
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
        // only what the edit uses goes to transcription
        let (send, all) = (
            ed.transcribe_seconds(None),
            ed.p.tape.iter().filter(|m| ed.p.media.get(*m).is_some_and(|x| x.meta.audio.is_some())).map(|m| ed.p.file_dur(m)).sum::<f64>(),
        );
        if all - send > 1.0 {
            ui.label(muted(tf!(
                "Wyślę tylko fragmenty użyte w montażu: {} z {} nagrania.",
                "Only the parts used in the edit are sent: {} of {} of footage.",
                crate::util::short_time(send),
                crate::util::short_time(all)
            )));
        }
        ui.add_space(4.0);
        ui.label(RichText::new(t!("Język", "Language")).color(DIM).size(12.0));
        let cur = LANGS.iter().find(|l| l.0 == ed.p.transcribe.lang).map(lang_name).unwrap_or(lang_name(&LANGS[0]));
        egui::ComboBox::from_id_salt("lang").selected_text(cur).width(ui.available_width()).show_ui(ui, |ui| {
            for lg in LANGS {
                let (k, l) = (lg.0, lang_name(&lg));
                if ui.selectable_label(ed.p.transcribe.lang == k, l).clicked() {
                    ed.p.transcribe.lang = k.into();
                    ed.touch();
                }
            }
        });
        ui.label(
            RichText::new(t!("Nazwy i trudne słowa · po przecinku, +20% kosztu", "Names and hard words · comma-separated, +20% cost")).color(DIM).size(12.0),
        );
        if egui::TextEdit::multiline(&mut ed.p.transcribe.keyterms)
            .hint_text(t!("np. Allegro, Kraków, Shopify", "e.g. Allegro, Kraków, Shopify"))
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .ui(ui)
            .changed()
        {
            ed.touch();
        }
        ui.horizontal(|ui| {
            if switch(ui, &mut ed.p.transcribe.digits).changed() {
                ed.touch();
            }
            ui.label(t!("Liczby cyframi: „2000 zł”", "Numbers as digits: „2000 zł”"));
        });
        if crate::settings::get().elevenlabs_key.trim().is_empty() {
            ui.label(
                RichText::new(tf!("{} Brak klucza ElevenLabs. Wpisz go w Ustawieniach.", "{} No ElevenLabs key. Add it in Settings.", ic::KEY))
                    .color(AMBER)
                    .size(12.5),
            );
        }
        ui.add_space(4.0);
        let replacing = !ed.p.words.is_empty();
        if button_ex(
            ui,
            ic::WAVEFORM,
            if replacing { t!("Rozpoznaj od nowa", "Transcribe again") } else { t!("Rozpoznaj mowę", "Transcribe") },
            Kind::Primary,
            true,
            true,
        )
        .clicked()
        {
            ed.start_transcribe(None);
        }
        if replacing && button_ex(ui, "", t!("Anuluj", "Cancel"), Kind::Ghost, true, true).clicked() {
            ed.show_transcribe = false;
        }
        if let Some(e) = &ed.transcribe_err {
            ui.label(RichText::new(e).color(RED).size(12.5));
        }
    });
}

/// "+" centred on the bottom edge of the hovered caption row: a new caption right after it. Drawn after all rows,
/// so it stays on top of the next row; it keeps its row while the pointer is on the button itself.
fn insert_button(ui: &mut Ui, ed: &mut Editor, rows: &[(usize, egui::Rect)]) {
    let id = egui::Id::new("caplist-insert");
    let Some(ptr) = ui.input(|i| i.pointer.hover_pos()) else { return };
    if !ui.clip_rect().contains(ptr) || ed.transcribing.is_some() {
        return;
    }
    let btn = |r: egui::Rect| egui::Rect::from_center_size(egui::pos2(r.center().x, r.bottom()), Vec2::splat(20.0));
    let kept: Option<usize> = ui.data(|d| d.get_temp::<(usize, egui::Rect)>(id)).filter(|(_, b)| b.expand(2.0).contains(ptr)).map(|(i, _)| i);
    let Some(&(i, r)) = kept.and_then(|k| rows.iter().find(|x| x.0 == k)).or_else(|| rows.iter().find(|(_, r)| r.contains(ptr))) else {
        ui.data_mut(|d| d.remove::<(usize, egui::Rect)>(id));
        return;
    };
    let b = btn(r);
    ui.data_mut(|d| d.insert_temp(id, (i, b)));
    let slot = ed.slot_after_caption(i);
    let resp = ui.interact(b, id.with(i), Sense::click());
    let p = ui.painter();
    let hot = resp.hovered() && slot.is_some();
    let col = if slot.is_none() {
        FAINT
    } else if hot {
        ACCENT_HI
    } else {
        ACCENT
    };
    p.circle(b.center(), 9.0, if hot { col } else { PANEL }, Stroke::new(1.2, col));
    p.text(b.center(), Align2::CENTER_CENTER, ic::PLUS, FontId::proportional(11.0), if hot { Color32::WHITE } else { col });
    let resp = if slot.is_some() {
        resp.on_hover_text(t!("Nowy napis po tym", "New caption after this one"))
    } else {
        resp.on_hover_text(t!(
            "Brak miejsca: następny napis zaczyna się od razu. Przesuń go na osi czasu.",
            "No room: the next caption starts right away. Move it on the timeline."
        ))
    };
    if resp.clicked() && slot.is_some() {
        if let Some(c) = ed.captions.get(i) {
            let at = c.words.last().map(|w| w.end).unwrap_or(c.end);
            ed.add_caption_and_edit(at);
        }
    }
}

/// Status shown at the right end of a caption row.
enum Marker {
    /// emphasised caption (S)
    Emphasis,
    /// the model was unsure about these words
    Doubt(Vec<String>),
}

fn marker(ed: &Editor, i: usize) -> Option<Marker> {
    let c = ed.captions.get(i)?;
    let unsure: Vec<String> = c.words.iter().filter(|w| w.doubt).map(|w| w.text.clone()).collect();
    if !unsure.is_empty() {
        Some(Marker::Doubt(unsure))
    } else if c.words[0].em {
        Some(Marker::Emphasis)
    } else {
        None
    }
}

/// Right end of a row (inside its padding): the marker's place, always shown.
fn marker_rect(inner: egui::Rect) -> egui::Rect {
    egui::Rect::from_center_size(egui::pos2(inner.right() - 16.0, inner.center().y), Vec2::splat(24.0))
}

/// The trash icon's place (shown on hover): left of the marker, or in its place when there is none.
fn trash_rect(inner: egui::Rect, has_marker: bool) -> egui::Rect {
    marker_rect(inner).translate(Vec2::new(if has_marker { -26.0 } else { 0.0 }, 0.0))
}

fn caption_row(ui: &mut Ui, ed: &mut Editor, i: usize, active: bool) -> egui::Rect {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    let Some(cap) = ed.captions.get(i) else {
        return ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::hover()).0;
    };
    #[cfg(test)]
    ui.data_mut(|d| d.insert_temp(egui::Id::new(("caprow", i)), rect));
    let sel = ed.is_selected(cap);
    let em = cap.words[0].em;
    let mark = marker(ed, i);
    let seq = cap.start;
    let text = cap.text();
    let p = ui.painter().clone();
    let inner = rect.shrink2(Vec2::new(6.0, 3.0));
    let bg = if sel {
        ACCENT.gamma_multiply(0.22)
    } else if active {
        RAISED2
    } else if resp.hovered() {
        RAISED
    } else {
        Color32::TRANSPARENT
    };
    p.rect(
        inner,
        CornerRadius::same(R_SM + 2),
        bg,
        Stroke::new(
            1.0,
            if sel {
                ACCENT.gamma_multiply(0.7)
            } else if active {
                LINE2
            } else {
                Color32::TRANSPARENT
            },
        ),
        StrokeKind::Inside,
    );
    if active {
        p.rect_filled(egui::Rect::from_min_size(inner.min + Vec2::new(0.0, 8.0), Vec2::new(3.0, inner.height() - 16.0)), CornerRadius::same(2), ACCENT_HI);
    }
    p.text(
        egui::pos2(inner.left() + 12.0, inner.center().y),
        Align2::LEFT_CENTER,
        crate::util::short_time(seq),
        FontId::new(11.0, mono()),
        if active { ACCENT_HI } else { FAINT },
    );
    let tx = inner.left() + 62.0;
    // the text stops before the trash's place, so hovering never covers it
    let text_rect =
        egui::Rect::from_min_max(egui::pos2(tx, inner.top() + 4.0), egui::pos2(trash_rect(inner, mark.is_some()).left() - 4.0, inner.bottom() - 4.0));
    let color = cap.words[0].cs.as_ref().and_then(|c| c.color.as_deref()).and_then(crate::core::style::Rgb::parse).map(|c| readable(c32(c))).unwrap_or(if em {
        ACCENT_HI
    } else {
        TEXT
    });
    let editing = ed.editing.as_ref().is_some_and(|e| e.0 == i);
    if editing {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let (_, buf, orig) = ed.editing.as_mut().unwrap();
        let r = egui::TextEdit::singleline(buf)
            .font(FontId::new(14.5, medium()))
            .text_color(color)
            .frame(egui::Frame::NONE)
            .desired_width(text_rect.width())
            .ui(&mut child);
        if ed.focus_caption.take().is_some() || !r.has_focus() && r.gained_focus() {
            r.request_focus();
            if std::mem::take(&mut ed.select_all_on_focus) {
                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                    let n = buf.chars().count();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                    st.store(ui.ctx(), r.id);
                }
            }
        }
        let (buf, orig) = (buf.clone(), orig.clone());
        if r.changed() && buf.contains('|') {
            ed.editing = None;
            ed.commit_caption(i, &buf, &orig);
        } else if r.lost_focus() {
            ed.editing = None;
            ed.commit_caption(i, &buf, &orig);
        } else if !r.has_focus() && !r.gained_focus() {
            r.request_focus();
        }
    } else {
        let pc = p.with_clip_rect(text_rect);
        super::widgets::text_fit(
            &pc,
            egui::pos2(text_rect.left(), text_rect.center().y),
            Align2::LEFT_CENTER,
            &text,
            FontId::new(14.5, medium()),
            color,
            text_rect.width(),
        );
    }
    // marker: always visible, with its own explanation on hover
    if let Some(m) = &mark {
        let mr = marker_rect(inner);
        let (glyph, font, col, tip) = match m {
            Marker::Emphasis => (
                egui_phosphor::fill::STAR,
                FontId::new(13.0, egui::FontFamily::Name("fill".into())),
                ACCENT_HI,
                t!("Wyróżniony napis (S)", "Emphasised caption (S)").to_string(),
            ),
            Marker::Doubt(words) => {
                let list = words.iter().map(|w| format!("„{w}”")).collect::<Vec<_>>().join(", ");
                (
                    ic::WARNING_CIRCLE,
                    FontId::proportional(15.0),
                    AMBER,
                    tf!("Model nie był pewny: {list}. Sprawdź i popraw, jeśli trzeba.", "The model was unsure about: {list}. Check it and fix it if needed."),
                )
            }
        };
        p.text(mr.center(), Align2::CENTER_CENTER, glyph, font, col);
        ui.interact(mr, ui.id().with(("cap-mark", i)), Sense::hover()).on_hover_text(tip);
    }
    // trash: on hover (and while typing), in its own place next to the marker
    let pointer_in = ui.input(|i| i.pointer.hover_pos()).is_some_and(|q| inner.contains(q) && ui.clip_rect().contains(q));
    if pointer_in || editing {
        let tr = trash_rect(inner, mark.is_some());
        let tresp = ui.interact(tr, ui.id().with(("cap-del", i)), Sense::click());
        if tresp.hovered() {
            p.rect_filled(tr, CornerRadius::same(R_SM), RED.gamma_multiply(0.18));
        }
        p.text(tr.center(), Align2::CENTER_CENTER, ic::TRASH, FontId::proportional(14.0), if tresp.hovered() { RED } else { DIM });
        if tresp.on_hover_text(t!("Usuń napis (obraz zostaje)", "Delete caption (the video stays)")).clicked() {
            ed.delete_caption(i);
            return rect;
        }
    }
    if resp.clicked() {
        let m = ui.input(|i| i.modifiers);
        if m.shift || m.ctrl || m.command {
            ed.select_caption(i, m.shift, m.ctrl || m.command);
        } else {
            // select it (the timeline shows it too), move the playhead there and open it for typing;
            // the list itself stays where it is
            ed.select_caption(i, false, false);
            ed.sel_anchor = Some(i);
            if ed.player.is_playing() {
                ed.toggle_play();
            }
            ed.seek_seq(seq + 0.001);
            ed.edit_caption_text(i, false);
        }
    }
    if let Some((fi, _, _)) = ed.focus_caption.map(|f| (f, 0, 0)) {
        if fi == i && !editing {
            if let Some(t) = ed.captions.get(i).map(|c| c.text()) {
                ed.editing = Some((i, t.clone(), t));
            }
        }
    }
    rect
}

fn readable(c: Color32) -> Color32 {
    let l = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if l < 90.0 { super::widgets::lerp_color(c, Color32::WHITE, 0.55) } else { c }
}

#[cfg(test)]
mod tests {
    use super::Editor;
    use egui::{Event, PointerButton, Pos2, Rect, pos2, vec2};

    const W: f32 = 500.0;

    /// The real captions panel in a headless egui context (files go wherever XDG_* point).
    struct Harness {
        ctx: egui::Context,
        ed: Editor,
    }

    impl Harness {
        fn new(n: usize) -> Self {
            use crate::core::captions::Word;
            let video = std::path::PathBuf::from(std::env::var("TEST_VIDEO").unwrap());
            let mut p = crate::ui::editor::new_project("panel-test", &[video], None).unwrap();
            for k in 0..n {
                let mut w = Word { manual: true, break_after: true, ..Word::new(&format!("caption {k}"), k as f64, k as f64 + 0.9) };
                w.doubt = k == 3;
                p.words.push(w);
            }
            let ed = Editor::open(p, std::sync::Arc::new(crate::media::store::Store::new()));
            let ctx = egui::Context::default();
            crate::ui::theme::install(&ctx);
            let mut h = Harness { ctx, ed };
            h.frame(vec![]);
            h
        }
        fn frame(&mut self, events: Vec<Event>) {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(W, 900.0))), events, ..Default::default() };
            let ed = &mut self.ed;
            let mut out = self.ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| super::show(ui, ed));
            });
            out.textures_delta.clear();
        }
        /// Frames until the list stops moving (scrolling is animated), then fresh row positions.
        fn settle(&mut self) {
            let off = |h: &Self| h.ctx.data(|d| d.get_temp::<f32>(egui::Id::new("caplist-off")));
            for _ in 0..300 {
                let o = off(self);
                self.frame(vec![]);
                if o.is_some() && off(self) == o {
                    break;
                }
            }
            self.clear_rows();
            self.frame(vec![]);
        }
        fn click(&mut self, pos: Pos2) {
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
            self.frame(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
            self.settle();
        }
        fn hover(&mut self, pos: Pos2) {
            self.frame(vec![Event::PointerMoved(pos)]);
            self.settle();
        }
        fn scroll(&mut self, at: Pos2, dy: f32) {
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, dy),
                phase: egui::TouchPhase::Move,
                modifiers: Default::default(),
            }]);
            self.settle();
        }
        /// Where row `i` was drawn last (None when it is not drawn).
        fn row(&self, i: usize) -> Option<Rect> {
            self.ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("caprow", i))))
        }
        fn clear_rows(&self) {
            let n = self.ed.captions.len();
            self.ctx.data_mut(|d| (0..n).for_each(|i| d.remove::<Rect>(egui::Id::new(("caprow", i)))));
        }
        fn list_clip(&self) -> Rect {
            self.ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("caplist-clip"))).unwrap()
        }
    }

    /// Clicks the trash icon of caption rows in the real panel: deleting must never panic.
    #[test]
    #[ignore = "needs FFmpeg and TEST_VIDEO"]
    fn deleting_from_the_list_does_not_panic() {
        let mut h = Harness::new(6);
        assert_eq!(h.ed.captions.len(), 6);
        for _ in 0..6 {
            let Some(r) = (0..h.ed.captions.len()).filter_map(|i| h.row(i)).next() else { break };
            h.hover(r.center());
            let trash = super::trash_rect(r.shrink2(vec2(6.0, 3.0)), super::marker(&h.ed, 0).is_some());
            h.click(trash.center());
        }
        assert!(h.ed.captions.len() < 6, "no caption was deleted");
    }

    /// Clicking a row opens it for typing and the list does not move.
    #[test]
    #[ignore = "needs FFmpeg and TEST_VIDEO"]
    fn clicking_a_row_keeps_the_list_still() {
        let mut h = Harness::new(80);
        let clip = h.list_clip();
        h.scroll(clip.center(), -1500.0);
        for frac in [0.2, 0.5, 0.85] {
            let y = clip.top() + clip.height() * frac;
            let i = (0..80).find(|&i| h.row(i).is_some_and(|r| r.top() <= y && r.bottom() > y)).expect("a row under the pointer");
            let before = h.row(i).unwrap();
            h.click(pos2(before.left() + 120.0, before.center().y));
            h.clear_rows();
            h.settle();
            let after = h.row(i).expect("clicked row still drawn");
            assert!(h.ed.editing.as_ref().is_some_and(|e| e.0 == i), "row {i} opened for typing");
            assert!((after.top() - before.top()).abs() < 0.5, "row {i} moved from {before:?} to {after:?}");
        }
    }

    /// Selecting a caption elsewhere (the timeline) brings it to the middle of the list.
    #[test]
    #[ignore = "needs FFmpeg and TEST_VIDEO"]
    fn timeline_selection_centres_the_row() {
        let mut h = Harness::new(80);
        for i in [60, 5, 40, 79] {
            h.ed.select_caption(i, false, false);
            h.ed.scroll_to_caption = Some((i, crate::ui::editor::CaptionScroll::Center));
            h.clear_rows();
            h.settle();
            let clip = h.list_clip();
            let r = h.row(i).expect("row drawn");
            assert!(clip.contains_rect(r), "row {i} {r:?} visible in {clip:?}");
            let max_off = 80.0 * super::ROW_H - clip.height();
            let ideal = clip.center().y;
            // centred unless the list cannot scroll that far
            let can_centre = (i as f32 * super::ROW_H + super::ROW_H / 2.0 - clip.height() / 2.0) >= 0.0
                && (i as f32 * super::ROW_H + super::ROW_H / 2.0 - clip.height() / 2.0) <= max_off;
            if can_centre {
                assert!((r.center().y - ideal).abs() < 1.0, "row {i} centre {} vs {ideal}", r.center().y);
            }
        }
    }

    /// The review marker stays visible on hover and has its own tooltip spot; the trash sits next to it.
    #[test]
    #[ignore = "needs FFmpeg and TEST_VIDEO"]
    fn marker_and_trash_do_not_overlap() {
        let mut h = Harness::new(10);
        let r = h.row(3).unwrap();
        h.hover(r.center());
        let inner = r.shrink2(vec2(6.0, 3.0));
        let m = super::marker_rect(inner);
        let t = super::trash_rect(inner, true);
        assert!(super::marker(&h.ed, 3).is_some());
        assert!(!m.intersects(t), "marker {m:?} and trash {t:?} overlap");
    }
}
