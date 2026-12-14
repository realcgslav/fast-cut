//! FFmpeg: finding the programs, running them without a console window, reading metadata (ffprobe).

use crate::core::project::{AudioMeta, MediaMeta};
use anyhow::{Context, Result, anyhow, bail};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

static TOOLS: OnceLock<Option<Tools>> = OnceLock::new();

/// How to install FFmpeg on this system (for messages).
pub const INSTALL_HINT: &str =
    if cfg!(windows) { "winget install Gyan.FFmpeg" } else { "sudo apt install ffmpeg / sudo pacman -S ffmpeg / sudo dnf install ffmpeg" };

pub fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

/// Set in the settings or next to the executable; checked before the bundled one.
fn own_candidates() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![];
    if let Ok(e) = std::env::current_exe() {
        if let Some(d) = e.parent() {
            dirs.push(d.to_path_buf());
            dirs.push(d.join("ffmpeg"));
            dirs.push(d.join("ffmpeg").join("bin"));
        }
    }
    if let Some(p) = crate::settings::get().ffmpeg_dir.clone() {
        dirs.insert(0, p);
    }
    dirs
}

/// Installed in the system.
fn system_candidates() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![];
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    // winget (Gyan.FFmpeg), scoop, choco
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let pk = PathBuf::from(&local).join("Microsoft").join("WinGet").join("Packages");
        if let Ok(rd) = std::fs::read_dir(&pk) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().to_lowercase().contains("ffmpeg") {
                    if let Ok(inner) = std::fs::read_dir(e.path()) {
                        for i in inner.flatten() {
                            dirs.push(i.path().join("bin"));
                        }
                    }
                }
            }
        }
        dirs.push(PathBuf::from(&local).join("Microsoft").join("WinGet").join("Links"));
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        dirs.push(PathBuf::from(&home).join("scoop").join("shims"));
    }
    if cfg!(windows) {
        dirs.push(PathBuf::from(r"C:\ProgramData\chocolatey\bin"));
        dirs.push(PathBuf::from(r"C:\ffmpeg\bin"));
    } else {
        dirs.extend(["/usr/bin", "/usr/local/bin", "/snap/bin", "/var/lib/flatpak/exports/bin"].map(PathBuf::from));
    }
    dirs
}

fn find(dirs: Vec<PathBuf>) -> Option<Tools> {
    dirs.into_iter().find_map(|d| {
        let (f, p) = (d.join(exe("ffmpeg")), d.join(exe("ffprobe")));
        (f.is_file() && p.is_file()).then_some(Tools { ffmpeg: f, ffprobe: p })
    })
}

#[cfg(feature = "bundled-ffmpeg")]
fn bundled() -> Option<Tools> {
    match super::bundled::dir() {
        Ok(d) => find(vec![d]),
        Err(e) => {
            eprintln!("{}", tf!("osadzony FFmpeg: {e:#}", "bundled FFmpeg: {e:#}"));
            None
        }
    }
}

#[cfg(not(feature = "bundled-ffmpeg"))]
fn bundled() -> Option<Tools> {
    None
}

/// FFmpeg programs; the first call may take a while (unpacking the bundled archive).
pub fn tools() -> Option<&'static Tools> {
    TOOLS.get_or_init(|| find(own_candidates()).or_else(bundled).or_else(|| find(system_candidates()))).as_ref()
}

/// Without waiting (for the UI): None while searching or unpacking is in progress.
pub fn tools_ready() -> Option<Option<&'static Tools>> {
    TOOLS.get().map(|t| t.as_ref())
}

pub fn require() -> Result<&'static Tools> {
    tools().ok_or_else(|| {
        anyhow!(tf!(
            "Nie znaleziono FFmpeg. Zainstaluj go ({INSTALL_HINT}) albo wskaż folder w Ustawieniach.",
            "FFmpeg not found. Install it ({INSTALL_HINT}) or choose its folder in Settings."
        ))
    })
}

/// A command without a flashing console window.
pub fn command(program: &Path) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    c
}

pub fn ffmpeg() -> Result<Command> {
    let mut c = command(&require()?.ffmpeg);
    c.args(["-hide_banner", "-nostdin", "-v", "error"]);
    Ok(c)
}

fn parse_rate(s: &str) -> Option<(u32, u32)> {
    let (n, d) = s.split_once('/')?;
    let (n, d): (u32, u32) = (n.parse().ok()?, d.parse().ok()?);
    (n > 0 && d > 0).then_some((n, d))
}

const IMAGE_EXT: [&str; 9] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "heic"];

const AUDIO_EXT: [&str; 9] = ["mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "wma", "aiff"];

pub fn is_audio_path(p: &Path) -> bool {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).is_some_and(|e| AUDIO_EXT.contains(&e.as_str()))
}

pub fn is_image_path(p: &Path) -> bool {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).is_some_and(|e| IMAGE_EXT.contains(&e.as_str()) || e == "heif" || e == "avif")
}

/// File metadata (ffprobe), corrected for phone rotation.
pub fn probe(path: &Path) -> Result<MediaMeta> {
    let t = require()?;
    let out = command(&t.ffprobe)
        .args(["-v", "error", "-print_format", "json", "-show_streams", "-show_format"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .context("ffprobe")?;
    if !out.status.success() {
        bail!(tf!("Nie da się odczytać pliku: {}", "Cannot read the file: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let j: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let streams = j["streams"].as_array().cloned().unwrap_or_default();
    let v = streams.iter().find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64() != Some(1));
    let a = streams.iter().find(|s| s["codec_type"] == "audio");
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let image = is_image_path(path)
        || v.is_some_and(|v| {
            matches!(v["codec_name"].as_str(), Some("png" | "mjpeg" | "webp" | "bmp" | "tiff" | "gif"))
                && j["format"]["duration"].as_str().is_none_or(|d| d.parse::<f64>().unwrap_or(0.0) < 0.1)
        });
    let Some(v) = v else {
        // audio only (music, voice-over): no picture
        let Some(a) = a else { bail!(t!("W pliku nie ma obrazu ani dźwięku.", "The file has no video or audio.")) };
        let duration = j["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).unwrap_or(0.0);
        return Ok(MediaMeta {
            width: 0,
            height: 0,
            duration,
            fps_num: 30,
            fps_den: 1,
            codec: String::new(),
            audio: Some(AudioMeta {
                codec: a["codec_name"].as_str().unwrap_or("").into(),
                channels: a["channels"].as_u64().unwrap_or(2) as u32,
                sample_rate: a["sample_rate"].as_str().and_then(|s| s.parse().ok()).unwrap_or(48000),
            }),
            image: false,
            hdr: false,
            size,
            audio_only: true,
        });
    };
    let mut w = v["width"].as_u64().unwrap_or(0) as u32;
    let mut h = v["height"].as_u64().unwrap_or(0) as u32;
    // phone rotation: side_data_list[].rotation or tags.rotate
    let rot = v["side_data_list"]
        .as_array()
        .and_then(|l| l.iter().find_map(|s| s["rotation"].as_f64()))
        .or_else(|| v["tags"]["rotate"].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0.0);
    if (rot.abs() as i64) % 180 == 90 {
        std::mem::swap(&mut w, &mut h);
    }
    let (fps_num, fps_den) = parse_rate(v["avg_frame_rate"].as_str().unwrap_or(""))
        .filter(|(n, d)| (*n as f64 / *d as f64) < 241.0)
        .or_else(|| parse_rate(v["r_frame_rate"].as_str().unwrap_or("")))
        .unwrap_or((30, 1));
    let duration =
        j["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).or_else(|| v["duration"].as_str().and_then(|d| d.parse().ok())).unwrap_or(0.0);
    let trc = v["color_transfer"].as_str().unwrap_or("");
    Ok(MediaMeta {
        width: w,
        height: h,
        duration: if image { 5.0 } else { duration },
        fps_num,
        fps_den,
        codec: v["codec_name"].as_str().unwrap_or("").to_string(),
        audio: if image {
            None
        } else {
            a.map(|a| AudioMeta {
                codec: a["codec_name"].as_str().unwrap_or("").into(),
                channels: a["channels"].as_u64().unwrap_or(2) as u32,
                sample_rate: a["sample_rate"].as_str().and_then(|s| s.parse().ok()).unwrap_or(48000),
            })
        },
        image,
        hdr: matches!(trc, "smpte2084" | "arib-std-b67"),
        size,
        audio_only: false,
    })
}

pub const TONEMAP: &str = "zscale=t=linear:npl=203,format=gbrpf32le,zscale=p=bt709,tonemap=mobius:desat=0,zscale=t=bt709:m=bt709:r=tv";

/// Hardware encoders that actually work on this machine (short test encode).
static HW: OnceLock<Vec<String>> = OnceLock::new();
/// VA-API render node the VA-API encoders were tested on (Linux).
static VAAPI_DEVICE: OnceLock<Option<String>> = OnceLock::new();

/// Hardware encoders, if detection has finished (no waiting; for the UI).
pub fn hw_encoders_ready() -> Option<&'static Vec<String>> {
    HW.get()
}

/// VA-API device for the `*_vaapi` encoders (`-vaapi_device`), once detection has run.
pub fn vaapi_device() -> Option<&'static str> {
    VAAPI_DEVICE.get().and_then(|d| d.as_deref())
}

/// Encodes two black frames with `enc`; VA-API encoders get `dev` and their frames uploaded to it.
fn encodes(ffmpeg: &Path, enc: &str, dev: Option<&str>) -> bool {
    let mut c = command(ffmpeg);
    c.args(["-hide_banner", "-v", "error"]);
    if let Some(d) = dev {
        c.args(["-vaapi_device", d]);
    }
    c.args(["-f", "lavfi", "-i", "color=c=black:s=256x256:d=0.1", "-frames:v", "2"]);
    if dev.is_some() {
        c.args(["-vf", "format=nv12,hwupload"]);
    }
    c.args(["-c:v", enc, "-f", "null", "-"]);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

pub fn hw_encoders() -> &'static Vec<String> {
    HW.get_or_init(|| {
        let Ok(t) = require() else {
            let _ = VAAPI_DEVICE.set(None);
            return vec![];
        };
        let list = command(&t.ffmpeg)
            .args(["-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let has = |e: &&str| list.contains(*e);
        let direct: Vec<&str> =
            ["h264_nvenc", "hevc_nvenc", "av1_nvenc", "h264_qsv", "hevc_qsv", "av1_qsv", "h264_amf", "hevc_amf", "av1_amf"].into_iter().filter(has).collect();
        // VA-API (Intel and AMD on Linux) needs a render node: the first one where any VA-API encoder works
        let vaapi: Vec<&str> = if cfg!(windows) { vec![] } else { ["h264_vaapi", "hevc_vaapi", "av1_vaapi"].into_iter().filter(has).collect() };
        let mut nodes: Vec<String> = std::fs::read_dir("/dev/dri")
            .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path().to_string_lossy().to_string()).filter(|p| p.contains("renderD")).collect())
            .unwrap_or_default();
        nodes.sort();
        let ff = t.ffmpeg.as_path();
        let (mut found, mut dev) = std::thread::scope(|s| {
            let direct_h: Vec<_> = direct.iter().map(|e| s.spawn(move || encodes(ff, e, None).then(|| e.to_string()))).collect();
            let vaapi_h = s.spawn(|| {
                for n in &nodes {
                    let ok: Vec<String> = vaapi.iter().filter(|e| encodes(ff, e, Some(n))).map(|e| e.to_string()).collect();
                    if !ok.is_empty() {
                        return (ok, Some(n.clone()));
                    }
                }
                (vec![], None)
            });
            let found: Vec<String> = direct_h.into_iter().filter_map(|h| h.join().ok().flatten()).collect();
            let (va, dev) = vaapi_h.join().unwrap_or_default();
            ((found, va), dev)
        });
        found.0.append(&mut found.1);
        let _ = VAAPI_DEVICE.set(dev.take());
        found.0
    })
}
