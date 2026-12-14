#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(dead_code)]
#[macro_use]
mod i18n;
mod core;
mod export;
mod gfx;
mod media;
mod playback;
mod settings;
mod transcribe;
mod ui;
mod util;

fn icon() -> egui::IconData {
    // app mark (see ui::app::app_mark): red tile, white play triangle with a diagonal cut
    use tiny_skia::{Color, FillRule, LineCap, PathBuilder, Stroke, Transform};
    let size = 128u32;
    let k = size as f32;
    // ui::theme::BRAND
    let tile = Color::from_rgba8(0xD9, 0x55, 0x59, 255);
    let mut pm = tiny_skia::Pixmap::new(size, size).unwrap();
    if let Some(p) = gfx::paint::round_rect(0.0, 0.0, k, k, 28.0, 28.0) {
        pm.fill_path(&p, &gfx::paint::paint(tile), FillRule::Winding, Transform::identity(), None);
    }
    let [a, b, c] = gfx::paint::MARK_PLAY;
    let mut pb = PathBuilder::new();
    pb.move_to(a.0 * k, a.1 * k);
    pb.line_to(b.0 * k, b.1 * k);
    pb.line_to(c.0 * k, c.1 * k);
    pb.close();
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &gfx::paint::paint(Color::WHITE), FillRule::Winding, Transform::identity(), None);
    }
    let [a, b] = gfx::paint::MARK_CUT;
    let mut pb = PathBuilder::new();
    pb.move_to(a.0 * k, a.1 * k);
    pb.line_to(b.0 * k, b.1 * k);
    if let Some(p) = pb.finish() {
        let st = Stroke { width: gfx::paint::MARK_CUT_W * k, line_cap: LineCap::Butt, ..Default::default() };
        pm.stroke_path(&p, &gfx::paint::paint(tile), &st, Transform::identity(), None);
    }
    let mut rgba = pm.take();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255) / a).min(255) as u8;
            }
        }
    }
    egui::IconData { rgba, width: size, height: size }
}

/// A command-line path made absolute (FFmpeg runs in the export work directory).
#[cfg(test)]
mod i18n_tests {
    #[test]
    fn macros() {
        let n = 3;
        crate::i18n::apply("en");
        assert_eq!(t!("Zapisz", "Save"), "Save");
        assert_eq!(tf!("{n} plików", "{n} files"), "3 files");
        assert_eq!(tf!("{} z {}", "{} of {}", 1, n), "1 of 3");
        crate::i18n::apply("pl");
        assert_eq!(tf!("{n} plików", "{n} files"), "3 plików");
    }
}

fn abs_path(p: &str) -> std::path::PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.into())
}

/// Headless test: `fast-cut --selftest video.mp4 image.png out.mp4 [preset]`: a project with cuts, zooms,
/// an overlay, captions, logo and end card, exported to a file. Result and timing on stdout.
fn selftest(args: &[String]) -> anyhow::Result<()> {
    use core::captions::Word;
    anyhow::ensure!(
        args.len() >= 3,
        t!("użycie: fast-cut --selftest film.mp4 obraz.png wynik.mp4 [profil]", "usage: fast-cut --selftest video.mp4 image.png output.mp4 [preset]")
    );
    let video = abs_path(&args[0]);
    let image = abs_path(&args[1]);
    let out = abs_path(&args[2]);
    let q = args.get(3).cloned().unwrap_or_else(|| "facebook".into());
    let mut p = ui::editor::new_project("selftest", &[video.clone(), video], Some((1080, 1920)))?;
    let len = p.tape_len();
    let words: Vec<Word> = "dwa tysiące złotych to jest test napisów w aplikacji fast cut która montuje filmy bardzo szybko i dobrze wygląda"
        .split(' ')
        .enumerate()
        .map(|(i, t)| Word::new(t, 0.3 + i as f64 * 0.42, 0.3 + i as f64 * 0.42 + 0.36))
        .collect();
    p.words = core::numbers::numbers_to_digits(&words).0;
    p.words[4].em = true;
    // a caption added by hand on the caption track, near the end
    p.words.push(core::captions::Word { manual: true, join_next: true, ..Word::new("FAST", len - 1.6, len - 1.2) });
    p.words.push(core::captions::Word { manual: true, ..Word::new("CUT", len - 1.2, len - 0.6) });
    p.words.retain(|w| w.manual || w.end <= len - 1.6 || w.start >= len - 0.6);
    p.words.sort_by(|a, b| a.start.total_cmp(&b.start));
    if std::env::var("FASTCUT_LOGO").is_ok() {
        p.style.logo = true;
        p.style.outro = true;
    }
    p.clips = core::clips::cut_ranges(&p.clips, &[(2.0, 2.6), (len / 2.0 + 0.5, len / 2.0 + 1.0)], 0.04);
    p.clips = core::clips::plan_zooms(&p.clips, &p.words, &core::clips::ZoomPlan::default(), &p.bounds());
    if std::env::var("FASTCUT_SWAP").is_ok() {
        // reordered clips: the last one first
        let last = p.clips.pop().unwrap();
        p.clips.insert(0, last);
    }
    let meta = media::ffmpeg::probe(&image)?;
    let id = util::new_id();
    p.media.insert(id.clone(), core::project::Media { id: id.clone(), path: image, name: "obraz".into(), meta, transcribed: false, spoken: vec![] });
    p.overlays.push(core::project::Overlay {
        id: util::new_id(),
        m: id,
        start: 1.0,
        in_: 0.0,
        out: 2.0,
        look: Some(core::look::Look::preset(core::look::Layout::Karta)),
        track: 0,
        audio_link: None,
    });
    // music on A2: the test video's audio, quieter
    p.audio_tracks.push(core::project::AudioTrack::default());
    let tid = p.tape[0].clone();
    p.audio_clips.push(core::project::AudioClip { id: util::new_id(), m: tid, track: 0, start: 3.0, in_: 0.0, out: 4.0, volume: 0.3 });
    println!("{}", tf!("napisy: {}, klipy: {}, profil: {q}", "captions: {}, clips: {}, preset: {q}", p.words.len(), p.clips.len()));
    // the project also goes to the list (FASTCUT_OPEN=<id> opens it right away)
    let _ = util::write_atomic(&ui::editor::project_file(&p.id), &serde_json::to_vec(&p)?);
    println!("{}", tf!("projekt {}", "project {}", p.id));
    let t0 = std::time::Instant::now();
    let job = export::start(&p, out.clone(), &q);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let g = job.progress.lock().clone();
        if let Some(d) = g.done {
            match d {
                Ok(o) => println!(
                    "{}",
                    tf!("OK {} w {:.2} s, {} B", "OK {} in {:.2} s, {} B", o.display(), t0.elapsed().as_secs_f32(), std::fs::metadata(&o)?.len())
                ),
                Err(e) => anyhow::bail!(tf!("BŁĄD: {e}", "ERROR: {e}")),
            }
            break;
        }
    }
    Ok(())
}

/// Headless export of a saved project: `fast-cut --render <project id> out.mp4 [preset]`.
fn render_cli(args: &[String]) -> anyhow::Result<()> {
    let id = args.first().ok_or_else(|| anyhow::anyhow!(t!("podaj id projektu", "missing project id")))?;
    let out = abs_path(args.get(1).ok_or_else(|| anyhow::anyhow!(t!("podaj plik wyniku", "missing output file")))?);
    let q = args.get(2).cloned().unwrap_or_else(|| "facebook".into());
    let p: core::project::Project = serde_json::from_slice(&std::fs::read(ui::editor::project_file(id))?)?;
    let t0 = std::time::Instant::now();
    let job = export::start(&p, out, &q);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let g = job.progress.lock().clone();
        if let Some(d) = g.done {
            match d {
                Ok(o) => println!("{}", tf!("OK {} w {:.2} s", "OK {} in {:.2} s", o.display(), t0.elapsed().as_secs_f32())),
                Err(e) => anyhow::bail!(tf!("BŁĄD: {e}", "ERROR: {e}")),
            }
            return Ok(());
        }
    }
}

/// Screen work area (without the taskbar) in logical points: the window is created at its final size right away,
/// without maximizing at startup (on Windows that shows the window before anything is drawn).
#[cfg(windows)]
fn work_area() -> Option<([f32; 2], [f32; 2])> {
    #[repr(C)]
    struct Rect {
        l: i32,
        t: i32,
        r: i32,
        b: i32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut std::ffi::c_void, win_ini: u32) -> i32;
        fn GetDpiForSystem() -> u32;
        fn SetProcessDpiAwarenessContext(value: isize) -> i32;
    }
    unsafe {
        // per-monitor DPI awareness (like winit), to get real pixels
        SetProcessDpiAwarenessContext(-4);
        let mut r = Rect { l: 0, t: 0, r: 0, b: 0 };
        if SystemParametersInfoW(0x0030, 0, &mut r as *mut Rect as *mut _, 0) == 0 {
            return None;
        }
        let k = GetDpiForSystem().max(96) as f32 / 96.0;
        Some(([r.l as f32 / k, r.t as f32 / k], [(r.r - r.l) as f32 / k, (r.b - r.t) as f32 / k]))
    }
}
#[cfg(not(windows))]
fn work_area() -> Option<([f32; 2], [f32; 2])> {
    None
}

/// Screen work area at startup (position, size): a "full screen" window without system maximization.
pub static WORK_AREA: std::sync::OnceLock<([f32; 2], [f32; 2])> = std::sync::OnceLock::new();

/// Process start time (startup timing: FASTCUT_TIMING).
pub static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn main() -> eframe::Result<()> {
    START.get_or_init(std::time::Instant::now);
    i18n::apply(&settings::get().language);
    let args: Vec<String> = std::env::args().collect();
    if matches!(args.get(1).map(|s| s.as_str()), Some("--selftest") | Some("--render")) {
        #[cfg(windows)]
        unsafe {
            unsafe extern "system" {
                fn AttachConsole(pid: u32) -> i32;
            }
            AttachConsole(u32::MAX);
        }
        let r = if args[1] == "--render" { render_cli(&args[2..]) } else { selftest(&args[2..]) };
        if let Err(e) = r {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    // diagnostics: FASTCUT_SIZE=1150x720 opens the window at that size (not maximized)
    let size: Option<(f32, f32)> = std::env::var("FASTCUT_SIZE").ok().and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    });
    let area = if size.is_none() { work_area() } else { None };
    if let Some(a) = area.or_else(work_area) {
        let _ = WORK_AREA.set(a);
    }
    let mut vp = egui::ViewportBuilder::default();
    if let Some((pos, wh)) = area {
        vp = vp.with_position(pos);
        vp = vp.with_inner_size(wh);
    }
    let options = eframe::NativeOptions {
        viewport: vp
            .with_title(t!("Fast Cut — studio wideo", "Fast Cut — video studio"))
            // Linux (Wayland/X11): ties the window to the fast-cut.desktop entry
            .with_app_id("fast-cut")
            .with_inner_size(size.map(|s| [s.0, s.1]).or(area.map(|a| [a.1[0], a.1[1]])).unwrap_or([1600.0, 960.0]))
            .with_min_inner_size([1100.0, 680.0])
            .with_maximized(false)
            .with_drag_and_drop(true)
            .with_decorations(false)
            // the window appears only with the first drawn frame (no white flash)
            .with_visible(false)
            .with_icon(icon()),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: {
            // DirectX 12 only (no probing of Vulkan and GL) and no validation layers: faster startup
            let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
            if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
                setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
            }
            setup.instance_descriptor.flags = eframe::wgpu::InstanceFlags::empty();
            setup.power_preference = eframe::wgpu::PowerPreference::HighPerformance;
            eframe::egui_wgpu::WgpuConfiguration { wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(setup), ..Default::default() }
        },
        // size and position are computed here (a remembered window would jump after startup); UI state
        // (panel sizes) in a separate file that holds no window state from earlier runs
        persist_window: false,
        persistence_path: Some(settings::data_dir().join("interfejs.ron")),
        ..Default::default()
    };
    eframe::run_native("Fast Cut", options, Box::new(|cc| Ok(Box::new(ui::app::App::new(cc)))))
}
