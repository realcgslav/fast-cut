//! Editor state and editing operations (no drawing): captions, cuts, overlays, undo, saving, export, transcription.

use crate::core::captions::{Caption, Word, realign};
use crate::core::clips::{Clip, ClipMap, cut_ranges, edit_captions, pauses, plan_zooms};
use crate::core::look::Look;
use crate::core::numbers::numbers_to_digits;
use crate::core::project::{AudioClip, AudioTrack, Media, Overlay, Project, Seg, insert_file, reorder, split_at_bounds};
use crate::export;
use crate::media::store::{MediaHandle, Store};
use crate::playback::{Extra, Player, Snapshot};
use crate::util::plural;
use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone)]
pub struct Snap {
    words: Vec<Word>,
    clips: Vec<Clip>,
    overlays: Vec<Overlay>,
    tape: Vec<String>,
    audio_clips: Vec<AudioClip>,
    audio_tracks: Vec<AudioTrack>,
    video_tracks: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Blade,
}

pub enum Toast {
    Info(String),
    Error(String),
}

/// Words of one file (file time) and the parts of the file they come from.
/// How the captions list brings a caption into view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CaptionScroll {
    /// only when it is out of view (playback, arrow keys, a new caption)
    Reveal,
    /// to the middle of the list (selected somewhere else, e.g. on the timeline)
    Center,
}

pub type TranscribeResult = Vec<(String, Vec<crate::core::spans::Span>, Vec<Word>)>;

pub struct TranscribeJob {
    pub rx: crossbeam_channel::Receiver<Result<TranscribeResult, String>>,
    /// `Some`: only the missing parts of these files, existing captions stay; `None`: everything again
    pub only: Option<Vec<String>>,
    pub started: Instant,
}

pub struct Editor {
    pub p: Project,
    pub path: PathBuf,
    pub store: Arc<Store>,
    pub player: Player,
    // derived
    pub segs: Vec<Seg>,
    pub bounds: Vec<f64>,
    pub map: ClipMap,
    pub captions: Vec<Caption>,
    /// changes with every caption or style change (invalidates layouts and the caption layer)
    pub cap_gen: u64,
    /// changes with every edit change (thumbnails, waveform)
    pub edit_gen: u64,
    // selection
    pub sel_words: BTreeSet<usize>,
    pub sel_anchor: Option<usize>,
    pub clip_sel: BTreeSet<usize>,
    pub clip_anchor: Option<usize>,
    pub ovl_sel: HashSet<String>,
    pub aud_sel: HashSet<String>,
    /// ids of audio clips linked to overlays
    pub linked_audio: HashSet<String>,
    /// track that new overlays (0 = V2) and new audio (0 = A2) go to
    pub active_vtrack: u32,
    pub active_atrack: u32,
    // undo
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    // tools
    pub tool: Tool,
    pub snap: bool,
    pub looping: bool,
    pub doubt_only: bool,
    pub find: String,
    pub replace: String,
    pub find_open: bool,
    pub fullscreen: bool,
    pub show_shortcuts: bool,
    pub show_transcribe: bool,
    pub editing: Option<(usize, String, String)>,
    pub focus_caption: Option<usize>,
    /// when the last caption was added by hand (a quick second click must not add another one)
    caption_added_at: Option<std::time::Instant>,
    /// select the whole text when the caption field gets focus (a new caption's placeholder)
    pub select_all_on_focus: bool,
    /// Captions list scroll request. Clicking in the list itself never scrolls it.
    pub scroll_to_caption: Option<(usize, CaptionScroll)>,
    // saving
    pub dirty: bool,
    pub last_change: Instant,
    pub saved_at: Option<Instant>,
    // jobs
    pub render: Option<export::Job>,
    pub render_result: Option<Result<PathBuf, String>>,
    pub transcribing: Option<TranscribeJob>,
    pub transcribe_err: Option<String>,
    pub toasts: Vec<(Toast, Instant)>,
    /// playhead time while the player is stopped (output time)
    pub head: f64,
    pub zoom_seed: u32,
    /// preview of the frame at the edge being trimmed (output time); the playhead stays put
    pub preview_at: Option<f64>,
    pub preview_label: &'static str,
    /// where files were dropped on V1 (timeline time), used instead of the playhead
    pub drop_at: Option<f64>,
}

pub fn project_file(id: &str) -> PathBuf {
    crate::settings::projects_dir().join(format!("{id}.json"))
}

impl Editor {
    pub fn open(p: Project, store: Arc<Store>) -> Self {
        store.clear();
        store.set_fps(&p.fps_rational(), p.fps());
        for m in p.media.values() {
            store.add(m);
        }
        let path = project_file(&p.id);
        let mut e = Editor {
            p,
            path,
            store,
            player: Player::new(),
            segs: vec![],
            bounds: vec![],
            map: ClipMap::default(),
            captions: vec![],
            cap_gen: 1,
            edit_gen: 1,
            sel_words: BTreeSet::new(),
            sel_anchor: None,
            clip_sel: BTreeSet::new(),
            clip_anchor: None,
            ovl_sel: HashSet::new(),
            aud_sel: HashSet::new(),
            linked_audio: HashSet::new(),
            active_vtrack: 0,
            active_atrack: 0,
            undo: vec![],
            redo: vec![],
            tool: Tool::Select,
            snap: crate::settings::get().snap,
            looping: false,
            doubt_only: false,
            find: String::new(),
            replace: String::new(),
            find_open: false,
            fullscreen: false,
            show_shortcuts: false,
            show_transcribe: false,
            editing: None,
            focus_caption: None,
            caption_added_at: None,
            select_all_on_focus: false,
            scroll_to_caption: None,
            dirty: false,
            last_change: Instant::now(),
            saved_at: None,
            render: None,
            render_result: None,
            transcribing: None,
            transcribe_err: None,
            toasts: vec![],
            head: 0.0,
            zoom_seed: 1,
            preview_at: None,
            preview_label: t!("Krawędź klipu", "Clip edge"),
            drop_at: None,
        };
        e.linked_audio = e.p.overlays.iter().filter_map(|o| o.audio_link.clone()).collect();
        e.rebuild();
        e.show_transcribe = e.p.words.is_empty();
        e
    }

    pub fn fps(&self) -> f64 {
        self.p.fps()
    }

    pub fn toast(&mut self, s: impl Into<String>) {
        self.toasts.push((Toast::Info(s.into()), Instant::now()));
    }
    pub fn error(&mut self, s: impl Into<String>) {
        self.toasts.push((Toast::Error(s.into()), Instant::now()));
    }

    pub fn handle(&self, m: &str) -> Option<Arc<MediaHandle>> {
        self.store.get(m)
    }

    // ———————————————— derived ————————————————

    /// After every change of the tape or the edit: time map, captions, player.
    pub fn rebuild(&mut self) {
        self.segs = self.p.segments();
        self.bounds = self.p.bounds();
        let tl = self.p.tape_len();
        let clips = if self.p.clips.is_empty() { vec![Clip::new(0.0, tl)] } else { self.p.clips.clone() };
        // clip order = timeline order (not sorted by source)
        let clips: Vec<Clip> = split_at_bounds(&clips, &self.bounds).into_iter().filter(|c| c.end - c.start > 0.005).collect();
        self.p.clips = clips;
        self.map = ClipMap::new(&self.p.clips, None);
        self.update_audio();
        self.edit_gen += 1;
        self.regroup();
        self.clip_sel.retain(|&i| i < self.p.clips.len());
    }

    /// New project frame size and frame rate. Changing the frame rate rebuilds the previews (proxies use the project frame rate).
    pub fn set_format(&mut self, w: u32, h: u32, fps_num: u32, fps_den: u32) {
        let (w, h) = ((w.max(16) / 2) * 2, (h.max(16) / 2) * 2);
        let fps_changed = (fps_num, fps_den) != (self.p.fps_num, self.p.fps_den);
        let was_landscape = self.p.landscape();
        self.p.width = w;
        self.p.height = h;
        self.p.fps_num = fps_num;
        self.p.fps_den = fps_den.max(1);
        // captions at the default height follow the frame orientation
        if was_landscape != self.p.landscape() {
            let (a, b) = if self.p.landscape() { (0.72, 0.84) } else { (0.84, 0.72) };
            if (self.p.style.y - a).abs() < 0.02 {
                self.p.style.y = b;
            }
        }
        if fps_changed {
            let playing = self.player.is_playing();
            if playing {
                self.toggle_play();
            }
            self.store.clear();
            self.store.set_fps(&self.p.fps_rational(), self.p.fps());
            for m in self.p.media.values() {
                self.store.add(m);
            }
        }
        self.rebuild();
        self.touch();
        {
            let fps = format!("{:.3}", self.p.fps()).trim_end_matches('0').trim_end_matches('.').to_string();
            self.toast(t!(format!("Projekt: {}×{} · {} kl./s", w, h, fps.replace('.', ",")), format!("Project: {}×{} · {} fps", w, h, fps)));
        }
    }

    /// After a change of clip framing only (no length change): the map and the player stay.
    pub fn rebuild_light(&mut self) {
        self.map = ClipMap::new(&self.p.clips, None);
        self.edit_gen += 1;
    }

    /// Loop: the selected clip or overlay plays over and over.
    pub fn toggle_loop(&mut self) {
        if self.looping {
            self.looping = false;
            self.player.set_loop(None);
            return;
        }
        let range = if let Some(id) = self.ovl_sel.iter().next() {
            self.p.overlays.iter().find(|o| &o.id == id).map(|o| (o.start, o.end()))
        } else if let Some(&i) = self.clip_sel.iter().next() {
            Some((self.map.seq[i], self.map.seq[i] + self.p.clips[i].len()))
        } else {
            None
        };
        match range {
            Some((a, b)) => {
                self.looping = true;
                self.player.set_loop(Some((a, b)));
                self.seek_seq(a);
                if !self.player.is_playing() {
                    self.player.play();
                }
            }
            None => self.error(t!("Zaznacz klip albo wstawkę na osi, żeby odtwarzać je w pętli.", "Select a clip or an overlay on the timeline to loop it.")),
        }
    }

    /// Playback mixer: A1 and A2+ clips with track volumes.
    pub fn update_audio(&mut self) {
        let segs: Vec<(Seg, Option<Arc<MediaHandle>>)> = self.segs.iter().map(|s| (s.clone(), self.store.get(&s.m))).collect();
        let mut snap = Snapshot::new(&self.p.clips, &self.bounds, segs);
        snap.main_gain = if self.p.main_muted { 0.0 } else { self.p.main_volume as f32 };
        snap.extras = self
            .p
            .audio_clips
            .iter()
            .filter_map(|c| {
                let tr = self.p.audio_tracks.get(c.track as usize)?;
                if tr.muted {
                    return None;
                }
                Some(Extra { start: c.start, in_: c.in_, end: c.end(), gain: (c.volume * tr.volume) as f32, h: self.store.get(&c.m)? })
            })
            .collect();
        self.player.set_snapshot(snap);
    }

    pub fn regroup(&mut self) {
        self.captions = edit_captions(&self.p.words, &self.p.clips, &self.p.style.group_options(), &self.bounds);
        self.cap_gen += 1;
    }

    pub fn style_changed(&mut self, regroup: bool) {
        if regroup {
            self.regroup();
        } else {
            self.cap_gen += 1;
        }
        self.touch();
    }

    pub fn touch(&mut self) {
        self.dirty = true;
        self.last_change = Instant::now();
    }

    // ———————————————— time ————————————————

    /// Output time under the playhead.
    /// Output time under the playhead (always the real playhead, never the edge preview).
    pub fn seq_time(&mut self) -> f64 {
        if self.player.is_playing() { self.player.position() } else { self.head }
    }

    /// Time of the previewed frame: while trimming (not playing) the frame at the edge, otherwise the playhead.
    pub fn view_time(&mut self) -> f64 {
        match self.preview_at {
            Some(p) if !self.player.is_playing() => p,
            _ => self.seq_time(),
        }
    }
    /// Source (tape) time under the playhead.
    pub fn src_time(&mut self) -> f64 {
        let s = self.seq_time();
        self.map.to_src(s)
    }
    pub fn frame_start(&self, s: f64) -> f64 {
        (s * self.fps() + 1e-3).floor() / self.fps()
    }
    pub fn seek_seq(&mut self, s: f64) {
        let d = self.map.duration;
        let s = s.clamp(0.0, (d - 0.5 / self.fps()).max(0.0));
        self.head = s;
        self.player.seek(s);
    }
    pub fn seek_src(&mut self, t: f64) {
        let s = self.map.to_seq(t);
        self.seek_seq(s);
    }
    pub fn toggle_play(&mut self) {
        if self.player.is_playing() {
            self.head = self.player.position();
            self.player.pause();
        } else {
            self.player.seek(self.head);
            self.player.play();
        }
    }
    pub fn step(&mut self, d: f64) {
        if self.player.is_playing() {
            self.toggle_play();
        }
        let s = self.head + d;
        self.seek_seq(s);
    }
    pub fn step_frame(&mut self, dir: f64) {
        let f = self.fps();
        let n = (self.head * f + 1e-3).floor() + dir;
        let s = (n + 0.5) / f;
        if self.player.is_playing() {
            self.toggle_play();
        }
        self.seek_seq(s.max(0.0));
    }
    pub fn jump_caption(&mut self, dir: i32) {
        let s = self.seq_time();
        let starts: Vec<f64> = self.captions.iter().map(|c| c.start).collect();
        let target = if dir > 0 { starts.iter().copied().find(|x| *x > s + 0.02) } else { starts.iter().rev().copied().find(|x| *x < s - 0.15) };
        if let Some(t) = target {
            self.seek_seq(t + 0.001);
            if let Some(i) = starts.iter().position(|x| *x == t) {
                self.scroll_to_caption = Some((i, CaptionScroll::Reveal));
            }
        }
    }
    /// Caption under the playhead (captions are in timeline time).
    pub fn caption_under_head(&mut self) -> Option<usize> {
        let s = self.seq_time() - self.p.style.offset;
        crate::core::captions::caption_at(&self.captions, s)
    }

    // ———————————————— undo ————————————————

    fn snapshot(&self) -> Snap {
        Snap {
            words: self.p.words.clone(),
            clips: self.p.clips.clone(),
            overlays: self.p.overlays.clone(),
            tape: self.p.tape.clone(),
            audio_clips: self.p.audio_clips.clone(),
            audio_tracks: self.p.audio_tracks.clone(),
            video_tracks: self.p.video_tracks,
        }
    }
    pub fn push_undo(&mut self) {
        let s = self.snapshot();
        self.undo.push(s);
        if self.undo.len() > 300 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self, redo: bool) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some(s) = from.pop() else { return };
        let cur = Snap {
            words: self.p.words.clone(),
            clips: self.p.clips.clone(),
            overlays: self.p.overlays.clone(),
            tape: self.p.tape.clone(),
            audio_clips: self.p.audio_clips.clone(),
            audio_tracks: self.p.audio_tracks.clone(),
            video_tracks: self.p.video_tracks,
        };
        to.push(cur);
        self.p.words = s.words;
        self.p.clips = s.clips;
        self.p.overlays = s.overlays;
        self.p.tape = s.tape;
        self.p.audio_clips = s.audio_clips;
        self.p.audio_tracks = s.audio_tracks;
        self.p.video_tracks = s.video_tracks;
        self.aud_sel.retain(|id| self.p.audio_clips.iter().any(|o| &o.id == id));
        self.linked_audio = self.p.overlays.iter().filter_map(|o| o.audio_link.clone()).collect();
        self.sel_words.clear();
        self.clip_sel.clear();
        self.ovl_sel.retain(|id| self.p.overlays.iter().any(|o| &o.id == id));
        self.editing = None;
        self.rebuild();
        self.touch();
        let h = self.head;
        self.seek_seq(h);
    }

    // ———————————————— captions ————————————————

    /// Changes a caption's text (realign: unchanged words keep their times, "|" splits the caption).
    pub fn commit_caption(&mut self, i: usize, value: &str, orig: &str) {
        let Some(cap) = self.captions.get(i) else { return };
        if cap.text() != orig {
            return; // captions were regrouped in the meantime
        }
        if value.trim() == orig.trim() && !value.contains('|') {
            return;
        }
        let idx = cap.word_idx.clone();
        if value.replace('|', "").trim().is_empty() {
            // all text erased: the caption goes, the video stays
            self.sel_words = idx.into_iter().collect();
            self.delete_selected_captions();
            return;
        }
        let old: Vec<Word> = idx.iter().map(|&k| self.p.words[k].clone()).collect();
        let (em, cs) = (old[0].em, old[0].cs.clone());
        let manual = old[0].manual;
        let mut new = realign(&old, value);
        let last = new.len().saturating_sub(1);
        for (k, w) in new.iter_mut().enumerate() {
            w.em = em;
            w.cs = cs.clone();
            if manual {
                // hand-placed text stays one caption whatever its length; "|" still splits it
                w.manual = true;
                w.join_next = k < last && !w.break_after;
            }
        }
        self.push_undo();
        let (a, b) = (idx[0], *idx.last().unwrap());
        self.p.words.splice(a..=b, new);
        self.sel_words.clear();
        self.regroup();
        self.touch();
    }

    // ———————————————— caption track: moving, retiming, adding text ————————————————

    /// Continuous stretch of source around timeline time `s` (clips that follow each other in the source, within
    /// one file): its start and end on the timeline. Inside it timeline and source time differ by a constant.
    pub fn run_bounds_seq(&self, s: f64) -> Option<(f64, f64)> {
        let k = self.map.clip_at_seq(s)?;
        let clips = &self.map.clips;
        let bounds = self.p.bounds();
        let joined = |a: usize, b: usize| (clips[a].end - clips[b].start).abs() < 1e-3 && !bounds.iter().any(|g| (g - clips[b].start).abs() < 1e-3);
        let (mut lo, mut hi) = (k, k);
        while lo > 0 && joined(lo - 1, lo) {
            lo -= 1;
        }
        while hi + 1 < clips.len() && joined(hi, hi + 1) {
            hi += 1;
        }
        Some((self.map.seq[lo], self.map.seq[hi] + clips[hi].len()))
    }

    /// Makes caption `i` a fixed object: its words always form this one caption (no split by length, no merge
    /// with the caption before or after). Called when a caption is moved or retimed by hand.
    pub fn pin_caption(&mut self, i: usize) {
        let Some(c) = self.captions.get(i) else { return };
        let idx = c.word_idx.clone();
        let (Some(&first), Some(&last)) = (idx.first(), idx.last()) else { return };
        for &k in &idx {
            if let Some(w) = self.p.words.get_mut(k) {
                w.join_next = k != last;
                w.break_after = k == last;
            }
        }
        if let Some(prev) = first.checked_sub(1).and_then(|k| self.p.words.get_mut(k)) {
            prev.break_after = true;
        }
        self.regroup();
    }

    /// Where caption `i` may move: the stretch of source it sits in, between its neighbours (timeline time).
    pub fn caption_room(&self, i: usize) -> Option<(f64, f64)> {
        let c = self.captions.get(i)?;
        let (wa, wb) = (c.words[0].start, c.words.last()?.end);
        let (mut lo, mut hi) = self.run_bounds_seq((wa + wb) / 2.0)?;
        if let Some(prev) = i.checked_sub(1).and_then(|k| self.captions.get(k)) {
            lo = lo.max(prev.words.last().map(|w| w.end).unwrap_or(lo).min(wa));
        }
        if let Some(next) = self.captions.get(i + 1) {
            hi = hi.min(next.words[0].start.max(wb));
        }
        Some((lo, hi))
    }

    /// Puts the words `idx` (originally `orig`, source time) so that their span, `orig_seq` on the timeline,
    /// becomes `new_seq`; times inside are stretched in proportion. No undo step (the caller makes one).
    pub fn retime_words(&mut self, idx: &[usize], orig: &[Word], orig_seq: (f64, f64), new_seq: (f64, f64)) {
        let (Some(first), Some(last)) = (orig.first(), orig.last()) else { return };
        let (oa, ob) = (first.start, last.end);
        let (na, nb) = (oa + (new_seq.0 - orig_seq.0), ob + (new_seq.1 - orig_seq.1));
        let k = if ob - oa > 1e-6 { (nb - na) / (ob - oa) } else { 1.0 };
        for (&i, w) in idx.iter().zip(orig) {
            if let Some(x) = self.p.words.get_mut(i) {
                x.start = na + (w.start - oa) * k;
                x.end = na + (w.end - oa) * k;
            }
        }
        self.regroup();
        self.touch();
    }

    /// Free place for a new caption starting at timeline time `s` (moved past a caption that is there):
    /// `(start, end)`, at most 2 s, inside one stretch of source and before the next caption. `None` when
    /// there is less than 0.3 s.
    pub fn free_slot(&self, s: f64) -> Option<(f64, f64)> {
        let dur = self.map.duration;
        if dur <= 0.0 {
            return None;
        }
        let mut s = s.clamp(0.0, (dur - 0.05).max(0.0));
        if let Some(c) = self.captions.iter().find(|c| s >= c.words[0].start && s < c.words.last().map(|w| w.end).unwrap_or(c.end)) {
            s = c.words.last().map(|w| w.end).unwrap_or(c.end);
        }
        let (_, hi) = self.run_bounds_seq(s)?;
        let next = self.captions.iter().map(|c| c.words[0].start).filter(|&a| a > s + 1e-6).fold(hi, f64::min);
        let e = (s + 2.0).min(next);
        (e - s >= 0.3).then_some((s, e))
    }

    /// Free place right after caption `i`.
    pub fn slot_after_caption(&self, i: usize) -> Option<(f64, f64)> {
        let c = self.captions.get(i)?;
        self.free_slot(c.words.last()?.end)
    }

    /// New text box on the caption track at timeline time `s` (after the caption there, if any), up to 2 s long;
    /// selected and opened for editing. Returns the new caption's index.
    pub fn add_text_caption(&mut self, s: f64) -> Option<usize> {
        if self.caption_added_at.is_some_and(|t| t.elapsed().as_secs_f64() < 0.35) {
            return None;
        }
        let Some((s, e)) = self.free_slot(s) else {
            if self.map.duration <= 0.0 {
                self.error(t!("Najpierw dodaj nagranie na oś czasu.", "Add a video to the timeline first."));
            } else {
                self.error(t!("Tu nie ma miejsca na napis.", "There is no room for a caption here."));
            }
            return None;
        };
        let src = self.map.to_src(s);
        let mut w = Word::new(t!("Tekst", "Text"), src, src + (e - s));
        w.manual = true;
        // always a caption of its own: never merged with the text before or after it
        w.break_after = true;
        self.push_undo();
        let at = self.p.words.partition_point(|x| x.start <= src);
        if let Some(prev) = at.checked_sub(1).and_then(|k| self.p.words.get_mut(k)) {
            prev.break_after = true;
            prev.join_next = false;
        }
        self.p.words.insert(at, w);
        self.caption_added_at = Some(std::time::Instant::now());
        self.regroup();
        self.touch();
        self.clear_selection();
        self.sel_words.insert(at);
        let i = self.captions.iter().position(|c| c.word_idx.contains(&at))?;
        self.focus_caption = Some(i);
        self.scroll_to_caption = Some((i, CaptionScroll::Reveal));
        Some(i)
    }

    /// Opens caption `i` for typing in the captions panel, the one place where caption text is edited.
    pub fn edit_caption_text(&mut self, i: usize, select_all: bool) {
        let Some(t) = self.captions.get(i).map(|c| c.text()) else { return };
        if self.player.is_playing() {
            self.toggle_play();
        }
        self.editing = Some((i, t.clone(), t));
        self.focus_caption = Some(i);
        self.select_all_on_focus = select_all;
    }

    /// New caption at timeline time `s` (see `add_text_caption`), opened for typing with its placeholder selected.
    /// Text being typed elsewhere is kept first.
    pub fn add_caption_and_edit(&mut self, s: f64) {
        if let Some((i, buf, orig)) = self.editing.take() {
            self.commit_caption(i, &buf, &orig);
        }
        if let Some(n) = self.add_text_caption(s) {
            self.edit_caption_text(n, true);
        }
    }

    /// Removes caption `i` from the caption track (the video stays as it is).
    pub fn delete_caption(&mut self, i: usize) {
        let Some(c) = self.captions.get(i) else { return };
        if self.editing.as_ref().is_some_and(|e| e.0 == i) {
            self.editing = None;
        }
        self.sel_words = c.word_idx.iter().copied().collect();
        self.delete_selected_captions();
    }

    /// Removes the selected captions' text from the caption track (the video stays as it is).
    pub fn delete_selected_captions(&mut self) {
        if self.sel_words.is_empty() {
            return;
        }
        self.push_undo();
        let n = self.selected_captions().len();
        let sel = std::mem::take(&mut self.sel_words);
        let mut k = 0;
        self.p.words.retain(|_| {
            let keep = !sel.contains(&k);
            k += 1;
            keep
        });
        self.sel_anchor = None;
        // caption numbers shift: an open text field would point at another caption
        self.editing = None;
        self.focus_caption = None;
        self.regroup();
        self.touch();
        self.toast(t!(
            format!("Usunięto {n} {}. Obraz bez zmian, Ctrl+Z cofa.", plural(n, "napis", "napisy", "napisów")),
            format!("Deleted {n} {}. The video is unchanged, Ctrl+Z undoes.", en_plural(n, "caption", "captions"))
        ));
    }

    pub fn is_selected(&self, c: &Caption) -> bool {
        c.word_idx.iter().any(|w| self.sel_words.contains(w))
    }
    pub fn selected_captions(&self) -> Vec<usize> {
        self.captions.iter().enumerate().filter(|(_, c)| self.is_selected(c)).map(|(i, _)| i).collect()
    }
    pub fn select_caption(&mut self, i: usize, range: bool, toggle: bool) {
        self.clip_sel.clear();
        self.ovl_sel.clear();
        let Some(cap) = self.captions.get(i) else { return };
        let words = cap.word_idx.clone();
        if range {
            if let Some(a) = self.sel_anchor {
                let (lo, hi) = if a < i { (a, i) } else { (i, a) };
                if !toggle {
                    self.sel_words.clear();
                }
                for c in &self.captions[lo..=hi.min(self.captions.len() - 1)] {
                    self.sel_words.extend(c.word_idx.iter().copied());
                }
                return;
            }
        }
        if toggle {
            if words.iter().any(|w| self.sel_words.contains(w)) {
                for w in &words {
                    self.sel_words.remove(w);
                }
            } else {
                self.sel_words.extend(words);
            }
        } else {
            self.sel_words.clear();
            self.sel_words.extend(words);
        }
        self.sel_anchor = Some(i);
    }
    pub fn select_all(&mut self) {
        self.sel_words = (0..self.p.words.len()).collect();
        self.clip_sel.clear();
        self.ovl_sel.clear();
    }
    pub fn clear_selection(&mut self) -> bool {
        let had = !self.sel_words.is_empty() || !self.clip_sel.is_empty() || !self.ovl_sel.is_empty() || !self.aud_sel.is_empty();
        self.sel_words.clear();
        self.sel_anchor = None;
        self.clip_sel.clear();
        self.ovl_sel.clear();
        self.aud_sel.clear();
        had
    }
    /// Highlights the selected captions (or the caption under the playhead).
    pub fn toggle_emphasis(&mut self) {
        let mut caps = self.selected_captions();
        if caps.is_empty() {
            if let Some(i) = self.caption_under_head() {
                caps.push(i);
            }
        }
        if caps.is_empty() {
            return;
        }
        let on = !caps.iter().all(|&i| self.captions[i].words[0].em);
        self.push_undo();
        for &i in &caps {
            for &w in &self.captions[i].word_idx {
                self.p.words[w].em = on;
            }
        }
        let n = caps.len();
        self.regroup();
        self.touch();
        self.toast(t!(
            format!("{} {} {}", if on { "Wyróżniono" } else { "Zdjęto wyróżnienie z" }, n, plural(n, "napis", "napisy", "napisów")),
            format!("{} {} {}", if on { "Highlighted" } else { "Removed highlight from" }, n, en_plural(n, "caption", "captions"))
        ));
    }
    /// Custom style of the selected captions.
    pub fn set_sel_style(&mut self, color: Option<Option<String>>, scale: Option<Option<f64>>, commit: bool) {
        let caps = self.selected_captions();
        if caps.is_empty() {
            return;
        }
        if commit {
            self.push_undo();
        }
        for &i in &caps {
            for &w in &self.captions[i].word_idx.clone() {
                let cs = self.p.words[w].cs.get_or_insert_with(Default::default);
                if let Some(c) = &color {
                    cs.color = c.clone();
                }
                if let Some(s) = scale {
                    cs.scale = s;
                }
                if cs.is_empty() {
                    self.p.words[w].cs = None;
                }
            }
        }
        if commit {
            self.regroup();
        } else {
            // live preview without regrouping: caption styles change in place
            for &i in &caps {
                let ws: Vec<Word> = self.captions[i].word_idx.iter().map(|&w| self.p.words[w].clone()).collect();
                self.captions[i].words = ws;
            }
            self.cap_gen += 1;
        }
        self.touch();
    }
    pub fn reset_sel_style(&mut self) {
        let caps = self.selected_captions();
        if caps.is_empty() {
            return;
        }
        self.push_undo();
        for &i in &caps {
            for &w in &self.captions[i].word_idx.clone() {
                self.p.words[w].cs = None;
                self.p.words[w].em = false;
            }
        }
        self.regroup();
        self.touch();
    }

    pub fn replace_all(&mut self) {
        let f = self.find.trim().to_string();
        if f.is_empty() {
            return;
        }
        let low = f.to_lowercase();
        let rep = self.replace.clone();
        let mut n = 0;
        let mut changes: Vec<(usize, String, String)> = vec![];
        for (i, c) in self.captions.iter().enumerate() {
            let t = c.text();
            if t.to_lowercase().contains(&low) {
                // case-insensitive replace
                let mut out = String::new();
                let tl = t.to_lowercase();
                let mut k = 0;
                while let Some(pos) = tl[k..].find(&low) {
                    out.push_str(&t[k..k + pos]);
                    out.push_str(&rep);
                    k += pos + low.len();
                    n += 1;
                }
                out.push_str(&t[k..]);
                changes.push((i, out, t));
            }
        }
        if changes.is_empty() {
            self.toast(t!("Nie znaleziono.", "Not found."));
            return;
        }
        self.push_undo();
        // from the end, so word indices do not shift
        for (i, new, orig) in changes.into_iter().rev() {
            let idx = self.captions[i].word_idx.clone();
            if self.captions[i].text() != orig {
                continue;
            }
            let old: Vec<Word> = idx.iter().map(|&k| self.p.words[k].clone()).collect();
            let (em, cs) = (old[0].em, old[0].cs.clone());
            let mut nw = realign(&old, &new);
            for w in &mut nw {
                w.em = em;
                w.cs = cs.clone();
            }
            self.p.words.splice(idx[0]..=*idx.last().unwrap(), nw);
        }
        self.sel_words.clear();
        self.regroup();
        self.touch();
        self.toast(t!(format!("Zamieniono {n} {}", plural(n, "raz", "razy", "razy")), format!("Replaced {n} {}", en_plural(n, "time", "times"))));
    }

    pub fn digits(&mut self) {
        let (w, n) = numbers_to_digits(&self.p.words);
        if n == 0 {
            self.toast(t!("Nie ma liczebników do zamiany.", "No number words to convert."));
            return;
        }
        self.push_undo();
        self.p.words = w;
        self.sel_words.clear();
        self.regroup();
        self.touch();
        self.toast(t!(
            format!("Zamieniono {n} {} na cyfry.", plural(n, "liczbę", "liczby", "liczb")),
            format!("Converted {n} {} to digits.", en_plural(n, "number", "numbers"))
        ));
    }

    pub fn doubt_count(&self) -> usize {
        self.captions.iter().filter(|c| c.words.iter().any(|w| w.doubt)).count()
    }

    // ———————————————— text-based editing ————————————————

    fn apply_clips(&mut self, clips: Vec<Clip>, what: &str) {
        if clips.is_empty() {
            self.error(t!("Z filmu nic by nie zostało.", "Nothing would be left of the video."));
            return;
        }
        let before = self.map.duration;
        self.push_undo();
        self.p.clips = clips;
        self.clip_sel.clear();
        self.rebuild();
        self.touch();
        let d = before - self.map.duration;
        if d.abs() < 0.01 {
            self.toast(t!("Nic się nie zmieniło.", "Nothing changed."));
        } else {
            self.toast(t!(
                format!("{what}: film krótszy o {:.1} s. Ctrl+Z cofa.", d).replace('.', ","),
                format!("{what}: video {:.1} s shorter. Ctrl+Z to undo.", d)
            ));
        }
        let h = self.head.min(self.map.duration);
        self.seek_seq(h);
    }

    /// The selected captions are cut out of the video together with the picture.
    pub fn cut_selected_captions(&mut self) {
        let caps = self.selected_captions();
        if caps.is_empty() {
            return;
        }
        let words = &self.p.words;
        let mut ranges = vec![];
        for &i in &caps {
            let c = &self.captions[i];
            let a_i = c.word_idx[0];
            let b_i = *c.word_idx.last().unwrap();
            let prev_end = a_i.checked_sub(1).map(|k| words[k].end);
            let next_start = words.get(b_i + 1).map(|w| w.start);
            let a = match prev_end {
                Some(pe) => (words[a_i].start - ((words[a_i].start - pe) / 2.0).min(0.06)).max(pe),
                None => words[a_i].start - 0.06,
            };
            let b = match next_start {
                Some(ns) => (words[b_i].end + ((ns - words[b_i].end) / 2.0).min(0.06)).min(ns),
                None => words[b_i].end + 0.06,
            };
            ranges.push((a, b));
        }
        let clips = cut_ranges(&self.p.clips, &ranges, 0.04);
        self.sel_words.clear();
        let n = caps.len();
        self.apply_clips(
            clips,
            &t!(format!("Wycięto {n} {}", plural(n, "napis", "napisy", "napisów")), format!("Cut {n} {}", en_plural(n, "caption", "captions"))),
        );
    }

    pub fn shorten_pauses(&mut self) {
        let r = pauses(&self.p.words, 0.5, 0.12, &self.bounds);
        let clips = cut_ranges(&self.p.clips, &r, 0.04);
        self.apply_clips(clips, t!("Skrócono pauzy", "Pauses shortened"));
    }

    pub fn apply_zooms(&mut self, on: bool, reroll: bool) {
        if reroll {
            self.zoom_seed = self.zoom_seed.wrapping_mul(1103515245).wrapping_add(12345) | 1;
        }
        let mut plan = self.p.zoom;
        plan.seed = self.zoom_seed;
        if !on {
            plan.strength = 1.0;
            plan.mode = crate::core::clips::ZoomMode::Naprzemian;
            plan.n = 1_000_000;
        }
        let clips = plan_zooms(&self.p.clips, &self.p.words, &plan, &self.bounds);
        self.push_undo();
        self.p.clips = clips;
        self.rebuild();
        self.touch();
        self.toast(if on {
            t!("Auto-zbliżenia gotowe. Ctrl+Z cofa.", "Auto zooms added. Ctrl+Z to undo.")
        } else {
            t!("Zdjęto zbliżenia.", "Zooms removed.")
        });
    }

    // ———————————————— timeline editing ————————————————

    pub fn min_clip(&self) -> f64 {
        2.0 / self.fps()
    }

    /// Splits the V1 clip at timeline time s.
    pub fn split_clip_at_seq(&mut self, s: f64) -> bool {
        let Some(k) = self.map.clip_at_seq(s) else { return false };
        let c = self.p.clips[k].clone();
        let t = c.start + (s - self.map.seq[k]);
        if t - c.start < self.min_clip() || c.end - t < self.min_clip() {
            return false;
        }
        self.push_undo();
        self.p.clips.splice(k..=k, [Clip { end: t, ..c.clone() }, Clip { start: t, auto: false, ..c }]);
        self.clip_sel.clear();
        self.rebuild();
        self.touch();
        true
    }

    pub fn split_overlay_at(&mut self, id: &str, s: f64) -> bool {
        let f = self.fps();
        let s = (s * f).round() / f;
        let Some(i) = self.p.overlays.iter().position(|o| o.id == id) else { return false };
        let o = self.p.overlays[i].clone();
        if s - o.start < self.min_clip() || o.end() - s < self.min_clip() {
            return false;
        }
        self.push_undo();
        let cut = o.in_ + (s - o.start);
        self.p.overlays[i].out = cut;
        let mut right = Overlay { id: crate::util::new_id(), start: s, in_: cut, audio_link: None, ..o.clone() };
        if let Some(a) = o.audio_link.as_ref().and_then(|l| self.p.audio_clips.iter().find(|c| &c.id == l)).cloned() {
            let nid = crate::util::new_id();
            self.p.audio_clips.push(AudioClip { id: nid.clone(), ..a });
            right.audio_link = Some(nid);
        }
        self.p.overlays.push(right);
        self.sort_overlays();
        self.sync_links();
        self.touch();
        true
    }

    /// Linked overlay audio follows the picture (start, source range); deleted overlays take their audio with them.
    pub fn sync_links(&mut self) {
        let ovs: Vec<(String, f64, f64, f64)> = self.p.overlays.iter().filter_map(|o| o.audio_link.clone().map(|l| (l, o.start, o.in_, o.out))).collect();
        let linked: HashSet<String> = ovs.iter().map(|x| x.0.clone()).collect();
        for (l, start, in_, out) in ovs {
            if let Some(c) = self.p.audio_clips.iter_mut().find(|c| c.id == l) {
                c.start = start;
                c.in_ = in_;
                c.out = out;
            }
        }
        // audio whose overlay is gone (only audio marked as linked)
        let orphans: Vec<String> = self.linked_audio.iter().filter(|id| !linked.contains(*id)).cloned().collect();
        if !orphans.is_empty() {
            self.p.audio_clips.retain(|c| !orphans.contains(&c.id));
        }
        self.linked_audio = linked;
        self.update_audio();
    }

    /// An A2+ track free in [a, b) (or a new one).
    fn free_audio_track(&mut self, a: f64, b: f64, prefer: u32) -> u32 {
        let n = self.p.audio_tracks.len() as u32;
        let free = |t: u32| !self.p.audio_clips.iter().any(|c| c.track == t && c.start < b && c.end() > a);
        if prefer < n && free(prefer) {
            return prefer;
        }
        if let Some(t) = (0..n).find(|t| free(*t)) {
            return t;
        }
        self.p.audio_tracks.push(AudioTrack::default());
        n
    }

    /// Audio of a video on V2+ as a linked clip on a free A2+ track.
    fn link_audio(&mut self, idx: usize) {
        let o = self.p.overlays[idx].clone();
        let has_audio = self.p.media.get(&o.m).is_some_and(|m| m.meta.audio.is_some() && !m.meta.image);
        if !has_audio || o.audio_link.is_some() {
            return;
        }
        let track = self.free_audio_track(o.start, o.end(), o.track);
        let id = crate::util::new_id();
        self.p.audio_clips.push(AudioClip { id: id.clone(), m: o.m.clone(), track, start: o.start, in_: o.in_, out: o.out, volume: 1.0 });
        self.p.overlays[idx].audio_link = Some(id.clone());
        self.linked_audio.insert(id);
    }

    /// V1 clip → overlay on track `track` from time `at` (with linked audio). The rest of V1 closes the gap.
    pub fn clip_to_overlay(&mut self, k: usize, track: u32, at: f64) {
        let Some(c) = self.p.clips.get(k).cloned() else { return };
        if self.p.clips.len() <= 1 {
            return self.error(t!("Na V1 musi zostać choć jeden klip.", "At least one clip must stay on V1."));
        }
        let Some(seg) = crate::core::project::seg_at(&self.segs, (c.start + c.end) / 2.0).cloned() else { return };
        self.push_undo();
        self.p.clips.remove(k);
        let o = Overlay {
            id: crate::util::new_id(),
            m: seg.m.clone(),
            start: at.max(0.0),
            in_: c.start - seg.off,
            out: c.end - seg.off,
            look: Some(Look::default_for(false)),
            track,
            audio_link: None,
        };
        self.p.overlays.push(o);
        let idx = self.p.overlays.len() - 1;
        self.link_audio(idx);
        let id = self.p.overlays[idx].id.clone();
        self.sort_overlays();
        self.clear_selection();
        self.ovl_sel.insert(id);
        self.rebuild();
        self.sync_links();
        self.touch();
    }

    /// Overlay → clip on V1 before boundary `to` (video with its audio on A1; the linked audio is removed).
    pub fn overlay_to_clip(&mut self, id: &str, to: usize) {
        let Some(o) = self.p.overlays.iter().find(|o| o.id == id).cloned() else { return };
        let Some(meta) = self.p.media.get(&o.m).map(|m| m.meta.clone()) else { return };
        if meta.image {
            return self.error(t!("Na V1 idą tylko filmy. Grafika zostaje na V2+.", "Only videos go on V1. Images stay on V2+."));
        }
        self.push_undo();
        if !self.p.tape.contains(&o.m) {
            self.p.tape.push(o.m.clone());
        }
        let segs = self.p.segments();
        let off = segs.iter().find(|s| s.m == o.m).map(|s| s.off).unwrap_or(0.0);
        let to = to.min(self.p.clips.len());
        self.p.clips.insert(to, Clip::new(off + o.in_, off + o.out));
        if let Some(l) = &o.audio_link {
            self.p.audio_clips.retain(|c| &c.id != l);
            self.linked_audio.remove(l);
        }
        self.p.overlays.retain(|x| x.id != id);
        self.clear_selection();
        self.clip_sel.insert(to);
        self.rebuild();
        self.sync_links();
        self.touch();
    }

    /// Overlay at time s on the highest track (or on the selected one).
    pub fn overlay_at(&self, s: f64) -> Option<&Overlay> {
        let all = self.overlays_at(s);
        all.iter().rev().find(|o| self.ovl_sel.contains(&o.id)).or(all.last()).copied()
    }

    /// All visible overlays from the lowest track to the highest.
    pub fn overlays_at(&self, s: f64) -> Vec<&Overlay> {
        let mut v: Vec<&Overlay> = self.p.overlays.iter().filter(|o| s >= o.start && s < o.end()).collect();
        v.sort_by_key(|o| o.track);
        v
    }

    pub fn split_audio_at(&mut self, id: &str, s: f64) -> bool {
        let f = self.fps();
        let s = (s * f).round() / f;
        let Some(i) = self.p.audio_clips.iter().position(|o| o.id == id) else { return false };
        let o = self.p.audio_clips[i].clone();
        if s - o.start < 0.05 || o.end() - s < 0.05 {
            return false;
        }
        self.push_undo();
        let cut = o.in_ + (s - o.start);
        self.p.audio_clips[i].out = cut;
        self.p.audio_clips.push(AudioClip { id: crate::util::new_id(), start: s, in_: cut, ..o });
        self.update_audio();
        self.touch();
        true
    }

    // ———————————————— tracks ————————————————

    pub fn add_video_track(&mut self) {
        self.push_undo();
        self.p.video_tracks += 1;
        self.active_vtrack = self.p.video_tracks - 1;
        self.touch();
    }
    pub fn add_audio_track(&mut self) {
        self.push_undo();
        self.p.audio_tracks.push(AudioTrack::default());
        self.active_atrack = self.p.audio_tracks.len() as u32 - 1;
        self.update_audio();
        self.touch();
    }
    /// Removes an empty video track (higher tracks move down by one).
    pub fn remove_video_track(&mut self, t: u32) {
        if self.p.video_tracks <= 1 || self.p.overlays.iter().any(|o| o.track == t) {
            return;
        }
        self.push_undo();
        for o in &mut self.p.overlays {
            if o.track > t {
                o.track -= 1;
            }
        }
        self.p.video_tracks -= 1;
        self.active_vtrack = self.active_vtrack.min(self.p.video_tracks - 1);
        self.touch();
    }
    pub fn remove_audio_track(&mut self, t: u32) {
        if self.p.audio_clips.iter().any(|o| o.track == t) || (t as usize) >= self.p.audio_tracks.len() {
            return;
        }
        self.push_undo();
        for o in &mut self.p.audio_clips {
            if o.track > t {
                o.track -= 1;
            }
        }
        self.p.audio_tracks.remove(t as usize);
        self.active_atrack = self.active_atrack.min(self.p.audio_tracks.len().saturating_sub(1) as u32);
        self.update_audio();
        self.touch();
    }

    /// Music and voice-over on the active A2+ track from the playhead, one after another.
    pub fn add_audio_files(&mut self, files: Vec<PathBuf>) {
        let st = self.seq_time();
        let s = self.frame_start(st);
        let t = self.active_atrack;
        self.add_audio_files_at(files, t, s);
    }

    pub fn add_audio_files_at(&mut self, files: Vec<PathBuf>, track: u32, at: f64) {
        let snap = self.snapshot();
        while self.p.audio_tracks.len() as u32 <= track.min(16) {
            self.p.audio_tracks.push(AudioTrack::default());
        }
        self.active_atrack = track;
        let mut s = at.max(0.0);
        let mut added = 0;
        for f in files {
            let Some(id) = self.import_media(&f) else { continue };
            let meta = self.p.media[&id].meta.clone();
            if meta.audio.is_none() {
                self.error(tf!("{}: w pliku nie ma dźwięku.", "{}: the file has no audio.", f.display()));
                continue;
            }
            let c = AudioClip { id: crate::util::new_id(), m: id, track: self.active_atrack, start: s, in_: 0.0, out: meta.duration, volume: 1.0 };
            s += meta.duration;
            self.p.audio_clips.push(c);
            added += 1;
        }
        if added == 0 {
            return;
        }
        self.undo.push(snap);
        self.redo.clear();
        self.update_audio();
        self.touch();
        self.toast(t!(
            format!("Dodano {added} {} na A{}.", plural(added, "plik dźwięku", "pliki dźwięku", "plików dźwięku"), self.active_atrack + 2),
            format!("Added {added} audio {} to A{}.", en_plural(added, "file", "files"), self.active_atrack + 2)
        ));
    }

    pub fn split_at_playhead(&mut self) {
        let st = self.seq_time();
        let s = self.frame_start(st);
        let t = self.map.to_src(s);
        if let Some(o) = self.overlays_at(s).into_iter().find(|o| self.ovl_sel.contains(&o.id)).map(|o| o.id.clone()) {
            if self.split_overlay_at(&o, s) {
                return;
            }
        }
        if let Some(a) = self.p.audio_clips.iter().find(|o| self.aud_sel.contains(&o.id) && s > o.start && s < o.end()).map(|o| o.id.clone()) {
            if self.split_audio_at(&a, s) {
                return;
            }
        }
        let _ = t;
        if !self.split_clip_at_seq(s) {
            self.error(t!("Ustaw głowicę wewnątrz klipu, z dala od jego krawędzi.", "Put the playhead inside a clip, away from its edges."));
        }
    }

    pub fn trim_to_playhead(&mut self, start: bool) {
        let st = self.seq_time();
        let s = self.frame_start(st);
        let Some(k) = self.map.clip_at_seq(s) else { return };
        let c = self.p.clips[k].clone();
        let t = c.start + (s - self.map.seq[k]);
        let clip_seq = self.map.seq[k];
        let half = 0.5 / self.fps();
        if start {
            if t - c.start < half {
                return;
            }
            if c.end - t < self.min_clip() {
                return self
                    .error(t!("Z klipu nic by nie zostało. Usuń go klawiszem Delete.", "Nothing would be left of the clip. Delete it with the Delete key."));
            }
            self.push_undo();
            self.p.clips[k].start = t;
        } else {
            if c.end - t < half {
                return;
            }
            if t - c.start < self.min_clip() {
                return self
                    .error(t!("Z klipu nic by nie zostało. Usuń go klawiszem Delete.", "Nothing would be left of the clip. Delete it with the Delete key."));
            }
            self.push_undo();
            self.p.clips[k].end = t;
        }
        self.rebuild();
        self.touch();
        // start trimmed: playhead at the clip's new start; end trimmed: it stays
        if start {
            self.seek_seq(clip_seq);
        }
    }

    /// Moves clips (indices `from`) to stand before boundary `to` (0…n), like drag and drop in DaVinci.
    pub fn move_clips(&mut self, from: &[usize], to: usize) {
        let mut from: Vec<usize> = from.iter().copied().filter(|&i| i < self.p.clips.len()).collect();
        from.sort();
        from.dedup();
        if from.is_empty() {
            return;
        }
        let before = from.iter().filter(|&&i| i < to).count();
        let target = to - before;
        let moving: Vec<Clip> = from.iter().map(|&i| self.p.clips[i].clone()).collect();
        let mut rest: Vec<Clip> = self.p.clips.iter().enumerate().filter(|(i, _)| !from.contains(i)).map(|(_, c)| c.clone()).collect();
        let target = target.min(rest.len());
        if (0..from.len()).all(|j| from[j] == target + j) {
            return; // no change
        }
        self.push_undo();
        for (j, c) in moving.into_iter().enumerate() {
            rest.insert(target + j, c);
        }
        self.p.clips = rest;
        self.clip_sel = (target..target + from.len()).collect();
        self.rebuild();
        self.touch();
    }

    /// Slip: the clip's content shifted by `d` s of source; length and timeline position unchanged (within the file).
    pub fn slip_clip(&mut self, k: usize, new_start: f64) {
        let Some(c) = self.p.clips.get(k).cloned() else { return };
        let len = c.len();
        let seg = crate::core::project::seg_at(&self.segs, (c.start + c.end) / 2.0).cloned();
        let (lo, hi) = seg.map(|s| (s.off, s.off + s.dur)).unwrap_or((0.0, f64::MAX));
        let st = new_start.clamp(lo, (hi - len).max(lo));
        self.p.clips[k].start = st;
        self.p.clips[k].end = st + len;
        self.rebuild();
        self.touch();
    }

    pub fn delete_selected(&mut self) {
        let (nc, no) = (self.clip_sel.len(), self.ovl_sel.len() + self.aud_sel.len());
        if nc == 0 && no == 0 {
            return self.delete_selected_captions();
        }
        if nc >= self.p.clips.len() {
            return self.error(t!("Musi zostać choć jeden klip.", "At least one clip must remain."));
        }
        self.push_undo();
        if no > 0 {
            let sel = std::mem::take(&mut self.ovl_sel);
            self.p.overlays.retain(|o| !sel.contains(&o.id));
            let asel = std::mem::take(&mut self.aud_sel);
            self.p.audio_clips.retain(|o| !asel.contains(&o.id));
            // deleted audio is unlinked from the picture
            for o in &mut self.p.overlays {
                if o.audio_link.as_ref().is_some_and(|l| asel.contains(l)) {
                    o.audio_link = None;
                }
            }
            self.sync_links();
        }
        if nc > 0 {
            let at = self.map.seq[*self.clip_sel.iter().next().unwrap()];
            let sel = std::mem::take(&mut self.clip_sel);
            self.p.clips = self.p.clips.iter().enumerate().filter(|(i, _)| !sel.contains(i)).map(|(_, c)| c.clone()).collect();
            self.drop_unused_files();
            self.rebuild();
            let d = self.map.duration;
            self.seek_seq(at.min(d - 1.0 / self.fps()));
        }
        self.touch();
        let mut parts = vec![];
        if nc > 0 {
            parts.push(t!(format!("{nc} {}", plural(nc, "klip", "klipy", "klipów")), format!("{nc} {}", en_plural(nc, "clip", "clips"))));
        }
        if no > 0 {
            parts.push(t!(format!("{no} {}", plural(no, "element", "elementy", "elementów")), format!("{no} {}", en_plural(no, "item", "items"))));
        }
        self.toast(t!(format!("Usunięto {}. Ctrl+Z cofa.", parts.join(" i ")), format!("Deleted {}. Ctrl+Z to undo.", parts.join(" and "))));
    }

    /// Tape files no clip touches any more leave the tape (they stay in the project for undo).
    fn drop_unused_files(&mut self) {
        let segs = self.p.segments();
        if segs.len() < 2 {
            return;
        }
        let unused: Vec<String> = segs.iter().filter(|s| !crate::core::project::file_in_edit(&segs, &self.p.clips, &s.m)).map(|s| s.m.clone()).collect();
        if unused.is_empty() || unused.len() == segs.len() {
            return;
        }
        let order: Vec<String> = segs.iter().filter(|s| !unused.contains(&s.m)).map(|s| s.m.clone()).chain(unused.iter().cloned()).collect();
        let (tape, words, clips) = reorder(&self.p, &self.p.words, &self.p.clips, &order);
        self.p.tape = tape.into_iter().filter(|m| !unused.contains(m)).collect();
        let len: f64 = self.p.tape_len();
        self.p.words = words.into_iter().filter(|w| w.start < len).collect();
        self.p.clips = clips.into_iter().filter(|c| c.start < len - 1e-3).collect();
    }

    pub fn sort_overlays(&mut self) {
        self.p.overlays.sort_by(|a, b| a.start.total_cmp(&b.start));
    }

    /// New order of files on V1.
    pub fn reorder_files(&mut self, order: Vec<String>) {
        if order == self.p.tape {
            return;
        }
        self.push_undo();
        let (tape, words, clips) = reorder(&self.p, &self.p.words, &self.p.clips, &order);
        self.p.tape = tape;
        self.p.words = words;
        self.p.clips = clips;
        self.clip_sel.clear();
        self.rebuild();
        self.touch();
    }

    // ———————————————— files ————————————————

    pub fn import_media(&mut self, path: &std::path::Path) -> Option<String> {
        match crate::media::ffmpeg::probe(path) {
            Ok(meta) => {
                let id = crate::util::new_id();
                let m = Media {
                    id: id.clone(),
                    path: path.to_path_buf(),
                    name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                    meta,
                    transcribed: false,
                    spoken: vec![],
                };
                self.store.add(&m);
                self.p.media.insert(id.clone(), m);
                Some(id)
            }
            Err(e) => {
                self.error(format!("{}: {e}", path.display()));
                None
            }
        }
    }

    /// Videos on V1 after the clip under the playhead.
    pub fn add_clip_files(&mut self, files: Vec<PathBuf>) {
        let mut ids = vec![];
        for f in files {
            if let Some(id) = self.import_media(&f) {
                if self.p.media[&id].meta.image || self.p.media[&id].meta.audio_only {
                    self.error(t!(
                        "Na V1 idą tylko filmy. Obraz dodaj jako wstawkę, dźwięk na A2.",
                        "Only videos go on V1. Add images as overlays and audio on A2."
                    ));
                    continue;
                }
                ids.push(id);
            }
        }
        if ids.is_empty() {
            return;
        }
        self.push_undo();
        // like DaVinci: the new clip goes in at the playhead (or drop point); the clip there is split, the rest moves right
        let st = self.drop_at.take().unwrap_or_else(|| self.seq_time());
        let s = self.frame_start(st);
        let mut at = match self.map.clip_at_seq(s) {
            Some(k) => {
                let off = s - self.map.seq[k];
                let c = self.p.clips[k].clone();
                if off < self.min_clip() {
                    k
                } else if c.len() - off < self.min_clip() {
                    k + 1
                } else {
                    let t = c.start + off;
                    self.p.clips.splice(k..=k, [Clip { end: t, ..c.clone() }, Clip { start: t, auto: false, ..c }]);
                    k + 1
                }
            }
            None => self.p.clips.len(),
        };
        for id in &ids {
            // the file goes to the end of the source tape; on the timeline, at the playhead
            let off = self.p.tape_len();
            let dur = self.p.file_dur(id);
            self.p.tape.push(id.clone());
            self.p.clips.insert(at, Clip::new(off, off + dur));
            at += 1;
        }
        let _ = insert_file;
        self.rebuild();
        self.touch();
        let n = ids.len();
        self.toast(t!(format!("Dodano {n} {} na V1.", plural(n, "film", "filmy", "filmów")), format!("Added {n} {} to V1.", en_plural(n, "video", "videos"))));
    }

    /// Overlays on V2 from the playhead, one after another.
    pub fn add_overlay_files(&mut self, files: Vec<PathBuf>) {
        let st = self.seq_time();
        let s = self.frame_start(st);
        let t = self.active_vtrack;
        self.add_overlay_files_at(files, t, s);
    }

    /// Overlays on track `track` from time `at` (dropped on the timeline); videos with linked audio.
    pub fn add_overlay_files_at(&mut self, files: Vec<PathBuf>, track: u32, at: f64) {
        let mut s = at.max(0.0);
        let mut added = 0;
        let snap = self.snapshot();
        for f in files {
            let Some(id) = self.import_media(&f) else { continue };
            let meta = self.p.media[&id].meta.clone();
            let len = if meta.image { 4.0 } else { meta.duration };
            let len = len.min((self.map.duration - s).max(0.5));
            if meta.audio_only {
                self.error(tf!("{}: sam dźwięk idzie na ścieżkę A2.", "{}: audio-only files go to track A2.", f.display()));
                continue;
            }
            let o = Overlay {
                id: crate::util::new_id(),
                m: id,
                start: s,
                in_: 0.0,
                out: len,
                look: Some(Look::default_for(meta.image)),
                track: track.min(self.p.video_tracks.max(1) - 1),
                audio_link: None,
            };
            s += len;
            self.p.overlays.push(o);
            let idx = self.p.overlays.len() - 1;
            self.link_audio(idx);
            added += 1;
        }
        if added == 0 {
            return;
        }
        self.undo.push(snap);
        self.redo.clear();
        let first_id = self.p.overlays.last().map(|o| o.id.clone());
        self.sort_overlays();
        self.ovl_sel.clear();
        self.clip_sel.clear();
        self.sel_words.clear();
        if let Some(o) = first_id.and_then(|id| self.p.overlays.iter().find(|o| o.id == id).cloned()) {
            self.ovl_sel.insert(o.id.clone());
        }
        self.sync_links();
        self.touch();
        self.toast(t!(
            format!("Dodano {added} {} na V{}.", plural(added, "wstawkę", "wstawki", "wstawek"), track + 2),
            format!("Added {added} {} to V{}.", en_plural(added, "overlay", "overlays"), track + 2)
        ));
    }

    // ———————————————— transcription ————————————————

    /// Parts of file `m` (file time) used by the current edit.
    pub fn kept_spans(&self, m: &str) -> Vec<crate::core::spans::Span> {
        let segs = self.p.segments();
        let Some(seg) = segs.iter().find(|s| s.m == m) else { return vec![] };
        crate::core::spans::kept_in_file(&self.p.clips, seg.off, seg.dur)
    }

    /// Parts of file `m` used by the edit but not transcribed yet.
    pub fn missing_spans(&self, m: &str) -> Vec<crate::core::spans::Span> {
        let Some(x) = self.p.media.get(m) else { return vec![] };
        crate::core::spans::subtract(&self.kept_spans(m), &x.covered(), crate::core::spans::MIN_SPAN)
    }

    /// Tape files with audio where the edit uses parts without transcribed speech
    /// (added after transcription, or revealed by extending a clip).
    pub fn untranscribed(&self) -> Vec<String> {
        if !self.p.words.iter().any(|w| !w.manual) {
            return vec![];
        }
        self.p.tape.iter().filter(|m| self.p.media.get(*m).is_some_and(|x| x.meta.audio.is_some()) && !self.missing_spans(m).is_empty()).cloned().collect()
    }

    /// Seconds of audio a transcription would send (`only` as in `start_transcribe`).
    pub fn transcribe_seconds(&self, only: Option<&[String]>) -> f64 {
        self.transcribe_jobs(only).iter().map(|j| crate::core::spans::total(&j.2)).sum()
    }

    fn transcribe_jobs(&self, only: Option<&[String]>) -> Vec<(String, PathBuf, Vec<crate::core::spans::Span>)> {
        self.p
            .tape
            .iter()
            .filter(|m| only.is_none_or(|o| o.contains(m)))
            .filter_map(|m| {
                let x = self.p.media.get(m).filter(|x| x.meta.audio.is_some())?;
                let spans = if only.is_some() { self.missing_spans(m) } else { self.kept_spans(m) };
                (!spans.is_empty()).then(|| (m.clone(), x.path.clone(), spans))
            })
            .collect()
    }

    pub fn start_transcribe(&mut self, only: Option<Vec<String>>) {
        let key = crate::settings::get().elevenlabs_key;
        if key.trim().is_empty() {
            self.transcribe_err =
                Some(t!("Brak klucza ElevenLabs. Wpisz go w Ustawieniach (ikona koła zębatego).", "No ElevenLabs key. Add it in Settings (gear icon).").into());
            return;
        }
        let jobs = self.transcribe_jobs(only.as_deref());
        if jobs.is_empty() {
            self.transcribe_err = Some(t!("W filmach nie ma dźwięku.", "The videos have no audio.").into());
            return;
        }
        let lang = self.p.transcribe.lang.clone();
        let terms: Vec<String> = self.p.transcribe.keyterms.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            use rayon::prelude::*;
            let r: Result<TranscribeResult, String> = jobs
                .par_iter()
                .map(|(m, p, spans)| {
                    crate::transcribe::transcribe_spans(p, spans, &key, &lang, &terms).map(|w| (m.clone(), spans.clone(), w)).map_err(|e| e.to_string())
                })
                .collect();
            let _ = tx.send(r);
        });
        self.transcribe_err = None;
        self.transcribing = Some(TranscribeJob { rx, only, started: Instant::now() });
    }

    pub fn poll_transcribe(&mut self) {
        let Some(job) = &self.transcribing else { return };
        let Ok(r) = job.rx.try_recv() else { return };
        let only = job.only.clone();
        self.transcribing = None;
        match r {
            Err(e) => self.transcribe_err = Some(e),
            Ok(list) => {
                self.push_undo();
                let segs = self.p.segments();
                let tape_spans = |m: &str, spans: &[crate::core::spans::Span]| -> Vec<crate::core::spans::Span> {
                    let off = segs.iter().find(|s| s.m == m).map(|s| s.off).unwrap_or(0.0);
                    spans.iter().map(|(a, b)| (a + off, b + off)).collect()
                };
                // text added by hand always stays; with `only`, so do corrected captions outside the new parts
                let replaced: Vec<crate::core::spans::Span> = list.iter().flat_map(|(m, spans, _)| tape_spans(m, spans)).collect();
                let mut words: Vec<Word> = self
                    .p
                    .words
                    .iter()
                    .filter(|w| {
                        let mid = (w.start + w.end) / 2.0;
                        w.manual || (only.is_some() && !replaced.iter().any(|(a, b)| mid >= *a && mid < *b))
                    })
                    .cloned()
                    .collect();
                if only.is_none() {
                    for x in self.p.media.values_mut() {
                        x.transcribed = false;
                        x.spoken.clear();
                    }
                }
                let mut n = 0;
                for (m, spans, ws) in list {
                    let off = segs.iter().find(|s| s.m == m).map(|s| s.off).unwrap_or(0.0);
                    let dur = self.p.file_dur(&m);
                    let ws: Vec<Word> =
                        ws.into_iter().filter(|w| w.start < dur).map(|w| Word { start: w.start + off, end: w.end.min(dur) + off, ..w }).collect();
                    let ws = if self.p.transcribe.digits { numbers_to_digits(&ws).0 } else { ws };
                    n += ws.len();
                    words.extend(ws);
                    if let Some(x) = self.p.media.get_mut(&m) {
                        let mut cov = x.covered();
                        cov.extend(spans);
                        x.spoken = crate::core::spans::merge(cov, 0.0);
                        x.transcribed = true;
                    }
                }
                words.sort_by(|a, b| a.start.total_cmp(&b.start));
                self.p.words = words;
                self.sel_words.clear();
                self.show_transcribe = false;
                self.regroup();
                self.touch();
                self.toast(t!(
                    format!("Rozpoznano {n} {}. Popraw literówki na liście.", plural(n, "słowo", "słowa", "słów")),
                    format!("Transcribed {n} {}. Fix typos in the list.", en_plural(n, "word", "words"))
                ));
            }
        }
    }

    // ———————————————— saving ————————————————

    pub fn save(&mut self) {
        self.p.updated = crate::util::now_secs();
        match serde_json::to_vec(&self.p) {
            Ok(b) => {
                let path = self.path.clone();
                std::thread::spawn(move || {
                    let _ = crate::util::write_atomic(&path, &b);
                });
                self.dirty = false;
                self.saved_at = Some(Instant::now());
            }
            Err(e) => self.error(tf!("Zapis: {e}", "Save: {e}")),
        }
    }

    pub fn autosave(&mut self) {
        if self.dirty && self.last_change.elapsed().as_millis() > 700 {
            self.save();
        }
    }

    // ———————————————— export ————————————————

    pub fn start_render(&mut self, out: PathBuf) {
        if self.render.is_some() {
            return;
        }
        if let Some(d) = out.parent() {
            crate::settings::update(|s| s.export_dir = Some(d.to_path_buf()));
        }
        self.render_result = None;
        self.p.last_export = Some(out.clone());
        self.touch();
        self.render = Some(export::start(&self.p, out, &self.p.quality.clone()));
    }

    pub fn poll_render(&mut self) {
        let done = self.render.as_ref().and_then(|j| j.progress.lock().done.clone());
        if let Some(d) = done {
            let secs = self.render.as_ref().map(|j| j.progress.lock().elapsed).unwrap_or(0.0);
            self.render = None;
            match &d {
                Ok(p) => {
                    let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                    self.toast(t!(
                        format!("Gotowe w {:.1} s · {}", secs, crate::util::fmt_size(size)).replace('.', ","),
                        format!("Done in {:.1} s · {}", secs, crate::util::fmt_size(size))
                    ));
                }
                Err(e) => self.error(e.clone()),
            }
            self.render_result = Some(d);
        }
    }

    pub fn default_output(&self) -> PathBuf {
        let dir = crate::settings::get()
            .export_dir
            .or_else(|| directories::UserDirs::new().and_then(|u| u.video_dir().map(|p| p.to_path_buf())))
            .unwrap_or_else(std::env::temp_dir);
        let name: String = self.p.name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
        dir.join(format!("{}.mp4", if name.trim().is_empty() { "film".into() } else { name.trim().to_string() }))
    }
}

/// New project from files (in list order), frame size W×H (None = from the first file).
pub fn new_project(name: &str, files: &[PathBuf], format: Option<(u32, u32)>) -> anyhow::Result<Project> {
    use rayon::prelude::*;
    let metas: Vec<anyhow::Result<crate::core::project::MediaMeta>> = files.par_iter().map(|f| crate::media::ffmpeg::probe(f)).collect();
    let mut media = std::collections::BTreeMap::new();
    let mut tape = vec![];
    for (f, m) in files.iter().zip(metas) {
        let meta = m?;
        if meta.image || meta.audio_only {
            anyhow::bail!("{}", tf!("{}: na V1 idą tylko filmy.", "{}: only videos go on V1.", f.display()));
        }
        let id = crate::util::new_id();
        tape.push(id.clone());
        media.insert(
            id.clone(),
            Media {
                id,
                path: f.clone(),
                name: f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                meta,
                transcribed: false,
                spoken: vec![],
            },
        );
    }
    let first = &media[&tape[0]].meta;
    let (w, h) = format.unwrap_or_else(|| {
        // from the file: longer side at most 1920, even numbers
        let k = (1920.0 / first.width.max(first.height) as f64).min(1.0);
        let ev = |v: f64| ((v / 2.0).round() * 2.0) as u32;
        (ev(first.width as f64 * k), ev(first.height as f64 * k))
    });
    let (fps_num, fps_den) = if first.fps() > 61.0 { (60, 1) } else { (first.fps_num, first.fps_den) };
    let mut style = crate::core::style::Style::default();
    style.y = if w > h { 0.84 } else { 0.72 };
    let now = crate::util::now_secs();
    let mut p = Project {
        version: 1,
        id: crate::util::new_id(),
        name: name.to_string(),
        created: now,
        updated: now,
        width: w,
        height: h,
        fps_num,
        fps_den,
        media,
        tape,
        words: vec![],
        clips: vec![],
        overlays: vec![],
        style,
        transcribe: Default::default(),
        quality: "facebook".into(),
        zoom: Default::default(),
        last_export: None,
        video_tracks: 1,
        audio_tracks: vec![],
        audio_clips: vec![],
        guides: vec![],
        main_muted: false,
        main_volume: 1.0,
    };
    p.clips = vec![Clip::new(0.0, p.tape_len())];
    Ok(p)
}

pub fn list_projects() -> Vec<Project> {
    let mut v: Vec<Project> = std::fs::read_dir(crate::settings::projects_dir())
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .filter_map(|e| std::fs::read(e.path()).ok().and_then(|b| serde_json::from_slice(&b).ok()))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a: &Project, b: &Project| b.updated.cmp(&a.updated));
    v
}

/// English singular/plural for counted toasts (Polish uses `util::plural`).
fn en_plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { one } else { many }
}
