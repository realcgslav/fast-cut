//! Project: files, V1 tape, words, edit, V2 overlays and style. Saved as JSON.

use super::captions::Word;
use super::clips::{Clip, ZoomPlan};
use super::look::Look;
use super::style::Style;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

const EPS: f64 = 1e-3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioMeta {
    pub codec: String,
    pub channels: u32,
    pub sample_rate: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaMeta {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps_num: u32,
    pub fps_den: u32,
    pub codec: String,
    #[serde(default)]
    pub audio: Option<AudioMeta>,
    #[serde(default)]
    pub image: bool,
    #[serde(default)]
    pub hdr: bool,
    #[serde(default)]
    pub size: u64,
    /// audio only (mp3, wav…)
    #[serde(default)]
    pub audio_only: bool,
}

impl MediaMeta {
    pub fn fps(&self) -> f64 {
        if self.fps_den == 0 { 30.0 } else { self.fps_num as f64 / self.fps_den as f64 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    pub meta: MediaMeta,
    /// speech transcribed for this file
    #[serde(default)]
    pub transcribed: bool,
    /// Parts of the file (file time) already sent to transcription. Empty with `transcribed` = the whole file
    /// (projects from before partial transcription).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spoken: Vec<(f64, f64)>,
}

impl Media {
    /// Parts of the file with transcribed speech.
    pub fn covered(&self) -> Vec<(f64, f64)> {
        if self.spoken.is_empty() && self.transcribed { vec![(0.0, self.meta.duration)] } else { self.spoken.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overlay {
    pub id: String,
    pub m: String,
    /// output (sequence) time
    pub start: f64,
    #[serde(rename = "in")]
    pub in_: f64,
    pub out: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    /// video track above V1: 0 = V2, 1 = V3…
    #[serde(default)]
    pub track: u32,
    /// linked audio clip (A2+), moves together with the video, as in DaVinci
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_link: Option<String>,
}

/// Audio track above A1 (music, voice-over).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioTrack {
    pub volume: f64,
    pub muted: bool,
}

impl Default for AudioTrack {
    fn default() -> Self {
        AudioTrack { volume: 1.0, muted: false }
    }
}

/// Audio clip on an A2+ track (output time, not affected by V1 cuts).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioClip {
    pub id: String,
    pub m: String,
    pub track: u32,
    pub start: f64,
    #[serde(rename = "in")]
    pub in_: f64,
    pub out: f64,
    pub volume: f64,
}

impl AudioClip {
    pub fn len(&self) -> f64 {
        self.out - self.in_
    }
    pub fn end(&self) -> f64 {
        self.start + self.len()
    }
}

/// Guide on the preview (fraction of the frame's width or height).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub vertical: bool,
    pub pos: f64,
}

impl Overlay {
    pub fn len(&self) -> f64 {
        self.out - self.in_
    }
    pub fn end(&self) -> f64 {
        self.start + self.len()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TranscribeSettings {
    pub lang: String,
    pub keyterms: String,
    pub digits: bool,
}

impl Default for TranscribeSettings {
    fn default() -> Self {
        Self { lang: "pl".into(), keyterms: String::new(), digits: true }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub created: u64,
    pub updated: u64,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub media: BTreeMap<String, Media>,
    /// order of files on the V1 tape
    pub tape: Vec<String>,
    pub words: Vec<Word>,
    pub clips: Vec<Clip>,
    pub overlays: Vec<Overlay>,
    pub style: Style,
    #[serde(default)]
    pub transcribe: TranscribeSettings,
    #[serde(default = "default_quality")]
    pub quality: String,
    #[serde(default)]
    pub zoom: ZoomPlan,
    #[serde(default)]
    pub last_export: Option<PathBuf>,
    /// number of video tracks above V1 (V2…)
    #[serde(default = "one")]
    pub video_tracks: u32,
    /// audio tracks above A1 (A2…)
    #[serde(default)]
    pub audio_tracks: Vec<AudioTrack>,
    #[serde(default)]
    pub audio_clips: Vec<AudioClip>,
    #[serde(default)]
    pub guides: Vec<Guide>,
    /// A1 (audio of the V1 videos)
    #[serde(default)]
    pub main_muted: bool,
    #[serde(default = "one_f")]
    pub main_volume: f64,
}

fn one_f() -> f64 {
    1.0
}

fn one() -> u32 {
    1
}

fn default_quality() -> String {
    "facebook".into()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub m: String,
    pub off: f64,
    pub dur: f64,
}

impl Project {
    pub fn fps(&self) -> f64 {
        self.fps_num as f64 / self.fps_den.max(1) as f64
    }
    pub fn fps_rational(&self) -> String {
        if self.fps_den == 1 { self.fps_num.to_string() } else { format!("{}/{}", self.fps_num, self.fps_den) }
    }
    pub fn landscape(&self) -> bool {
        self.width > self.height
    }
    pub fn file_dur(&self, m: &str) -> f64 {
        self.media.get(m).map(|x| x.meta.duration).unwrap_or(0.0)
    }
    pub fn segments(&self) -> Vec<Seg> {
        segments_of(&self.tape, |m| self.file_dur(m))
    }
    pub fn tape_len(&self) -> f64 {
        self.segments().iter().map(|s| s.dur).sum()
    }
    pub fn bounds(&self) -> Vec<f64> {
        bounds(&self.segments())
    }
}

pub fn segments_of(tape: &[String], dur: impl Fn(&str) -> f64) -> Vec<Seg> {
    let mut off = 0.0;
    tape.iter()
        .map(|m| {
            let s = Seg { m: m.clone(), off, dur: dur(m) };
            off += s.dur;
            s
        })
        .collect()
}

/// File starts from the second file on: cuts do not merge into one stretch here.
pub fn bounds(tape: &[Seg]) -> Vec<f64> {
    tape.iter().skip(1).map(|s| s.off).collect()
}

pub fn seg_at(tape: &[Seg], t: f64) -> Option<&Seg> {
    tape.iter().rev().find(|s| t >= s.off - EPS).or(tape.first())
}

/// Clips split at file boundaries.
pub fn split_at_bounds(clips: &[Clip], gr: &[f64]) -> Vec<Clip> {
    let mut out = vec![];
    for c in clips {
        let mut start = c.start;
        for &g in gr {
            if g > start + EPS && g < c.end - EPS {
                out.push(Clip { start, end: g, ..c.clone() });
                start = g;
            }
        }
        out.push(Clip { start, ..c.clone() });
    }
    out
}

/// New order of files on the tape: words and clips move with their file.
pub fn reorder(p: &Project, words: &[Word], clips: &[Clip], order: &[String]) -> (Vec<String>, Vec<Word>, Vec<Clip>) {
    let old = p.segments();
    let mut tape: Vec<String> = order.iter().filter(|m| old.iter().any(|o| &o.m == *m)).cloned().collect();
    for o in &old {
        if !tape.contains(&o.m) {
            tape.push(o.m.clone());
        }
    }
    let new = segments_of(&tape, |m| p.file_dur(m));
    let new_off = |m: &str| new.iter().find(|s| s.m == m).map(|s| s.off).unwrap_or(0.0);
    let mut w2: Vec<Word> = words
        .iter()
        .map(|w| {
            let z = seg_at(&old, (w.start + w.end) / 2.0).unwrap();
            let d = new_off(&z.m) - z.off;
            Word { start: w.start + d, end: w.end + d, ..w.clone() }
        })
        .collect();
    w2.sort_by(|a, b| a.start.total_cmp(&b.start));
    // the order of clips on the timeline stays (files on the tape are only a store of sources)
    let c2: Vec<Clip> = split_at_bounds(clips, &bounds(&old))
        .into_iter()
        .map(|c| {
            let z = seg_at(&old, (c.start + c.end) / 2.0).unwrap();
            let d = new_off(&z.m) - z.off;
            Clip { start: c.start + d, end: c.end + d, ..c }
        })
        .collect();
    (tape, w2, c2)
}

/// Adds file `m` (already in `media`) after the file at index `after` and gives it one full-length clip.
pub fn insert_file(p: &Project, words: &[Word], clips: &[Clip], m: &str, after: Option<usize>) -> (Vec<String>, Vec<Word>, Vec<Clip>) {
    let old = p.segments();
    let i = after.map(|a| (a + 1).min(old.len())).unwrap_or(old.len());
    let mut order: Vec<String> = old.iter().map(|o| o.m.clone()).collect();
    order.insert(i, m.to_string());
    let mut tmp = p.clone();
    tmp.tape = old.iter().map(|o| o.m.clone()).chain([m.to_string()]).collect();
    let end_seg = tmp.segments().last().cloned().unwrap();
    let mut cl = if clips.is_empty() { vec![Clip::new(0.0, old.iter().map(|o| o.dur).sum())] } else { clips.to_vec() };
    cl.push(Clip::new(end_seg.off, end_seg.off + end_seg.dur));
    reorder(&tmp, words, &cl, &order)
}

/// Whether the edit uses file `m`.
pub fn file_in_edit(tape: &[Seg], clips: &[Clip], m: &str) -> bool {
    tape.iter().find(|x| x.m == m).is_some_and(|o| clips.iter().any(|c| c.end > o.off + EPS && c.start < o.off + o.dur - EPS))
}
