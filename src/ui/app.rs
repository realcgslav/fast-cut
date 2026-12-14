//! Application: start screen (new video, recent projects), editor (panels), shortcuts, settings, notifications.

use super::editor::{Editor, Toast, Tool, list_projects, new_project};
use super::inspector;
use super::preview::PreviewState;
use super::theme::*;
use super::timeline::{TimelineState, pick_files};
use super::widgets::{Kind, button, button_ex, ic, icon_btn, kbd, muted, segmented, switch};
use crate::core::project::Project;
use crate::media::store::Store;
use egui::{Align2, Color32, CornerRadius, FontId, Key, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, Widget};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

struct NewFilm {
    files: Vec<PathBuf>,
    title: String,
    format: usize,
    error: Option<String>,
    busy: Option<crossbeam_channel::Receiver<anyhow::Result<Project>>>,
}

pub struct App {
    store: Arc<Store>,
    editor: Option<Editor>,
    preview: PreviewState,
    timeline: TimelineState,
    projects: Vec<Project>,
    new_film: NewFilm,
    settings_open: bool,
    about_open: bool,
    key_buf: String,
    confirm_delete: Option<String>,
    home_toasts: Vec<(Toast, Instant)>,
    /// diagnostics: save a window screenshot to a file after a few seconds (FASTCUT_SHOT)
    shot: Option<(PathBuf, Instant, bool)>,
    was_fullscreen: bool,
    project_settings: Option<ProjForm>,
    mouse_step: u32,
    /// frames drawn since start (the window is revealed after a few)
    frames: u32,
    hwnd: Option<isize>,
    /// time of the first frame with the interface (entry animation)
    intro: Option<f64>,
}

/// Project settings form (frame format, resolution, frame rate).
#[derive(Clone)]
struct ProjForm {
    aspect: usize,
    res: usize,
    w: u32,
    h: u32,
    fps: usize,
    file_fps: (u32, u32),
}

/// English names of the fixed labels in ASPECTS / FPS / FORMATS.
fn lbl(s: &'static str) -> &'static str {
    if crate::i18n::pl() {
        return s;
    }
    match s {
        "Własny" => "Custom",
        "Jak plik" => "Same as file",
        "9:16 rolka" => "9:16 vertical",
        "16:9 poziom" => "16:9 landscape",
        "1:1 kwadrat" => "1:1 square",
        _ => s,
    }
}

const ASPECTS: [(&str, (u32, u32)); 5] = [("9:16", (9, 16)), ("16:9", (16, 9)), ("1:1", (1, 1)), ("4:5", (4, 5)), ("Własny", (0, 0))];
/// shorter side of the frame
const RESOLUTIONS: [(&str, u32); 3] = [("HD 720p", 720), ("Full HD 1080p", 1080), ("4K 2160p", 2160)];
const FPS: [(&str, (u32, u32)); 6] = [("Jak plik", (0, 0)), ("24", (24, 1)), ("25", (25, 1)), ("30", (30, 1)), ("50", (50, 1)), ("60", (60, 1))];

fn dims(aspect: (u32, u32), short: u32) -> (u32, u32) {
    let ev = |v: f64| ((v / 2.0).round() * 2.0) as u32;
    if aspect.0 >= aspect.1 {
        (ev(short as f64 * aspect.0 as f64 / aspect.1 as f64), short)
    } else {
        (short, ev(short as f64 * aspect.1 as f64 / aspect.0 as f64))
    }
}

impl ProjForm {
    fn from(p: &Project) -> Self {
        let file_fps = p.tape.first().and_then(|m| p.media.get(m)).map(|m| (m.meta.fps_num, m.meta.fps_den)).unwrap_or((30, 1));
        let g = gcd(p.width, p.height).max(1);
        let ar = (p.width / g, p.height / g);
        let aspect = ASPECTS.iter().position(|a| a.1 == ar).unwrap_or(4);
        let short = p.width.min(p.height);
        let res = RESOLUTIONS.iter().position(|r| r.1 == short).unwrap_or(1);
        let fps = FPS.iter().position(|f| f.1 == (p.fps_num, p.fps_den)).unwrap_or(0);
        ProjForm { aspect, res, w: p.width, h: p.height, fps, file_fps }
    }
    fn size(&self) -> (u32, u32) {
        if ASPECTS[self.aspect].1 == (0, 0) { (self.w, self.h) } else { dims(ASPECTS[self.aspect].1, RESOLUTIONS[self.res].1) }
    }
    fn fps(&self) -> (u32, u32) {
        if self.fps == 0 { self.file_fps } else { FPS[self.fps].1 }
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

const FORMATS: [(&str, Option<(u32, u32)>); 4] =
    [("9:16 rolka", Some((1080, 1920))), ("16:9 poziom", Some((1920, 1080))), ("1:1 kwadrat", Some((1080, 1080))), ("Jak plik", None)];

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        if std::env::var_os("FASTCUT_TIMING").is_some() {
            println!("start: GPU gotowe po {:.0} ms", crate::START.get().map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0));
        }
        let hwnd = window_hwnd(cc);
        #[cfg(windows)]
        if let Some(h) = hwnd {
            dark_window_background(h);
        }
        install(&cc.egui_ctx);
        let store = Arc::new(Store::new());
        *store.repaint.write() = Some(cc.egui_ctx.clone());
        // detect hardware encoders in the background (the first call takes a moment)
        let ctx_hw = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            let _ = crate::media::ffmpeg::hw_encoders();
            ctx_hw.request_repaint();
        });
        App {
            store,
            editor: None,
            preview: PreviewState::default(),
            timeline: TimelineState::default(),
            projects: list_projects(),
            new_film: NewFilm { files: vec![], title: String::new(), format: 0, error: None, busy: None },
            settings_open: false,
            about_open: false,
            key_buf: crate::settings::get().elevenlabs_key,
            confirm_delete: None,
            home_toasts: vec![],
            shot: std::env::var_os("FASTCUT_SHOT").map(|p| (PathBuf::from(p), Instant::now(), false)),
            was_fullscreen: false,
            project_settings: None,
            mouse_step: 0,
            frames: 0,
            hwnd,
            intro: None,
        }
        .with_env()
    }

    fn with_env(mut self) -> Self {
        if let Ok(id) = std::env::var("FASTCUT_OPEN") {
            if let Some(p) = self.projects.iter().find(|p| p.id == id).cloned() {
                self.open(p);
                if let Some(ed) = &mut self.editor {
                    if let Ok(t) = std::env::var("FASTCUT_SEEK").map(|s| s.parse::<f64>().unwrap_or(0.0)) {
                        ed.seek_seq(t);
                    }
                    if std::env::var("FASTCUT_PROJ").is_ok() {
                        self.project_settings = Some(ProjForm::from(&ed.p));
                    }
                    if std::env::var("FASTCUT_CLIP").is_ok() {
                        ed.clip_sel.insert(0);
                    }
                    if std::env::var("FASTCUT_OVL").is_ok() {
                        if let Some(o) = ed.p.overlays.first() {
                            ed.ovl_sel.insert(o.id.clone());
                        }
                    }
                    if std::env::var("FASTCUT_SELECT").is_ok() {
                        if let Some(o) = ed.p.overlays.first() {
                            ed.ovl_sel.insert(o.id.clone());
                        }
                        ed.select_caption(1, false, false);
                    }
                }
            }
        }
        self
    }

    /// App entry: the interface emerges from the window background — title bar at once, content a moment later (about 0.4 s).
    fn intro_overlay(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let t0 = *self.intro.get_or_insert(now);
        let t = (now - t0) as f32;
        if t > 0.5 {
            return;
        }
        let ease = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            1.0 - (1.0 - x).powi(3)
        };
        let r = ctx.content_rect();
        let bar = egui::Rect::from_min_max(r.min, egui::pos2(r.max.x, r.min.y + 46.0));
        let body = egui::Rect::from_min_max(egui::pos2(r.min.x, bar.max.y), r.max);
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("wejscie")));
        for (rect, delay, dur) in [(bar, 0.0, 0.22), (body, 0.08, 0.32)] {
            let a = 1.0 - ease((t - delay) / dur);
            if a > 0.0 {
                p.rect_filled(rect, CornerRadius::ZERO, BG.gamma_multiply(a));
            }
        }
        ctx.request_repaint();
    }

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, t0, sent)) = self.shot.clone() else { return };
        ctx.request_repaint();
        if let Some((w, h)) =
            std::env::var("FASTCUT_SIZE").ok().and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?))))
        {
            if t0.elapsed().as_secs_f32() < 2.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(w, h)));
            }
        }
        // ask every 1.5 s until the screenshot arrives (the first request is sometimes lost)
        let el = t0.elapsed().as_secs_f32();
        let first = std::env::var_os("FASTCUT_SHOT_FIRST").is_some();
        if (first && !sent) || (el > 6.0 && (!sent || ((el - 6.0) % 1.5) < 0.02)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            self.shot = Some((path.clone(), t0, true));
        }
        let shot = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(img) = shot {
            let [w, h] = img.size;
            let raw: Vec<u8> = img.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b(), 255]).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                let _ = buf.save(&path);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn open(&mut self, p: Project) {
        self.preview = PreviewState::default();
        self.timeline = TimelineState::default();
        self.editor = Some(Editor::open(p, self.store.clone()));
    }

    fn close_editor(&mut self) {
        if let Some(ed) = &mut self.editor {
            ed.player.pause();
            ed.save();
        }
        self.editor = None;
        self.store.clear();
        self.projects = list_projects();
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // window background in the app colour from the very first moment
        BG.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // First frame: egui draws it twice in one pass — the first pass sets up the layout (panels, text),
        // the second paints the finished result. eframe shows the window only after this frame, so the laid-out interface is visible at once.
        // Startup: until Windows has given the window its target size (sometimes only after the first frame), we draw
        // just the background in the app colour — the interface appears once, in the first frame of the right size.
        if let Some(log) = std::env::var_os("FASTCUT_STARTLOG") {
            if self.frames < 8 || (self.frames >= 1000 && self.frames < 1003) {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
                    let _ = writeln!(
                        f,
                        "klatka {} ppp={} native={:?} content={:?} outer={:?} work={:?} settled={} t={:.0}ms",
                        self.frames,
                        ctx.pixels_per_point(),
                        ctx.input(|i| i.viewport().native_pixels_per_point),
                        ctx.content_rect().size(),
                        ctx.input(|i| i.viewport().outer_rect.map(|r| r.size())),
                        crate::WORK_AREA.get(),
                        window_settled(&ctx),
                        crate::START.get().map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0)
                    );
                }
            }
            if self.frames >= 1000 && self.frames < 1003 {
                self.frames += 1;
            }
        }
        // The first frame (eframe shows the window with it) is background only: the GPU buffer still has the size
        // from when the window was created, and the interface would be stretched in it. From the second frame the buffer has the right size.
        if self.frames < 60 && (self.frames < 2 || !window_settled(&ctx)) {
            self.frames += 1;
            ui.painter().rect_filled(ctx.content_rect(), CornerRadius::ZERO, BG);
            ctx.request_repaint();
            return;
        }
        if self.frames < 1000 {
            // the first full pass sets up the layout (panels, text), the second paints the finished result
            self.frames = 1000;
            ctx.request_discard("pierwszy układ okna");
        }
        // files dropped onto the window
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if let Some(ed) = &mut self.editor {
            ed.poll_render();
            ed.poll_transcribe();
            ed.autosave();
            // dropped onto the timeline: track and time under the cursor (DaVinci)
            let drop_pos = ctx.input(|i| i.pointer.latest_pos());
            let dropped = match drop_pos {
                Some(pos) if !dropped.is_empty() && self.timeline.drop_files(ed, pos, dropped.clone()) => vec![],
                _ => dropped,
            };
            if !dropped.is_empty() {
                let (aud, rest): (Vec<PathBuf>, Vec<PathBuf>) = dropped.into_iter().partition(|p| crate::media::ffmpeg::is_audio_path(p));
                if !aud.is_empty() {
                    ed.add_audio_files(aud);
                }
                let (img, vid): (Vec<PathBuf>, Vec<PathBuf>) = rest.into_iter().partition(|p| crate::media::ffmpeg::is_image_path(p));
                // dropped videos: to V2 with Shift, to V1 by default
                let shift = ctx.input(|i| i.modifiers.shift);
                if !vid.is_empty() {
                    if shift { ed.add_overlay_files(vid) } else { ed.add_clip_files(vid) }
                }
                if !img.is_empty() {
                    ed.add_overlay_files(img);
                }
            }
            if ed.render.is_some() || ed.transcribing.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        } else if !dropped.is_empty() {
            self.new_film.files.extend(dropped.into_iter().filter(|p| !crate::media::ffmpeg::is_image_path(p)));
            if self.new_film.title.is_empty() {
                self.new_film.title = default_title(&self.new_film.files);
            }
        }
        let fullscreen = self.editor.as_ref().is_some_and(|e| e.fullscreen);
        if !fullscreen {
            window_resize(&ctx);
            let mut go_home = false;
            egui::Panel::top("titlebar").exact_size(46.0).frame(egui::Frame::NONE.fill(FIELD).stroke(Stroke::new(1.0, LINE))).show(ui, |ui| {
                go_home = self.title_bar(ui);
            });
            if go_home {
                self.close_editor();
            }
        }
        if self.editor.is_some() {
            self.editor_ui(ui);
        } else {
            self.home_ui(ui);
        }
        if !fullscreen && !fills_work_area(&ctx) {
            // thin window border without system decorations
            let r = ctx.content_rect();
            ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("ramka"))).rect_stroke(
                r,
                CornerRadius::ZERO,
                Stroke::new(1.0, LINE2),
                StrokeKind::Inside,
            );
        }
        self.intro_overlay(&ctx);
        self.project_settings_modal(&ctx);
        self.settings_window(&ctx);
        self.about_window(&ctx);
        self.toasts(&ctx);
        self.screenshot(&ctx);
    }

    /// Diagnostics: FASTCUT_MOUSE="x1,y1;x2,y2" — after 3 s, press at the first point, move smoothly to the second, release.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        let Some((_, t0, _)) = &self.shot else { return };
        let Ok(spec) = std::env::var("FASTCUT_MOUSE") else { return };
        let pts: Vec<egui::Pos2> =
            spec.split(';').filter_map(|p| p.split_once(',').and_then(|(x, y)| Some(egui::pos2(x.parse().ok()?, y.parse().ok()?)))).collect();
        if pts.is_empty() {
            return;
        }
        let a = pts[0];
        let b = *pts.last().unwrap();
        let t = t0.elapsed().as_secs_f32() - 3.0;
        let step = self.mouse_step;
        let mods = egui::Modifiers::NONE;
        let ev = &mut raw.events;
        match step {
            0 if t > 0.0 => {
                ev.push(egui::Event::PointerMoved(a));
                if std::env::var("FASTCUT_DOUBLE").is_ok() {
                    // first click of a double click (press and release in the same frame)
                    ev.push(egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers: mods });
                    ev.push(egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: false, modifiers: mods });
                }
                self.mouse_step = 1;
            }
            1 if t > 0.1 => {
                ev.push(egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers: mods });
                self.mouse_step = 2;
            }
            2..=21 if t > 0.15 + (step - 2) as f32 * 0.03 => {
                let k = (step - 1) as f32 / 20.0;
                ev.push(egui::Event::PointerMoved(a + (b - a) * k));
                self.mouse_step += 1;
            }
            22 if (t > 1.0 || (a == b && t > 0.25)) && std::env::var("FASTCUT_HOLD").is_err() => {
                ev.push(egui::Event::PointerButton { pos: b, button: egui::PointerButton::Primary, pressed: false, modifiers: mods });
                self.mouse_step = 23;
            }
            _ => {}
        }
    }

    fn on_exit(&mut self) {
        if let Some(ed) = &mut self.editor {
            ed.p.updated = crate::util::now_secs();
            if let Ok(b) = serde_json::to_vec(&ed.p) {
                let _ = crate::util::write_atomic(&ed.path, &b);
            }
        }
    }
}

fn default_title(files: &[PathBuf]) -> String {
    files.first().and_then(|f| f.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// Link that opens in the default browser (egui's own hyperlinks need eframe's browser support, not built in).
fn web_link(ui: &mut Ui, text: &str, url: &str) {
    if ui.link(text).on_hover_text(url).clicked() {
        let _ = open::that(url);
    }
}

/// Small "BETA" pill next to the app name; a click opens About.
fn beta_badge(ui: &mut Ui) -> egui::Response {
    let font = FontId::new(9.5, bold());
    let g = ui.painter().layout_no_wrap("BETA".into(), font, ACCENT_HI);
    let size = g.size() + Vec2::new(10.0, 4.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    p.rect(
        r,
        CornerRadius::same(R_SM),
        ACCENT.gamma_multiply(if resp.hovered() { 0.28 } else { 0.16 }),
        Stroke::new(1.0, ACCENT.gamma_multiply(0.55)),
        StrokeKind::Inside,
    );
    p.galley(r.center() - g.size() / 2.0, g, ACCENT_HI);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// App mark (also the window icon): a play triangle with a diagonal cut on a red tile.
fn app_mark(ui: &mut Ui, h: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(h), Sense::hover());
    let p = ui.painter();
    let pt = |(x, y): (f32, f32)| r.min + Vec2::new(x * h, y * h);
    p.rect_filled(r, CornerRadius::same((h * 0.22) as u8), BRAND);
    p.add(egui::Shape::convex_polygon(crate::gfx::paint::MARK_PLAY.iter().map(|&q| pt(q)).collect(), Color32::WHITE, Stroke::NONE));
    let [a, b] = crate::gfx::paint::MARK_CUT;
    p.line_segment([pt(a), pt(b)], Stroke::new(h * crate::gfx::paint::MARK_CUT_W, BRAND));
}

impl App {
    // ———————————————— start screen ————————————————
    fn home_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if let Some(rx) = &self.new_film.busy {
            if let Ok(r) = rx.try_recv() {
                self.new_film.busy = None;
                match r {
                    Ok(p) => {
                        self.new_film.files.clear();
                        self.new_film.title.clear();
                        let path = super::editor::project_file(&p.id);
                        if let Ok(b) = serde_json::to_vec(&p) {
                            let _ = crate::util::write_atomic(&path, &b);
                        }
                        self.open(p);
                        return;
                    }
                    Err(e) => self.new_film.error = Some(e.to_string()),
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BG)).show(ui, |ui| {
            // background: soft accent glow
            let r = ui.max_rect();
            let p = ui.painter();
            for k in 0..14 {
                let t = k as f32 / 14.0;
                p.circle_filled(egui::pos2(r.left() + r.width() * 0.18, r.top() + 40.0), 520.0 * (1.0 - t) + 40.0, BRAND.gamma_multiply(0.006));
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let w = ui.available_width().min(1120.0);
                let pad = ((ui.available_width() - w) / 2.0).max(24.0);
                egui::Frame::NONE.inner_margin(egui::Margin { left: pad as i8, right: pad as i8, top: 34, bottom: 40 }).show(ui, |ui| {
                    self.new_film_card(ui);
                    ui.add_space(30.0);
                    self.recent(ui);
                });
            });
        });
    }

    fn new_film_card(&mut self, ui: &mut Ui) {
        egui::Frame::NONE.fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(20)).inner_margin(egui::Margin::same(26)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() * 0.5).max(320.0));
                    ui.label(RichText::new(t!("Nowy film", "New video")).font(FontId::new(T_HERO, bold())));
                    ui.add_space(4.0);
                    ui.label(muted(t!("Wybierz jeden albo kilka filmów albo przeciągnij je na okno. Ustawią się na osi w tej kolejności. Potem rozpoznajesz mowę, tniesz, poprawiasz napisy i renderujesz.", "Choose one or more videos, or drag them onto the window. They are placed on the timeline in this order. Then transcribe, cut, fix the captions and export.")));
                    ui.add_space(14.0);
                    ui.label(section_label(t!("FORMAT KADRU", "FRAME FORMAT")));
                    let names: Vec<&str> = FORMATS.iter().map(|f| lbl(f.0)).collect();
                    if let Some(i) = segmented(ui, &names, self.new_film.format) {
                        self.new_film.format = i;
                    }
                    ui.add_space(10.0);
                    ui.label(section_label(t!("TYTUŁ", "TITLE")));
                    egui::TextEdit::singleline(&mut self.new_film.title).hint_text(t!("Nazwa projektu", "Project name")).desired_width(f32::INFINITY).font(FontId::new(T_MD, medium())).margin(Vec2::new(10.0, 8.0)).ui(ui);
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if button(ui, ic::PLUS, t!("Wybierz filmy", "Choose videos"), Kind::Normal).clicked() {
                            if let Some(f) = pick_files(true) {
                                self.new_film.files.extend(f);
                                if self.new_film.title.is_empty() {
                                    self.new_film.title = default_title(&self.new_film.files);
                                }
                            }
                        }
                        let ready = !self.new_film.files.is_empty() && self.new_film.busy.is_none() && crate::media::ffmpeg::tools_ready().flatten().is_some();
                        if button_ex(ui, ic::FILM_SLATE, t!("Montuj", "Start editing"), Kind::Primary, ready, false).clicked() {
                            let files = self.new_film.files.clone();
                            let title = if self.new_film.title.trim().is_empty() { default_title(&files) } else { self.new_film.title.trim().to_string() };
                            let fmt = FORMATS[self.new_film.format].1;
                            let (tx, rx) = crossbeam_channel::bounded(1);
                            std::thread::spawn(move || {
                                let _ = tx.send(new_project(&title, &files, fmt));
                            });
                            self.new_film.error = None;
                            self.new_film.busy = Some(rx);
                        }
                        if self.new_film.busy.is_some() {
                            ui.spinner();
                        }
                    });
                    if let Some(e) = &self.new_film.error {
                        ui.label(RichText::new(e).color(RED));
                    }
                });
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    let h = 250.0;
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
                    let hover = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
                    ui.painter().rect(r, CornerRadius::same(16), if hover { ACCENT.gamma_multiply(0.12) } else { RAISED }, Stroke::new(1.5, if hover { ACCENT_HI } else { LINE2 }), StrokeKind::Inside);
                    if self.new_film.files.is_empty() {
                        ui.painter().text(r.center() - Vec2::new(0.0, 18.0), Align2::CENTER_CENTER, ic::FILM_REEL, FontId::proportional(40.0), if hover { ACCENT_HI } else { FAINT });
                        ui.painter().text(r.center() + Vec2::new(0.0, 22.0), Align2::CENTER_CENTER, t!("Upuść tu filmy albo kliknij", "Drop videos here or click"), FontId::new(T_BODY, medium()), DIM);
                        if resp.clicked() {
                            if let Some(f) = pick_files(true) {
                                self.new_film.files.extend(f);
                                if self.new_film.title.is_empty() {
                                    self.new_film.title = default_title(&self.new_film.files);
                                }
                            }
                        }
                    } else {
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(12.0)));
                        egui::ScrollArea::vertical().id_salt("newfiles").show(&mut child, |ui| {
                            let mut action: Option<(usize, i32)> = None;
                            for (i, f) in self.new_film.files.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("{}", i + 1)).font(FontId::new(T_SM, bold())).color(ACCENT_HI));
                                    ui.label(RichText::new(ic::FILM_STRIP).color(DIM));
                                    let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                                    let size = std::fs::metadata(f).map(|m| crate::util::fmt_size(m.len())).unwrap_or_default();
                                    ui.add(egui::Label::new(RichText::new(name).font(FontId::new(T_BODY, medium()))).truncate());
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if icon_btn(ui, ic::X, t!("Usuń z listy", "Remove from list"), false).clicked() {
                                            action = Some((i, 0));
                                        }
                                        if i + 1 < self.new_film.files.len() && icon_btn(ui, ic::ARROW_DOWN, t!("Niżej", "Move down"), false).clicked() {
                                            action = Some((i, 1));
                                        }
                                        if i > 0 && icon_btn(ui, ic::ARROW_UP, t!("Wyżej", "Move up"), false).clicked() {
                                            action = Some((i, -1));
                                        }
                                        ui.label(muted(size));
                                    });
                                });
                            }
                            match action {
                                Some((i, 0)) => {
                                    self.new_film.files.remove(i);
                                }
                                Some((i, d)) => self.new_film.files.swap(i, (i as i32 + d) as usize),
                                None => {}
                            }
                        });
                    }
                });
            });
        });
    }

    fn recent(&mut self, ui: &mut Ui) {
        if self.projects.is_empty() {
            return;
        }
        ui.label(RichText::new(t!("Ostatnie projekty", "Recent projects")).font(FontId::new(T_LG, bold())));
        ui.add_space(10.0);
        let cols = ((ui.available_width() + 14.0) / 274.0).floor().max(1.0) as usize;
        let w = (ui.available_width() - 14.0 * (cols as f32 - 1.0)) / cols as f32;
        let mut open: Option<Project> = None;
        let mut delete: Option<String> = None;
        egui::Grid::new("recent").spacing(Vec2::splat(14.0)).show(ui, |ui| {
            for (i, p) in self.projects.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 112.0), Sense::click());
                // pointer anywhere over the card, also over its trash icon (which then is the hovered widget)
                let hov = resp.contains_pointer();
                let pa = ui.painter();
                pa.rect(
                    r,
                    CornerRadius::same(16),
                    if hov { RAISED2 } else { PANEL },
                    Stroke::new(1.0, if hov { ACCENT.gamma_multiply(0.7) } else { LINE }),
                    StrokeKind::Inside,
                );
                // frame thumbnail
                let fr = if p.width > p.height {
                    Vec2::new(64.0, 36.0)
                } else if p.width == p.height {
                    Vec2::new(46.0, 46.0)
                } else {
                    Vec2::new(34.0, 60.0)
                };
                let tr = egui::Rect::from_center_size(egui::pos2(r.left() + 46.0, r.center().y), fr);
                pa.rect_filled(tr, CornerRadius::same(6), BRAND.gamma_multiply(0.45));
                pa.text(tr.center(), Align2::CENTER_CENTER, ic::PLAY, FontId::proportional(16.0), Color32::WHITE);
                let x = r.left() + 92.0;
                let name = pa.layout(p.name.clone(), FontId::new(T_MD, bold()), TEXT, r.right() - x - 14.0);
                pa.galley(egui::pos2(x, r.top() + 18.0), name, TEXT);
                let dur = p.clips.iter().map(|c| c.end - c.start).sum::<f64>();
                pa.text(
                    egui::pos2(x, r.bottom() - 36.0),
                    Align2::LEFT_CENTER,
                    format!(
                        "{} · {}×{} · {} {}",
                        crate::util::short_time(dur),
                        p.width,
                        p.height,
                        p.tape.len(),
                        if crate::i18n::pl() {
                            crate::util::plural(p.tape.len(), "plik", "pliki", "plików")
                        } else if p.tape.len() == 1 {
                            "file"
                        } else {
                            "files"
                        }
                    ),
                    FontId::new(T_SM, medium()),
                    DIM,
                );
                pa.text(egui::pos2(x, r.bottom() - 18.0), Align2::LEFT_CENTER, ago(p.updated), FontId::new(T_XS, egui::FontFamily::Proportional), FAINT);
                if hov {
                    let dr = egui::Rect::from_min_size(egui::pos2(r.right() - 36.0, r.top() + 8.0), Vec2::splat(28.0));
                    let dresp = ui.interact(dr, ui.id().with(("del", i)), Sense::click());
                    if dresp.hovered() {
                        pa.rect_filled(dr, CornerRadius::same(R_SM), RED.gamma_multiply(0.18));
                    }
                    pa.text(dr.center(), Align2::CENTER_CENTER, ic::TRASH, FontId::proportional(15.0), if dresp.hovered() { RED } else { DIM });
                    if dresp.on_hover_text(t!("Usuń projekt", "Delete project")).clicked() {
                        delete = Some(p.id.clone());
                    }
                }
                if resp.clicked() && delete.is_none() {
                    open = Some(p.clone());
                }
                if (i + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
        if let Some(id) = delete {
            self.confirm_delete = Some(id);
        }
        if let Some(id) = self.confirm_delete.clone() {
            let name = self.projects.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
            let m = egui::Modal::new(egui::Id::new("confirm-del")).show(ui.ctx(), |ui| {
                ui.set_width(360.0);
                ui.label(RichText::new(t!("Usunąć projekt?", "Delete project?")).font(FontId::new(T_LG, bold())));
                ui.label(muted(tf!(
                    "„{name}” zniknie z listy. Pliki filmów na dysku zostają.",
                    "“{name}” will be removed from the list. Video files on disk are kept."
                )));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if button(ui, ic::TRASH, t!("Usuń", "Delete"), Kind::Danger).clicked() {
                        let _ = std::fs::remove_file(super::editor::project_file(&id));
                        self.projects.retain(|p| p.id != id);
                        self.confirm_delete = None;
                    }
                    if button(ui, "", t!("Anuluj", "Cancel"), Kind::Ghost).clicked() {
                        self.confirm_delete = None;
                    }
                });
            });
            if m.should_close() {
                self.confirm_delete = None;
            }
        }
        if let Some(p) = open {
            self.open(p);
        }
    }

    // ———————————————— editor ————————————————
    fn editor_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.shortcuts(&ctx);
        let Some(ed) = self.editor.as_mut() else { return };
        if ed.player.is_playing() {
            ctx.request_repaint();
        } else if !ed.looping {
            // playback ended: playhead where the audio stopped
            let p = ed.player.position();
            if (p - ed.head).abs() > 1e-6 && p > 0.0 && ed.head < p {
                ed.head = p.min(ed.map.duration);
            }
        }
        if ed.fullscreen != self.was_fullscreen {
            self.was_fullscreen = ed.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(ed.fullscreen));
        }
        if ed.fullscreen {
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ui, |ui| {
                self.preview.show(ui, ed);
            });
        } else {
            let panel_frame = egui::Frame::NONE.fill(PANEL).inner_margin(egui::Margin::same(6));
            egui::Panel::bottom("timeline")
                .resizable(true)
                .default_size(340.0)
                .size_range(200.0..=640.0)
                .frame(egui::Frame::NONE.fill(PANEL).stroke(Stroke::new(1.0, LINE)))
                .show(ui, |ui| {
                    self.timeline.show(ui, ed);
                });
            egui::Panel::left("captions").resizable(true).default_size(330.0).size_range(240.0..=560.0).frame(panel_frame).show(ui, |ui| {
                super::captions_panel::show(ui, ed);
            });
            egui::Panel::right("inspector").resizable(true).default_size(318.0).size_range(260.0..=480.0).frame(panel_frame).show(ui, |ui| {
                inspector::show(ui, ed);
            });
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BG)).show(ui, |ui| {
                self.preview.show(ui, ed);
            });
            if ed.show_shortcuts {
                shortcuts_modal(&ctx, ed);
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let Some(ed) = self.editor.as_mut() else { return };
        let typing = ctx.memory(|m| m.focused().is_some()) && ed.editing.is_some() || ctx.egui_wants_keyboard_input();
        let (pressed, m) = ctx.input(|i| (i.events.clone(), i.modifiers));
        let ctrl = m.command || m.ctrl;
        for e in pressed {
            match e {
                egui::Event::Key { key, pressed: true, repeat, .. } => {
                    if typing {
                        if key == Key::Escape {
                            ed.editing = None;
                            ctx.memory_mut(|m| m.request_focus(egui::Id::NULL));
                        }
                        continue;
                    }
                    match key {
                        Key::Space if !repeat => ed.toggle_play(),
                        Key::ArrowLeft => {
                            if m.shift {
                                ed.step(-1.0)
                            } else {
                                ed.step_frame(-1.0)
                            }
                        }
                        Key::ArrowRight => {
                            if m.shift {
                                ed.step(1.0)
                            } else {
                                ed.step_frame(1.0)
                            }
                        }
                        Key::ArrowUp => ed.jump_caption(-1),
                        Key::ArrowDown => ed.jump_caption(1),
                        Key::Enter => {
                            if let Some(i) = ed.caption_under_head() {
                                ed.edit_caption_text(i, false);
                                ed.scroll_to_caption = Some((i, super::editor::CaptionScroll::Reveal));
                            }
                        }
                        Key::Escape => {
                            if ed.fullscreen {
                                ed.fullscreen = false;
                            } else if ed.show_shortcuts {
                                ed.show_shortcuts = false;
                            } else {
                                ed.clear_selection();
                            }
                        }
                        Key::A if ctrl => ed.select_all(),
                        Key::S if ctrl => {
                            ed.save();
                            ed.toast(t!("Zapisano.", "Saved."));
                        }
                        Key::S => ed.toggle_emphasis(),
                        Key::Z if ctrl => ed.undo(m.shift),
                        Key::Y if ctrl => ed.undo(true),
                        Key::Z if m.shift => {
                            let w = self.preview.frame_rect.width().max(600.0);
                            let _ = w;
                            self.timeline.fit(ctx.content_rect().width() - 700.0, ed.map.duration);
                        }
                        Key::F if ctrl => ed.find_open = !ed.find_open,
                        Key::F => ed.fullscreen = !ed.fullscreen,
                        Key::V => ed.tool = Tool::Select,
                        Key::B => ed.tool = Tool::Blade,
                        Key::C if !ctrl => ed.split_at_playhead(),
                        Key::T if !ctrl => {
                            let h = ed.head;
                            ed.add_caption_and_edit(h);
                        }
                        Key::Q => ed.trim_to_playhead(true),
                        Key::W => ed.trim_to_playhead(false),
                        Key::Delete | Key::Backspace => ed.delete_selected(),
                        Key::N => {
                            ed.snap = !ed.snap;
                            let v = ed.snap;
                            crate::settings::update(|s| s.snap = v);
                        }
                        Key::L => ed.toggle_loop(),
                        Key::R => {
                            let r = crate::settings::get().rulers;
                            crate::settings::update(|s| s.rulers = !r);
                        }
                        Key::Home => ed.seek_seq(0.0),
                        Key::End => {
                            let d = ed.map.duration;
                            ed.seek_seq(d);
                        }
                        Key::Questionmark | Key::Slash => ed.show_shortcuts = !ed.show_shortcuts,
                        Key::Plus | Key::Equals => self.timeline.zoom_around_head(ed, 1.5),
                        Key::Minus => self.timeline.zoom_around_head(ed, 1.0 / 1.5),
                        _ => {}
                    }
                }
                egui::Event::Text(t) if !typing && t == "?" => ed.show_shortcuts = !ed.show_shortcuts,
                _ => {}
            }
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        egui::Window::new(RichText::new(tf!("{}  Ustawienia", "{}  Settings", ic::GEAR_SIX)).font(FontId::new(T_MD, bold())))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .title_bar(true)
            .frame(
                egui::Frame::NONE
                    .fill(RAISED)
                    .stroke(Stroke::new(1.0, LINE2))
                    .corner_radius(CornerRadius::same(R_LG))
                    .inner_margin(egui::Margin::same(20))
                    .shadow(egui::epaint::Shadow { offset: [0, 16], blur: 48, spread: 0, color: Color32::from_black_alpha(160) }),
            )
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(section_label(t!("JĘZYK", "LANGUAGE")));
                ui.horizontal(|ui| {
                    ui.add_sized([70.0, CTRL_H], egui::Label::new(RichText::new(t!("Język", "Language")).color(DIM)));
                    let cur = crate::settings::get().language;
                    let opts: [(&str, &str); 3] = [("", t!("Systemowy", "System")), ("pl", "Polski"), ("en", "English")];
                    let sel = opts.iter().find(|o| o.0 == cur).map(|o| o.1).unwrap_or(opts[0].1);
                    egui::ComboBox::from_id_salt("ui-language").selected_text(sel).width(200.0).show_ui(ui, |ui| {
                        for (v, label) in opts {
                            if ui.selectable_label(cur == v, label).clicked() && cur != v {
                                crate::settings::update(|s| s.language = v.to_string());
                                crate::i18n::apply(v);
                            }
                        }
                    });
                });
                ui.add_space(10.0);
                ui.label(section_label(t!("ROZPOZNAWANIE MOWY", "TRANSCRIPTION")));
                ui.label(muted(t!(
                    "Klucz API ElevenLabs (Scribe v3). Zostaje tylko na tym komputerze.",
                    "ElevenLabs API key (Scribe v3). Stored only on this computer."
                )));
                ui.horizontal(|ui| {
                    egui::TextEdit::singleline(&mut self.key_buf).password(true).hint_text("sk_…").desired_width(300.0).ui(ui);
                    if button(ui, ic::CHECK, t!("Zapisz", "Save"), Kind::Primary).clicked() {
                        let k = self.key_buf.trim().to_string();
                        crate::settings::update(|s| s.elevenlabs_key = k);
                        self.home_toasts.push((Toast::Info(t!("Zapisano klucz.", "Key saved.").into()), Instant::now()));
                    }
                });
                ui.add_space(10.0);
                ui.label(section_label(t!("OPRAWA", "BRANDING")));
                ui.label(muted(t!(
                    "Własne logo i tyłówka. W projekcie włączasz je w Inspektorze → Oprawa.",
                    "Your own logo and end card. Turn them on per project in Inspector → Branding."
                )));
                let st = crate::settings::get();
                let file_row = |ui: &mut Ui, label: &str, cur: &Option<PathBuf>, filters: &[&str], set: &dyn Fn(Option<PathBuf>)| {
                    ui.horizontal(|ui| {
                        ui.add_sized([70.0, CTRL_H], egui::Label::new(RichText::new(label).color(DIM)));
                        let name = cur
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| t!("brak pliku", "no file").into());
                        ui.add_sized([200.0, CTRL_H], egui::Label::new(RichText::new(name).color(if cur.is_some() { TEXT } else { FAINT })).truncate());
                        if button(ui, ic::FOLDER_OPEN, t!("Wybierz", "Choose"), Kind::Normal).clicked() {
                            if let Some(f) = rfd::FileDialog::new().add_filter(label, filters).pick_file() {
                                set(Some(f));
                            }
                        }
                        if cur.is_some() && icon_btn(ui, ic::X, t!("Usuń", "Remove"), false).clicked() {
                            set(None);
                        }
                    });
                };
                file_row(ui, "Logo", &st.logo_path, &["png", "jpg", "jpeg", "webp"], &|p| crate::settings::update(|s| s.logo_path = p));
                if st.logo_path.is_some() {
                    ui.horizontal(|ui| {
                        ui.add_sized([70.0, CTRL_H], egui::Label::new(RichText::new(t!("Pozycja", "Position")).color(DIM)));
                        egui::ComboBox::from_id_salt("logopos-set").selected_text(st.logo_pos.label()).width(200.0).show_ui(ui, |ui| {
                            for p in crate::core::style::LogoPos::ALL {
                                if ui.selectable_label(st.logo_pos == p, p.label()).clicked() {
                                    crate::settings::update(|s| s.logo_pos = p);
                                }
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.add_sized([70.0, CTRL_H], egui::Label::new(RichText::new(t!("Rozmiar", "Size")).color(DIM)));
                        let mut v = st.logo_size * 100.0;
                        if super::widgets::slider(ui, &mut v, 4.0..=40.0, 1.0, |v| format!("{v:.0}%")).0 {
                            crate::settings::update(|s| s.logo_size = v / 100.0);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add_sized([70.0, CTRL_H], egui::Label::new(RichText::new(t!("Krycie", "Opacity")).color(DIM)));
                        let mut v = st.logo_opacity * 100.0;
                        if super::widgets::slider(ui, &mut v, 10.0..=100.0, 1.0, |v| format!("{v:.0}%")).0 {
                            crate::settings::update(|s| s.logo_opacity = v / 100.0);
                        }
                    });
                }
                file_row(ui, t!("Tyłówka", "End card"), &st.outro_path, &["mp4", "mov", "mkv", "webm"], &|p| crate::settings::update(|s| s.outro_path = p));
                ui.add_space(10.0);
                ui.label(section_label("FFMPEG"));
                match crate::media::ffmpeg::tools_ready() {
                    None => {
                        ui.label(muted(t!("Przygotowuję FFmpeg…", "Preparing FFmpeg…")));
                    }
                    Some(Some(t)) => {
                        ui.label(muted(t.ffmpeg.display().to_string()));
                    }
                    Some(None) => {
                        ui.label(
                            RichText::new(tf!(
                                "Nie znaleziono FFmpeg. Zainstaluj: {} i uruchom ponownie, albo wskaż folder z {}.",
                                "FFmpeg not found. Install it ({}) and restart, or choose the folder containing {}.",
                                crate::media::ffmpeg::INSTALL_HINT,
                                crate::media::ffmpeg::exe("ffmpeg")
                            ))
                            .color(RED),
                        );
                        if button(ui, ic::FOLDER_OPEN, t!("Wskaż folder", "Choose folder"), Kind::Normal).clicked() {
                            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                crate::settings::update(|s| s.ffmpeg_dir = Some(d));
                                self.home_toasts.push((Toast::Info(t!("Uruchom aplikację ponownie.", "Restart the app.").into()), Instant::now()));
                            }
                        }
                    }
                }
                let hw = crate::media::ffmpeg::hw_encoders_ready().cloned().unwrap_or_default();
                ui.label(muted(if hw.is_empty() {
                    t!("Kodery sprzętowe: brak (render na procesorze).", "Hardware encoders: none (CPU export).").to_string()
                } else {
                    tf!("Kodery sprzętowe: {}", "Hardware encoders: {}", hw.join(", "))
                }));
                ui.horizontal(|ui| {
                    let mut v = crate::settings::get().hw_decode;
                    if switch(ui, &mut v).changed() {
                        crate::settings::update(|s| s.hw_decode = v);
                    }
                    ui.label(if cfg!(windows) {
                        t!("Dekodowanie sprzętowe (D3D11 / QSV)", "Hardware decoding (D3D11 / QSV)")
                    } else {
                        t!("Dekodowanie sprzętowe (VAAPI / CUDA)", "Hardware decoding (VAAPI / CUDA)")
                    });
                });
                ui.add_space(10.0);
                ui.label(section_label(t!("PAMIĘĆ PODRĘCZNA", "CACHE")));
                let dir = crate::settings::cache_dir();
                ui.label(muted(format!("{} · {}", dir.display(), crate::util::fmt_size(dir_size(&dir)))));
                ui.horizontal(|ui| {
                    if button(ui, ic::FOLDER_OPEN, t!("Otwórz", "Open"), Kind::Ghost).clicked() {
                        let _ = open::that(&dir);
                    }
                    if self.editor.is_none() && button(ui, ic::BROOM, t!("Wyczyść podglądy", "Clear previews"), Kind::Ghost).clicked() {
                        let _ = std::fs::remove_dir_all(&dir);
                        let _ = std::fs::create_dir_all(&dir);
                    }
                });
                ui.add_space(10.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(muted(format!("Fast Cut {} beta · JLD Group Łukasz Dudzic", env!("CARGO_PKG_VERSION"))));
                    if button(ui, ic::INFO, t!("O programie", "About"), Kind::Ghost).clicked() {
                        self.about_open = true;
                    }
                });
            });
        if !open {
            self.settings_open = false;
        }
    }

    /// About: version, who makes it, links, licences.
    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let m = egui::Modal::new(egui::Id::new("about")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                app_mark(ui, 40.0);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Fast Cut").font(FontId::new(T_LG, bold())).color(TEXT));
                        beta_badge(ui);
                    });
                    ui.label(muted(tf!("Wersja {}", "Version {}", env!("CARGO_PKG_VERSION"))));
                });
            });
            ui.add_space(6.0);
            ui.label(t!(
                "Szybki montaż krótkich filmów z napisami słowo po słowie: tniesz, poprawiasz napisy i eksportujesz gotowe pod Reels, TikToka i Shorts.",
                "Fast editing of short videos with word-by-word captions: cut, fix the captions and export ready for Reels, TikTok and Shorts."
            ));
            ui.label(muted(t!(
                "To wersja beta: program jest wciąż rozwijany i może mieć błędy.",
                "This is a beta: the app is still in development and may have bugs."
            )));
            ui.add_space(8.0);
            ui.label(RichText::new("© 2026 JLD Group Łukasz Dudzic").color(TEXT));
            ui.horizontal(|ui| {
                web_link(ui, "jldgroup.pl", "https://jldgroup.pl");
                ui.label(RichText::new("·").color(FAINT));
                web_link(ui, "lukaszdudzic.pl", "https://lukaszdudzic.pl");
                ui.label(RichText::new("·").color(FAINT));
                web_link(ui, "GitHub", env!("CARGO_PKG_REPOSITORY"));
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new(t!(
                    "Licencja MIT. Wbudowany FFmpeg: GPL v3. Kroje pisma: SIL Open Font License.",
                    "MIT License. Built-in FFmpeg: GPL v3. Typefaces: SIL Open Font License."
                ))
                .size(T_XS)
                .color(FAINT),
            );
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, "", t!("Zamknij", "Close"), Kind::Normal).clicked() {
                    self.about_open = false;
                }
            });
        });
        if m.should_close() {
            self.about_open = false;
        }
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        let mut list: Vec<(Toast, Instant)> = std::mem::take(&mut self.home_toasts);
        if let Some(ed) = &mut self.editor {
            list.extend(std::mem::take(&mut ed.toasts));
        }
        let id = egui::Id::new("toasts");
        let mut all: Vec<(bool, String, f64)> = ctx.data_mut(|d| d.get_temp(id)).unwrap_or_default();
        let now = ctx.input(|i| i.time);
        for (t, _) in list {
            match t {
                Toast::Info(s) => all.push((false, s, now)),
                Toast::Error(s) => all.push((true, s, now)),
            }
        }
        all.retain(|(err, _, t0)| now - t0 < if *err { 6.0 } else { 3.2 });
        if all.len() > 4 {
            all.drain(..all.len() - 4);
        }
        if !all.is_empty() {
            let screen = ctx.content_rect();
            let mut y = screen.bottom() - 24.0;
            for (k, (err, s, t0)) in all.iter().enumerate().rev() {
                let age = (now - t0) as f32;
                let a = (age / 0.15).min(1.0);
                egui::Area::new(egui::Id::new(("toast", k, (*t0 * 1000.0) as i64)))
                    .order(egui::Order::Tooltip)
                    .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -(screen.bottom() - y) - (1.0 - a) * 12.0))
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::NONE
                            .fill(if *err { Color32::from_rgb(0x3A, 0x18, 0x18) } else { RAISED2 })
                            .stroke(Stroke::new(1.0, if *err { RED } else { LINE2 }))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(120) })
                            .show(ui, |ui| {
                                ui.set_max_width(520.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(if *err { ic::WARNING_CIRCLE } else { ic::CHECK_CIRCLE })
                                            .color(if *err { RED } else { GREEN })
                                            .size(T_MD),
                                    );
                                    ui.label(RichText::new(s).color(TEXT));
                                });
                            });
                    });
                y -= 52.0;
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        ctx.data_mut(|d| d.insert_temp(id, all));
    }
}

/// Window background in the app colour (Windows paints it before the GPU delivers the first frame; winit
/// leaves the window class without a background, so the system showed white). Plus a dark border and title bar in DWM dark mode.
#[cfg(windows)]
fn dark_window_background(hwnd: isize) {
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateSolidBrush(color: u32) -> isize;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetClassLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
        fn InvalidateRect(hwnd: isize, rect: *const std::ffi::c_void, erase: i32) -> i32;
    }
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const std::ffi::c_void, size: u32) -> i32;
    }
    let bg = BG;
    let colorref = bg.r() as u32 | (bg.g() as u32) << 8 | (bg.b() as u32) << 16;
    unsafe {
        let brush = CreateSolidBrush(colorref);
        SetClassLongPtrW(hwnd, -10, brush); // GCLP_HBRBACKGROUND
        let dark: i32 = 1;
        DwmSetWindowAttribute(hwnd, 20, &dark as *const i32 as *const _, 4); // DWMWA_USE_IMMERSIVE_DARK_MODE
        InvalidateRect(hwnd, std::ptr::null(), 1);
    }
}

fn window_hwnd(h: &impl raw_window_handle::HasWindowHandle) -> Option<isize> {
    match h.window_handle().ok()?.as_raw() {
        raw_window_handle::RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
        _ => None,
    }
}

fn dir_size(d: &std::path::Path) -> u64 {
    std::fs::read_dir(d)
        .map(|rd| rd.flatten().map(|e| if e.path().is_dir() { dir_size(&e.path()) } else { e.metadata().map(|m| m.len()).unwrap_or(0) }).sum())
        .unwrap_or(0)
}

fn pill(ui: &mut Ui, text: &str, col: Color32) {
    let g = ui.painter().layout_no_wrap(text.to_string(), FontId::new(T_SM, medium()), col);
    let (r, _) = ui.allocate_exact_size(g.size() + Vec2::new(20.0, 10.0), Sense::hover());
    ui.painter().rect(r, CornerRadius::same(20), col.gamma_multiply(0.12), Stroke::new(1.0, col.gamma_multiply(0.5)), StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, col);
}

fn ago(t: u64) -> String {
    let d = crate::util::now_secs().saturating_sub(t);
    match d {
        0..=59 => t!("przed chwilą", "just now").into(),
        60..=3599 => tf!("{} min temu", "{} min ago", d / 60),
        3600..=86399 => tf!("{} godz. temu", "{} h ago", d / 3600),
        _ => tf!("{} dni temu", "{} days ago", d / 86400),
    }
}

/// Whether the window already has its startup size (the screen work area).
fn window_settled(ctx: &egui::Context) -> bool {
    if std::env::var_os("FASTCUT_SIZE").is_some() {
        return true;
    }
    let Some((_, size)) = crate::WORK_AREA.get() else { return true };
    let r = ctx.content_rect();
    (r.width() - size[0]).abs() < 4.0 && (r.height() - size[1]).abs() < 4.0
}

/// Whether the window fills the screen work area (our equivalent of "maximised", without the system animation).
fn fills_work_area(ctx: &egui::Context) -> bool {
    let (os_max, outer) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().outer_rect));
    if os_max {
        return true;
    }
    match (crate::WORK_AREA.get(), outer) {
        (Some((pos, size)), Some(r)) => {
            (r.left() - pos[0]).abs() < 2.0 && (r.top() - pos[1]).abs() < 2.0 && (r.width() - size[0]).abs() < 2.0 && (r.height() - size[1]).abs() < 2.0
        }
        _ => false,
    }
}

/// Toggles between the full work area and a normal window in the centre.
fn toggle_full(ctx: &egui::Context, full: bool) {
    let Some((pos, size)) = crate::WORK_AREA.get().copied() else {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!full));
        return;
    };
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
    }
    if full {
        let w = (size[0] * 0.78).max(1100.0).min(size[0]);
        let h = (size[1] * 0.82).max(680.0).min(size[1]);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(w, h)));
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(pos[0] + (size[0] - w) / 2.0, pos[1] + (size[1] - h) / 2.0)));
    } else {
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(pos[0], pos[1])));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(size[0], size[1])));
    }
}

/// Resizing the borderless window: edges and corners (6 px).
fn window_resize(ctx: &egui::Context) {
    use egui::viewport::ResizeDirection as D;
    if fills_work_area(ctx) {
        return;
    }
    let r = ctx.content_rect();
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let m = 6.0;
    let (l, rt, t, b) = (p.x - r.left() < m, r.right() - p.x < m, p.y - r.top() < m, r.bottom() - p.y < m);
    let dir = match (l, rt, t, b) {
        (true, _, true, _) => Some(D::NorthWest),
        (_, true, true, _) => Some(D::NorthEast),
        (true, _, _, true) => Some(D::SouthWest),
        (_, true, _, true) => Some(D::SouthEast),
        (true, ..) => Some(D::West),
        (_, true, ..) => Some(D::East),
        (_, _, true, _) => Some(D::North),
        (_, _, _, true) => Some(D::South),
        _ => None,
    };
    let Some(dir) = dir else { return };
    ctx.set_cursor_icon(match dir {
        D::North | D::South => egui::CursorIcon::ResizeVertical,
        D::East | D::West => egui::CursorIcon::ResizeHorizontal,
        D::NorthWest | D::SouthEast => egui::CursorIcon::ResizeNwSe,
        D::NorthEast | D::SouthWest => egui::CursorIcon::ResizeNeSw,
    });
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

/// Window button (minimise, maximise, close).
fn window_btn(ui: &mut Ui, icon: &str, tip: &str, danger: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(46.0, 46.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::ZERO, if danger { Color32::from_rgb(0xE8, 0x11, 0x23) } else { RAISED2 });
    }
    ui.painter().text(r.center(), Align2::CENTER_CENTER, icon, FontId::proportional(15.0), if resp.hovered() { Color32::WHITE } else { DIM });
    resp.on_hover_text(tip)
}

impl App {
    /// App title bar (instead of the system one): mark, project, tools, window buttons. Returns true = back to the project list.
    fn title_bar(&mut self, ui: &mut Ui) -> bool {
        let ctx = ui.ctx().clone();
        let rect = ui.max_rect();
        // drag the window by the empty parts of the title bar (registered before the controls)
        let drag = ui.interact(rect, ui.id().with("titlebar-drag"), Sense::click_and_drag());
        let maximized = fills_work_area(&ctx);
        if drag.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            toggle_full(&ctx, maximized);
        }
        let mut home = false;
        let narrow = rect.width() < 1380.0;
        let compact = rect.width() < 1180.0;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(8.0);
        if self.editor.is_some() && icon_btn(ui, ic::CARET_LEFT, t!("Wszystkie projekty", "All projects"), false).clicked() {
            home = true;
        }
        ui.add_space(4.0);
        app_mark(ui, 17.0);
        ui.label(RichText::new("Fast Cut").font(FontId::new(T_BODY, bold())).color(if self.editor.is_some() { DIM } else { TEXT }));
        if beta_badge(ui).on_hover_text(t!("O programie", "About")).clicked() {
            self.about_open = true;
        }
        if let Some(ed) = &mut self.editor {
            ui.label(RichText::new("/").color(FAINT));
            let r = egui::TextEdit::singleline(&mut ed.p.name)
                .font(FontId::new(T_BODY, bold()))
                .text_color(TEXT)
                .frame(egui::Frame::NONE)
                .clip_text(true)
                .desired_width(if compact {
                    110.0
                } else if narrow {
                    160.0
                } else {
                    220.0
                })
                .ui(ui);
            if r.changed() {
                ed.touch();
            }
            let (icon, word, col) = if ed.dirty { (ic::CIRCLE_NOTCH, t!("zapisuję", "saving"), DIM) } else { (ic::CHECK, t!("zapisano", "saved"), FAINT) };
            let txt = if narrow { icon.to_string() } else { format!("{icon} {word}") };
            ui.label(RichText::new(txt).size(T_XS).color(col)).on_hover_text(word);
            ui.add_space(6.0);
            // project format: a click opens the project settings
            let fps_s = format!("{:.2}", ed.fps()).trim_end_matches('0').trim_end_matches('.').replace('.', t!(",", "."));
            let chip = if compact {
                format!("{}  {}×{}", ic::FRAME_CORNERS, ed.p.width, ed.p.height)
            } else {
                tf!("{}  {}×{} · {} kl./s", "{}  {}×{} · {} fps", ic::FRAME_CORNERS, ed.p.width, ed.p.height, fps_s)
            };
            if button(ui, "", &chip, Kind::Normal)
                .on_hover_text(t!("Ustawienia projektu: kadr, rozdzielczość, klatkaż", "Project settings: frame, resolution, frame rate"))
                .clicked()
            {
                self.project_settings = Some(ProjForm::from(&ed.p));
            }
        } else {
            let hw = crate::media::ffmpeg::hw_encoders_ready().cloned().unwrap_or_default();
            ui.add_space(10.0);
            if !hw.is_empty() {
                pill(
                    ui,
                    &format!(
                        "{} GPU: {}",
                        ic::LIGHTNING,
                        hw.iter()
                            .map(|e| e.split('_').next_back().unwrap_or("").to_uppercase())
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    GREEN,
                );
            }
            match crate::media::ffmpeg::tools_ready() {
                None => {
                    ui.label(muted(t!("Przygotowuję FFmpeg…", "Preparing FFmpeg…")));
                }
                Some(None) => {
                    pill(ui, &tf!("{} Brak FFmpeg", "{} No FFmpeg", ic::WARNING), RED);
                }
                Some(Some(_)) => {}
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if window_btn(ui, ic::X, t!("Zamknij", "Close"), true).clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if window_btn(
                ui,
                if maximized { ic::CORNERS_IN } else { ic::SQUARE },
                if maximized { t!("Przywróć", "Restore") } else { t!("Maksymalizuj", "Maximize") },
                false,
            )
            .clicked()
            {
                toggle_full(&ctx, maximized);
            }
            if window_btn(ui, ic::MINUS, t!("Minimalizuj", "Minimize"), false).clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            ui.add_space(10.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(ed) = &mut self.editor {
                render_controls(ui, ed, narrow);
                ui.add_space(4.0);
            }
            if icon_btn(ui, ic::GEAR_SIX, t!("Ustawienia aplikacji", "App settings"), self.settings_open).clicked() {
                self.settings_open = true;
            }
            // Help: keyboard shortcuts (in the editor) and About, on every screen
            let help = icon_btn(ui, ic::QUESTION, t!("Pomoc", "Help"), self.about_open || self.editor.as_ref().is_some_and(|e| e.show_shortcuts));
            egui::Popup::menu(&help).show(|ui| {
                ui.set_min_width(200.0);
                if let Some(ed) = &mut self.editor {
                    if ui.button(format!("{}  {}", ic::KEYBOARD, t!("Skróty klawiszowe   ?", "Keyboard shortcuts   ?"))).clicked() {
                        ed.show_shortcuts = true;
                    }
                }
                if ui.button(format!("{}  {}", ic::INFO, t!("O programie", "About Fast Cut"))).clicked() {
                    self.about_open = true;
                }
            });
        });
        home
    }

    fn project_settings_modal(&mut self, ctx: &egui::Context) {
        let (Some(form), Some(ed)) = (self.project_settings.as_mut(), self.editor.as_mut()) else { return };
        let mut close = false;
        let m = egui::Modal::new(egui::Id::new("proj-settings"))
            .frame(egui::Frame::NONE.fill(RAISED).stroke(Stroke::new(1.0, LINE2)).corner_radius(CornerRadius::same(R_LG)).inner_margin(egui::Margin::same(22)))
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t!("Ustawienia projektu", "Project settings")).font(FontId::new(T_LG, bold())));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_btn(ui, ic::X, t!("Zamknij", "Close"), false).clicked() {
                            close = true;
                        }
                    });
                });
                ui.label(muted(t!(
                    "Kadr i klatkaż możesz zmienić w każdej chwili. Klipy, wstawki i napisy dopasują się do nowego kadru.",
                    "You can change the frame and frame rate at any time. Clips, overlays and captions adapt to the new frame."
                )));
                ui.add_space(12.0);
                ui.label(section_label(t!("PROPORCJE KADRU", "ASPECT RATIO")));
                let names: Vec<&str> = ASPECTS.iter().map(|a| lbl(a.0)).collect();
                if let Some(i) = segmented(ui, &names, form.aspect) {
                    form.aspect = i;
                }
                ui.add_space(8.0);
                let (w, h) = form.size();
                if ASPECTS[form.aspect].1 == (0, 0) {
                    ui.label(section_label(t!("ROZMIAR (PX)", "SIZE (PX)")));
                    ui.horizontal(|ui| {
                        super::widgets::number(ui, 120.0, egui::DragValue::new(&mut form.w).range(240..=4096).speed(2).prefix(t!("Szer. ", "W ")));
                        ui.label(RichText::new(ic::X).color(FAINT));
                        super::widgets::number(ui, 120.0, egui::DragValue::new(&mut form.h).range(240..=4096).speed(2).prefix(t!("Wys. ", "H ")));
                    });
                } else {
                    ui.label(section_label(t!("ROZDZIELCZOŚĆ", "RESOLUTION")));
                    let names: Vec<&str> = RESOLUTIONS.iter().map(|r| r.0).collect();
                    if let Some(i) = segmented(ui, &names, form.res) {
                        form.res = i;
                    }
                }
                ui.add_space(8.0);
                ui.label(section_label(t!("KLATKAŻ", "FRAME RATE")));
                let names: Vec<&str> = FPS.iter().map(|r| lbl(r.0)).collect();
                if let Some(i) = segmented(ui, &names, form.fps) {
                    form.fps = i;
                }
                ui.add_space(14.0);
                // aspect ratio preview
                let (pw, ph) = if w >= h { (120.0, 120.0 * h as f32 / w as f32) } else { (120.0 * w as f32 / h as f32, 120.0) };
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(130.0, 126.0), Sense::hover());
                    let fr = egui::Rect::from_center_size(r.center(), Vec2::new(pw, ph));
                    ui.painter().rect(fr, CornerRadius::same(6), BRAND.gamma_multiply(0.35), Stroke::new(1.5, ACCENT_HI), StrokeKind::Inside);
                    ui.vertical(|ui| {
                        ui.add_space(30.0);
                        let (fn_, fd) = form.fps();
                        ui.label(RichText::new(format!("{w} × {h}")).font(FontId::new(T_LG, bold())));
                        ui.label(muted(tf!(
                            "{} kl./s",
                            "{} fps",
                            format!("{:.2}", fn_ as f64 / fd.max(1) as f64).trim_end_matches('0').trim_end_matches('.').replace('.', t!(",", "."))
                        )));
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if button(ui, ic::CHECK, t!("Zastosuj", "Apply"), Kind::Primary).clicked() {
                        let (fnum, fden) = form.fps();
                        ed.set_format(w, h, fnum, fden);
                        close = true;
                    }
                    if button(ui, "", t!("Anuluj", "Cancel"), Kind::Ghost).clicked() {
                        close = true;
                    }
                });
            });
        if close || m.should_close() {
            self.project_settings = None;
        }
    }
}

/// Export preset and export button (or progress) in the title bar.
fn render_controls(ui: &mut Ui, ed: &mut Editor, narrow: bool) {
    if let Some(job) = &ed.render {
        let pr = job.progress.lock().clone();
        if icon_btn(ui, ic::X, t!("Przerwij render", "Cancel export"), false).clicked() {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let w = if narrow { 220.0 } else { 300.0 };
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, CTRL_H), Sense::hover());
        let p = ui.painter();
        p.rect(r, CornerRadius::same(R_SM), FIELD, Stroke::new(1.0, LINE), StrokeKind::Inside);
        p.rect_filled(
            egui::Rect::from_min_size(r.min, Vec2::new(w * pr.progress.clamp(0.0, 1.0), CTRL_H)),
            CornerRadius::same(R_SM),
            ACCENT.gamma_multiply(0.75),
        );
        let eta = if pr.progress > 0.02 {
            tf!(" · zostało {}", " · {} left", crate::util::short_time((pr.elapsed / pr.progress * (1.0 - pr.progress)) as f64))
        } else {
            String::new()
        };
        super::widgets::text_fit(
            p,
            r.center(),
            Align2::CENTER_CENTER,
            format!(
                "{} {:.0}%{}{}",
                pr.stage,
                pr.progress * 100.0,
                if pr.fps > 0.0 { tf!(" · {:.0} kl./s", " · {:.0} fps", pr.fps) } else { String::new() },
                eta
            ),
            FontId::new(T_SM, medium()),
            Color32::WHITE,
            w - 12.0,
        );
    } else {
        if button(ui, ic::FILM_SLATE, t!("Renderuj", "Export"), Kind::Primary).on_hover_text("Ctrl+E").clicked()
            || ui.input(|i| i.modifiers.command && i.key_pressed(Key::E))
        {
            let def = ed.p.last_export.clone().unwrap_or_else(|| ed.default_output());
            let mut d = rfd::FileDialog::new()
                .set_title(t!("Zapisz film", "Save video"))
                .add_filter("MP4", &["mp4"])
                .set_file_name(def.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or("film.mp4".into()));
            if let Some(dir) = def.parent() {
                d = d.set_directory(dir);
            }
            if let Some(mut out) = d.save_file() {
                if out.extension().is_none() {
                    out.set_extension("mp4");
                }
                ed.save();
                ed.start_render(out);
            }
        }
        if let Some(Ok(path)) = &ed.render_result {
            let path = path.clone();
            if icon_btn(ui, ic::FOLDER_OPEN, t!("Pokaż w folderze", "Show in folder"), false).clicked() {
                reveal(&path);
            }
            if icon_btn(ui, ic::PLAY_CIRCLE, t!("Otwórz gotowy film", "Open exported video"), false).clicked() {
                let _ = open::that(&path);
            }
        }
    }
    let q = crate::export::quality(&ed.p.quality);
    let avail = crate::export::available_qualities();
    egui::ComboBox::from_id_salt("quality")
        .selected_text(format!("{}  {}", ic::SLIDERS_HORIZONTAL, q.label))
        .width(if narrow { 170.0 } else { 260.0 })
        .height(420.0)
        .truncate()
        .show_ui(ui, |ui| {
            ui.set_min_width(300.0);
            let mut group = "";
            for qq in avail {
                if qq.group != group {
                    group = qq.group;
                    ui.add_space(4.0);
                    ui.label(section_label(group.to_uppercase()));
                }
                if ui.selectable_label(ed.p.quality == qq.key, qq.label).on_hover_text(qq.hint).clicked() {
                    ed.p.quality = qq.key.into();
                    ed.touch();
                }
            }
        });
}

fn reveal(path: &std::path::Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = open::that(path.parent().unwrap_or(path));
    }
}

fn shortcuts_modal(ctx: &egui::Context, ed: &mut Editor) {
    let keys: [(&str, &str); 32] = [
        (t!("Spacja", "Space"), t!("Odtwórz / pauza", "Play / pause")),
        ("← →", t!("Klatka wstecz / dalej", "Previous / next frame")),
        ("Shift ← →", t!("Sekunda wstecz / dalej", "Back / forward one second")),
        ("↑ ↓", t!("Poprzedni / następny napis", "Previous / next caption")),
        ("Enter", t!("Edytuj napis pod głowicą", "Edit the caption under the playhead")),
        ("|", t!("W tekście napisu: podziel w tym miejscu", "In caption text: split here")),
        ("S", t!("Wyróżnij zaznaczone lub napis pod głowicą", "Highlight the selection or the caption under the playhead")),
        (t!("Shift klik", "Shift click"), t!("Zaznacz zakres", "Select a range")),
        (t!("Ctrl klik", "Ctrl click"), t!("Dodaj do zaznaczenia", "Add to selection")),
        ("Ctrl A", t!("Zaznacz wszystkie napisy", "Select all captions")),
        ("Esc", t!("Odznacz", "Deselect")),
        ("V  B", t!("Narzędzie: zaznaczanie / żyletka", "Tool: selection / razor")),
        ("C", t!("Przetnij w miejscu głowicy", "Split at the playhead")),
        ("Q  W", t!("Przytnij początek / koniec klipu do głowicy", "Trim clip start / end to the playhead")),
        ("Delete", t!("Usuń zaznaczone (klipy: reszta się dosuwa; napisy: sam tekst)", "Delete selection (clips ripple; captions: text only)")),
        ("T", t!("Nowy napis w miejscu głowicy", "New caption at the playhead")),
        (t!("2× klik na N1", "Double-click on N1"), t!("Nowy napis w tym miejscu", "New caption at that point")),
        (t!("Przeciągnij napis", "Drag a caption"), t!("Przesuń go; krawędzie zmieniają długość", "Move it; its edges change the duration")),
        (t!("Krawędź klipu", "Clip edge"), t!("Przeciągnij, żeby przyciąć; Alt wyłącza przyciąganie", "Drag to trim; Alt disables snapping")),
        (t!("Przeciągnij klip", "Drag clip"), t!("Przestaw klip (reszta się dosuwa)", "Move the clip (ripple)")),
        (t!("2× klik + przeciągnij", "Double-click + drag"), t!("Przesuń zawartość w klipie (slip)", "Slip the clip content")),
        ("N", t!("Przyciąganie włącz / wyłącz", "Toggle snapping")),
        ("F", t!("Podgląd na cały ekran (albo dwuklik)", "Fullscreen preview (or double-click)")),
        ("L", t!("Pętla zaznaczonego klipu albo wstawki", "Loop the selected clip or overlay")),
        ("R", t!("Linijki i prowadnice na podglądzie", "Rulers and guides on the preview")),
        (t!("Kółko na podglądzie", "Wheel on preview"), t!("Skala wstawki, z Shift obrót", "Overlay scale, with Shift rotation")),
        ("Ctrl F", t!("Znajdź i zamień", "Find and replace")),
        ("Ctrl Z", t!("Cofnij, z Shift ponów", "Undo, with Shift redo")),
        ("Shift Z", t!("Dopasuj oś czasu do okna", "Fit the timeline to the window")),
        (t!("Ctrl kółko", "Ctrl wheel"), t!("Powiększ oś czasu", "Zoom the timeline")),
        ("Ctrl S  Ctrl E", t!("Zapisz / renderuj", "Save / export")),
        (
            t!("Upuść pliki", "Drop files"),
            t!("Filmy na V1 (z Shift na V2), obrazy na V2, dźwięk na A2", "Videos to V1 (with Shift to V2), images to V2, audio to A2"),
        ),
    ];
    let m = egui::Modal::new(egui::Id::new("shortcuts")).show(ctx, |ui| {
        ui.set_width(560.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t!("Skróty klawiszowe", "Keyboard shortcuts")).font(FontId::new(T_LG, bold())));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_btn(ui, ic::X, t!("Zamknij (Esc)", "Close (Esc)"), false).clicked() {
                    ed.show_shortcuts = false;
                }
            });
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
            egui::Grid::new("keys").num_columns(2).spacing(Vec2::new(18.0, 8.0)).show(ui, |ui| {
                for (k, d) in keys {
                    ui.horizontal(|ui| {
                        for part in k.split("  ") {
                            kbd(ui, part);
                        }
                    });
                    ui.label(RichText::new(d).color(DIM));
                    ui.end_row();
                }
            });
        });
    });
    if m.should_close() {
        ed.show_shortcuts = false;
    }
}
