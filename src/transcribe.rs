//! Speech recognition with ElevenLabs Scribe v3: each file on the track separately (in parallel), words shifted onto the track.
//! Only the parts of a file the edit uses are sent: they are cut out, joined into one audio file, and word times
//! are mapped back to the source file.

use crate::core::captions::{Word, words_from_scribe};
use crate::core::spans::{self, Span};
use crate::media::ffmpeg;
use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::Stdio;

const ENDPOINT: &str = "https://api.elevenlabs.io/v1/speech-to-text";
const MODEL: &str = "scribe_v3";

/// Key terms the API accepts: at most 1000, each at most 50 characters and 5 words, without `<>{}[]\`.
/// Anything else is dropped here, so one bad term does not fail the whole request.
fn valid_keyterms(terms: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for t in terms {
        let t: String = t.chars().filter(|c| !"<>{}[]\\".contains(*c)).collect();
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() && t.chars().count() <= 50 && t.split(' ').count() <= 5 && !out.contains(&t) {
            out.push(t);
        }
    }
    out.truncate(1000);
    out
}

/// Mono 16 kHz FLAC of the given parts of `src` (file time), joined back to back; `None` = the whole file.
fn flac(src: &Path, dst: &Path, spans: Option<&[Span]>) -> Result<()> {
    let mut cmd = ffmpeg::ffmpeg()?;
    cmd.arg("-i").arg(src);
    if let Some(spans) = spans {
        // sample-accurate cuts: atrim per part, then concat
        let mut g: Vec<String> =
            spans.iter().enumerate().map(|(k, (a, b))| format!("[0:a:0]atrim=start={a:.4}:end={b:.4},asetpts=PTS-STARTPTS[p{k}]")).collect();
        let ins: String = (0..spans.len()).map(|k| format!("[p{k}]")).collect();
        g.push(format!("{ins}concat=n={}:v=0:a=1[out]", spans.len()));
        cmd.args(["-filter_complex", &g.join(";"), "-map", "[out]"]);
    }
    let out = cmd.args(["-vn", "-sn", "-ac", "1", "-ar", "16000", "-c:a", "flac", "-y"]).arg(dst).stdout(Stdio::null()).stderr(Stdio::piped()).output()?;
    if !out.status.success() {
        bail!(tf!("dźwięk do rozpoznania: {}", "audio for transcription: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

/// Words spoken in the given parts of a file (file time). Long lists of parts are merged further, so the
/// FFmpeg command stays short.
pub fn transcribe_spans(src: &Path, spans: &[Span], key: &str, lang: &str, keyterms: &[String]) -> Result<Vec<Word>> {
    let mut spans = spans.to_vec();
    let mut gap = spans::JOIN_GAP;
    while spans.len() > 200 {
        gap *= 2.0;
        spans = spans::merge(spans, gap);
    }
    let words = transcribe_audio(src, Some(&spans), key, lang, keyterms)?;
    Ok(to_file_time(&spans, words))
}

/// Word times in audio joined from `spans` → file time. A word stays inside the part where it starts.
fn to_file_time(spans: &[Span], words: Vec<Word>) -> Vec<Word> {
    if spans.is_empty() {
        return words;
    }
    words
        .into_iter()
        .map(|w| {
            let k = spans::joined_span(spans, w.start);
            let acc: f64 = spans[..k].iter().map(|s| s.1 - s.0).sum();
            let (a, b) = spans[k];
            let start = a + (w.start - acc).clamp(0.0, b - a);
            let end = (a + (w.end - acc)).clamp(start, b);
            Word { start, end, ..w }
        })
        .collect()
}

/// Words of one file (file time).
pub fn transcribe_file(src: &Path, key: &str, lang: &str, keyterms: &[String]) -> Result<Vec<Word>> {
    transcribe_audio(src, None, key, lang, keyterms)
}

/// Words of the audio made from `src` (whole file or the joined parts), in that audio's time.
fn transcribe_audio(src: &Path, spans: Option<&[Span]>, key: &str, lang: &str, keyterms: &[String]) -> Result<Vec<Word>> {
    let tmp = crate::settings::cache_dir().join(format!("mowa-{}.flac", crate::util::new_id()));
    flac(src, &tmp, spans)?;
    let res = (|| -> Result<Vec<Word>> {
        let mut form = reqwest::blocking::multipart::Form::new()
            .text("model_id", MODEL)
            .text("timestamps_granularity", "word")
            .text("tag_audio_events", "false")
            .text("no_verbatim", "true")
            .text("diarize", "false")
            .file("file", &tmp)
            .context(t!("plik dźwięku", "audio file"))?;
        if !lang.is_empty() {
            form = form.text("language_code", lang.to_string());
        }
        for k in valid_keyterms(keyterms) {
            form = form.text("keyterms", k);
        }
        let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(20 * 60)).build()?;
        let res = client.post(ENDPOINT).header("xi-api-key", key).multipart(form).send().context(t!("połączenie z ElevenLabs", "connecting to ElevenLabs"))?;
        let status = res.status();
        let body = res.text()?;
        if !status.is_success() {
            let detail = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|j| j["detail"]["message"].as_str().or(j["detail"]["status"].as_str()).map(String::from))
                .unwrap_or(body);
            bail!(tf!("ElevenLabs odpowiedział {}: {}", "ElevenLabs responded {}: {}", status.as_u16(), detail));
        }
        let j: serde_json::Value = serde_json::from_str(&body)?;
        Ok(words_from_scribe(&j))
    })();
    let _ = std::fs::remove_file(&tmp);
    res
}

#[cfg(test)]
mod tests {
    #[test]
    fn keyterms_follow_api_limits() {
        let long = "x".repeat(51);
        let terms: Vec<String> =
            ["Fast Cut", "  Nowa  [Sól] ", "", "jeden dwa trzy cztery pięć sześć", &long, "Fast Cut"].iter().map(|s| s.to_string()).collect();
        assert_eq!(super::valid_keyterms(&terms), ["Fast Cut", "Nowa Sól"]);
    }

    use crate::core::captions::Word;

    #[test]
    fn words_map_back_to_file_time() {
        // parts 10–20 s and 100–105 s of the file, joined: 0–10 s and 10–15 s
        let spans = [(10.0, 20.0), (100.0, 105.0)];
        let w = super::to_file_time(&spans, vec![Word::new("a", 1.0, 1.5), Word::new("b", 9.8, 10.3), Word::new("c", 12.0, 12.4)]);
        assert_eq!((w[0].start, w[0].end), (11.0, 11.5));
        // starts in the first part: clipped to its end, never jumps into the second
        assert_eq!((w[1].start, w[1].end), (19.8, 20.0));
        assert!((w[2].start - 102.0).abs() < 1e-9 && (w[2].end - 102.4).abs() < 1e-9);
    }

    /// Needs FFmpeg; run with `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn joins_only_the_given_parts() {
        let dir = std::env::temp_dir().join(format!("fastcut-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("tone.wav");
        let ok = super::ffmpeg::ffmpeg().unwrap().args(["-f", "lavfi", "-i", "sine=f=440:d=60", "-y"]).arg(&src).status().unwrap().success();
        assert!(ok);
        let out = dir.join("parts.flac");
        super::flac(&src, &out, Some(&[(5.0, 8.0), (30.0, 34.5)])).unwrap();
        let meta = crate::media::ffmpeg::probe(&out).unwrap();
        assert!((meta.duration - 7.5).abs() < 0.05, "duration {}", meta.duration);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
