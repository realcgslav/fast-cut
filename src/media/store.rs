//! Project media: preview proxy (indexed MJPEG frames; random access to any frame in a few ms), PCM audio
//! (memory-mapped), waveform and a cache of decoded frames. Everything is computed in the background, once per file.

use super::ffmpeg;
use crate::core::project::{Media, MediaMeta};
use crate::settings::cache_dir;
use anyhow::{Context, Result, bail};
use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

/// Longer side of the preview proxy.
pub const PROXY_LONG: u32 = 1280;
pub const SAMPLE_RATE: u32 = 48_000;
/// Waveform samples per second.
pub const PEAKS_PER_SEC: usize = 200;

#[derive(Clone)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

// ———————————————————————————— frame cache ————————————————————————————

struct CacheEntry {
    frame: Arc<Frame>,
    used: u64,
}

pub struct FrameCache {
    map: Mutex<HashMap<(u64, u32), CacheEntry>>,
    bytes: AtomicU64,
    tick: AtomicU64,
    budget: u64,
}

impl FrameCache {
    fn new(budget: u64) -> Self {
        FrameCache { map: Mutex::new(HashMap::new()), bytes: AtomicU64::new(0), tick: AtomicU64::new(0), budget }
    }
    pub fn get(&self, key: (u64, u32)) -> Option<Arc<Frame>> {
        let mut m = self.map.lock();
        let e = m.get_mut(&key)?;
        e.used = self.tick.fetch_add(1, Ordering::Relaxed);
        Some(e.frame.clone())
    }
    pub fn contains(&self, key: (u64, u32)) -> bool {
        self.map.lock().contains_key(&key)
    }
    pub fn put(&self, key: (u64, u32), frame: Arc<Frame>) {
        let size = frame.rgba.len() as u64;
        let mut m = self.map.lock();
        let used = self.tick.fetch_add(1, Ordering::Relaxed);
        if m.insert(key, CacheEntry { frame, used }).is_none() {
            self.bytes.fetch_add(size, Ordering::Relaxed);
        }
        if self.bytes.load(Ordering::Relaxed) > self.budget {
            // drop the least recently used quarter
            let mut v: Vec<((u64, u32), u64)> = m.iter().map(|(k, e)| (*k, e.used)).collect();
            v.sort_by_key(|x| x.1);
            for (k, _) in v.iter().take(v.len() / 4 + 1) {
                if let Some(e) = m.remove(k) {
                    self.bytes.fetch_sub(e.frame.rgba.len() as u64, Ordering::Relaxed);
                }
            }
        }
    }
}

pub static FRAMES: LazyLock<FrameCache> = LazyLock::new(|| FrameCache::new(900 * 1024 * 1024));

/// Frame decoding pool (separate from the global rayon pool, so export and preview do not starve each other).
pub static DECODE_POOL: LazyLock<rayon::ThreadPool> = LazyLock::new(|| {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("dekoder-{i}")).build().unwrap()
});

pub fn decode_jpeg(data: &[u8]) -> Result<Frame> {
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(data, opts);
    let rgba = d.decode().map_err(|e| anyhow::anyhow!("jpeg: {e:?}"))?;
    let (w, h) = d.dimensions().unwrap_or((0, 0));
    Ok(Frame { w: w as u32, h: h as u32, rgba })
}

// ———————————————————————————— proxy ————————————————————————————

pub struct Proxy {
    dir: PathBuf,
    index: RwLock<Vec<(u64, u32)>>,
    file: Mutex<Option<File>>,
    pub complete: AtomicBool,
    pub total: AtomicU32,
    pub w: AtomicU32,
    pub h: AtomicU32,
}

#[cfg(windows)]
fn read_at(f: &File, buf: &mut [u8], off: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut done = 0;
    while done < buf.len() {
        let n = f.seek_read(&mut buf[done..], off + done as u64)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        done += n;
    }
    Ok(())
}
#[cfg(not(windows))]
fn read_at(f: &File, buf: &mut [u8], off: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    f.read_exact_at(buf, off)
}

impl Proxy {
    fn new(dir: PathBuf) -> Self {
        Proxy {
            dir,
            index: RwLock::new(vec![]),
            file: Mutex::new(None),
            complete: AtomicBool::new(false),
            total: AtomicU32::new(0),
            w: AtomicU32::new(0),
            h: AtomicU32::new(0),
        }
    }
    pub fn frames(&self) -> usize {
        self.index.read().len()
    }
    fn data_path(&self) -> PathBuf {
        self.dir.join("klatki.mjpg")
    }
    fn index_path(&self) -> PathBuf {
        self.dir.join("indeks.bin")
    }
    /// Finished proxy from disk.
    fn load(&self) -> bool {
        let Ok(b) = std::fs::read(self.index_path()) else { return false };
        if b.len() < 8 || !self.data_path().is_file() {
            return false;
        }
        let (w, h) = (u32::from_le_bytes(b[0..4].try_into().unwrap()), u32::from_le_bytes(b[4..8].try_into().unwrap()));
        let idx: Vec<(u64, u32)> =
            b[8..].chunks_exact(12).map(|c| (u64::from_le_bytes(c[0..8].try_into().unwrap()), u32::from_le_bytes(c[8..12].try_into().unwrap()))).collect();
        if idx.is_empty() {
            return false;
        }
        self.w.store(w, Ordering::Relaxed);
        self.h.store(h, Ordering::Relaxed);
        self.total.store(idx.len() as u32, Ordering::Relaxed);
        *self.index.write() = idx;
        self.complete.store(true, Ordering::Release);
        true
    }
    fn save_index(&self) -> Result<()> {
        let idx = self.index.read();
        let mut b = Vec::with_capacity(8 + idx.len() * 12);
        b.extend_from_slice(&self.w.load(Ordering::Relaxed).to_le_bytes());
        b.extend_from_slice(&self.h.load(Ordering::Relaxed).to_le_bytes());
        for (o, l) in idx.iter() {
            b.extend_from_slice(&o.to_le_bytes());
            b.extend_from_slice(&l.to_le_bytes());
        }
        crate::util::write_atomic(&self.index_path(), &b)?;
        Ok(())
    }
    pub fn read_jpeg(&self, n: usize) -> Option<Vec<u8>> {
        let (off, len) = *self.index.read().get(n)?;
        let mut g = self.file.lock();
        if g.is_none() {
            *g = File::open(self.data_path()).ok();
        }
        let f = g.as_ref()?;
        let mut buf = vec![0u8; len as usize];
        read_at(f, &mut buf, off).ok()?;
        Some(buf)
    }
}

/// Proxy size for a w×h picture (longer side PROXY_LONG, even numbers).
pub fn proxy_size(w: u32, h: u32) -> (u32, u32) {
    let long = w.max(h).max(1);
    let k = (PROXY_LONG as f64 / long as f64).min(1.0);
    let ev = |v: f64| ((v / 2.0).round() * 2.0).max(2.0) as u32;
    (ev(w as f64 * k), ev(h as f64 * k))
}

fn build_proxy(p: &Proxy, src: &Path, meta: &MediaMeta, fps: &str, cancel: &AtomicBool, hw: bool) -> Result<()> {
    std::fs::create_dir_all(&p.dir)?;
    let (pw, ph) = proxy_size(meta.width, meta.height);
    p.w.store(pw, Ordering::Relaxed);
    p.h.store(ph, Ordering::Relaxed);
    p.total.store((meta.duration * meta.fps().max(1.0)).ceil() as u32, Ordering::Relaxed);
    let mut vf = vec![format!("fps={fps}"), format!("scale={pw}:{ph}:flags=fast_bilinear")];
    if meta.hdr {
        vf.insert(1, ffmpeg::TONEMAP.into());
    }
    vf.push("format=yuvj420p".into());
    let mut cmd = ffmpeg::ffmpeg()?;
    if hw {
        cmd.args(["-hwaccel", "auto"]);
    }
    cmd.arg("-i").arg(src).args(["-an", "-sn", "-vf", &vf.join(","), "-c:v", "mjpeg", "-q:v", "4", "-f", "image2pipe", "pipe:1"]);
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("ffmpeg (proxy)")?;
    let mut out = BufReader::with_capacity(1 << 20, child.stdout.take().unwrap());
    let mut data = File::create(p.data_path())?;
    let mut off: u64 = 0;
    let mut buf: Vec<u8> = Vec::with_capacity(1 << 20);
    let mut chunk = vec![0u8; 1 << 18];
    let mut scan = 0usize;
    p.index.write().clear();
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            bail!(t!("przerwane", "cancelled"));
        }
        let n = out.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        // JPEG frames end with the EOI marker (FF D9); inside the data 0xFF is always followed by a zero byte
        let mut start = 0usize;
        let mut i = scan.max(1);
        while i < buf.len() {
            if buf[i - 1] == 0xFF && buf[i] == 0xD9 {
                let frame = &buf[start..=i];
                data.write_all(frame)?;
                p.index.write().push((off, frame.len() as u32));
                off += frame.len() as u64;
                start = i + 1;
                i = start + 1;
                continue;
            }
            i += 1;
        }
        buf.drain(..start);
        scan = buf.len().max(1);
    }
    data.flush()?;
    let status = child.wait()?;
    if !status.success() || p.frames() == 0 {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        bail!("proxy: {}", err.trim().lines().last().unwrap_or("ffmpeg"));
    }
    p.total.store(p.frames() as u32, Ordering::Relaxed);
    p.save_index()?;
    p.complete.store(true, Ordering::Release);
    Ok(())
}

// ———————————————————————————— audio ————————————————————————————

/// Memory-mapped PCM s16le stereo 48 kHz.
pub struct Pcm {
    map: memmap2::Mmap,
}

impl Pcm {
    pub fn samples(&self) -> &[i16] {
        let b: &[u8] = &self.map;
        // safe: mmap is page-aligned and the length is cut to whole samples
        unsafe { std::slice::from_raw_parts(b.as_ptr() as *const i16, b.len() / 2) }
    }
    /// Number of stereo frames.
    pub fn frames(&self) -> usize {
        self.map.len() / 4
    }
}

fn build_pcm(dir: &Path, src: &Path) -> Result<Arc<Pcm>> {
    let path = dir.join("dzwiek.pcm");
    let done = dir.join("dzwiek.ok");
    if !done.is_file() {
        std::fs::create_dir_all(dir)?;
        let out = ffmpeg::ffmpeg()?
            .arg("-i")
            .arg(src)
            .args(["-vn", "-sn", "-ac", "2", "-ar", "48000", "-c:a", "pcm_s16le", "-f", "s16le", "-y"])
            .arg(&path)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()?;
        if !out.status.success() {
            bail!(tf!("dźwięk: {}", "audio: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        std::fs::write(&done, b"1")?;
    }
    let f = File::open(&path)?;
    let map = unsafe { memmap2::Mmap::map(&f)? };
    Ok(Arc::new(Pcm { map }))
}

/// Waveform: maximum |sample| in buckets of 1/PEAKS_PER_SEC s (0–255), computed in parallel.
fn build_peaks(pcm: &Pcm) -> Vec<u8> {
    use rayon::prelude::*;
    let s = pcm.samples();
    let per = (SAMPLE_RATE as usize / PEAKS_PER_SEC) * 2;
    s.par_chunks(per)
        .map(|c| {
            let m = c.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0;
            // square-root scale: quieter speech is visible too
            (m.sqrt() * 255.0).min(255.0) as u8
        })
        .collect()
}

// ———————————————————————————— file handle ————————————————————————————

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Pending,
    Working(f32),
    Ready,
    Failed(String),
}

pub struct MediaHandle {
    pub id: String,
    pub key: u64,
    pub path: PathBuf,
    pub meta: MediaMeta,
    pub proxy: Arc<Proxy>,
    pub image: RwLock<Option<Arc<Frame>>>,
    pub pcm: RwLock<Option<Arc<Pcm>>>,
    pub peaks: RwLock<Option<Arc<Vec<u8>>>>,
    pub status: RwLock<Status>,
    pub cancel: AtomicBool,
    pub fps: f64,
}

impl MediaHandle {
    /// Proxy frame number at file time t.
    pub fn frame_index(&self, t: f64) -> usize {
        let n = (t * self.fps + 1e-6).floor().max(0.0) as usize;
        let total = self.proxy.total.load(Ordering::Relaxed) as usize;
        if total > 0 { n.min(total - 1) } else { n }
    }
    pub fn ready(&self) -> bool {
        self.meta.image || self.meta.audio_only || self.proxy.complete.load(Ordering::Acquire)
    }
    /// Frame from the cache (no decoding).
    pub fn cached(&self, n: usize) -> Option<Arc<Frame>> {
        if self.meta.image {
            return self.image.read().clone();
        }
        FRAMES.get((self.key, n as u32))
    }
    /// Decodes a frame (blocking). None when the proxy does not have it yet.
    pub fn decode(&self, n: usize) -> Option<Arc<Frame>> {
        if self.meta.image {
            return self.image.read().clone();
        }
        if let Some(f) = FRAMES.get((self.key, n as u32)) {
            return Some(f);
        }
        let jpg = self.proxy.read_jpeg(n)?;
        let f = Arc::new(decode_jpeg(&jpg).ok()?);
        FRAMES.put((self.key, n as u32), f.clone());
        Some(f)
    }
    /// Nearest available frame ≤ n (while the proxy is being built).
    pub fn nearest_available(&self, n: usize) -> Option<usize> {
        let have = self.proxy.frames();
        (have > 0).then(|| n.min(have - 1))
    }
    /// Decodes frames missing from the cache in the background.
    pub fn prefetch(self: &Arc<Self>, frames: impl IntoIterator<Item = usize>) {
        if self.meta.image {
            return;
        }
        let have = self.proxy.frames();
        for n in frames {
            if n >= have || FRAMES.contains((self.key, n as u32)) || !INFLIGHT.lock().insert((self.key, n as u32)) {
                continue;
            }
            let me = self.clone();
            DECODE_POOL.spawn(move || {
                me.decode(n);
                INFLIGHT.lock().remove(&(me.key, n as u32));
            });
        }
    }
}

static INFLIGHT: LazyLock<Mutex<std::collections::HashSet<(u64, u32)>>> = LazyLock::new(|| Mutex::new(Default::default()));

/// Limits the number of parallel ffmpeg jobs (proxies), so the disk is not overwhelmed.
static JOB_SLOTS: LazyLock<(Mutex<usize>, parking_lot::Condvar)> = LazyLock::new(|| (Mutex::new(0), parking_lot::Condvar::new()));
fn with_slot<T>(f: impl FnOnce() -> T) -> T {
    let (m, cv) = &*JOB_SLOTS;
    {
        let mut g = m.lock();
        while *g >= 2 {
            cv.wait(&mut g);
        }
        *g += 1;
    }
    let r = f();
    *m.lock() -= 1;
    cv.notify_one();
    r
}

fn load_image(path: &Path, dir: &Path) -> Result<Frame> {
    let img = match image::open(path) {
        Ok(i) => i,
        Err(_) => {
            // HEIC/AVIF and others: through ffmpeg to PNG
            std::fs::create_dir_all(dir)?;
            let png = dir.join("obraz.png");
            if !png.is_file() {
                let out = ffmpeg::ffmpeg()?.arg("-i").arg(path).args(["-frames:v", "1", "-y"]).arg(&png).output()?;
                if !out.status.success() {
                    bail!(tf!("obraz: {}", "image: {}", String::from_utf8_lossy(&out.stderr).trim()));
                }
            }
            image::open(&png)?
        }
    };
    // pictures larger than 2560 px are scaled down (the preview is smaller anyway)
    let img = if img.width().max(img.height()) > 2560 { img.resize(2560, 2560, image::imageops::FilterType::Triangle) } else { img };
    let rgba = img.to_rgba8();
    Ok(Frame { w: rgba.width(), h: rgba.height(), rgba: rgba.into_raw() })
}

pub struct Store {
    pub items: RwLock<HashMap<String, Arc<MediaHandle>>>,
    pub fps: RwLock<String>,
    pub fps_f: RwLock<f64>,
    /// state change of any file (the UI refreshes)
    pub epoch: AtomicU64,
    pub repaint: RwLock<Option<egui::Context>>,
}

impl Store {
    pub fn new() -> Self {
        Store {
            items: RwLock::new(HashMap::new()),
            fps: RwLock::new("30".into()),
            fps_f: RwLock::new(30.0),
            epoch: AtomicU64::new(0),
            repaint: RwLock::new(None),
        }
    }
    pub fn get(&self, id: &str) -> Option<Arc<MediaHandle>> {
        self.items.read().get(id).cloned()
    }
    fn bump(&self) {
        self.epoch.fetch_add(1, Ordering::Relaxed);
        if let Some(c) = self.repaint.read().as_ref() {
            c.request_repaint();
        }
    }
    pub fn set_fps(&self, rational: &str, f: f64) {
        *self.fps.write() = rational.to_string();
        *self.fps_f.write() = f;
    }
    pub fn clear(&self) {
        for h in self.items.read().values() {
            h.cancel.store(true, Ordering::Relaxed);
        }
        self.items.write().clear();
    }
    /// Registers a file and starts the proxy, audio and waveform in the background.
    pub fn add(self: &Arc<Self>, m: &Media) -> Arc<MediaHandle> {
        if let Some(h) = self.get(&m.id) {
            return h;
        }
        let fps = self.fps.read().clone();
        let key_s = crate::util::file_key(&m.path, &format!("{fps}|{PROXY_LONG}|v1"));
        let key = u64::from_str_radix(&key_s, 16).unwrap_or(0);
        let dir = cache_dir().join(&key_s);
        let h = Arc::new(MediaHandle {
            id: m.id.clone(),
            key,
            path: m.path.clone(),
            meta: m.meta.clone(),
            proxy: Arc::new(Proxy::new(dir.clone())),
            image: RwLock::new(None),
            pcm: RwLock::new(None),
            peaks: RwLock::new(None),
            status: RwLock::new(Status::Pending),
            cancel: AtomicBool::new(false),
            fps: *self.fps_f.read(),
        });
        self.items.write().insert(m.id.clone(), h.clone());
        let me = self.clone();
        let hh = h.clone();
        std::thread::Builder::new()
            .name(format!("media-{}", m.id))
            .spawn(move || {
                let r = me.prepare(&hh, &dir);
                *hh.status.write() = match r {
                    Ok(()) => Status::Ready,
                    Err(e) => Status::Failed(e.to_string()),
                };
                me.bump();
            })
            .ok();
        h
    }

    fn prepare(&self, h: &Arc<MediaHandle>, dir: &Path) -> Result<()> {
        if h.meta.image {
            let f = load_image(&h.path, dir)?;
            *h.image.write() = Some(Arc::new(f));
            self.bump();
            return Ok(());
        }
        // audio and waveform first (a few seconds), proxy alongside
        let audio = h.meta.audio.is_some();
        let fps = self.fps.read().clone();
        std::thread::scope(|s| -> Result<()> {
            let a = s.spawn(|| -> Result<()> {
                if !audio {
                    return Ok(());
                }
                let pcm = build_pcm(dir, &h.path)?;
                let peaks_path = dir.join("fala.bin");
                let peaks = match std::fs::read(&peaks_path) {
                    Ok(p) if !p.is_empty() => p,
                    _ => {
                        let p = build_peaks(&pcm);
                        let _ = std::fs::write(&peaks_path, &p);
                        p
                    }
                };
                *h.pcm.write() = Some(pcm);
                *h.peaks.write() = Some(Arc::new(peaks));
                self.bump();
                Ok(())
            });
            if h.meta.audio_only {
                // audio only: no picture proxy
            } else if !h.proxy.load() {
                *h.status.write() = Status::Working(0.0);
                let hw = crate::settings::get().hw_decode;
                let r = with_slot(|| {
                    // progress for the UI
                    let p2 = h.proxy.clone();
                    let st = h.clone();
                    let stop = Arc::new(AtomicBool::new(false));
                    let stop2 = stop.clone();
                    let rp = self.repaint.read().clone();
                    let t = std::thread::spawn(move || {
                        while !stop2.load(Ordering::Relaxed) {
                            let tot = p2.total.load(Ordering::Relaxed).max(1) as f32;
                            *st.status.write() = Status::Working((p2.frames() as f32 / tot).min(1.0));
                            if let Some(c) = &rp {
                                c.request_repaint();
                            }
                            std::thread::sleep(std::time::Duration::from_millis(120));
                        }
                    });
                    let mut r = build_proxy(&h.proxy, &h.path, &h.meta, &fps, &h.cancel, hw);
                    if r.is_err() && hw && !h.cancel.load(Ordering::Relaxed) {
                        r = build_proxy(&h.proxy, &h.path, &h.meta, &fps, &h.cancel, false);
                    }
                    stop.store(true, Ordering::Relaxed);
                    let _ = t.join();
                    r
                });
                r?;
            }
            a.join().map_err(|_| anyhow::anyhow!(t!("wątek dźwięku", "audio thread")))??;
            Ok(())
        })
    }
}

pub fn load_image_pub(path: &Path, dir: &Path) -> Result<Frame> {
    load_image(path, dir)
}
