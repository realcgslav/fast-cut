//! Polish number words → digits in timed words ("dwa tysiące złotych" → "2000 zł").

use super::captions::{Word, normalize};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    U,
    N,
    T,
    H,
    S,
    Half,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    value: f64,
    kind: Kind,
    ordinal: bool,
}

static LEX: LazyLock<HashMap<String, Entry>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    let mut add = |v: f64, k: Kind, forms: &str| {
        for f in forms.split(' ') {
            m.insert(f.to_string(), Entry { value: v, kind: k, ordinal: false });
        }
    };
    use Kind::*;
    add(0.0, U, "zero zera zeru zerem");
    add(1.0, U, "jeden jedna jedno jednego jednej jednemu jednym jedną");
    add(2.0, U, "dwa dwie dwóch dwu dwom dwoma dwiema dwaj");
    add(3.0, U, "trzy trzech trzem trzema trzej");
    add(4.0, U, "cztery czterech czterem czterema czterej");
    add(5.0, U, "pięć pięciu pięcioma");
    add(6.0, U, "sześć sześciu sześcioma");
    add(7.0, U, "siedem siedmiu siedmioma");
    add(8.0, U, "osiem ośmiu ośmioma");
    add(9.0, U, "dziewięć dziewięciu dziewięcioma");
    add(10.0, N, "dziesięć dziesięciu dziesięcioma");
    for (i, stem) in ["jede", "dwa", "trzy", "czter", "pięt", "szes", "siedem", "osiem", "dziewięt"].iter().enumerate() {
        add(11.0 + i as f64, N, &format!("{stem}naście {stem}nastu {stem}nastoma"));
    }
    add(12.0, N, "dwunastu dwunastoma");
    add(20.0, T, "dwadzieścia dwudziestu dwudziestoma");
    add(30.0, T, "trzydzieści trzydziestu trzydziestoma");
    add(40.0, T, "czterdzieści czterdziestu czterdziestoma");
    for (i, stem) in ["pięć", "sześć", "siedem", "osiem", "dziewięć"].iter().enumerate() {
        add(50.0 + i as f64 * 10.0, T, &format!("{stem}dziesiąt {stem}dziesięciu {stem}dziesięcioma"));
    }
    add(100.0, H, "sto stu stoma");
    add(200.0, H, "dwieście dwustu dwustoma");
    add(300.0, H, "trzysta trzystu trzystoma");
    add(400.0, H, "czterysta czterystu czterystoma");
    add(500.0, H, "pięćset pięciuset");
    add(600.0, H, "sześćset sześciuset");
    add(700.0, H, "siedemset siedmiuset");
    add(800.0, H, "osiemset ośmiuset");
    add(900.0, H, "dziewięćset dziewięciuset");
    add(1e3, S, "tysiąc tysiąca tysiące tysięcy tysiącem tysiącu tysiącach tysiącami");
    add(1e6, S, "milion miliona miliony milionów milionem milionie milionach milionami");
    add(1e9, S, "miliard miliarda miliardy miliardów miliardem miliardzie miliardach miliardami");
    add(1.5, Half, "półtora półtorej");
    add(0.5, Half, "pół");

    let hard: Vec<&str> = "y a e ego ej emu ym ą ych ymi".split(' ').collect();
    let soft: Vec<&str> = "i a ie iego iej iemu im ą ich imi".split(' ').collect();
    let mut ord = |v: f64, k: Kind, stem: &str, endings: &[&str]| {
        for e in endings {
            m.insert(format!("{stem}{e}"), Entry { value: v, kind: k, ordinal: true });
        }
    };
    ord(1.0, U, "pierwsz", &hard);
    ord(2.0, U, "drug", &soft);
    ord(3.0, U, "trzec", &soft);
    ord(4.0, U, "czwart", &hard);
    ord(5.0, U, "piąt", &hard);
    ord(6.0, U, "szóst", &hard);
    ord(7.0, U, "siódm", &hard);
    ord(8.0, U, "ósm", &hard);
    ord(9.0, U, "dziewiąt", &hard);
    for (i, stem) in
        ["dziesiąt", "jedenast", "dwunast", "trzynast", "czternast", "piętnast", "szesnast", "siedemnast", "osiemnast", "dziewiętnast"].iter().enumerate()
    {
        ord(10.0 + i as f64, N, stem, &hard);
    }
    for (i, stem) in
        ["dwudziest", "trzydziest", "czterdziest", "pięćdziesiąt", "sześćdziesiąt", "siedemdziesiąt", "osiemdziesiąt", "dziewięćdziesiąt"].iter().enumerate()
    {
        ord(20.0 + i as f64 * 10.0, T, stem, &hard);
    }
    ord(100.0, H, "setn", &hard);
    ord(1000.0, S, "tysięczn", &hard);
    m
});

static MONTHS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| "stycznia lutego marca kwietnia maja czerwca lipca sierpnia września października listopada grudnia".split(' ').collect());

static UNITS: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    for f in "złoty złote złotych złotego złotemu złotym złotówek złotówki złotówka złotówkę".split(' ') {
        m.insert(f, " zł");
    }
    for f in "grosz grosze groszy grosza groszem".split(' ') {
        m.insert(f, " gr");
    }
    for f in "procent procenta procentów procentach procentami procentom".split(' ') {
        m.insert(f, "%");
    }
    m
});

const NBSP: char = '\u{00A0}';

fn rank(k: Kind) -> i32 {
    match k {
        Kind::H => 3,
        Kind::T => 2,
        Kind::N => 1,
        _ => 0,
    }
}

fn ends_punct(s: &str) -> bool {
    s.chars().last().is_some_and(|c| matches!(c, '.' | ',' | '!' | '?' | '…' | ';' | ':'))
}

fn format_num(n: f64) -> String {
    let r = (n * 1000.0).round() / 1000.0;
    let int = r.trunc() as i64;
    let frac = ((r - r.trunc()) * 1000.0).round() as i64;
    let s = int.to_string();
    let grouped = if s.len() > 4 {
        let mut out = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i) % 3 == 0 {
                out.push(NBSP);
            }
            out.push(c);
        }
        out
    } else {
        s
    };
    if frac != 0 {
        let f = format!("{:03}", frac);
        format!("{grouped},{}", f.trim_end_matches('0'))
    } else {
        grouped
    }
}

struct Hit {
    value: f64,
    end: usize,
    frac_digits: Option<String>,
}

fn parse_at(words: &[Word], i: usize) -> Option<Hit> {
    let (mut total, mut group) = (0.0f64, 0.0f64);
    let mut last_rank = 99;
    let mut last_scale = f64::INFINITY;
    let mut end = i;
    let mut half = false;
    let (mut cardinals, mut ordinals) = (0, 0);
    let mut k = i;
    while k < words.len() {
        let raw = &words[k].text;
        let key = normalize(raw);
        let Some(entry) = LEX.get(&key).copied() else { break };
        if ordinals > 0 && !entry.ordinal {
            break;
        }
        if entry.ordinal && entry.kind == Kind::S {
            if group == 0.0 && total == 0.0 {
                break;
            }
            group = (if group == 0.0 { 1.0 } else { group }) * 1000.0;
            ordinals += 1;
            end = k + 1;
            break;
        }
        if entry.kind == Kind::Half {
            let next = words.get(k + 1).and_then(|w| LEX.get(&normalize(&w.text)));
            if k != i || next.map(|e| e.kind) != Some(Kind::S) {
                break;
            }
            group = entry.value;
            half = true;
            last_rank = -1;
        } else if entry.kind == Kind::S {
            if entry.value >= last_scale {
                break;
            }
            total += (if group == 0.0 { 1.0 } else { group }) * entry.value;
            group = 0.0;
            last_rank = 99;
            last_scale = entry.value;
            half = false;
        } else {
            let r = rank(entry.kind);
            if half || r >= last_rank || (entry.kind == Kind::N && last_rank <= 2) {
                break;
            }
            group += entry.value;
            last_rank = if entry.kind == Kind::N { 0 } else { r };
        }
        if entry.ordinal {
            ordinals += 1;
        } else {
            cardinals += 1;
        }
        end = k + 1;
        if ends_punct(raw) {
            break;
        }
        k += 1;
    }
    if end == i {
        return None;
    }
    if ordinals > 0 && cardinals == 0 && ordinals < 2 {
        let next = words.get(end).map(|w| normalize(&w.text)).unwrap_or_default();
        if !MONTHS.contains(next.as_str()) {
            return None;
        }
    }
    let value = total + group;
    if words.get(end).map(|w| normalize(&w.text)).as_deref() == Some("przecinek") && !ends_punct(&words[end - 1].text) {
        if let Some(frac) = parse_at(words, end + 1) {
            if frac.value < 1000.0 && frac.value.fract() == 0.0 {
                let digits = (frac.value as i64).to_string();
                let v = value + format!("0.{digits}").parse::<f64>().unwrap_or(0.0);
                return Some(Hit { value: v, end: frac.end, frac_digits: Some(digits) });
            }
        }
    }
    Some(Hit { value, end, frac_digits: None })
}

/// New word list with numbers as digits, and the number of replacements.
pub fn numbers_to_digits(words: &[Word]) -> (Vec<Word>, usize) {
    let mut out = Vec::with_capacity(words.len());
    let mut changed = 0;
    let mut i = 0;
    while i < words.len() {
        let Some(hit) = parse_at(words, i) else {
            out.push(words[i].clone());
            i += 1;
            continue;
        };
        let span = &words[i..hit.end];
        let unit_word = words.get(hit.end);
        let unit = unit_word.filter(|_| !ends_punct(&span.last().unwrap().text)).and_then(|w| UNITS.get(normalize(&w.text).as_str()).copied());
        let is_one = span.len() == 1 && LEX.get(&normalize(&span[0].text)).is_some_and(|e| e.value == 1.0 && !e.ordinal);
        if is_one && unit.is_none() {
            out.push(words[i].clone());
            i += 1;
            continue;
        }
        let all: Vec<&Word> = span.iter().chain(if unit.is_some() { unit_word } else { None }).collect();
        let last = *all.last().unwrap();
        let trail: String = last.text.chars().rev().take_while(|c| !c.is_alphanumeric()).collect::<Vec<_>>().into_iter().rev().collect();
        let lead: String = all[0].text.chars().take_while(|c| !c.is_alphanumeric()).collect();
        let mut text = match &hit.frac_digits {
            Some(d) => format!("{},{}", format_num(hit.value.trunc()), d),
            None => format_num(hit.value),
        };
        text = format!("{lead}{text}{}{trail}", unit.unwrap_or("")).replacen(' ', &NBSP.to_string(), 1);
        let mut word = Word { text, start: all[0].start, end: last.end, ..last.clone() };
        word.doubt = all.iter().any(|w| w.doubt);
        out.push(word);
        changed += 1;
        i += all.len();
    }
    (out, changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn conv(s: &str) -> String {
        let ws: Vec<Word> = s.split(' ').map(|t| Word::new(t, 0.0, 0.1)).collect();
        numbers_to_digits(&ws).0.iter().map(|w| w.text.replace(NBSP, " ")).collect::<Vec<_>>().join(" ")
    }
    #[test]
    fn basics() {
        assert_eq!(conv("dwa tysiące złotych"), "2000 zł");
        assert_eq!(conv("jeden z nich"), "jeden z nich");
        assert_eq!(conv("dwadzieścia pięć procent"), "25%");
        assert_eq!(conv("pierwszego maja"), "1 maja");
        assert_eq!(conv("trzy przecinek pięć"), "3,5");
        assert_eq!(conv("sto dwadzieścia tysięcy"), "120 000");
        assert_eq!(conv("półtora miliona"), "1 500 000");
    }
}
