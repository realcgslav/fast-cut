//! FFmpeg embedded in the executable (feature `bundled-ffmpeg`): unpacked to local data on first start.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

static PAYLOAD: &[u8] = include_bytes!("../../vendor/ffmpeg.tar.xz");
const ID: &str = include_str!("../../vendor/ffmpeg.id");

fn base() -> PathBuf {
    crate::settings::dirs().map(|d| d.data_local_dir().to_path_buf()).unwrap_or_else(|| std::env::temp_dir().join("FastCut"))
}

fn complete(d: &Path) -> bool {
    use super::ffmpeg::exe;
    d.join(exe("ffmpeg")).is_file() && d.join(exe("ffprobe")).is_file()
}

/// Directory with ffmpeg and ffprobe; unpacks them if they are not there yet.
pub fn dir() -> Result<PathBuf> {
    let base = base();
    let dst = base.join(format!("ffmpeg-{}", ID.trim()));
    if complete(&dst) {
        return Ok(dst);
    }
    // unpack next to it and rename at the end: the target directory is always complete
    let tmp = base.join(format!("ffmpeg-{}.{}.tmp", ID.trim(), std::process::id()));
    std::fs::create_dir_all(&tmp).with_context(|| tmp.display().to_string())?;
    let r = unpack(&tmp).and_then(|_| {
        if !complete(&tmp) {
            bail!(t!("niepełna paczka FFmpeg", "incomplete FFmpeg archive"));
        }
        match std::fs::rename(&tmp, &dst) {
            Ok(()) => Ok(()),
            // another running copy of the program got there first
            Err(_) if complete(&dst) => Ok(()),
            Err(e) => Err(e.into()),
        }
    });
    if tmp.exists() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    r.map(|_| dst)
}

fn unpack(to: &Path) -> Result<()> {
    let xz = lzma_rust2::XzReader::new(PAYLOAD, false);
    tar::Archive::new(std::io::BufReader::with_capacity(1 << 20, xz)).unpack(to)?;
    Ok(())
}
