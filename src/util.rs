//! Small helpers: atomic writes, file hashes, time formatting.

use std::io::Write;
use std::path::Path;

pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// FNV-1a 64: a stable hash (cache directory names).
pub fn fnv(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// File key: path, size and modification time.
pub fn file_key(path: &Path, extra: &str) -> String {
    let meta = std::fs::metadata(path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    format!("{:016x}", fnv(format!("{}|{size}|{mtime}|{extra}", path.display()).as_bytes()))
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn new_id() -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let c = CTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{:010x}", fnv(format!("{n}-{c}").as_bytes()) & 0xff_ffff_ffff)
}

/// Timecode HH:MM:SS:FF.
pub fn timecode(t: f64, fps: f64) -> String {
    // everything from a single frame count (1.9999999 s is frame 60, not "1 s and 29 frames")
    let fr = fps.round().max(1.0) as i64;
    let total = (t.max(0.0) * fps + 1e-3).floor() as i64;
    let secs = total / fr;
    format!("{:02}:{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60, total % fr)
}

/// Readable time: 1:05, 12:03:05.
pub fn short_time(t: f64) -> String {
    let t = t.max(0.0).round() as i64;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

pub fn fmt_size(b: u64) -> String {
    let s = if b > 1_000_000_000 { format!("{:.2} GB", b as f64 / 1e9) } else { format!("{:.1} MB", b as f64 / 1e6) };
    // decimal comma in Polish
    if crate::i18n::pl() { s.replace('.', ",") } else { s }
}

pub fn plural<'a>(n: usize, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    if n == 1 {
        return one;
    }
    let (d, h) = (n % 10, n % 100);
    if (2..=4).contains(&d) && !(12..=14).contains(&h) { few } else { many }
}
