//! Editing: a clip = a kept part of the source tape [start, end). The result (sequence time) is the clips joined in order.

use super::captions::{Caption, GroupOptions, Word, group_captions};
use super::look::Tf;
use serde::{Deserialize, Serialize};

const EPS: f64 = 1e-3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub start: f64,
    pub end: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tf: Option<Tf>,
    /// the cut at the start was made by auto-zoom
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
}

impl Clip {
    pub fn new(start: f64, end: f64) -> Self {
        Clip { start, end, tf: None, auto: false }
    }
    pub fn len(&self) -> f64 {
        self.end - self.start
    }
}

/// Clips in timeline order (any order and overlapping source parts, as in an NLE).
pub fn normalize_clips(clips: &[Clip], duration: f64) -> Vec<Clip> {
    let out: Vec<Clip> = clips
        .iter()
        .map(|c| Clip { start: c.start.max(0.0), end: c.end.min(duration), tf: c.tf.and_then(|t| t.clean()), auto: c.auto })
        .filter(|c| c.start.is_finite() && c.end.is_finite() && c.end - c.start > 0.01)
        .collect();
    if out.is_empty() { vec![Clip::new(0.0, duration)] } else { out }
}

/// Continuous source stretches: adjacent clips with no gap merge (not across file boundaries or with different framing).
pub fn clip_runs(clips: &[Clip], bounds: &[f64]) -> Vec<Clip> {
    let mut runs: Vec<Clip> = vec![];
    for c in clips {
        if let Some(last) = runs.last_mut() {
            if (c.start - last.end).abs() < EPS && !bounds.iter().any(|g| (g - c.start).abs() < EPS) && last.tf == c.tf {
                last.end = c.end;
                continue;
            }
        }
        runs.push(Clip { start: c.start, end: c.end, tf: c.tf, auto: false });
    }
    runs
}

pub fn is_edited(clips: &[Clip], duration: f64) -> bool {
    let runs = clip_runs(clips, &[]);
    runs.len() != 1 || runs[0].start > EPS || runs[0].end < duration - EPS || runs[0].tf.is_some()
}

fn last_at_or_before<T>(arr: &[T], t: f64, key: impl Fn(&T) -> f64) -> isize {
    let (mut lo, mut hi, mut ans) = (0isize, arr.len() as isize - 1, -1isize);
    while lo <= hi {
        let mid = (lo + hi) / 2;
        if key(&arr[mid as usize]) <= t {
            ans = mid;
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    ans
}

/// Time map source ⇄ sequence.
#[derive(Clone, Debug, Default)]
pub struct ClipMap {
    pub clips: Vec<Clip>,
    pub seq: Vec<f64>,
    pub duration: f64,
}

impl ClipMap {
    /// `pad` = (index, seconds): pushes clips from the index on (only while dragging a left edge).
    pub fn new(clips: &[Clip], pad: Option<(usize, f64)>) -> Self {
        let mut seq = Vec::with_capacity(clips.len());
        let mut acc = 0.0;
        for (i, c) in clips.iter().enumerate() {
            if let Some((at, by)) = pad {
                if i == at {
                    acc += by;
                }
            }
            seq.push(acc);
            acc += c.end - c.start;
        }
        ClipMap { clips: clips.to_vec(), seq, duration: acc }
    }
    /// Source → sequence time: the first clip that contains it; cut-out time goes to the start of the nearest
    /// later part.
    pub fn to_seq(&self, t: f64) -> f64 {
        if let Some(i) = self.clip_at(t) {
            return self.seq[i] + t - self.clips[i].start;
        }
        let next = self.clips.iter().enumerate().filter(|(_, c)| c.start > t).min_by(|a, b| a.1.start.total_cmp(&b.1.start)).map(|(i, _)| self.seq[i]);
        next.unwrap_or(self.duration)
    }
    pub fn to_src(&self, s: f64) -> f64 {
        let i = last_at_or_before(&self.seq, s, |x| *x).max(0) as usize;
        match self.clips.get(i) {
            Some(c) => c.end.min(c.start + (s - self.seq[i]).max(0.0)),
            None => 0.0,
        }
    }
    /// Index of the first clip that contains source time t (None when cut out).
    pub fn clip_at(&self, t: f64) -> Option<usize> {
        self.clips.iter().position(|c| t >= c.start && t < c.end)
    }
    /// Index of the clip under sequence time.
    pub fn clip_at_seq(&self, s: f64) -> Option<usize> {
        let i = last_at_or_before(&self.seq, s, |x| *x);
        (i >= 0 && s < self.seq[i as usize] + self.clips[i as usize].len()).then_some(i as usize)
    }
}

/// Captions after editing in TIMELINE (output) time: each stretch takes its words (midpoint inside), shifted to
/// the stretch's place on the timeline; every cut ends a caption. Project words stay in source time (`word_idx`).
pub fn edit_captions(words: &[Word], clips: &[Clip], o: &GroupOptions, bounds: &[f64]) -> Vec<Caption> {
    let runs = clip_runs(clips, bounds);
    let mut out = vec![];
    let mut acc = 0.0;
    for r in &runs {
        let shift = acc - r.start;
        let len = r.end - r.start;
        let shifted: Vec<(usize, Word)> = words
            .iter()
            .enumerate()
            .filter(|(_, w)| {
                let mid = (w.start + w.end) / 2.0;
                mid >= r.start && mid < r.end
            })
            .map(|(i, w)| (i, Word { start: w.start + shift, end: w.end + shift, ..w.clone() }))
            .collect();
        if !shifted.is_empty() {
            let refs: Vec<(usize, &Word)> = shifted.iter().map(|(i, w)| (*i, w)).collect();
            let limit = acc + len;
            for mut c in group_captions(&refs, o) {
                c.end = (c.start + 0.05).max(c.end.min(limit));
                out.push(c);
            }
        }
        acc += len;
    }
    out
}

/// Text-based editing: removes source time ranges; scraps shorter than `min_len` disappear.
pub fn cut_ranges(clips: &[Clip], ranges: &[(f64, f64)], min_len: f64) -> Vec<Clip> {
    let mut out = clips.to_vec();
    for &(a, b) in ranges {
        if b - a <= 0.01 {
            continue;
        }
        let mut next = vec![];
        for c in out {
            if b <= c.start || a >= c.end {
                next.push(c);
                continue;
            }
            if a - c.start > min_len {
                next.push(Clip { end: a, ..c.clone() });
            }
            if c.end - b > min_len {
                next.push(Clip { start: b, ..c });
            }
        }
        out = next;
    }
    out
}

/// Silence between words longer than `threshold` (`breath` s is kept next to words). File boundaries stay.
pub fn pauses(words: &[Word], threshold: f64, breath: f64, bounds: &[f64]) -> Vec<(f64, f64)> {
    let mut w: Vec<&Word> = words.iter().collect();
    w.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut out = vec![];
    for i in 1..w.len() {
        let a = w[i - 1].end + breath;
        let b = w[i].start - breath;
        if w[i].start - w[i - 1].end > threshold && b - a > 0.05 && !bounds.iter().any(|g| *g > w[i - 1].end && *g < w[i].start) {
            out.push((a, b));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ZoomMode {
    Naprzemian,
    Co,
    Losowo,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ZoomPlan {
    pub mode: ZoomMode,
    /// alternate: every nth; every: every so many seconds; random: how many zooms
    pub n: u32,
    pub strength: f64,
    pub seed: u32,
}

impl Default for ZoomPlan {
    fn default() -> Self {
        ZoomPlan { mode: ZoomMode::Naprzemian, n: 2, strength: 1.12, seed: 1 }
    }
}

fn with_zoom(c: &Clip, s: f64) -> Clip {
    let tf = Tf { s, ..c.tf.unwrap_or_default() };
    Clip { tf: tf.clean(), ..c.clone() }
}

/// Auto-zoom: plans zooms across the whole edit (manual cuts and other framing stay).
pub fn plan_zooms(clips: &[Clip], words: &[Word], p: &ZoomPlan, bounds: &[f64]) -> Vec<Clip> {
    let mut out: Vec<Clip> = vec![];
    for c in clips.iter().map(|x| with_zoom(x, 1.0)) {
        if let Some(last) = out.last_mut() {
            if c.auto && (last.end - c.start).abs() < 1e-3 {
                last.end = c.end;
                continue;
            }
        }
        out.push(Clip { auto: false, ..c });
    }
    let mut sw: Vec<&Word> = words.iter().collect();
    sw.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut gaps = vec![];
    for i in 1..sw.len() {
        let t = (sw[i - 1].end + sw[i].start) / 2.0;
        if sw[i].start - sw[i - 1].end >= 0.08 && !bounds.iter().any(|g| (g - t).abs() < 0.3) {
            gaps.push(t);
        }
    }
    let cut = |out: &mut Vec<Clip>, t: f64| {
        if let Some(i) = out.iter().position(|c| t - c.start > 0.3 && c.end - t > 0.3) {
            let c = out[i].clone();
            out.splice(i..=i, [Clip { end: t, ..c.clone() }, Clip { start: t, auto: true, ..c }]);
        }
    };
    let s = p.strength;
    match p.mode {
        ZoomMode::Naprzemian => {
            let n = p.n.max(2) as usize;
            return out.iter().enumerate().map(|(i, c)| if i % n == n - 1 { with_zoom(c, s) } else { c.clone() }).collect();
        }
        ZoomMode::Co => {
            let map = ClipMap::new(&out, None);
            let in_edit: Vec<(f64, f64)> = gaps.iter().filter(|t| map.clip_at(**t).is_some()).map(|t| (*t, map.to_seq(*t))).collect();
            let every = p.n.max(2) as f64;
            let mut target = every;
            while target < map.duration - 1.0 {
                if let Some(best) = in_edit.iter().min_by(|a, b| (a.1 - target).abs().total_cmp(&(b.1 - target).abs())) {
                    if (best.1 - target).abs() < every / 2.0 {
                        cut(&mut out, best.0);
                    }
                }
                target += every;
            }
            out.iter().enumerate().map(|(i, c)| if i % 2 == 1 { with_zoom(c, s) } else { c.clone() }).collect()
        }
        ZoomMode::Losowo => {
            let map = ClipMap::new(&out, None);
            let mut a: u32 = if p.seed == 0 { 1 } else { p.seed };
            let mut rnd = || {
                a = a.wrapping_add(0x6d2b79f5);
                let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
                t = (t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t))) ^ t;
                ((t ^ (t >> 14)) as f64) / 4294967296.0
            };
            let mut starts: Vec<(f64, f64)> = gaps.iter().filter(|t| map.clip_at(**t).is_some()).map(|t| (*t, map.to_seq(*t))).collect();
            starts.extend(out.iter().enumerate().map(|(i, c)| (c.start, map.seq[i])));
            starts.sort_by(|x, y| x.1.total_cmp(&y.1));
            let mut keyed: Vec<(f64, (f64, f64))> = starts.iter().map(|x| (rnd(), *x)).collect();
            keyed.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut chosen: Vec<(f64, f64)> = vec![];
            for (_, pnt) in keyed {
                if chosen.len() >= p.n as usize {
                    break;
                }
                if pnt.1 > map.duration - 2.0 || chosen.iter().any(|w| (w.0 - pnt.1).abs() < 5.0) {
                    continue;
                }
                let end = starts.iter().find(|x| x.1 >= pnt.1 + 2.0 && x.1 <= pnt.1 + 5.0).map(|x| x.1).unwrap_or((pnt.1 + 3.0).min(map.duration));
                chosen.push((pnt.1, end));
            }
            let cuts: Vec<f64> = chosen.iter().flat_map(|w| [map.to_src(w.0), map.to_src(w.1)]).collect();
            for t in cuts {
                cut(&mut out, t);
            }
            let m2 = ClipMap::new(&out, None);
            out.iter()
                .enumerate()
                .map(|(i, c)| {
                    let mid = m2.seq[i] + c.len() / 2.0;
                    if chosen.iter().any(|w| mid > w.0 && mid < w.1) { with_zoom(c, s) } else { c.clone() }
                })
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn map_roundtrip() {
        let clips = vec![Clip::new(0.0, 2.0), Clip::new(5.0, 8.0)];
        let m = ClipMap::new(&clips, None);
        assert_eq!(m.duration, 5.0);
        assert_eq!(m.to_seq(6.0), 3.0);
        assert_eq!(m.to_src(3.0), 6.0);
        assert_eq!(m.clip_at(3.0), None);
        assert_eq!(m.to_seq(3.0), 2.0);
    }
    #[test]
    fn cut() {
        let c = cut_ranges(&[Clip::new(0.0, 10.0)], &[(2.0, 3.0)], 0.04);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].end, 2.0);
        assert_eq!(c[1].start, 3.0);
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;
    #[test]
    fn reordered_runs_do_not_merge() {
        let clips = vec![Clip::new(9.0, 16.0), Clip::new(0.0, 2.0), Clip::new(2.0, 3.0)];
        let runs = clip_runs(&clips, &[]);
        assert_eq!(runs.len(), 2);
        assert_eq!((runs[0].start, runs[0].end), (9.0, 16.0));
        assert_eq!((runs[1].start, runs[1].end), (0.0, 3.0));
        let m = ClipMap::new(&clips, None);
        assert_eq!(m.to_src(7.5), 0.5);
        assert_eq!(m.to_seq(10.0), 1.0);
    }
}
