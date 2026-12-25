//! Play-along scoring: how close a take is to the part being learned.
//!
//! The take is transcribed with the same engine as the song (a clean guitar or bass is the easy
//! case for it), then the played notes are aligned to the expected ones by dynamic programming:
//! a match costs its timing and pitch error, a missed or an extra note costs a fixed amount. One
//! slip therefore costs one note and does not shift everything after it, which is what a teacher
//! listening would do. The rhythm part is scored on strum timing and on the chords heard.
//!
//! Every number has a plain meaning (notes right, milliseconds early or late) and the result
//! carries one tip: the change that would raise the score the most.

use serde::{Deserialize, Serialize};

use crate::chords::chord_at_time;
use crate::fretboard::tuning_by_id;
use crate::song::clock_tenths;
use crate::theory::Quality;
use crate::transcribe::{TranscribeInput, transcribe};
use crate::types::{Note, Part, Settings, Transcription};

/// Where the take sits against the song, and how strict to be.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeSetup {
    /// song time (s) of the take's first sample
    pub take_start: f64,
    /// only expected notes starting inside [from, to) count; to = 0 means the end of the song
    pub from: f64,
    pub to: f64,
    /// measured round-trip latency of the player's audio interface (s), removed before grading
    pub latency: f64,
    /// playback speed the take was played at (0.5 = half speed); expected times are stretched
    pub speed: f64,
    /// the key the part is written in, so that chords go by the same names as in its chart
    #[serde(default)]
    pub key: Option<(usize, Quality)>,
}

impl Default for TakeSetup {
    fn default() -> Self {
        TakeSetup { take_start: 0.0, from: 0.0, to: 0.0, latency: 0.0, speed: 1.0, key: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// right note, on time
    Hit,
    /// right note, outside the timing window
    Late,
    Early,
    /// right note in the wrong octave
    Octave,
    /// a different note at the right moment
    Wrong,
    Missed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteScore {
    /// index into the song's notes
    pub idx: usize,
    pub verdict: Verdict,
    /// played minus expected onset, in ms, latency removed (None when missed)
    pub timing_ms: Option<f64>,
    /// the MIDI pitch played (None when missed)
    pub played: Option<i32>,
}

/// A note in the take that matched nothing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Extra {
    /// song time (s)
    pub t: f64,
    pub p: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    /// 0..100
    pub score: u32,
    /// S, A, B, C or D
    pub grade: String,
    pub expected: usize,
    pub hits: usize,
    /// right note but outside the timing window
    pub off_time: usize,
    pub wrong: usize,
    pub missed: usize,
    pub extra: usize,
    /// mean signed timing of the right notes (ms, + = late) and its spread
    pub timing_mean_ms: f64,
    pub timing_spread_ms: f64,
    pub notes: Vec<NoteScore>,
    pub extras: Vec<Extra>,
    /// the one change that would raise the score the most
    pub tip: String,
    /// rhythm part only: share of chords heard right and of strums on time
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chords_right: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strums_on_time: Option<f64>,
}

/// On time means within this many seconds (a 16th note at 120 BPM is 125 ms).
const ON_TIME: f64 = 0.06;
/// Beyond this a played note cannot be the expected one.
const MAX_OFFSET: f64 = 0.35;
const MISS_COST: f64 = 1.0;
const EXTRA_COST: f64 = 0.6;

fn match_cost(e: &Note, et: f64, p: &Note, pt: f64) -> Option<f64> {
    let dt = (pt - et).abs();
    if dt > MAX_OFFSET {
        return None;
    }
    let dp = (p.p - e.p).abs();
    let pitch = if dp == 0 {
        0.0
    } else if dp % 12 == 0 {
        0.35
    } else {
        0.9
    };
    Some(pitch + 0.6 * (dt / MAX_OFFSET))
}

/// Aligns played notes to expected ones. Both are (song time, note), sorted by time.
/// Returns, per expected note, the matched played note.
fn align(exp: &[(f64, &Note)], play: &[(f64, &Note)]) -> Vec<Option<usize>> {
    let (n, m) = (exp.len(), play.len());
    // dp[i][j]: best cost for the first i expected and j played notes
    let mut dp = vec![vec![f64::INFINITY; m + 1]; n + 1];
    let mut from = vec![vec![0u8; m + 1]; n + 1]; // 1 match, 2 miss, 3 extra
    dp[0][0] = 0.0;
    for i in 0..=n {
        for j in 0..=m {
            let here = dp[i][j];
            if !here.is_finite() {
                continue;
            }
            if i < n
                && j < m
                && let Some(c) = match_cost(exp[i].1, exp[i].0, play[j].1, play[j].0)
                && here + c < dp[i + 1][j + 1]
            {
                dp[i + 1][j + 1] = here + c;
                from[i + 1][j + 1] = 1;
            }
            if i < n && here + MISS_COST < dp[i + 1][j] {
                dp[i + 1][j] = here + MISS_COST;
                from[i + 1][j] = 2;
            }
            if j < m && here + EXTRA_COST < dp[i][j + 1] {
                dp[i][j + 1] = here + EXTRA_COST;
                from[i][j + 1] = 3;
            }
        }
    }
    let mut out = vec![None; n];
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        match from[i][j] {
            1 => {
                out[i - 1] = Some(j - 1);
                i -= 1;
                j -= 1;
            }
            2 => i -= 1,
            _ => j -= 1,
        }
    }
    out
}

fn grade(score: u32) -> &'static str {
    match score {
        95.. => "S",
        85.. => "A",
        70.. => "B",
        55.. => "C",
        _ => "D",
    }
}

fn mean_spread(v: &[f64]) -> (f64, f64) {
    if v.is_empty() {
        return (0.0, 0.0);
    }
    let m = v.iter().sum::<f64>() / v.len() as f64;
    let var = v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / v.len() as f64;
    (m, var.sqrt())
}

/// Transcribes a take (mono, [`crate::transcribe::ANALYSIS_SR`]) for scoring.
pub fn transcribe_take(samples: &[f32], song: &Transcription) -> Transcription {
    let settings = Settings { start: 0.0, end: 0.0, ..song.settings.clone() };
    let input = TranscribeInput { samples, settings, title: "take".into(), id: "take".into(), created: 0.0 };
    transcribe(&input, &mut |_, _| {})
}

/// Scores a transcribed take against the song.
pub fn score_take(song: &Transcription, take: &Transcription, setup: &TakeSetup) -> Score {
    if song.settings.part() == Part::Rhythm {
        return score_rhythm(song, take, setup);
    }
    let speed = if setup.speed > 0.0 { setup.speed } else { 1.0 };
    let to = if setup.to > setup.from { setup.to } else { f64::INFINITY };
    // expected notes, in take time
    let exp: Vec<(usize, f64, &Note)> = song
        .notes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.t >= setup.from && n.t < to)
        .map(|(i, n)| (i, (n.t - setup.take_start) / speed, n))
        .collect();
    let play: Vec<(f64, &Note)> = take.notes.iter().map(|n| (n.t - setup.latency, n)).collect();
    let e2: Vec<(f64, &Note)> = exp.iter().map(|&(_, t, n)| (t, n)).collect();
    let m = align(&e2, &play);

    let mut notes = Vec::with_capacity(exp.len());
    let mut used = vec![false; play.len()];
    let mut timings = Vec::new();
    let (mut hits, mut off_time, mut wrong, mut missed) = (0, 0, 0, 0);
    let mut credit = 0.0;
    for (k, &(idx, et, e)) in exp.iter().enumerate() {
        let Some(j) = m[k] else {
            missed += 1;
            notes.push(NoteScore { idx, verdict: Verdict::Missed, timing_ms: None, played: None });
            continue;
        };
        used[j] = true;
        let (pt, p) = play[j];
        let dt = pt - et;
        let verdict = if p.p == e.p {
            timings.push(dt * 1000.0);
            if dt.abs() <= ON_TIME {
                Verdict::Hit
            } else if dt > 0.0 {
                Verdict::Late
            } else {
                Verdict::Early
            }
        } else if (p.p - e.p) % 12 == 0 {
            Verdict::Octave
        } else {
            Verdict::Wrong
        };
        match verdict {
            Verdict::Hit => {
                hits += 1;
                credit += 1.0;
            }
            Verdict::Late | Verdict::Early => {
                off_time += 1;
                // half credit fading to a quarter at the edge of the window
                credit += 0.5 - 0.25 * ((dt.abs() - ON_TIME) / (MAX_OFFSET - ON_TIME)).min(1.0);
            }
            Verdict::Octave => {
                wrong += 1;
                credit += 0.5;
            }
            _ => wrong += 1,
        }
        notes.push(NoteScore { idx, verdict, timing_ms: Some(dt * 1000.0), played: Some(p.p) });
    }
    let extras: Vec<Extra> =
        play.iter().zip(&used).filter(|(_, u)| !**u).map(|(&(t, n), _)| Extra { t: t * speed + setup.take_start, p: n.p }).collect();
    let n = exp.len().max(1) as f64;
    // extra notes cost a third of a note each, up to the whole score
    let raw = ((credit - extras.len() as f64 / 3.0) / n).clamp(0.0, 1.0);
    let score = (raw * 100.0).round() as u32;
    let (timing_mean_ms, timing_spread_ms) = mean_spread(&timings);
    let mut s = Score {
        score,
        grade: grade(score).into(),
        expected: exp.len(),
        hits,
        off_time,
        wrong,
        missed,
        extra: extras.len(),
        timing_mean_ms,
        timing_spread_ms,
        notes,
        extras,
        tip: String::new(),
        chords_right: None,
        strums_on_time: None,
    };
    s.tip = tip(&s, song, speed);
    s
}

fn tip(s: &Score, song: &Transcription, speed: f64) -> String {
    if s.expected == 0 {
        return "There are no notes in this section to score.".into();
    }
    if s.hits + s.off_time + s.wrong == 0 {
        return "No notes from the part were heard. Check the input level and that the take lines up with the count-in.".into();
    }
    let n = s.expected as f64;
    let slower = ((speed * 100.0 - 15.0).max(40.0) / 5.0).round() * 5.0;
    // losses per cause, in notes of credit
    let miss_loss = s.missed as f64;
    let wrong_loss = s.wrong as f64;
    let time_loss = s.off_time as f64 * 0.6;
    let extra_loss = s.extra as f64 / 3.0;
    if s.score >= 95 {
        return if speed < 1.0 {
            format!("Clean. Move the speed up to {}% and keep it this tidy.", ((speed * 100.0 + 10.0).min(100.0) / 5.0).round() * 5.0)
        } else if s.timing_spread_ms > 25.0 {
            format!("Clean. To polish it, tighten the timing: your notes spread over ±{:.0} ms.", s.timing_spread_ms)
        } else {
            "Clean and in time. Play it from memory next, without looking at the tab.".into()
        };
    }
    let worst = [miss_loss, wrong_loss, time_loss, extra_loss].into_iter().fold(0.0, f64::max);
    if worst == miss_loss && miss_loss / n > 0.25 {
        return format!(
            "{} of {} notes were not heard. Slow down to {}% and play the phrase in two halves before joining them.",
            s.missed, s.expected, slower
        );
    }
    if worst == wrong_loss {
        let first = s.notes.iter().find(|x| matches!(x.verdict, Verdict::Wrong | Verdict::Octave));
        if let Some(x) = first {
            let e = &song.notes[x.idx];
            // strings count from the lowest (0); players count from the highest (1)
            let strings = tuning_by_id(&song.settings.tuning).strings.len();
            let at = match (e.string, e.fret) {
                (Some(st), Some(f)) => format!(" (string {}, fret {f})", strings.saturating_sub(st)),
                _ => String::new(),
            };
            let count = if s.wrong == 1 { "One wrong note".to_string() } else { format!("{} wrong notes", s.wrong) };
            let first = if s.wrong == 1 { "It" } else { "The first" };
            return format!("{count}. {first} is at {}{at}: say the note names out loud as you play it slowly.", clock_tenths(e.t));
        }
    }
    if worst == time_loss || s.timing_mean_ms.abs() > 35.0 {
        let dir = if s.timing_mean_ms > 0.0 { "behind" } else { "ahead of" };
        if s.timing_mean_ms.abs() > 25.0 {
            return format!(
                "You play {:.0} ms {dir} the beat on average. Turn the click on and aim to land each note on it.",
                s.timing_mean_ms.abs()
            );
        }
        return format!("Your timing wanders by ±{:.0} ms. Practise with the click at {slower}% until it locks.", s.timing_spread_ms);
    }
    if worst == extra_loss {
        let heard = if s.extra == 1 { "One extra note was heard".to_string() } else { format!("{} extra notes were heard", s.extra) };
        return format!("{heard}. Mute the strings you are not playing with the side of your picking hand.");
    }
    let missed = if s.missed == 1 { "Missed one note".to_string() } else { format!("Missed {} notes", s.missed) };
    format!("{missed}. Repeat the phrase at {slower}% until you get through it twice in a row.")
}

/// Rhythm part: strum timing against the song's strums, and the chord heard at each change.
fn score_rhythm(song: &Transcription, take: &Transcription, setup: &TakeSetup) -> Score {
    let speed = if setup.speed > 0.0 { setup.speed } else { 1.0 };
    let to = if setup.to > setup.from { setup.to } else { f64::INFINITY };
    let to_take = |t: f64| (t - setup.take_start) / speed;
    // (take time, weight): accented strums matter more than the light up-strokes between them
    let exp_strums: Vec<(f64, f64)> =
        song.strums.iter().flatten().filter(|s| s.t >= setup.from && s.t < to).map(|s| (to_take(s.t), s.a.clamp(0.2, 1.0))).collect();
    let played: Vec<f64> = take.strums.iter().flatten().map(|s| s.t - setup.latency).collect();
    // greedy nearest match inside the window (strums are evenly spread, so this is enough)
    let mut used = vec![false; played.len()];
    let mut timings = Vec::new();
    let (mut on, mut off) = (0usize, 0usize);
    let (mut got, mut total) = (0.0f64, 0.0f64);
    for &(e, w) in &exp_strums {
        total += w;
        let best = played
            .iter()
            .enumerate()
            .filter(|(j, p)| !used[*j] && (*p - e).abs() <= 0.15)
            .min_by(|a, b| (a.1 - e).abs().total_cmp(&(b.1 - e).abs()));
        if let Some((j, &p)) = best {
            used[j] = true;
            timings.push((p - e) * 1000.0);
            if (p - e).abs() <= ON_TIME {
                on += 1;
                got += w;
            } else {
                off += 1;
                got += 0.5 * w;
            }
        }
    }
    let empty = Vec::new();
    let song_chords = song.chords.as_ref().unwrap_or(&empty);
    let take_chords = take.chords.as_ref().unwrap_or(&empty);
    let spans: Vec<_> = song_chords.iter().filter(|c| c.t >= setup.from && c.t < to).collect();
    let mut right = 0usize;
    let mut first_wrong: Option<(f64, String, Option<String>)> = None;
    let (tonic, quality) = setup.key.unwrap_or((0, Quality::Major));
    let label = |c: &crate::types::Chord| crate::chordlesson::chord_label(c, tonic, quality);
    for c in &spans {
        // listen in the middle of the chord, latency removed
        let mid = to_take(c.t + c.d / 2.0) + setup.latency;
        let heard = chord_at_time(take_chords, mid);
        if heard.is_some_and(|h| h.root == c.root && h.q == c.q) {
            right += 1;
        } else if first_wrong.is_none() {
            first_wrong = Some((c.t, label(c), heard.map(label)));
        }
    }
    let chords_right = if spans.is_empty() { 1.0 } else { right as f64 / spans.len() as f64 };
    let strum_share = if total > 0.0 { got / total } else { 1.0 };
    let extra = used.iter().filter(|u| !**u).count();
    let raw = (0.5 * chords_right + 0.5 * strum_share - 0.01 * extra as f64).clamp(0.0, 1.0);
    let score = (raw * 100.0).round() as u32;
    let (timing_mean_ms, timing_spread_ms) = mean_spread(&timings);
    let missed = exp_strums.len() - on - off;
    let tip = if spans.is_empty() && exp_strums.is_empty() {
        "There is nothing to score in this section.".into()
    } else if let Some((t, want, heard)) = first_wrong.filter(|_| chords_right < 0.9) {
        let heard = heard.unwrap_or_else(|| "no clear chord".to_string());
        format!(
            "{} of {} chords sounded right. At {} the chart says {want} and Woodshed heard {heard}: check that shape, then practise the change into it slowly.",
            right,
            spans.len(),
            clock_tenths(t)
        )
    } else if missed * 4 > exp_strums.len() {
        "Many strums were not heard. Keep your hand moving down and up all the time, and only touch the strings on the strokes that sound."
            .into()
    } else if timing_mean_ms.abs() > 30.0 {
        format!(
            "Your strums land {:.0} ms {} the beat. Count out loud with the click.",
            timing_mean_ms.abs(),
            if timing_mean_ms > 0.0 { "behind" } else { "ahead of" }
        )
    } else if score >= 95 {
        "Solid. Try it without looking at the chart.".into()
    } else {
        "Good. Accent beats 2 and 4 a little to make the groove sit.".into()
    };
    Score {
        score,
        grade: grade(score).into(),
        expected: exp_strums.len(),
        hits: on,
        off_time: off,
        wrong: spans.len() - right,
        missed,
        extra,
        timing_mean_ms,
        timing_spread_ms,
        notes: Vec::new(),
        extras: Vec::new(),
        tip,
        chords_right: Some(chords_right),
        strums_on_time: Some(strum_share),
    }
}

/// Per-phrase scores (0..100) from a note-level result, for spaced repetition.
pub fn phrase_scores(s: &Score, phrases: &[Vec<usize>]) -> Vec<Option<u32>> {
    phrases
        .iter()
        .map(|idx| {
            let mine: Vec<&NoteScore> = s.notes.iter().filter(|n| idx.contains(&n.idx)).collect();
            if mine.is_empty() {
                return None;
            }
            let credit: f64 = mine
                .iter()
                .map(|n| match n.verdict {
                    Verdict::Hit => 1.0,
                    Verdict::Late | Verdict::Early | Verdict::Octave => 0.5,
                    _ => 0.0,
                })
                .sum();
            Some((100.0 * credit / mine.len() as f64).round() as u32)
        })
        .collect()
}
