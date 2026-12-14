//! Captions: timed words → captions (grouping), realigning corrected text, reading ElevenLabs Scribe output.
//! Words live in source time (the V1 tape), so cuts do not touch the transcript.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::LazyLock;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CapStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
}

impl CapStyle {
    pub fn is_empty(&self) -> bool {
        self.color.is_none() && self.scale.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub break_after: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub join_next: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub doubt: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub em: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cs: Option<CapStyle>,
    /// Text added by hand on the caption track (not from speech): its words always form one caption,
    /// shown exactly for the words' time, and transcription never replaces it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
}

impl Word {
    pub fn new(text: impl Into<String>, start: f64, end: f64) -> Self {
        Self { text: text.into(), start, end, ..Default::default() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Caption {
    pub start: f64,
    pub end: f64,
    pub words: Vec<Word>,
    /// Indices of the words in the project's `words` (for editing and selection).
    pub word_idx: Vec<usize>,
}

impl Caption {
    pub fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

const STICKY_PL: &str = "a i o u w z we ze na do od po za pod nad przed przez dla bez przy ku spod znad zza
  sprzed między wśród obok około koło według oprócz poza wokół ponad poprzez mimo
  oraz lub albo ale lecz czy ani bo że żeby aby by gdy kiedy jak jeśli jeżeli więc zatem czyli niż
  choć chociaż gdyż ponieważ bowiem jednak natomiast iż albowiem toteż tudzież bądź
  nie no ten ta to te tej tego tym tych mój moja moje twój twoja twoje jego jej ich nasz nasza nasze
  który która które którego której którym których co gdzie";
const STICKY_EN: &str = "a an the and or but nor so yet to of in on at for with from by as if than that
  into onto about because while when where which who my your his her our their its this these those not";

static STICKY: LazyLock<HashSet<&'static str>> = LazyLock::new(|| STICKY_PL.split_whitespace().chain(STICKY_EN.split_whitespace()).collect());

/// Lowercase (Polish-aware), letters and digits only.
pub fn normalize(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

fn is_trail_punct(c: char) -> bool {
    matches!(c, '.' | ',' | '!' | '?' | '…' | ';' | ':' | ')' | '"' | '”' | '»' | ']' | '-' | '–' | '—')
}

fn ends_with_class(text: &str, class: &[char]) -> bool {
    let t = text.trim_end_matches(['"', '”', '»', ')']);
    t.chars().last().is_some_and(|c| class.contains(&c))
}

pub fn sentence_end(text: &str) -> bool {
    ends_with_class(text, &['.', '!', '?', '…'])
}
pub fn soft_end(text: &str) -> bool {
    ends_with_class(text, &[',', ';', ':', '–', '—'])
}
pub fn ends_with_punct(text: &str) -> bool {
    text.chars().last().is_some_and(|c| matches!(c, '.' | ',' | '!' | '?' | '…' | ';' | ':'))
}

const UNITS: [&str; 13] = ["zł", "gr", "%", "tys", "tys.", "mln", "mld", "km", "kg", "m", "cm", "h", "min"];

/// Abbreviations that cannot start a caption or a line: they stay with the number before them.
pub fn is_unit(w: &Word) -> bool {
    let t = w.text.trim_end_matches(['.', ',', '!', '?', '…', ';', ':']);
    let low = t.to_lowercase();
    // "tys." loses its dot when trimmed, so check the stem
    UNITS.contains(&low.as_str()) || low == "s"
}

pub fn is_sticky(w: &Word) -> bool {
    if w.text.chars().last().is_some_and(is_trail_punct) {
        return false;
    }
    STICKY.contains(normalize(&w.text).as_str())
}

/// ElevenLabs Scribe response → timed words.
pub fn words_from_scribe(json: &serde_json::Value) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let Some(list) = json.get("words").and_then(|w| w.as_array()) else { return out };
    for w in list {
        if w.get("type").and_then(|t| t.as_str()) != Some("word") {
            continue;
        }
        let text = w.get("text").and_then(|t| t.as_str()).unwrap_or("").trim().to_string();
        if text.is_empty() {
            continue;
        }
        let start = w.get("start").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let end = w.get("end").and_then(|v| v.as_f64()).unwrap_or(start);
        // lone punctuation attaches to the previous word
        if !text.chars().any(|c| c.is_alphanumeric()) {
            if let Some(last) = out.last_mut() {
                last.text.push_str(&text);
                last.end = last.end.max(end);
                continue;
            }
        }
        let mut word = Word::new(text, start, end);
        if let Some(lp) = w.get("logprob").and_then(|v| v.as_f64()) {
            if lp.exp() < 0.6 {
                word.doubt = true;
            }
        }
        out.push(word);
    }
    out
}

/// Text tokens; "|" forces a caption break after the previous word. A non-breaking space keeps "2000 zł" together.
fn tokenize(text: &str) -> Vec<Word> {
    let mut tokens: Vec<Word> = Vec::new();
    let spaced = text.replace('|', " | ");
    for raw in spaced.split([' ', '\t', '\r', '\n']) {
        if raw.is_empty() {
            continue;
        }
        if raw == "|" {
            if let Some(t) = tokens.last_mut() {
                t.break_after = true;
            }
            continue;
        }
        tokens.push(Word { text: raw.to_string(), ..Default::default() });
    }
    tokens
}

/// Matches corrected text to the old words: unchanged words keep their times, new ones share the time of changed ones.
pub fn realign(old: &[Word], new_text: &str) -> Vec<Word> {
    let toks = tokenize(new_text);
    if toks.is_empty() {
        return vec![];
    }
    if old.is_empty() {
        return toks;
    }
    let a: Vec<String> = old.iter().map(|w| normalize(&w.text)).collect();
    let b: Vec<String> = toks.iter().map(|w| normalize(&w.text)).collect();
    let (m, n) = (a.len(), b.len());
    let mut dp = vec![vec![0u32; n + 1]; m + 1];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i][j] = if !a[i].is_empty() && a[i] == b[j] { dp[i + 1][j + 1] + 1 } else { dp[i + 1][j].max(dp[i][j + 1]) };
        }
    }
    let mut out: Vec<Word> = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    let mut run_old: Vec<Word> = vec![];
    let mut run_new: Vec<Word> = vec![];

    let flush = |out: &mut Vec<Word>, run_old: &mut Vec<Word>, run_new: &mut Vec<Word>, next_old: Option<&Word>| {
        if run_new.is_empty() {
            run_old.clear();
            return;
        }
        let prev_end = out.last().map(|w| w.end).unwrap_or(old[0].start);
        let mut s = run_old.first().map(|w| w.start).unwrap_or(prev_end);
        let mut e = match run_old.last() {
            Some(w) => w.end,
            None => next_old.map(|w| w.start).unwrap_or(prev_end),
        };
        if run_old.is_empty() && e - s < 0.08 * run_new.len() as f64 && !out.is_empty() {
            let prev = out.pop().unwrap();
            s = prev.start;
            e = e.max(prev.end);
            run_new.insert(0, prev);
        }
        if run_old.len() == run_new.len() {
            for (k, t) in run_new.drain(..).enumerate() {
                out.push(Word { start: run_old[k].start, end: run_old[k].end, ..t });
            }
        } else {
            if e - s < 0.08 * run_new.len() as f64 {
                e = s + 0.08 * run_new.len() as f64;
            }
            let weights: Vec<f64> = run_new.iter().map(|t| (t.text.chars().count()).max(1) as f64).collect();
            let total: f64 = weights.iter().sum();
            let mut acc = s;
            for (k, t) in run_new.drain(..).enumerate() {
                let d = (e - s) * weights[k] / total;
                out.push(Word { start: acc, end: acc + d, ..t });
                acc += d;
            }
        }
        run_old.clear();
        run_new.clear();
    };

    while i < m || j < n {
        if i < m && j < n && !a[i].is_empty() && a[i] == b[j] {
            flush(&mut out, &mut run_old, &mut run_new, old.get(i));
            let o = &old[i];
            out.push(Word {
                start: o.start,
                end: o.end,
                join_next: o.join_next,
                doubt: o.doubt && o.text == toks[j].text,
                em: o.em,
                cs: o.cs.clone(),
                ..toks[j].clone()
            });
            i += 1;
            j += 1;
        } else if j < n && (i >= m || dp[i][j + 1] >= dp[i + 1][j]) {
            run_new.push(toks[j].clone());
            j += 1;
        } else {
            run_old.push(old[i].clone());
            i += 1;
        }
    }
    flush(&mut out, &mut run_old, &mut run_new, None);
    out
}

#[derive(Clone, Copy, Debug)]
pub struct GroupOptions {
    pub max_words: usize,
    pub max_chars: usize,
    pub pause_break: f64,
    pub max_duration: f64,
    pub hold_gap: f64,
}

impl Default for GroupOptions {
    fn default() -> Self {
        Self { max_words: 3, max_chars: 18, pause_break: 0.45, max_duration: 2.6, hold_gap: 0.6 }
    }
}

fn style_key(w: &Word) -> String {
    let mut s = String::new();
    if w.em {
        s.push('e');
    }
    if let Some(cs) = &w.cs {
        s.push_str(&format!("|{}|{}", cs.color.clone().unwrap_or_default(), cs.scale.map(|x| x.to_string()).unwrap_or_default()));
    }
    s
}

/// Groups words (with indices) into captions. A caption never ends on a conjunction/preposition.
pub fn group_captions(words: &[(usize, &Word)], o: &GroupOptions) -> Vec<Caption> {
    let mut groups: Vec<Vec<(usize, &Word)>> = vec![];
    let mut cur: Vec<(usize, &Word)> = vec![];
    let chars = |arr: &[(usize, &Word)]| -> usize { arr.iter().map(|(_, w)| w.text.chars().count()).sum::<usize>() + arr.len().saturating_sub(1) };
    for k in 0..words.len() {
        let w = words[k];
        cur.push(w);
        let Some(&next) = words.get(k + 1) else { break };
        let (w, next) = (w.1, next.1);
        if w.break_after || style_key(w) != style_key(next) || w.manual != next.manual {
            groups.push(std::mem::take(&mut cur));
            continue;
        }
        if w.join_next || (is_unit(next) && w.text.chars().last().is_some_and(|c| c.is_ascii_digit())) {
            continue;
        }
        let gap = next.start - w.end;
        let too_long = cur.len() >= o.max_words || chars(&cur) + 1 + next.text.chars().count() > o.max_chars || next.end - cur[0].1.start > o.max_duration;
        let brk = gap >= o.pause_break || sentence_end(&w.text) || soft_end(&w.text) || too_long;
        if !brk {
            continue;
        }
        let mut carry = vec![];
        while cur.len() > 1 && is_sticky(cur.last().unwrap().1) {
            carry.insert(0, cur.pop().unwrap());
        }
        if cur.len() == 1 && is_sticky(cur[0].1) {
            cur.extend(carry);
            continue;
        }
        groups.push(std::mem::replace(&mut cur, carry));
    }
    if !cur.is_empty() {
        groups.push(cur);
    }
    let n = groups.len();
    let mut out = Vec::with_capacity(n);
    for idx in 0..n {
        let ws = &groups[idx];
        let start = ws[0].1.start;
        let mut end = ws.last().unwrap().1.end;
        if ws[0].1.manual {
            // hand-placed text: exactly its own time
        } else if idx + 1 < n {
            let ns = groups[idx + 1][0].1.start;
            end = if ns - end < o.hold_gap { ns } else { (end + 0.25).min(ns) };
        } else {
            end += 0.4;
        }
        out.push(Caption {
            start,
            end: end.max(start + 0.2),
            words: ws.iter().map(|(_, w)| (*w).clone()).collect(),
            word_idx: ws.iter().map(|(i, _)| *i).collect(),
        });
    }
    out
}

/// Caption active at time t (captions sorted).
pub fn caption_at(caps: &[Caption], t: f64) -> Option<usize> {
    let (mut lo, mut hi) = (0isize, caps.len() as isize - 1);
    while lo <= hi {
        let mid = ((lo + hi) / 2) as usize;
        let c = &caps[mid];
        if t < c.start {
            hi = mid as isize - 1;
        } else if t >= c.end {
            lo = mid as isize + 1;
        } else {
            return Some(mid);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(text: &str) -> Vec<Word> {
        text.split(' ').enumerate().map(|(i, t)| Word::new(t, i as f64 * 0.3, i as f64 * 0.3 + 0.25)).collect()
    }

    #[test]
    fn manual_text_is_one_caption_for_its_own_time() {
        // speech, then a hand-added text of five words right after it
        let mut w = ws("ala ma kota");
        let mut manual: Vec<Word> = ["to", "jest", "dodany", "napis", "ręcznie"]
            .iter()
            .enumerate()
            .map(|(i, t)| Word { manual: true, join_next: i < 4, ..Word::new(*t, 1.0 + i as f64 * 0.4, 1.3 + i as f64 * 0.4) })
            .collect();
        w.append(&mut manual);
        let idx: Vec<_> = w.iter().enumerate().collect();
        let caps = group_captions(&idx, &GroupOptions::default());
        let last = caps.last().unwrap();
        assert_eq!(last.text(), "to jest dodany napis ręcznie");
        assert!((last.start - 1.0).abs() < 1e-9 && (last.end - 2.9).abs() < 1e-9, "{} {}", last.start, last.end);
        assert!(caps[..caps.len() - 1].iter().all(|c| !c.words.iter().any(|x| x.manual)));
    }

    #[test]
    fn pinned_words_stay_one_caption() {
        // five words that would normally make two captions, pinned as one (join_next + break before and after)
        let mut w = ws("raz dwa trzy cztery pięć sześć siedem");
        w[0].break_after = true;
        for k in 1..6 {
            w[k].join_next = k < 5;
        }
        w[5].break_after = true;
        let idx: Vec<_> = w.iter().enumerate().collect();
        let caps = group_captions(&idx, &GroupOptions::default());
        let texts: Vec<String> = caps.iter().map(|c| c.text()).collect();
        assert_eq!(texts, ["raz", "dwa trzy cztery pięć sześć", "siedem"]);
    }

    #[test]
    fn manual_captions_side_by_side_stay_apart() {
        // three captions added by hand right after each other (each ends with a break)
        let w: Vec<Word> = (0..3).map(|i| Word { manual: true, break_after: true, ..Word::new("Text", i as f64 * 2.0, i as f64 * 2.0 + 2.0) }).collect();
        let idx: Vec<_> = w.iter().enumerate().collect();
        let caps = group_captions(&idx, &GroupOptions::default());
        assert_eq!(caps.iter().map(|c| c.text()).collect::<Vec<_>>(), ["Text", "Text", "Text"]);
    }

    #[test]
    fn no_sticky_end() {
        let w = ws("idziemy do sklepu po chleb i mleko");
        let idx: Vec<_> = w.iter().enumerate().collect();
        let caps = group_captions(&idx, &GroupOptions::default());
        for c in &caps[..caps.len() - 1] {
            assert!(!is_sticky(c.words.last().unwrap()), "{}", c.text());
        }
    }

    #[test]
    fn realign_keeps_times() {
        let w = ws("ala ma kota");
        let r = realign(&w, "Ala ma psa");
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].start, w[0].start);
        assert_eq!(r[2].text, "psa");
        let r = realign(&w, "ala | ma kota");
        assert!(r[0].break_after);
    }
}
