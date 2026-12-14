//! Video export: a single FFmpeg pass (V1 track with cuts and framing, V2 overlays, captions, logo, end card).
//! Caption band frames are drawn in Rust in parallel (rayon) and piped in raw (RGBA).

use crate::core::captions::Caption;
use crate::core::clips::{Clip, ClipMap, clip_runs, edit_captions, normalize_clips};
use crate::core::look::{BoxGeo, Fill, Fit, Look, Tf, box_geo, even, exprs};
use crate::core::project::{MediaMeta, Project, split_at_bounds};
use crate::core::style::{Style, logo_rect};
use crate::gfx::captions::{Canvas, all_layouts, captions_bounds, frame_key, render_frame_pre};
use crate::gfx::paint::{Shape, draw_shadow, paint, round_rect};
use crate::media::ffmpeg::{self, TONEMAP};
use anyhow::{Context, Result, anyhow, bail};
use parking_lot::Mutex;
use rayon::prelude::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tiny_skia::{BlendMode, Color, FillRule, Mask, Pixmap, PixmapPaint, Transform};

// ———————————————————————————— presets ————————————————————————————

#[derive(Clone, Debug)]
pub struct Quality {
    pub key: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    /// longest side of the output
    pub long: Option<u32>,
    /// file size limit (bytes)
    pub limit: Option<u64>,
    /// required hardware encoder
    pub hw: Option<&'static str>,
}

/// Builds one entry in language `l` (0 = Polish, 1 = English): text fields are `[pl, en]` pairs.
const fn q(
    l: usize,
    key: &'static str,
    group: [&'static str; 2],
    label: [&'static str; 2],
    hint: [&'static str; 2],
    long: Option<u32>,
    limit: Option<u64>,
    hw: Option<&'static str>,
) -> Quality {
    Quality { key, group: group[l], label: label[l], hint: hint[l], long, limit, hw }
}

macro_rules! qualities {
    ($l:expr) => {
        &[
            q(
                $l,
                "facebook",
                ["Publikacja", "Publishing"],
                ["Facebook (rolka / film) · H.264", "Facebook (reel / video) · H.264"],
                [
                    "H.264 High, do 1080p, klatka kluczowa co 2 s, AAC 48 kHz. Rozsądny rozmiar pliku.",
                    "H.264 High, up to 1080p, keyframe every 2 s, AAC 48 kHz. Reasonable file size.",
                ],
                Some(1920),
                None,
                None,
            ),
            q(
                $l,
                "publish",
                ["Publikacja", "Publishing"],
                ["TikTok / Reels / Shorts · H.264", "TikTok / Reels / Shorts · H.264"],
                [
                    "H.264 High do 1080p, CRF 13, GOP pół sekundy. Wszystkie trzy platformy przyjmują bez kombinowania.",
                    "H.264 High up to 1080p, CRF 13, half-second GOP. Accepted as is by all three platforms.",
                ],
                Some(1920),
                None,
                None,
            ),
            q(
                $l,
                "publishHevc",
                ["Publikacja", "Publishing"],
                ["TikTok / Reels / Shorts · HEVC", "TikTok / Reels / Shorts · HEVC"],
                [
                    "H.265 CRF 18 (hvc1) do 1080p. Około 40% mniejszy plik, koduje się wolniej.",
                    "H.265 CRF 18 (hvc1) up to 1080p. About 40% smaller file, slower to encode.",
                ],
                Some(1920),
                None,
                None,
            ),
            q(
                $l,
                "qsvH264",
                ["Błyskawiczne (GPU)", "Fast (GPU)"],
                ["Intel Quick Sync · H.264", "Intel Quick Sync · H.264"],
                [
                    "Koder sprzętowy Intel Arc: kilka razy szybciej niż procesor, jakość do publikacji.",
                    "Intel Arc hardware encoder: several times faster than the CPU, publishing quality.",
                ],
                Some(1920),
                None,
                Some("h264_qsv"),
            ),
            q(
                $l,
                "qsvHevc",
                ["Błyskawiczne (GPU)", "Fast (GPU)"],
                ["Intel Quick Sync · HEVC", "Intel Quick Sync · HEVC"],
                ["HEVC na karcie Intel: mały plik i bardzo szybko.", "HEVC on an Intel GPU: small file, very fast."],
                Some(1920),
                None,
                Some("hevc_qsv"),
            ),
            q(
                $l,
                "qsvAv1",
                ["Błyskawiczne (GPU)", "Fast (GPU)"],
                ["Intel Quick Sync · AV1", "Intel Quick Sync · AV1"],
                ["AV1 na karcie Intel Arc: najmniejszy plik przy tej samej jakości.", "AV1 on an Intel Arc GPU: the smallest file at the same quality."],
                Some(1920),
                None,
                Some("av1_qsv"),
            ),
            q(
                $l,
                "nvencH264",
                ["Błyskawiczne (GPU)", "Fast (GPU)"],
                ["NVIDIA NVENC · H.264", "NVIDIA NVENC · H.264"],
                ["Koder sprzętowy NVIDIA.", "NVIDIA hardware encoder."],
                Some(1920),
                None,
                Some("h264_nvenc"),
            ),
            q(
                $l,
                "nvencHevc",
                ["Błyskawiczne (GPU)", "Fast (GPU)"],
                ["NVIDIA NVENC · HEVC", "NVIDIA NVENC · HEVC"],
                ["HEVC na karcie NVIDIA.", "HEVC on an NVIDIA GPU."],
                Some(1920),
                None,
                Some("hevc_nvenc"),
            ),
            q(
                $l,
                "amfH264",
                ["Błyskawiczne (GPU)", "Fast (GPU)"],
                ["AMD AMF · H.264", "AMD AMF · H.264"],
                ["Koder sprzętowy AMD.", "AMD hardware encoder."],
                Some(1920),
                None,
                Some("h264_amf"),
            ),
            q(
                $l,
                "vaapiH264",
                ["Błyskawiczne (GPU)", "Fast (GPU)"],
                ["VA-API · H.264", "VA-API · H.264"],
                [
                    "Koder sprzętowy karty graficznej (Intel, AMD) przez VA-API: kilka razy szybciej niż procesor, jakość do publikacji.",
                    "GPU hardware encoder (Intel, AMD) through VA-API: several times faster than the CPU, publishing quality.",
                ],
                Some(1920),
                None,
                Some("h264_vaapi"),
            ),
            q(
                $l,
                "vaapiHevc",
                ["Błyskawiczne (GPU)", "Fast (GPU)"],
                ["VA-API · HEVC", "VA-API · HEVC"],
                ["HEVC na karcie graficznej: mniejszy plik, bardzo szybko.", "HEVC on the GPU: smaller file, very fast."],
                Some(1920),
                None,
                Some("hevc_vaapi"),
            ),
            q(
                $l,
                "vaapiAv1",
                ["Błyskawiczne (GPU)", "Fast (GPU)"],
                ["VA-API · AV1", "VA-API · AV1"],
                ["AV1 na karcie graficznej: najmniejszy plik przy tej samej jakości.", "AV1 on the GPU: the smallest file at the same quality."],
                Some(1920),
                None,
                Some("av1_vaapi"),
            ),
            q(
                $l,
                "discord20",
                ["Discord", "Discord"],
                ["Discord bez Nitro · do 20 MB", "Discord without Nitro · up to 20 MB"],
                [
                    "Najmniejszy plik, który nadal wygląda jak oryginał. Gdy trzeba, zmniejsza rozdzielczość.",
                    "The smallest file that still looks like the original. Lowers the resolution when needed.",
                ],
                None,
                Some(20_000_000),
                None,
            ),
            q(
                $l,
                "discord50",
                ["Discord", "Discord"],
                ["Discord Nitro Basic · do 50 MB", "Discord Nitro Basic · up to 50 MB"],
                ["Jak wyżej, limit 50 MB.", "As above, 50 MB limit."],
                None,
                Some(50_000_000),
                None,
            ),
            q(
                $l,
                "discord500",
                ["Discord", "Discord"],
                ["Discord Nitro · do 500 MB", "Discord Nitro · up to 500 MB"],
                ["Jak wyżej, limit 500 MB.", "As above, 500 MB limit."],
                None,
                Some(500_000_000),
                None,
            ),
            q(
                $l,
                "visually",
                ["Master", "Master"],
                ["Bez widocznej straty · H.264 CRF 10", "Visually lossless · H.264 CRF 10"],
                ["Duży plik do archiwum lub dalszego montażu (pełna rozdzielczość).", "Large file for archiving or further editing (full resolution)."],
                None,
                None,
                None,
            ),
            q(
                $l,
                "lossless",
                ["Master", "Master"],
                ["Bezstratny · H.264 qp 0", "Lossless · H.264 qp 0"],
                [
                    "Piksele poza napisami identyczne z oryginałem. Bardzo duży plik.",
                    "Pixels outside the captions are identical to the original. Very large file.",
                ],
                None,
                None,
                None,
            ),
            q(
                $l,
                "draft",
                ["Szkic", "Draft"],
                ["Szybki szkic · CRF 22", "Quick draft · CRF 22"],
                ["Do sprawdzenia całości (do 720p).", "For reviewing the whole video (up to 720p)."],
                Some(1280),
                None,
                None,
            ),
        ]
    };
}

static QUALITIES_PL: &[Quality] = qualities!(0);
static QUALITIES_EN: &[Quality] = qualities!(1);

/// Export presets in the interface language.
pub fn qualities() -> &'static [Quality] {
    if crate::i18n::pl() { QUALITIES_PL } else { QUALITIES_EN }
}

pub fn quality(key: &str) -> &'static Quality {
    let all = qualities();
    all.iter().find(|q| q.key == key).unwrap_or(&all[0])
}

pub fn available_qualities() -> Vec<&'static Quality> {
    // the UI does not wait for hardware encoder detection (the test encode takes a second or two)
    static NONE: Vec<String> = Vec::new();
    let hw = ffmpeg::hw_encoders_ready().unwrap_or(&NONE);
    qualities().iter().filter(|q| q.hw.is_none_or(|e| hw.iter().any(|h| h == e))).collect()
}

fn gop(fps: f64) -> String {
    ((fps / 2.0).round().max(1.0) as u32).to_string()
}

fn video_args(key: &str, fps: f64) -> Vec<String> {
    let v: Vec<&str> = match key {
        "publish" => vec![
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "13",
            "-maxrate",
            "30M",
            "-bufsize",
            "60M",
            "-profile:v",
            "high",
            "-level:v",
            "4.2",
            "-bf",
            "2",
            "-flags",
            "+cgop",
            "-pix_fmt",
            "yuv420p",
        ],
        "publishHevc" => vec!["-c:v", "libx265", "-preset", "faster", "-crf", "18", "-tag:v", "hvc1", "-pix_fmt", "yuv420p"],
        "qsvH264" => vec!["-c:v", "h264_qsv", "-preset", "faster", "-global_quality", "21", "-look_ahead", "0", "-profile:v", "high", "-pix_fmt", "nv12"],
        "qsvHevc" => vec!["-c:v", "hevc_qsv", "-preset", "faster", "-global_quality", "23", "-tag:v", "hvc1", "-pix_fmt", "nv12"],
        "qsvAv1" => vec!["-c:v", "av1_qsv", "-preset", "faster", "-global_quality", "26", "-pix_fmt", "nv12"],
        "nvencH264" => {
            vec!["-c:v", "h264_nvenc", "-preset", "p4", "-tune", "hq", "-rc", "vbr", "-cq", "19", "-b:v", "0", "-profile:v", "high", "-pix_fmt", "yuv420p"]
        }
        "nvencHevc" => vec!["-c:v", "hevc_nvenc", "-preset", "p4", "-rc", "vbr", "-cq", "21", "-b:v", "0", "-tag:v", "hvc1", "-pix_fmt", "yuv420p"],
        // quality levels picked by SSIM against x264 CRF 18 (Intel iHD); AV1 takes its CQP level from global_quality
        "vaapiH264" => vec!["-c:v", "h264_vaapi", "-rc_mode", "ICQ", "-global_quality", "21", "-profile:v", "high"],
        "vaapiHevc" => vec!["-c:v", "hevc_vaapi", "-rc_mode", "ICQ", "-global_quality", "24", "-tag:v", "hvc1"],
        "vaapiAv1" => vec!["-c:v", "av1_vaapi", "-rc_mode", "CQP", "-global_quality", "90"],
        "amfH264" => vec!["-c:v", "h264_amf", "-quality", "quality", "-rc", "cqp", "-qp_i", "18", "-qp_p", "20", "-pix_fmt", "yuv420p"],
        "visually" => vec!["-c:v", "libx264", "-preset", "veryfast", "-crf", "10", "-pix_fmt", "yuv420p", "-profile:v", "high"],
        "lossless" => vec!["-c:v", "libx264", "-preset", "ultrafast", "-qp", "0", "-pix_fmt", "yuv420p"],
        "draft" => vec!["-c:v", "libx264", "-preset", "ultrafast", "-crf", "22", "-pix_fmt", "yuv420p"],
        _ => vec![
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "18",
            "-maxrate",
            "16M",
            "-bufsize",
            "32M",
            "-profile:v",
            "high",
            "-level:v",
            "4.2",
            "-g",
            "60",
            "-keyint_min",
            "60",
            "-flags",
            "+cgop",
            "-pix_fmt",
            "yuv420p",
        ],
    };
    let mut v: Vec<String> = v.into_iter().map(String::from).collect();
    match key {
        "publish" | "qsvH264" | "qsvHevc" | "nvencH264" | "nvencHevc" | "amfH264" | "vaapiH264" | "vaapiHevc" | "vaapiAv1" => v.extend(["-g".into(), gop(fps)]),
        "publishHevc" => v.extend(["-x265-params".into(), format!("log-level=error:keyint={0}:min-keyint={0}:bframes=2", gop(fps))]),
        _ => {}
    }
    v
}

// ———————————————————————————— geometry ————————————————————————————

#[derive(Clone, Debug)]
pub struct Geo {
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub fps_r: String,
}

pub struct LimitPlan {
    pub audio_k: u32,
    pub video_k: u32,
    pub fps: f64,
    pub w: u32,
    pub h: u32,
}

const MIN_BPP: f64 = 0.05;

pub fn plan_for_limit(w: u32, h: u32, fps: f64, duration: f64, audio: bool, limit: u64) -> Result<LimitPlan> {
    let audio_k = if audio { 96 } else { 0 };
    let total_k = (limit as f64 * 8.0 / 1000.0) * 0.96 / duration.max(0.1);
    let video_k = (total_k - audio_k as f64).min(20000.0).floor();
    if video_k < 150.0 {
        bail!(tf!(
            "Ten film jest za długi, żeby zmieścić go w {} MB w znośnej jakości.",
            "This video is too long to fit in {} MB at acceptable quality.",
            limit / 1_000_000
        ));
    }
    let portrait = h >= w;
    let (long, short) = (w.max(h) as f64, w.min(h) as f64);
    let fps2 = if fps > 31.0 && video_k < 8000.0 { 30.0 } else { fps };
    let ev = |v: f64| ((v / 2.0).round() * 2.0).max(2.0);
    let mut sizes: Vec<(f64, f64)> = [1920.0, 1600.0, 1280.0, 960.0, 640.0].iter().filter(|l| **l <= long).map(|l| (*l, ev(short * l / long))).collect();
    if sizes.first().is_none_or(|s| s.0 != long) {
        sizes.insert(0, (long, short));
    }
    let bpp = |(l, s): (f64, f64)| video_k * 1000.0 / (l * s * fps2);
    let pick = sizes.iter().copied().find(|x| bpp(*x) >= MIN_BPP).unwrap_or(*sizes.last().unwrap());
    Ok(LimitPlan {
        audio_k,
        video_k: video_k as u32,
        fps: fps2,
        w: if portrait { pick.1 } else { pick.0 } as u32,
        h: if portrait { pick.0 } else { pick.1 } as u32,
    })
}

fn profile_size(q: &Quality, w: u32, h: u32) -> (u32, u32) {
    match q.long {
        Some(l) if w.max(h) > l => {
            let s = l as f64 / w.max(h) as f64;
            (even(w as f64 * s) as u32, even(h as f64 * s) as u32)
        }
        _ => (w, h),
    }
}

// ———————————————————————————— clip framing ————————————————————————————

/// Clip framing as a filter chain (no rotation: crop + scale + pad; with rotation: rotate).
fn clip_frame_filters(iw: f64, ih: f64, w_: f64, h_: f64, tf: &Tf, hdr: bool) -> Vec<String> {
    let (kw, kh) = (w_ * tf.s, h_ * tf.s);
    let f = if tf.dop == Fit::Zmiesc { (kw / iw).min(kh / ih) } else { (kw / iw).max(kh / ih) };
    let (sw, sh) = (even(iw * f), even(ih * f));
    let ev = |v: f64| (v / 2.0).round() * 2.0;
    let black = || vec![format!("scale={w_}:{h_}"), "drawbox=c=black:t=fill".into()];
    let tm = || hdr.then(|| TONEMAP.to_string());
    if tf.r == 0.0 {
        let x = ev(w_ / 2.0 + tf.x * w_ - sw / 2.0);
        let y = ev(h_ / 2.0 + tf.y * h_ - sh / 2.0);
        let (ox, oy) = (x.max(0.0), y.max(0.0));
        let ow = w_.min(x + sw) - ox;
        let oh = h_.min(y + sh) - oy;
        if ow < 2.0 || oh < 2.0 {
            return black();
        }
        let (kx, ky) = (iw / sw, ih / sh);
        let cw = iw.min((ow * kx).round());
        let ch = ih.min((oh * ky).round());
        let cx = (iw - cw).min(((ox - x) * kx).round().max(0.0));
        let cy = (ih - ch).min(((oy - y) * ky).round().max(0.0));
        let mut v = vec![];
        if cw != iw || ch != ih {
            v.push(format!("crop={cw}:{ch}:{cx}:{cy}"));
        }
        v.push(format!("scale={ow}:{oh}:flags=lanczos"));
        v.extend(tm());
        if ow != w_ || oh != h_ {
            v.push(format!("pad={w_}:{h_}:{ox}:{oy}:black"));
        }
        return v;
    }
    let mut v = vec![format!("scale={sw}:{sh}:flags=lanczos")];
    v.extend(tm());
    let a = tf.r.to_radians();
    let rw = even(a.cos().abs() * sw + a.sin().abs() * sh);
    let rh = even(a.sin().abs() * sw + a.cos().abs() * sh);
    v.push(format!("format=rgba,rotate={a:.6}:ow={rw}:oh={rh}:c=black"));
    let x = ev(w_ / 2.0 + tf.x * w_ - rw / 2.0);
    let y = ev(h_ / 2.0 + tf.y * h_ - rh / 2.0);
    let (cx, cy) = ((-x).max(0.0), (-y).max(0.0));
    let cw = rw.min(w_ - x) - cx;
    let ch = rh.min(h_ - y) - cy;
    if cw < 2.0 || ch < 2.0 {
        return black();
    }
    if cx > 0.0 || cy > 0.0 || cw != rw || ch != rh {
        v.push(format!("crop={cw}:{ch}:{cx}:{cy}"));
    }
    if cw != w_ || ch != h_ {
        v.push(format!("pad={w_}:{h_}:{}:{}:black", x.max(0.0), y.max(0.0)));
    }
    v
}

#[derive(Clone, Copy, PartialEq)]
struct Crop {
    w: f64,
    h: f64,
    x: f64,
    y: f64,
}

/// A zoom without black borders or rotation is a crop of the finished frame (one chain for the whole track).
fn zoom_crop(w_: f64, h_: f64, tf: Option<&Tf>) -> Option<Crop> {
    let tf = tf?;
    if tf.r != 0.0 || tf.dop != Fit::Wypelnij || tf.s < 1.0 || tf.x.abs() > (tf.s - 1.0) / 2.0 + 1e-9 || tf.y.abs() > (tf.s - 1.0) / 2.0 + 1e-9 {
        return None;
    }
    let (w, h) = (even(w_ / tf.s), even(h_ / tf.s));
    let mid = |d: f64, dd: f64, o: f64| (d - dd).min(((d - dd) / 2.0 - o * d / tf.s).round().max(0.0));
    Some(Crop { w, h, x: mid(w_, w, tf.x), y: mid(h_, h, tf.y) })
}

// ———————————————————————————— overlays: tiles ————————————————————————————

fn rotated_size(w: f64, h: f64, r: f64) -> (u32, u32) {
    let a = r.to_radians();
    (even(a.cos().abs() * w + a.sin().abs() * h + 2.0) as u32, even(a.sin().abs() * w + a.cos().abs() * h + 2.0) as u32)
}

fn save_png(pm: &Pixmap, path: &Path) -> Result<()> {
    pm.save_png(path).map_err(|e| anyhow!("png: {e}"))
}

/// Canvas with room for the shadow and rotation; `draw` gets a transform with the tile centre at (0, 0).
fn canvas_for(b: &BoxGeo, draw: impl FnOnce(&mut Pixmap, Transform)) -> Pixmap {
    let pad = b.shadow.map(|s| s.blur + s.dy.abs()).unwrap_or(0.0);
    let (cw, ch) = rotated_size(b.w + 2.0 * pad, b.h + 2.0 * pad, b.r);
    let mut pm = Pixmap::new(cw, ch).unwrap();
    let ts = Transform::from_translate(cw as f32 / 2.0, ch as f32 / 2.0).pre_concat(Transform::from_rotate(b.r as f32));
    draw(&mut pm, ts);
    pm
}

fn shadow_of(pm: &mut Pixmap, b: &BoxGeo, ts: Transform) {
    if let (Some(s), Some(p)) = (b.shadow, round_rect(-(b.w as f32) / 2.0, -(b.h as f32) / 2.0, b.w as f32, b.h as f32, b.corner as f32, b.corner as f32)) {
        let a = b.r.to_radians();
        draw_shadow(pm, &Shape::Fill(&p), ts, s.blur as f32, (-a.sin() * s.dy) as f32, (a.cos() * s.dy) as f32, s.alpha as f32);
    }
}

fn frame_to_pixmap(f: &crate::media::store::Frame) -> Pixmap {
    let mut pm = Pixmap::new(f.w.max(1), f.h.max(1)).unwrap();
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(f.rgba.chunks_exact(4)) {
        let a = s[3] as u32;
        d[0] = (s[0] as u32 * a / 255) as u8;
        d[1] = (s[1] as u32 * a / 255) as u8;
        d[2] = (s[2] as u32 * a / 255) as u8;
        d[3] = s[3];
    }
    pm
}

struct OvlFiles {
    tile: Option<String>,
    mask: Option<String>,
    shadow: Option<String>,
    image: Option<String>,
}

fn prepare_overlay(i: usize, look: &Look, b: &BoxGeo, meta: &MediaMeta, src: &Path, dir: &Path) -> Result<OvlFiles> {
    let mut out = OvlFiles { tile: None, mask: None, shadow: None, image: None };
    if meta.image {
        let f = crate::media::store::load_image_pub(src, dir)?;
        let img = frame_to_pixmap(&f);
        let name = format!("{i}-obraz.png");
        save_png(&img, &dir.join(&name))?;
        out.image = Some(name);
        if b.fill != Fill::Backdrop {
            let (bw, bh) = (b.w as u32, b.h as u32);
            let mut card = Pixmap::new(bw, bh).unwrap();
            let mut mask = Mask::new(bw, bh).unwrap();
            if let Some(p) = round_rect(0.0, 0.0, bw as f32, bh as f32, b.corner as f32, b.corner as f32) {
                mask.fill_path(&p, FillRule::Winding, true, Transform::identity());
            }
            let (iw, ih) = (img.width() as f32, img.height() as f32);
            let ts = if b.fill == Fill::Cover {
                let s = (bw as f32 / iw).max(bh as f32 / ih);
                Transform::from_translate((bw as f32 - iw * s) / 2.0, (bh as f32 - ih * s) / 2.0).pre_scale(s, s)
            } else {
                Transform::from_scale(bw as f32 / iw, bh as f32 / ih)
            };
            let pp = PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
            card.draw_pixmap(0, 0, img.as_ref(), &pp, ts, Some(&mask));
            let tile = canvas_for(b, |pm, ts| {
                shadow_of(pm, b, ts);
                pm.draw_pixmap(0, 0, card.as_ref(), &pp, ts.pre_translate(-(bw as f32) / 2.0, -(bh as f32) / 2.0), None);
            });
            let name = format!("{i}-kafel.png");
            save_png(&tile, &dir.join(&name))?;
            out.tile = Some(name);
            return Ok(out);
        }
    }
    if b.corner > 0.0 {
        let (bw, bh) = (b.w as u32, b.h as u32);
        let mut m = Pixmap::new(bw, bh).unwrap();
        m.fill(Color::BLACK);
        if let Some(p) = round_rect(0.0, 0.0, bw as f32, bh as f32, b.corner as f32, b.corner as f32) {
            m.fill_path(&p, &paint(Color::WHITE), FillRule::Winding, Transform::identity(), None);
        }
        let name = format!("{i}-maska.png");
        save_png(&m, &dir.join(&name))?;
        out.mask = Some(name);
    }
    if b.shadow.is_some() {
        let sh = canvas_for(b, |pm, ts| {
            shadow_of(pm, b, ts);
            if let Some(p) = round_rect(-(b.w as f32) / 2.0, -(b.h as f32) / 2.0, b.w as f32, b.h as f32, b.corner as f32, b.corner as f32) {
                let mut pt = paint(Color::BLACK);
                pt.blend_mode = BlendMode::DestinationOut;
                pm.fill_path(&p, &pt, FillRule::Winding, ts, None);
            }
        });
        let name = format!("{i}-cien.png");
        save_png(&sh, &dir.join(&name))?;
        out.shadow = Some(name);
    }
    let _ = look;
    Ok(out)
}

// ———————————————————————————— export ————————————————————————————

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub progress: f32,
    pub stage: String,
    pub fps: f32,
    pub elapsed: f32,
    pub done: Option<std::result::Result<PathBuf, String>>,
}

pub struct Job {
    pub progress: Arc<Mutex<Progress>>,
    pub cancel: Arc<AtomicBool>,
    pub out: PathBuf,
}

struct TapeIn {
    off: f64,
    dur: f64,
    src: PathBuf,
    meta: MediaMeta,
}

struct Plan {
    geo: Geo,
    duration: f64,
    with_audio: bool,
    cut: Vec<Clip>,
    map: ClipMap,
    captions: Vec<Caption>,
    tape: Vec<TapeIn>,
    style: Style,
    overlays: Vec<(crate::core::project::Overlay, MediaMeta, PathBuf)>,
    /// A2+: (start, in, length, volume, file)
    extras: Vec<(f64, f64, f64, f64, PathBuf)>,
    main_gain: f64,
    outro: Option<OutroIn>,
    logo: Option<LogoIn>,
}

struct OutroIn {
    path: PathBuf,
    dur: f64,
    audio: bool,
}

struct LogoIn {
    path: PathBuf,
    pos: crate::core::style::LogoPos,
    size: f64,
    opacity: f64,
}

pub fn start(p: &Project, out: PathBuf, quality_key: &str) -> Job {
    let progress = Arc::new(Mutex::new(Progress { stage: t!("Przygotowanie", "Preparing").into(), ..Default::default() }));
    let cancel = Arc::new(AtomicBool::new(false));
    let job = Job { progress: progress.clone(), cancel: cancel.clone(), out: out.clone() };
    let p = p.clone();
    let qk = quality_key.to_string();
    std::thread::Builder::new()
        .name("render".into())
        .spawn(move || {
            let t0 = Instant::now();
            let r = run(&p, &out, &qk, &progress, &cancel, t0);
            let mut g = progress.lock();
            g.elapsed = t0.elapsed().as_secs_f32();
            g.done = Some(match r {
                Ok(()) => {
                    g.progress = 1.0;
                    Ok(out.clone())
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&out);
                    Err(if cancel.load(Ordering::Relaxed) { t!("Render przerwany.", "Export cancelled.").into() } else { e.to_string() })
                }
            });
        })
        .ok();
    job
}

fn plan(p: &Project, q: &Quality) -> Result<Plan> {
    let segs = p.segments();
    let tape: Vec<TapeIn> =
        segs.iter().filter_map(|s| p.media.get(&s.m).map(|m| TapeIn { off: s.off, dur: s.dur, src: m.path.clone(), meta: m.meta.clone() })).collect();
    if tape.is_empty() {
        bail!(t!("Na ścieżce V1 nie ma filmu.", "There is no video on track V1."));
    }
    let dl: f64 = tape.iter().map(|t| t.dur).sum();
    let gr = p.bounds();
    let edit = split_at_bounds(&normalize_clips(&p.clips, dl), &gr);
    let cut = clip_runs(&edit, &gr);
    let map = ClipMap::new(&edit, None);
    let duration = map.duration;
    let st = crate::settings::get();
    // end card and logo from the settings (user files); skipped when there is no file
    let outro = if p.style.outro {
        st.outro_path.as_ref().filter(|p| p.is_file()).and_then(|path| {
            let m = ffmpeg::probe(path).ok()?;
            Some(OutroIn { path: path.clone(), dur: m.duration, audio: m.audio.is_some() })
        })
    } else {
        None
    };
    let logo = if p.style.logo {
        st.logo_path.as_ref().filter(|p| p.is_file()).map(|path| LogoIn { path: path.clone(), pos: st.logo_pos, size: st.logo_size, opacity: st.logo_opacity })
    } else {
        None
    };
    let extras: Vec<(f64, f64, f64, f64, PathBuf)> = p
        .audio_clips
        .iter()
        .filter_map(|c| {
            let tr = p.audio_tracks.get(c.track as usize)?;
            let m = p.media.get(&c.m)?;
            let len = c.len().min(duration - c.start);
            (!tr.muted && len > 0.02 && m.meta.audio.is_some()).then(|| (c.start, c.in_, len, c.volume * tr.volume, m.path.clone()))
        })
        .collect();
    let with_audio = tape.iter().any(|t| t.meta.audio.is_some()) || !extras.is_empty() || outro.as_ref().is_some_and(|o| o.audio);
    let outro_len = outro.as_ref().map(|o| o.dur).unwrap_or(0.0);
    let captions = edit_captions(&p.words, &edit, &p.style.group_options(), &gr);
    let fps = p.fps();
    let geo = if let Some(limit) = q.limit {
        let pl = plan_for_limit(p.width, p.height, fps, duration + outro_len, with_audio, limit)?;
        Geo { w: pl.w, h: pl.h, fps: pl.fps, fps_r: if pl.fps == fps { p.fps_rational() } else { format!("{}", pl.fps) } }
    } else {
        let (w, h) = profile_size(q, p.width, p.height);
        Geo { w, h, fps, fps_r: p.fps_rational() }
    };
    let mut sorted = p.overlays.clone();
    sorted.sort_by(|a, b| a.track.cmp(&b.track).then(a.start.total_cmp(&b.start)));
    let overlays = sorted
        .iter()
        .filter_map(|o| {
            let m = p.media.get(&o.m).filter(|m| !m.meta.audio_only)?;
            let len = o.len().min(duration - o.start);
            (len > 0.01).then(|| (crate::core::project::Overlay { out: o.in_ + len, ..o.clone() }, m.meta.clone(), m.path.clone()))
        })
        .collect();
    Ok(Plan {
        geo,
        duration,
        with_audio,
        cut,
        map,
        captions,
        tape,
        style: p.style.clone(),
        overlays,
        extras,
        main_gain: if p.main_muted { 0.0 } else { p.main_volume },
        outro,
        logo,
    })
}

fn run(p: &Project, out: &Path, qk: &str, progress: &Arc<Mutex<Progress>>, cancel: &Arc<AtomicBool>, t0: Instant) -> Result<()> {
    let q = quality(qk);
    let pl = plan(p, q)?;
    let work = crate::settings::cache_dir().join(format!("render-{}", crate::util::new_id()));
    std::fs::create_dir_all(&work)?;
    let res = (|| -> Result<()> {
        let outro: Option<PathBuf> = pl.outro.as_ref().map(|o| o.path.clone());
        let fin = |video: Vec<String>, audio: Vec<String>| -> Vec<String> {
            let mut v = video;
            v.extend(audio);
            v.extend(["-movflags".into(), "+faststart".into(), "-f".into(), "mp4".into(), out.to_string_lossy().to_string()]);
            v
        };
        let aac = |k: u32| vec!["-c:a".to_string(), "aac".into(), "-b:a".into(), format!("{k}k"), "-ar".into(), "48000".into()];
        let hw = crate::settings::get().hw_decode;
        let pass = |args: Vec<String>, from: f32, to: f32, stage: &str| -> Result<()> {
            let r = run_pass(&pl, outro.as_deref(), &work, args.clone(), hw, progress, cancel, from, to, stage, t0);
            if r.is_err() && hw && !cancel.load(Ordering::Relaxed) {
                // hardware decoding does not suit every file: second attempt on the CPU
                return run_pass(&pl, outro.as_deref(), &work, args, false, progress, cancel, from, to, stage, t0);
            }
            r
        };
        match q.limit {
            None => pass(fin(video_args(q.key, pl.geo.fps), if pl.with_audio { aac(256) } else { vec![] }), 0.0, 1.0, t!("Render", "Export"))?,
            Some(limit) => {
                let lp = plan_for_limit(p.width, p.height, p.fps(), pl.duration + pl.outro.as_ref().map(|o| o.dur).unwrap_or(0.0), pl.with_audio, limit)?;
                let x264: Vec<String> = ["-c:v", "libx264", "-preset", "medium", "-profile:v", "high", "-pix_fmt", "yuv420p", "-x264-params", "aq-mode=3"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect();
                let audio = if pl.with_audio { aac(lp.audio_k) } else { vec![] };
                let mut v = x264.clone();
                v.extend(["-crf".into(), "19".into(), "-maxrate".into(), format!("{}k", lp.video_k), "-bufsize".into(), format!("{}k", lp.video_k * 2)]);
                pass(fin(v, audio.clone()), 0.0, 1.0, "CRF")?;
                let fits = || std::fs::metadata(out).map(|m| m.len() <= limit).unwrap_or(false);
                if !fits() {
                    let log = work.join("x264").to_string_lossy().to_string();
                    let mut rate = (lp.video_k as f64 * 0.95) as u32;
                    let mut v1 = x264.clone();
                    v1.extend([
                        "-b:v".into(),
                        format!("{rate}k"),
                        "-pass".into(),
                        "1".into(),
                        "-passlogfile".into(),
                        log.clone(),
                        "-an".into(),
                        "-f".into(),
                        "null".into(),
                        "-".into(),
                    ]);
                    pass(v1, 0.0, 0.4, "1/2")?;
                    for attempt in 0.. {
                        let mut v2 = x264.clone();
                        v2.extend(["-b:v".into(), format!("{rate}k"), "-pass".into(), "2".into(), "-passlogfile".into(), log.clone()]);
                        pass(fin(v2, audio.clone()), 0.4, 1.0, "2/2")?;
                        if fits() {
                            break;
                        }
                        if attempt == 2 {
                            bail!(t!("Nie udało się zmieścić pliku w limicie.", "Could not fit the file within the size limit."));
                        }
                        rate = (rate as f64 * 0.92) as u32;
                    }
                }
            }
        }
        Ok(())
    })();
    // FASTCUT_DEBUG: the work directory is kept (the ffmpeg command can be rerun by hand)
    if std::env::var("FASTCUT_DEBUG").is_ok() {
        println!("{}", tf!("katalog roboczy: {}", "working directory: {}", work.display()));
    } else {
        let _ = std::fs::remove_dir_all(&work);
    }
    res
}

/// Process exit code; on Windows exception codes (0xC…) in hex.
fn exit_desc(status: &std::process::ExitStatus) -> String {
    match status.code() {
        Some(c) if c < 0 || c > 0xFFFF => tf!("kod 0x{:08X}", "code 0x{:08X}", c as u32),
        Some(c) => tf!("kod {c}", "code {c}"),
        None => status.to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_pass(
    pl: &Plan,
    outro: Option<&Path>,
    work: &Path,
    out_args: Vec<String>,
    hw: bool,
    progress: &Arc<Mutex<Progress>>,
    cancel: &Arc<AtomicBool>,
    from: f32,
    to: f32,
    stage: &str,
    t0: Instant,
) -> Result<()> {
    let Geo { w, h, fps, ref fps_r } = pl.geo;
    let (wf, hf) = (w as f64, h as f64);
    let mut args: Vec<String> = ["-y", "-hide_banner", "-v", "error", "-progress", "pipe:1", "-nostats"].iter().map(|s| s.to_string()).collect();
    let mut parts: Vec<String> = vec![];
    let with_audio = pl.with_audio;
    let with_outro = outro.is_some();
    let hwa = |args: &mut Vec<String>| {
        if hw {
            args.extend(["-hwaccel".into(), "auto".into()]);
        }
    };

    // —— track: groups of consecutive pieces from the same file
    let seg_of = |t: f64| pl.tape.iter().rposition(|z| t >= z.off - 1e-3).unwrap_or(0);
    let mut groups: Vec<(usize, Vec<(usize, &Clip)>)> = vec![];
    for (i, r) in pl.cut.iter().enumerate() {
        let z = seg_of((r.start + r.end) / 2.0);
        match groups.last_mut() {
            // same file and further ahead: one input; going back in the source (reordered clips): a new input
            Some(g) if g.0 == z && g.1.last().is_some_and(|l| r.start >= l.1.end - 1e-6) => g.1.push((i, r)),
            _ => groups.push((z, vec![(i, r)])),
        }
    }
    let n = pl.cut.len();
    let fade = 0.005;
    let mut commands: Vec<(i64, Crop)> = vec![];
    let mut out_frame: i64 = 0;
    let mut last_key: Option<Crop> = None;
    let full = Crop { w: wf, h: hf, x: 0.0, y: 0.0 };
    for (wi, (zi, runs)) in groups.iter().enumerate() {
        let z = &pl.tape[*zi];
        // pieces of one file may come in any order (reordered, slipped): the input covers all of them
        let t0s = (runs.iter().map(|r| r.1.start).fold(f64::INFINITY, f64::min) - z.off).max(0.0);
        let end = runs.iter().map(|r| r.1.end).fold(0.0, f64::max) - z.off;
        hwa(&mut args);
        args.extend(["-ss".into(), format!("{t0s:.6}"), "-t".into(), format!("{:.3}", end - t0s + 0.5), "-i".into(), z.src.to_string_lossy().to_string()]);
        parts.push(format!("[{wi}:v]fps={fps_r},setpts=N/FRAME_RATE/TB,setsar=1[g{wi}]"));
        let split = |parts: &mut Vec<String>, input: String, kind: &str| -> Vec<String> {
            if runs.len() == 1 {
                return vec![input];
            }
            let ids: Vec<String> = runs.iter().map(|(i, _)| format!("[{kind}{i}]")).collect();
            parts.push(format!("{input}{}={}{}", if kind == "w" { "split" } else { "asplit" }, runs.len(), ids.join("")));
            ids
        };
        let video = split(&mut parts, format!("[g{wi}]"), "w");
        let audio = (with_audio && z.meta.audio.is_some()).then(|| split(&mut parts, format!("[{wi}:a:0]"), "x"));
        let (iw, ih) = (z.meta.width as f64, z.meta.height as f64);
        let mut to_frame: Vec<String> = vec![];
        if iw != wf || ih != hf {
            to_frame.push(format!("scale={w}:{h}:force_original_aspect_ratio=increase:flags=lanczos"));
            to_frame.push(format!("crop={w}:{h}"));
        }
        if z.meta.hdr {
            to_frame.push(TONEMAP.into());
        }
        for (k, (i, r)) in runs.iter().enumerate() {
            let a = ((r.start - z.off - t0s) * fps).round() as i64;
            let b = (a + 1).max(((r.end - z.off - t0s) * fps).round() as i64);
            let tf = r.tf.and_then(|t| t.clean());
            let crop = zoom_crop(wf, hf, tf.as_ref()).or(if tf.is_none() { Some(full) } else { None });
            let kadr = if crop.is_some() { to_frame.clone() } else { clip_frame_filters(iw, ih, wf, hf, tf.as_ref().unwrap(), z.meta.hdr) };
            let key = crop.unwrap_or(full);
            if last_key != Some(key) {
                commands.push((out_frame, key));
            }
            last_key = Some(key);
            out_frame += b - a;
            let mut chain = vec![format!("trim=start_frame={a}:end_frame={b}"), "setpts=PTS-STARTPTS".into()];
            chain.extend(kadr);
            chain.extend(["format=yuv420p".into(), "setsar=1".into()]);
            parts.push(format!("{}{}[c{i}]", video[k], chain.join(",")));
            if !with_audio {
                continue;
            }
            let len = (b - a) as f64 / fps;
            let mut af = vec![format!("atrim=duration={len:.6}"), "asetpts=PTS-STARTPTS".into()];
            if *i > 0 {
                af.push(format!("afade=t=in:d={fade}"));
            }
            if *i < n - 1 {
                af.push(format!("afade=t=out:st={:.6}:d={fade}", (len - fade).max(0.0)));
            }
            let src = match &audio {
                Some(ids) => format!(
                    "{}atrim=start={:.6}:end={:.6},asetpts=PTS-STARTPTS,aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,",
                    ids[k],
                    a as f64 / fps,
                    b as f64 / fps
                ),
                None => "anullsrc=r=48000:cl=stereo,".into(),
            };
            parts.push(format!("{src}{}[ac{i}]", af.join(",")));
        }
    }
    let inputs: String = (0..n).map(|i| if with_audio { format!("[c{i}][ac{i}]") } else { format!("[c{i}]") }).collect();
    let zooms = commands.len() > 1 || commands.first().is_some_and(|c| c.1.w != wf);
    parts.push(format!("{inputs}concat=n={n}:v=1:a={}{}{}", with_audio as u8, if zooms { "[cat]" } else { "[b0]" }, if with_audio { "[a0]" } else { "" }));
    if zooms {
        // commands only to the named crop: a bare "crop" would reach every crop in the graph (source and overlay framing)
        // and resize them mid-stream; FFmpeg 9 then crashes without a message (0xC0000005)
        let txt: String = commands
            .iter()
            .map(|(k, c)| {
                format!("{:.6} crop@zoom w {}, crop@zoom h {}, crop@zoom x {}, crop@zoom y {};\n", ((*k as f64 - 0.5) / fps).max(0.0), c.w, c.h, c.x, c.y)
            })
            .collect();
        std::fs::write(work.join("kadr.txt"), txt)?;
        parts.push(format!("[cat]sendcmd=f=kadr.txt,crop@zoom={w}:{h}:0:0,scale={w}:{h}:flags=lanczos,setsar=1[b0]"));
    }
    let mut next_in = groups.len();

    // —— captions from the pipe
    let band = captions_bounds(&pl.captions, &pl.style, wf, hf);
    let band_in = band.map(|(_, _, bw, bh)| {
        args.extend([
            "-f".into(),
            "rawvideo".into(),
            "-pix_fmt".into(),
            "rgba".into(),
            "-s".into(),
            format!("{bw}x{bh}"),
            "-framerate".into(),
            fps_r.clone(),
            "-i".into(),
            "pipe:0".into(),
        ]);
        next_in += 1;
        next_in - 1
    });

    // —— V2 overlays
    let f6 = |v: f64| format!("{v:.6}");
    for (i, (o, meta, src)) in pl.overlays.iter().enumerate() {
        let len = o.len();
        let look = o.look.map(|l| l.clean());
        let base = format!("[b{i}]");
        let place = format!("setsar=1,format=yuv420p,setpts=PTS-STARTPTS+{}/TB[o{i}]", f6(o.start));
        let backdrop = |parts: &mut Vec<String>, input: &str, tail: &str| {
            parts.push(format!("{input}format=yuv420p,split[ot{i}][op{i}]"));
            parts.push(format!(
                "[ot{i}]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},gblur=sigma={},eq=brightness=-0.12[otb{i}]",
                (wf / 27.0).round()
            ));
            parts.push(format!("[op{i}]scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos[opp{i}]"));
            parts.push(format!("[otb{i}][opp{i}]overlay=(W-w)/2:(H-h)/2{tail}"));
        };
        match look.filter(|l| !l.is_simple()) {
            None => {
                if meta.image {
                    let files =
                        prepare_overlay(i, &Look::default(), &box_geo(wf, hf, meta.width as f64, meta.height as f64, &Look::default(), true), meta, src, work)?;
                    args.extend(["-loop".into(), "1".into(), "-framerate".into(), fps_r.clone(), "-t".into(), f6(len), "-i".into(), files.image.unwrap()]);
                    backdrop(&mut parts, &format!("[{next_in}:v]"), &format!(",{place}"));
                } else {
                    hwa(&mut args);
                    args.extend(["-ss".into(), f6(o.in_), "-t".into(), f6(len), "-i".into(), src.to_string_lossy().to_string()]);
                    let mut pre = vec![format!("scale={w}:{h}:force_original_aspect_ratio=increase"), format!("crop={w}:{h}")];
                    if meta.hdr {
                        pre.push(TONEMAP.into());
                    }
                    parts.push(format!("[{next_in}:v]{},{place}", pre.join(",")));
                }
                next_in += 1;
                parts.push(format!("{base}[o{i}]overlay=0:0:eof_action=pass[b{}]", i + 1));
            }
            Some(lk) => {
                let b = box_geo(wf, hf, meta.width as f64, meta.height as f64, &lk, meta.image);
                let files = prepare_overlay(i, &lk, &b, meta, src, work)?;
                let ex = exprs(&lk, o.start, len, wf, hf, &b);
                let mut anim = vec![format!("setpts=PTS-STARTPTS+{}/TB", f6(o.start))];
                // fade before scaling: fade rejects frames that change size (scale with eval=frame)
                if ex.fade_in > 0.0 {
                    anim.push(format!("fade=t=in:st={}:d={}:alpha=1", f6(o.start), f6(ex.fade_in)));
                }
                if ex.fade_out > 0.0 {
                    anim.push(format!("fade=t=out:st={}:d={}:alpha=1", f6(o.start + len - ex.fade_out), f6(ex.fade_out)));
                }
                if ex.scales {
                    anim.push(format!("scale=w='max(2,trunc(iw*({0})/2)*2)':h='max(2,trunc(ih*({0})/2)*2)':eval=frame", ex.k));
                }
                let anim = anim.join(",");
                let x = format!("'{}+{}-w/2'", f6(b.cx), if b.axis_x { format!("({})", ex.shift) } else { "0".into() });
                let y = format!("'{}+{}-h/2'", f6(b.cy), if b.axis_x { "0".into() } else { format!("({})", ex.shift) });
                let on = |inp: &str, outp: &str| format!("{inp}overlay=x={x}:y={y}:eof_action=pass{outp}");
                let lp = |args: &mut Vec<String>, next_in: &mut usize, file: &str| -> String {
                    args.extend(["-loop".into(), "1".into(), "-framerate".into(), fps_r.clone(), "-t".into(), f6(len), "-i".into(), file.into()]);
                    *next_in += 1;
                    format!("[{}:v]", *next_in - 1)
                };
                let mut basel = base.clone();
                if let Some(sh) = &files.shadow {
                    let inp = lp(&mut args, &mut next_in, sh);
                    parts.push(format!("{inp}format=rgba,{anim}[s{i}]"));
                    parts.push(on(&format!("{basel}[s{i}]"), &format!("[bs{i}]")));
                    basel = format!("[bs{i}]");
                }
                if let Some(tile) = &files.tile {
                    let inp = lp(&mut args, &mut next_in, tile);
                    parts.push(format!("{inp}format=rgba,{anim}[o{i}]"));
                } else {
                    if meta.image {
                        let inp = lp(&mut args, &mut next_in, files.image.as_ref().unwrap());
                        backdrop(&mut parts, &inp, &format!(",scale={}:{}[oz{i}]", b.w, b.h));
                    } else {
                        hwa(&mut args);
                        args.extend(["-ss".into(), f6(o.in_), "-t".into(), f6(len), "-i".into(), src.to_string_lossy().to_string()]);
                        let mut c = vec![format!("scale={}:{}:force_original_aspect_ratio=increase:flags=lanczos", b.w, b.h), format!("crop={}:{}", b.w, b.h)];
                        if meta.hdr {
                            c.push(TONEMAP.into());
                        }
                        c.push("setsar=1".into());
                        parts.push(format!("[{next_in}:v]{}[oz{i}]", c.join(",")));
                        next_in += 1;
                    }
                    let mut card = format!("[oz{i}]format=rgba");
                    if let Some(m) = &files.mask {
                        let inp = lp(&mut args, &mut next_in, m);
                        parts.push(format!("{inp}format=gray[om{i}]"));
                        parts.push(format!("{card}[ozr{i}];[ozr{i}][om{i}]alphamerge[oa{i}]"));
                        card = format!("[oa{i}]null");
                    }
                    if b.r != 0.0 {
                        let rad = f6(b.r.to_radians());
                        card.push_str(&format!(",rotate={rad}:ow=rotw({rad}):oh=roth({rad}):c=none"));
                    }
                    parts.push(format!("{card},{anim}[o{i}]"));
                }
                parts.push(on(&format!("{basel}[o{i}]"), &format!("[b{}]", i + 1)));
            }
        }
    }
    let last = format!("[b{}]", pl.overlays.len());
    let style = &pl.style;
    let v_out = if with_outro { "[vm]" } else { "[v]" };
    let v_caps = if pl.logo.is_some() { "[vl]" } else { v_out };
    match (band, band_in) {
        (Some((bx, by, _, _)), Some(bi)) => parts.push(format!("{last}[{bi}:v]overlay={bx}:{by}:alpha=premultiplied:eof_action=pass:format=yuv420{v_caps}")),
        _ => parts.push(format!("{last}null{v_caps}")),
    }
    let _ = style;
    if let Some(lg) = &pl.logo {
        // user logo: scaled down to the size from the settings, with opacity
        let img = image::open(&lg.path).map_err(|e| anyhow!("logo: {e}"))?.to_rgba8();
        let aspect = img.height() as f64 / img.width().max(1) as f64;
        let (lx, ly, lw, lh) = logo_rect(wf, hf, lg.pos, lg.size, aspect);
        let mut small = image::imageops::resize(&img, lw.max(2.0) as u32, lh.max(2.0) as u32, image::imageops::FilterType::Lanczos3);
        for px in small.pixels_mut() {
            px.0[3] = (px.0[3] as f64 * lg.opacity.clamp(0.0, 1.0)) as u8;
        }
        small.save(work.join("logo.png")).map_err(|e| anyhow!("logo: {e}"))?;
        args.extend(["-i".into(), "logo.png".into()]);
        parts.push(format!("{v_caps}[{next_in}:v]overlay={lx}:{ly}:format=auto,format=yuv420p{v_out}"));
        next_in += 1;
    }
    // —— audio: A1 (volume) + A2… (music, voice-over) offset in output time
    if with_audio {
        let a_out = if with_outro { "[am]" } else { "[a]" };
        let sfera = "aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo";
        let mut mix = vec![format!("[a0]volume={:.4}[a0v]", pl.main_gain)];
        let mut labels = vec!["[a0v]".to_string()];
        for (k, (start, in_, len, gain, path)) in pl.extras.iter().enumerate() {
            args.extend(["-ss".into(), f6(*in_), "-t".into(), f6(*len), "-i".into(), path.to_string_lossy().to_string()]);
            let ms = (start * 1000.0).round() as i64;
            mix.push(format!(
                "[{next_in}:a]{sfera},volume={gain:.4},afade=t=in:d=0.01,afade=t=out:st={}:d=0.01,adelay={ms}|{ms}[x{k}]",
                f6((len - 0.01).max(0.0))
            ));
            labels.push(format!("[x{k}]"));
            next_in += 1;
        }
        if labels.len() == 1 {
            mix.push(format!("[a0v]anull{a_out}"));
        } else {
            mix.push(format!("{}amix=inputs={}:normalize=0:duration=first:dropout_transition=0{a_out}", labels.join(""), labels.len()));
        }
        parts.extend(mix);
    }
    if let Some(o) = outro {
        args.extend(["-i".into(), o.to_string_lossy().to_string()]);
        let oi = next_in;
        let sfera = "aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo";
        parts.push("[vm]setsar=1,format=yuv420p[vk]".into());
        parts.push(format!(
            "[{oi}:v]scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,fps={fps_r},format=yuv420p,setsar=1[ov]"
        ));
        if with_audio {
            parts.push(format!("[am]{sfera}[ak]"));
            if pl.outro.as_ref().is_some_and(|o| o.audio) {
                parts.push(format!("[{oi}:a]{sfera}[oa]"));
            } else {
                parts.push(format!("anullsrc=r=48000:cl=stereo,atrim=duration={}[oa]", f6(pl.outro.as_ref().map(|o| o.dur).unwrap_or(0.0))));
            }
            parts.push("[vk][ak][ov][oa]concat=n=2:v=1:a=1[v][a]".into());
        } else {
            parts.push("[vk][ov]concat=n=2:v=1:a=0[v]".into());
        }
    }
    // VA-API encoders take frames on the GPU: upload the finished picture there
    let vaapi = out_args.iter().any(|a| a.ends_with("_vaapi"));
    let v_map = if vaapi {
        ffmpeg::hw_encoders(); // detection finds the device (cached after the first run)
        let dev = ffmpeg::vaapi_device().ok_or_else(|| anyhow::anyhow!(t!("Nie znaleziono urządzenia VA-API.", "No VA-API device found.")))?;
        args.splice(0..0, ["-vaapi_device".to_string(), dev.to_string()]);
        parts.push("[v]format=nv12,hwupload[vhw]".into());
        "[vhw]"
    } else {
        "[v]"
    };
    args.extend(["-filter_complex".into(), parts.join(";"), "-map".into(), v_map.into()]);
    if with_audio {
        args.extend(["-map".into(), "[a]".into()]);
    }
    args.extend(["-fps_mode:v".into(), "cfr".into()]);
    args.extend(out_args);

    if std::env::var("FASTCUT_DEBUG").is_ok() {
        println!("ffmpeg {}", args.join(" "));
    }
    let tools = ffmpeg::require()?;
    let mut cmd = ffmpeg::command(&tools.ffmpeg);
    cmd.args(&args).current_dir(work).stdin(if band.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child: Child = cmd.spawn().context("ffmpeg (render)")?;
    let stderr = child.stderr.take().unwrap();
    let err_buf = Arc::new(Mutex::new(String::new()));
    let eb = err_buf.clone();
    let et = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = BufReader::new(stderr).read_to_string(&mut s);
        *eb.lock() = s;
    });
    let total = pl.duration + pl.outro.as_ref().map(|o| o.dur).unwrap_or(0.0);
    let stdout = child.stdout.take().unwrap();
    let prog = progress.clone();
    let stage_s = stage.to_string();
    let pt = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(v) = line.strip_prefix("out_time_us=") {
                if let Ok(us) = v.trim().parse::<f64>() {
                    let p = ((us / 1e6) / total.max(0.01)).clamp(0.0, 0.999) as f32;
                    let mut g = prog.lock();
                    g.progress = from + (to - from) * p;
                    g.stage = stage_s.clone();
                    g.elapsed = t0.elapsed().as_secs_f32();
                }
            }
            if let Some(v) = line.strip_prefix("fps=") {
                if let Ok(f) = v.trim().parse::<f32>() {
                    prog.lock().fps = f;
                }
            }
        }
    });
    // —— caption frames: keys in order, unique images drawn in parallel
    if let Some((bx, by, bw, bh)) = band {
        let mut stdin = child.stdin.take().unwrap();
        let layouts = all_layouts(&pl.captions, style, wf);
        let frames = ((pl.duration + 0.5) * fps).ceil() as usize;
        let mut last: Option<(u64, Arc<Vec<u8>>)> = None;
        let draw = |t: f64| -> Vec<u8> {
            let mut pm = Pixmap::new(bw, bh).unwrap();
            {
                let mut cv = Canvas { pm: &mut pm, base: Transform::from_translate(-(bx as f32), -(by as f32)), scale: 1.0 };
                render_frame_pre(&mut cv, wf, hf, &pl.captions, style, t, &layouts);
            }
            pm.take()
        };
        const CHUNK: usize = 48;
        let mut k = 0;
        'outer: while k < frames {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
            let end = (k + CHUNK).min(frames);
            // captions are in timeline time: frame n is time n / fps
            let times: Vec<f64> = (k..end).map(|n| n as f64 / fps).collect();
            let keys: Vec<Option<u64>> = times.iter().map(|t| frame_key(&pl.captions, style, *t)).collect();
            // which frames need drawing (key None or different from the previous one)
            let mut need: Vec<usize> = vec![];
            let mut prev = last.as_ref().map(|l| l.0);
            for (j, key) in keys.iter().enumerate() {
                if key.is_none() || *key != prev {
                    need.push(j);
                }
                prev = *key;
            }
            let drawn: Vec<(usize, Arc<Vec<u8>>)> = need.par_iter().map(|&j| (j, Arc::new(draw(times[j])))).collect();
            let mut di = 0;
            for (j, key) in keys.iter().enumerate() {
                let buf = if di < drawn.len() && drawn[di].0 == j {
                    di += 1;
                    let b = drawn[di - 1].1.clone();
                    last = key.map(|kk| (kk, b.clone()));
                    b
                } else {
                    last.as_ref().map(|l| l.1.clone()).unwrap()
                };
                if stdin.write_all(&buf).is_err() {
                    break 'outer;
                }
            }
            k = end;
        }
        drop(stdin);
    }
    let status = child.wait()?;
    let _ = pt.join();
    let _ = et.join();
    if cancel.load(Ordering::Relaxed) {
        bail!(t!("Render przerwany.", "Export cancelled."));
    }
    if !status.success() {
        let e = err_buf.lock().clone();
        let tail: Vec<&str> = e.trim().lines().rev().take(6).collect();
        if tail.is_empty() {
            // no message: the process crashed (e.g. 0xC0000005) or was killed; show at least the code
            bail!(tf!("ffmpeg zakończył się bez komunikatu ({})", "ffmpeg exited without a message ({})", exit_desc(&status)));
        }
        bail!("ffmpeg: {}", tail.into_iter().rev().collect::<Vec<_>>().join("\n"));
    }
    Ok(())
}
