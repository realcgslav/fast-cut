//! Playback: audio through cpal is the clock; the picture follows it. Cuts play without gaps (the mixer reads PCM
//! straight from the track), with 5 ms fades at the joins as in export.

use crate::core::clips::{Clip, clip_runs};
use crate::core::project::Seg;
use crate::media::store::{MediaHandle, SAMPLE_RATE};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

/// A piece to play: a continuous part of the track in output time.
#[derive(Clone)]
struct Run {
    seq: f64,
    start: f64,
    end: f64,
}

/// An A2+ audio clip in output time.
#[derive(Clone)]
pub struct Extra {
    pub start: f64,
    pub in_: f64,
    pub end: f64,
    pub gain: f32,
    pub h: Arc<MediaHandle>,
}

pub struct Snapshot {
    runs: Vec<Run>,
    segs: Vec<(Seg, Option<Arc<MediaHandle>>)>,
    pub duration: f64,
    pub extras: Vec<Extra>,
    /// A1 volume (0 = muted)
    pub main_gain: f32,
}

fn sample_pcm(h: &MediaHandle, t: f64) -> (f32, f32) {
    let g = h.pcm.read();
    let Some(pcm) = g.as_ref() else { return (0.0, 0.0) };
    let x = t * SAMPLE_RATE as f64;
    let i = x.floor() as isize;
    let s = pcm.samples();
    if i < 0 || (i as usize + 1) * 2 + 1 >= s.len() {
        return (0.0, 0.0);
    }
    let i = i as usize;
    let f = (x - i as f64) as f32;
    let l = s[i * 2] as f32 * (1.0 - f) + s[i * 2 + 2] as f32 * f;
    let r = s[i * 2 + 1] as f32 * (1.0 - f) + s[i * 2 + 3] as f32 * f;
    (l / 32768.0, r / 32768.0)
}

impl Snapshot {
    pub fn new(clips: &[Clip], bounds: &[f64], segs: Vec<(Seg, Option<Arc<MediaHandle>>)>) -> Self {
        let runs0 = clip_runs(clips, bounds);
        let mut acc = 0.0;
        let runs = runs0
            .iter()
            .map(|r| {
                let x = Run { seq: acc, start: r.start, end: r.end };
                acc += r.end - r.start;
                x
            })
            .collect();
        Snapshot { runs, segs, duration: acc, extras: vec![], main_gain: 1.0 }
    }
    fn run_at(&self, s: f64, hint: &mut usize) -> Option<usize> {
        let n = self.runs.len();
        if n == 0 {
            return None;
        }
        let ok = |i: usize| {
            let r = &self.runs[i];
            s >= r.seq && s < r.seq + (r.end - r.start)
        };
        if *hint < n && ok(*hint) {
            return Some(*hint);
        }
        if *hint + 1 < n && ok(*hint + 1) {
            *hint += 1;
            return Some(*hint);
        }
        let i = self.runs.partition_point(|r| r.seq <= s).checked_sub(1)?;
        ok(i).then(|| {
            *hint = i;
            i
        })
    }
    fn sample(&self, t: f64, seg_hint: &mut usize) -> (f32, f32) {
        let n = self.segs.len();
        if n == 0 {
            return (0.0, 0.0);
        }
        if !(*seg_hint < n && t >= self.segs[*seg_hint].0.off - 1e-6 && t < self.segs[*seg_hint].0.off + self.segs[*seg_hint].0.dur) {
            *seg_hint = self.segs.iter().rposition(|(s, _)| t >= s.off - 1e-6).unwrap_or(0);
        }
        let (seg, h) = &self.segs[*seg_hint];
        let Some(h) = h else { return (0.0, 0.0) };
        let g = h.pcm.read();
        let Some(pcm) = g.as_ref() else { return (0.0, 0.0) };
        let x = (t - seg.off) * SAMPLE_RATE as f64;
        let i = x.floor() as isize;
        let s = pcm.samples();
        if i < 0 || (i as usize + 1) * 2 + 1 >= s.len() {
            return (0.0, 0.0);
        }
        let i = i as usize;
        let f = (x - i as f64) as f32;
        let l = s[i * 2] as f32 * (1.0 - f) + s[i * 2 + 2] as f32 * f;
        let r = s[i * 2 + 1] as f32 * (1.0 - f) + s[i * 2 + 3] as f32 * f;
        (l / 32768.0, r / 32768.0)
    }
}

pub struct Player {
    snap: Arc<RwLock<Arc<Snapshot>>>,
    /// position (output time) as f64 bits
    pos: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    loop_range: Arc<RwLock<Option<(f64, f64)>>>,
    pub volume: Arc<RwLock<f32>>,
    _stream: Option<cpal::Stream>,
    has_audio: bool,
    started: Option<(Instant, f64)>,
}

fn load(a: &AtomicU64) -> f64 {
    f64::from_bits(a.load(Ordering::Acquire))
}
fn store(a: &AtomicU64, v: f64) {
    a.store(v.to_bits(), Ordering::Release);
}

impl Player {
    pub fn new() -> Self {
        let snap = Arc::new(RwLock::new(Arc::new(Snapshot::new(&[], &[], vec![]))));
        let pos = Arc::new(AtomicU64::new(0f64.to_bits()));
        let playing = Arc::new(AtomicBool::new(false));
        let loop_range = Arc::new(RwLock::new(None));
        let volume = Arc::new(RwLock::new(1.0f32));
        let stream = Self::open_stream(snap.clone(), pos.clone(), playing.clone(), loop_range.clone(), volume.clone());
        let has_audio = stream.is_some();
        Player { snap, pos, playing, loop_range, volume, _stream: stream, has_audio, started: None }
    }

    fn open_stream(
        snap: Arc<RwLock<Arc<Snapshot>>>,
        pos: Arc<AtomicU64>,
        playing: Arc<AtomicBool>,
        loop_range: Arc<RwLock<Option<(f64, f64)>>>,
        volume: Arc<RwLock<f32>>,
    ) -> Option<cpal::Stream> {
        let host = cpal::default_host();
        let dev = host.default_output_device()?;
        let sup = dev.default_output_config().ok()?;
        let channels = sup.channels() as usize;
        let rate = sup.sample_rate().0 as f64;
        let cfg = cpal::StreamConfig { channels: sup.channels(), sample_rate: sup.sample_rate(), buffer_size: cpal::BufferSize::Default };
        let mut run_hint = 0usize;
        let mut seg_hint = 0usize;
        let fade = 0.005;
        let mut render = move |out: &mut [f32]| {
            if !playing.load(Ordering::Acquire) {
                out.fill(0.0);
                return;
            }
            let sn = snap.read().clone();
            let vol = *volume.read();
            let lr = *loop_range.read();
            let mut s = load(&pos);
            let dt = 1.0 / rate;
            for frame in out.chunks_mut(channels) {
                if let Some((a, b)) = lr {
                    if s >= b {
                        s = a;
                    }
                }
                let (mut l, mut r) = (0.0f32, 0.0f32);
                if s >= sn.duration {
                    playing.store(false, Ordering::Release);
                    s = sn.duration;
                } else if let Some(i) = sn.run_at(s, &mut run_hint) {
                    let run = &sn.runs[i];
                    let local = s - run.seq;
                    let t = run.start + local;
                    let (a, b) = sn.sample(t, &mut seg_hint);
                    let len = run.end - run.start;
                    let mut g = 1.0f64;
                    if i > 0 && local < fade {
                        g = local / fade;
                    }
                    if i + 1 < sn.runs.len() && len - local < fade {
                        g = g.min((len - local) / fade);
                    }
                    l = a * g as f32 * sn.main_gain;
                    r = b * g as f32 * sn.main_gain;
                }
                // A2+: music and voice-over (output time), 10 ms fades at the edges
                for x in &sn.extras {
                    if s >= x.start && s < x.end {
                        let u = s - x.start;
                        let g = ((u / 0.01).min((x.end - s) / 0.01)).min(1.0) as f32 * x.gain;
                        let (a, b) = sample_pcm(&x.h, x.in_ + u);
                        l += a * g;
                        r += b * g;
                    }
                }
                l = (l * vol).clamp(-1.0, 1.0);
                r = (r * vol).clamp(-1.0, 1.0);
                if channels >= 2 {
                    frame[0] = l;
                    frame[1] = r;
                    for c in frame.iter_mut().skip(2) {
                        *c = 0.0;
                    }
                } else {
                    frame[0] = (l + r) * 0.5;
                }
                if playing.load(Ordering::Relaxed) {
                    s += dt;
                }
            }
            store(&pos, s);
        };
        let err = |e| eprintln!("{}", tf!("dźwięk: {e}", "audio: {e}"));
        let stream = match sup.sample_format() {
            cpal::SampleFormat::F32 => dev.build_output_stream(&cfg, move |d: &mut [f32], _| render(d), err, None).ok()?,
            cpal::SampleFormat::I16 => {
                let mut buf: Vec<f32> = vec![];
                dev.build_output_stream(
                    &cfg,
                    move |d: &mut [i16], _| {
                        buf.resize(d.len(), 0.0);
                        render(&mut buf);
                        for (o, v) in d.iter_mut().zip(&buf) {
                            *o = (v.clamp(-1.0, 1.0) * 32767.0) as i16;
                        }
                    },
                    err,
                    None,
                )
                .ok()?
            }
            _ => return None,
        };
        stream.play().ok()?;
        Some(stream)
    }

    pub fn set_snapshot(&self, s: Snapshot) {
        *self.snap.write() = Arc::new(s);
    }
    pub fn duration(&self) -> f64 {
        self.snap.read().duration
    }
    pub fn is_playing(&mut self) -> bool {
        let p = self.playing.load(Ordering::Acquire);
        if !self.has_audio && p {
            // clock without an audio device
            if let Some((t0, s0)) = self.started {
                let mut s = s0 + t0.elapsed().as_secs_f64();
                if let Some((a, b)) = *self.loop_range.read() {
                    if s >= b {
                        s = a + (s - a) % (b - a).max(0.01);
                    }
                }
                let d = self.duration();
                if s >= d {
                    s = d;
                    self.playing.store(false, Ordering::Release);
                }
                store(&self.pos, s);
            }
        }
        self.playing.load(Ordering::Acquire)
    }
    pub fn position(&self) -> f64 {
        load(&self.pos)
    }
    pub fn seek(&mut self, s: f64) {
        store(&self.pos, s.clamp(0.0, self.duration()));
        if self.playing.load(Ordering::Acquire) {
            self.started = Some((Instant::now(), s));
        }
    }
    pub fn play(&mut self) {
        let d = self.duration();
        if self.position() >= d - 1e-3 {
            store(&self.pos, 0.0);
        }
        if let Some((a, b)) = *self.loop_range.read() {
            let p = self.position();
            if p < a || p >= b {
                store(&self.pos, a);
            }
        }
        self.started = Some((Instant::now(), self.position()));
        self.playing.store(true, Ordering::Release);
    }
    pub fn pause(&mut self) {
        self.playing.store(false, Ordering::Release);
        self.started = None;
    }
    pub fn set_loop(&self, r: Option<(f64, f64)>) {
        *self.loop_range.write() = r;
    }
    pub fn loop_range(&self) -> Option<(f64, f64)> {
        *self.loop_range.read()
    }
}
