//! App settings (ElevenLabs key, FFmpeg folder) and data directories.

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::LazyLock;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub elevenlabs_key: String,
    pub ffmpeg_dir: Option<PathBuf>,
    pub export_dir: Option<PathBuf>,
    pub import_dir: Option<PathBuf>,
    pub snap: bool,
    pub hw_decode: bool,
    pub ui_scale: f32,
    /// branding: user logo (PNG/JPG/WebP) and end card (a video appended at the end)
    pub logo_path: Option<PathBuf>,
    pub logo_pos: crate::core::style::LogoPos,
    /// logo width as a fraction of the frame width
    pub logo_size: f64,
    pub logo_opacity: f64,
    pub outro_path: Option<PathBuf>,
    /// rulers and guides on the preview
    pub rulers: bool,
    /// interface language: "" = system, "pl", "en"
    pub language: String,
}

/// Application directories (Windows: %APPDATA%\FastCut and %LOCALAPPDATA%\FastCut, Linux: ~/.local/share/fastcut, ~/.cache/fastcut).
pub fn dirs() -> Option<directories::ProjectDirs> {
    static MIGRATED: std::sync::Once = std::sync::Once::new();
    MIGRATED.call_once(migrate_legacy_dirs);
    directories::ProjectDirs::from("", "", "FastCut")
}

/// Versions before 0.3 kept data on Windows in `%APPDATA%\<organisation>\FastCut` (and the same under
/// `%LOCALAPPDATA%`); move such a folder to the new place once.
fn migrate_legacy_dirs() {
    #[cfg(windows)]
    {
        let Some(new) = directories::ProjectDirs::from("", "", "FastCut") else { return };
        // data_dir() = <root>\data, data_local_dir() = <local root>\data
        for to in [new.data_dir(), new.data_local_dir()] {
            let Some(to) = to.parent() else { continue };
            let (Some(base), Some(name)) = (to.parent(), to.file_name()) else { continue };
            if to.exists() {
                continue;
            }
            // <base>\<organisation>\FastCut with the app's data folder inside
            let found = std::fs::read_dir(base)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path().join(name))
                .find(|p| p.join("data").is_dir() && p.parent() != Some(base));
            if let Some(from) = found {
                let _ = std::fs::rename(&from, to);
                if let Some(org) = from.parent() {
                    let _ = std::fs::remove_dir(org); // only if empty
                }
            }
        }
    }
}

pub fn data_dir() -> PathBuf {
    dirs().map(|d| d.data_dir().to_path_buf()).unwrap_or_else(|| std::env::temp_dir().join("FastCut"))
}

pub fn cache_dir() -> PathBuf {
    let d = dirs().map(|d| d.cache_dir().to_path_buf()).unwrap_or_else(|| std::env::temp_dir().join("FastCut").join("cache"));
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn projects_dir() -> PathBuf {
    let d = data_dir().join("projekty");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn path() -> PathBuf {
    data_dir().join("ustawienia.json")
}

static SETTINGS: LazyLock<RwLock<Settings>> = LazyLock::new(|| {
    let s = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice::<Settings>(&b).ok()).unwrap_or(Settings {
        snap: true,
        hw_decode: true,
        ui_scale: 1.0,
        ..Default::default()
    });
    let mut s = s;
    if s.logo_size <= 0.0 {
        s.logo_size = 0.12;
    }
    if s.logo_opacity <= 0.0 {
        s.logo_opacity = 0.9;
    }
    RwLock::new(s)
});

pub fn get() -> Settings {
    SETTINGS.read().clone()
}

pub fn update(f: impl FnOnce(&mut Settings)) {
    let mut s = SETTINGS.write();
    f(&mut s);
    let _ = std::fs::create_dir_all(data_dir());
    if let Ok(b) = serde_json::to_vec_pretty(&*s) {
        let _ = crate::util::write_atomic(&path(), &b);
    }
}
