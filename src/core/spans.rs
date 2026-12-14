//! Time spans `(start, end)` in seconds: which parts of a source file the edit keeps, which of them still need
//! transcription, and mapping times in audio cut from those parts back to the file.

use super::clips::Clip;

pub type Span = (f64, f64);

/// Extra audio around every kept part, so words cut at an edit point are still recognised whole.
pub const PAD: f64 = 0.3;
/// Kept parts closer than this are sent as one piece (fewer cuts in the audio, better context for recognition).
pub const JOIN_GAP: f64 = 1.0;
/// Parts shorter than this are not worth a transcription request.
pub const MIN_SPAN: f64 = 0.3;

/// Sorts and merges spans that overlap or are closer than `gap`; drops empty ones.
pub fn merge(mut v: Vec<Span>, gap: f64) -> Vec<Span> {
    v.retain(|s| s.1 - s.0 > 1e-6 && s.0.is_finite() && s.1.is_finite());
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<Span> = Vec::with_capacity(v.len());
    for s in v {
        match out.last_mut() {
            Some(last) if s.0 <= last.1 + gap => last.1 = last.1.max(s.1),
            _ => out.push(s),
        }
    }
    out
}

/// Parts of `a` not covered by `b` (both merged), shorter than `min_len` dropped.
pub fn subtract(a: &[Span], b: &[Span], min_len: f64) -> Vec<Span> {
    let b = merge(b.to_vec(), 0.0);
    let mut out = vec![];
    for &(mut s, e) in a {
        for &(bs, be) in &b {
            if be <= s || bs >= e {
                continue;
            }
            if bs > s {
                out.push((s, bs));
            }
            s = s.max(be);
            if s >= e {
                break;
            }
        }
        if e > s {
            out.push((s, e));
        }
    }
    out.retain(|x| x.1 - x.0 >= min_len);
    out
}

/// Parts of one source file (`off`, `dur` on the tape) used by the clips, in file time, padded and merged.
pub fn kept_in_file(clips: &[Clip], off: f64, dur: f64) -> Vec<Span> {
    let parts = clips
        .iter()
        .filter_map(|c| {
            let (a, b) = (c.start.max(off), c.end.min(off + dur));
            (b > a).then(|| ((a - off - PAD).max(0.0), (b - off + PAD).min(dur)))
        })
        .collect();
    merge(parts, JOIN_GAP)
}

/// Total length of the spans.
pub fn total(spans: &[Span]) -> f64 {
    spans.iter().map(|s| s.1 - s.0).sum()
}

/// Time `t` in audio made by joining `spans` back to back → time in the source file.
pub fn joined_to_file(spans: &[Span], t: f64) -> f64 {
    let mut acc = 0.0;
    for (k, &(a, b)) in spans.iter().enumerate() {
        let len = b - a;
        if t < acc + len || k + 1 == spans.len() {
            return a + (t - acc).clamp(0.0, len);
        }
        acc += len;
    }
    t
}

/// Index of the span that contains time `t` of the joined audio.
pub fn joined_span(spans: &[Span], t: f64) -> usize {
    let mut acc = 0.0;
    for (k, &(a, b)) in spans.iter().enumerate() {
        acc += b - a;
        if t < acc {
            return k;
        }
    }
    spans.len().saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_and_subtract() {
        assert_eq!(merge(vec![(5.0, 6.0), (0.0, 1.0), (1.5, 2.0)], 0.6), vec![(0.0, 2.0), (5.0, 6.0)]);
        assert_eq!(subtract(&[(0.0, 10.0)], &[(2.0, 3.0), (5.0, 12.0)], 0.3), vec![(0.0, 2.0), (3.0, 5.0)]);
        assert_eq!(subtract(&[(0.0, 10.0)], &[(0.0, 9.9)], 0.3), vec![]);
    }

    #[test]
    fn kept_parts_of_second_file() {
        // file 2 starts at 100 s on the tape and is 300 s long; two short parts are kept
        let clips = vec![Clip::new(10.0, 20.0), Clip::new(110.0, 120.0), Clip::new(200.0, 215.0)];
        let k = kept_in_file(&clips, 100.0, 300.0);
        assert_eq!(k, vec![(10.0 - PAD, 20.0 + PAD), (100.0 - PAD, 115.0 + PAD)]);
        assert!((total(&k) - (25.0 + 4.0 * PAD)).abs() < 1e-9);
    }

    #[test]
    fn joined_time_maps_back() {
        let s = vec![(10.0, 20.0), (100.0, 105.0)];
        assert_eq!(joined_to_file(&s, 0.0), 10.0);
        assert_eq!(joined_to_file(&s, 9.0), 19.0);
        assert_eq!(joined_to_file(&s, 11.0), 101.0);
        assert_eq!(joined_to_file(&s, 99.0), 105.0);
        assert_eq!(joined_span(&s, 9.5), 0);
        assert_eq!(joined_span(&s, 10.5), 1);
    }
}
