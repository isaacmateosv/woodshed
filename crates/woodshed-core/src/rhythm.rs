//! Rhythm: place notes on the beat grid, choose the simplest subdivision per beat, and name the
//! rhythm with Takadimi syllables (a counting system used in conservatory ear training) plus
//! food-word hooks for the most common beat patterns.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::js::{fixed, jround};
use crate::types::{BeatGrid, Note};

/// Fractional beat index of time t on a (possibly uneven) beat grid.
pub fn beat_position(t: f64, beats: &[f64]) -> f64 {
    let n = beats.len();
    if n < 2 {
        return t / 0.5;
    }
    if t <= beats[0] {
        return (t - beats[0]) / (beats[1] - beats[0]);
    }
    if t >= beats[n - 1] {
        return (n - 1) as f64 + (t - beats[n - 1]) / (beats[n - 1] - beats[n - 2]);
    }
    let (mut lo, mut hi) = (0usize, n - 1);
    while hi - lo > 1 {
        let mid = (lo + hi) >> 1;
        if beats[mid] <= t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo as f64 + (t - beats[lo]) / (beats[hi] - beats[lo])
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    /// beat index
    pub beat: i64,
    /// slot within the beat
    pub slot: usize,
    /// subdivision used for this beat
    pub sub: usize,
    /// quantised position in beats
    pub q: f64,
    /// duration in beats
    pub dur: f64,
}

const SUBS: [usize; 6] = [1, 2, 4, 3, 6, 8];
const TICKS: f64 = 24.0;

/// Quantise every note; one placement per note, same order.
pub fn quantize(notes: &[Note], grid: &BeatGrid) -> Vec<Placed> {
    let pos: Vec<f64> = notes.iter().map(|n| beat_position(n.t, &grid.beats)).collect();
    let ticks: Vec<f64> = pos.iter().map(|b| jround(b * TICKS)).collect();
    let mut by_beat: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (i, tk) in ticks.iter().enumerate() {
        by_beat.entry((tk / TICKS).floor() as i64).or_default().push(i);
    }
    let mut out = vec![Placed { beat: 0, slot: 0, sub: 1, q: 0.0, dur: 0.0 }; notes.len()];
    for (&k, idx) in &by_beat {
        let mut chosen = 8usize;
        for &s in &SUBS {
            let mut slots: Vec<i64> = Vec::new();
            let mut ok = true;
            for &i in idx {
                let f = pos[i] - k as f64;
                let slot = jround(f * s as f64) as i64;
                if (f - slot as f64 / s as f64).abs() > 0.075 || slot >= s as i64 || slots.contains(&slot) {
                    ok = false;
                    break;
                }
                slots.push(slot);
            }
            if ok {
                chosen = s;
                break;
            }
        }
        for &i in idx {
            let f = pos[i] - k as f64;
            let slot = (jround(f * chosen as f64) as i64).clamp(0, chosen as i64 - 1) as usize;
            out[i] = Placed { beat: k, slot, sub: chosen, q: k as f64 + slot as f64 / chosen as f64, dur: 0.0 };
        }
    }
    // durations: to the next onset, or to the note's own end when a rest follows
    for i in 0..notes.len() {
        let end_b = beat_position(notes[i].t + notes[i].d, &grid.beats);
        let sub = out[i].sub as f64;
        let own = (1.0 / sub).max(jround((end_b - out[i].q) * sub) / sub);
        let next = if i + 1 < notes.len() { out[i + 1].q - out[i].q } else { f64::INFINITY };
        let d = next.min(if next - own > 0.24 { own } else { next }).min(8.0);
        out[i].dur = if d.is_finite() { fixed(d, 3) } else { own };
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RhythmCell {
    /// absolute beat index
    pub beat: i64,
    /// subdivision used for this beat (1,2,3,4,6,8)
    pub sub: usize,
    /// note index (within the phrase) starting in each slot
    pub slots: Vec<Option<usize>>,
    /// e.g. "ta ka di mi"
    pub syllables: String,
    /// food-word hook, if any
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<String>,
}

fn syllables(sub: usize) -> &'static [&'static str] {
    match sub {
        1 => &["ta"],
        2 => &["ta", "di"],
        3 => &["ta", "ki", "da"],
        6 => &["ta", "va", "ki", "di", "da", "ma"],
        8 => &["ta", "ka", "di", "mi", "ta", "ka", "di", "mi"],
        _ => &["ta", "ka", "di", "mi"],
    }
}

fn word(key: &str) -> Option<&'static str> {
    Some(match key {
        "1:1" => "Tea",
        "2:11" => "Cof-fee",
        "3:111" => "Straw-ber-ry",
        "4:1111" => "Wa-ter-mel-on",
        "6:111111" => "Straw-ber-ry straw-ber-ry",
        "4:1011" => "Tea, wa-ter",
        "4:1101" => "Wa-ter, tea",
        _ => return None,
    })
}

/// Rhythm cells for a run of notes (`idx` are indices into `placed`; slots hold positions
/// within `idx`).
pub fn rhythm_cells(placed: &[Placed], idx: &[usize]) -> Vec<RhythmCell> {
    let mut cells: BTreeMap<i64, RhythmCell> = BTreeMap::new();
    for (local, &ni) in idx.iter().enumerate() {
        let Some(p) = placed.get(ni) else { continue };
        let c = cells.entry(p.beat).or_insert_with(|| RhythmCell {
            beat: p.beat,
            sub: p.sub,
            slots: vec![None; p.sub],
            syllables: String::new(),
            word: None,
        });
        if c.sub == p.sub {
            c.slots[p.slot] = Some(local);
        }
    }
    let list: Vec<RhythmCell> = cells.into_values().collect();
    // fill beats in between (held notes / rests) so the rhythm reads continuously
    let mut full: Vec<RhythmCell> = Vec::new();
    for i in 0..list.len() {
        full.push(list[i].clone());
        if let Some(next) = list.get(i + 1) {
            let mut b = list[i].beat + 1;
            while b < next.beat && full.len() < 64 {
                full.push(RhythmCell { beat: b, sub: 1, slots: vec![None], syllables: String::new(), word: None });
                b += 1;
            }
        }
    }
    for c in full.iter_mut() {
        let syl = syllables(c.sub);
        c.syllables =
            c.slots.iter().enumerate().map(|(i, s)| if s.is_none() { "·" } else { syl[i % syl.len()] }).collect::<Vec<_>>().join(" ");
        let key = format!("{}:{}", c.sub, c.slots.iter().map(|s| if s.is_none() { '0' } else { '1' }).collect::<String>());
        c.word = word(&key).map(String::from);
    }
    full
}

/// Share of beats felt in threes (triplets/sextuplets): "straight" vs "triplet" feel.
pub fn triplet_share(placed: &[Placed]) -> f64 {
    let mut beats: BTreeMap<i64, usize> = BTreeMap::new();
    for p in placed {
        beats.insert(p.beat, p.sub);
    }
    let subs: Vec<usize> = beats.values().copied().filter(|s| *s > 1).collect();
    if subs.is_empty() {
        return 0.0;
    }
    subs.iter().filter(|s| **s == 3 || **s == 6).count() as f64 / subs.len() as f64
}

pub fn sub_name(sub: usize) -> &'static str {
    match sub {
        1 => "quarter notes",
        2 => "8th notes",
        3 => "8th-note triplets",
        4 => "16th notes",
        6 => "16th-note sextuplets",
        8 => "32nd notes",
        _ => "notes",
    }
}
