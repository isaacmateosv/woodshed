//! What the whole song shares, whichever part you study: one key, and its chords told in plain
//! words.
//!
//! Each part on its own can be fooled. A solo bends the chord detector toward its own notes, a
//! bass line alone cannot tell C major from A minor, chords alone cannot tell where a clip that
//! starts mid-song is heading. Together they rarely disagree, so the key is decided once, from
//! all of them, and every lesson is built in it.

use serde::{Deserialize, Serialize};

use crate::chordlesson::{ChordLesson, chord_label, chord_pseudo_notes, home_evidence, numeral_in};
use crate::chords::chord_tones;
use crate::theory::{Quality, key_scores, pc_histogram, pci, spell, tonic_name};
use crate::types::{BeatGrid, Chord, ChordQuality, Note, Part, Transcription};

/// The key the song agreed on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SongKey {
    pub tonic: usize,
    pub quality: Quality,
    /// 0..1: how far ahead of the runner-up it came
    pub confidence: f64,
}

/// How much the bass line counts in the shared histogram: it plays the roots, the harmony's spine.
const BASS_WEIGHT: f64 = 1.5;
/// Points for a key whose tonic the bass sits on the whole time.
const BASS_HOME: f64 = 4.0;

fn hist(notes: &[Note]) -> Vec<f64> {
    pc_histogram(notes, &Default::default())
}

/// The key of a song from every part analysed so far (any order, any subset).
///
/// Notes from all parts and the chords make one pitch-class histogram; every key that fits it
/// nearly as well as the best is then weighed on what tells keys with the same notes apart: what
/// the harmony treats as home ([`home_evidence`]) and how much the bass rests on the tonic.
pub fn song_key(parts: &[&Transcription]) -> Option<SongKey> {
    let with_chords = |p: &&&Transcription| p.chords.as_deref().is_some_and(|c| c.iter().any(|c| c.q != ChordQuality::N));
    // the rhythm part's chords come from the whole band; a stem's are only that instrument's
    let harmony = parts.iter().filter(with_chords).find(|p| p.settings.part() == Part::Rhythm).or_else(|| parts.iter().find(with_chords));
    let mut h = vec![0.0f64; 12];
    let mut add = |v: Vec<f64>, w: f64| {
        for (a, b) in h.iter_mut().zip(v) {
            *a += w * b;
        }
    };
    if let Some(tr) = harmony {
        add(hist(&chord_pseudo_notes(tr.chords.as_deref().unwrap_or(&[]))), 1.0);
    }
    let mut bass: Vec<&Note> = Vec::new();
    for tr in parts {
        match tr.settings.part() {
            Part::Rhythm => {}
            Part::Bass => {
                if !tr.notes.is_empty() {
                    add(hist(&tr.notes), BASS_WEIGHT);
                }
                bass.extend(tr.notes.iter());
            }
            _ => {
                if !tr.notes.is_empty() {
                    add(hist(&tr.notes), 1.0);
                }
            }
        }
    }
    if h.iter().all(|v| *v == 0.0) {
        return None;
    }
    let bass_total: f64 = bass.iter().map(|n| n.d).sum();
    let bass_on =
        |t: usize| if bass_total > 0.0 { bass.iter().filter(|n| pci(n.p) == t).map(|n| n.d).sum::<f64>() / bass_total } else { 0.0 };
    let ranked = key_scores(&h);
    let top = ranked[0].score;
    let mut scored: Vec<(f64, usize, Quality)> = ranked
        .iter()
        .take_while(|c| c.score >= top - 0.15)
        .map(|c| {
            let chords = harmony.map_or(0.0, |tr| home_evidence(tr.chords.as_deref().unwrap_or(&[]), &tr.grid, c.tonic, c.quality));
            (chords + BASS_HOME * bass_on(c.tonic) - 10.0 * (top - c.score), c.tonic, c.quality)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (best, tonic, quality) = scored[0];
    let second = scored.get(1).map_or(best - 3.0, |s| s.0);
    Some(SongKey { tonic, quality, confidence: ((best - second) / 3.0).clamp(0.0, 1.0) })
}

/// The song's chords, told for one part, in plain words first and theory last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongStory {
    /// "E♭ minor"
    pub key: String,
    /// what that kind of key sounds like
    pub key_feel: String,
    /// the progression, in the order it is played
    pub chords: Vec<String>,
    /// how many times round it goes (0: not a repeating loop)
    pub reps: usize,
    /// the progression as a little story
    pub story: String,
    /// a well-known name for it, with why it matters
    pub known: Option<String>,
    /// what this part does over these chords
    pub job: Vec<String>,
    /// for the curious: numerals, the relative key
    pub theory: Vec<String>,
    /// said when the chords did not come through clearly
    pub caution: Option<String>,
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn list(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        n => format!("{} and {}", items[..n - 1].join(", "), items[n - 1]),
    }
}

/// The song's chords told for `part`, from a chord lesson built in the song's key.
pub fn song_story(cl: &ChordLesson, part: Part) -> Option<SongStory> {
    song_story_in(cl, part, &[], &[])
}

/// [`song_story`] for a song whose chords and key sections ([`key_sections`]) are known: a song
/// that changes key is told key by key.
pub fn song_story_in(cl: &ChordLesson, part: Part, chords: &[Chord], sections: &[KeySection]) -> Option<SongStory> {
    if cl.vocab.is_empty() {
        return None;
    }
    if sections.len() >= 2 {
        return Some(moving_story(cl, part, chords, sections));
    }
    use crate::chordlesson::ChordUse;
    let (tonic, quality) = (cl.key.tonic, cl.key.quality);
    // a power chord is the full chord on the same root without its third: tell them as one
    let canon = |u: &'_ ChordUse| -> String {
        use ChordQuality::*;
        if u.q == Five
            && let Some(full) = cl
                .vocab
                .iter()
                .filter(|v| v.root == u.root && matches!(v.q, Min | Maj | Min7 | Seven | Maj7))
                .max_by(|a, b| a.share.total_cmp(&b.share))
        {
            return full.key.clone();
        }
        u.key.clone()
    };
    let find = |k: &str| cl.vocab.iter().find(|v| v.key == k);
    // the progression: the main loop if the song repeats one, else the chords that carry it
    let main = cl.loops.iter().find(|l| l.reps >= 2 && l.chords.len() >= 2);
    let mut keys: Vec<String> = match main {
        Some(l) => l.keys.iter().filter_map(|k| find(k)).map(canon).collect(),
        None => {
            let mut shares: Vec<(String, f64, f64)> = Vec::new(); // key, share, first heard
            for u in &cl.vocab {
                let k = canon(u);
                match shares.iter_mut().find(|s| s.0 == k) {
                    Some(s) => {
                        s.1 += u.share;
                        s.2 = s.2.min(u.first);
                    }
                    None => shares.push((k, u.share, u.first)),
                }
            }
            shares.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut picked = Vec::new();
            let mut covered = 0.0;
            for c in shares {
                if picked.len() == 4 || (covered >= 0.6 && picked.len() >= 2) {
                    break;
                }
                covered += c.1;
                picked.push(c);
            }
            picked.sort_by(|a, b| a.2.total_cmp(&b.2));
            picked.into_iter().map(|c| c.0).collect()
        }
    };
    keys.dedup();
    let uses: Vec<&ChordUse> = keys.iter().filter_map(|k| find(k)).collect();
    if uses.is_empty() {
        return None;
    }
    let names: Vec<String> = uses.iter().map(|u| u.name.clone()).collect();
    let mut distinct: Vec<&ChordUse> = Vec::new();
    for u in &uses {
        if !distinct.iter().any(|d| d.key == u.key) {
            distinct.push(u);
        }
    }
    let key = format!("{} {}", tonic_name(tonic, quality), quality.as_str());
    let key_feel = match quality {
        Quality::Minor => "A minor key: it sounds dark, serious or sad, and the music keeps coming back to it.".to_string(),
        Quality::Major => "A major key: it sounds bright and settled, and the music keeps coming back to it.".to_string(),
    };
    let home = cl.vocab.iter().find(|v| v.root.rem_euclid(12) as usize == tonic && v.role.starts_with("Home"));
    let roles: Vec<String> = uses.iter().map(|u| lower_first(&u.role)).collect();
    let mut story = match home {
        Some(h) => format!("{} is home. ", h.name),
        None => String::new(),
    };
    story += &match main {
        Some(_) => format!("Round and round: {}, then back to the start.", roles.join(" → ")),
        None => format!("Mostly these, in this order: {}.", roles.join(" → ")),
    };
    let known = main.and_then(|l| match (&l.nickname, &l.about) {
        (Some(n), Some(a)) => Some(format!("{n}: {a}")),
        (Some(n), None) => Some(n.clone()),
        _ => None,
    });
    let spelled = |pc: i32| spell(60.0 + pc.rem_euclid(12) as f64, tonic, quality, false, false);
    let root_of = |u: &ChordUse| spelled(u.root);
    let job = match part {
        Part::Rhythm => {
            let shapes: Vec<String> = distinct.iter().map(|u| u.name.clone()).collect();
            vec![
                format!("Learn {} shape{}: {}.", shapes.len(), if shapes.len() == 1 { "" } else { "s" }, list(&shapes)),
                "Change chord right on the beat where the next one starts, not after it: move your hand during the last strum.".into(),
                "Then add the strum pattern below; keep your strumming hand moving even when it misses the strings.".into(),
            ]
        }
        Part::Bass => {
            let roots: Vec<String> = distinct.iter().map(|u| format!("{} under {}", root_of(u), u.name)).collect();
            vec![
                format!("Play each chord's root, the note it is named after, as the chord starts: {}.", list(&roots)),
                "Get those landing in time with the kick drum first; every other note in the line decorates them.".into(),
            ]
        }
        _ => {
            let safe: Vec<String> = distinct
                .iter()
                .take(4)
                .map(|u| {
                    let tones: Vec<String> = chord_tones(u.root, u.q).iter().map(|&p| spelled(p)).collect();
                    format!("{} over {}", tones.join(" "), u.name)
                })
                .collect();
            vec![
                format!("The safest notes are the chord's own: {}.", list(&safe)),
                "Aim to land on one of them as each chord starts, and the solo sounds right even when the notes between wander.".into(),
            ]
        }
    };
    let mut theory = Vec::new();
    if let Some(l) = main {
        theory.push(format!(
            "In numbers: {}. Roman numerals count up from the home note, so the same pattern can be played in any key; lower case means a minor chord.",
            l.numerals.join(" – ")
        ));
        if let Some(r) = &l.relative {
            theory.push(r.clone());
        }
    }
    // spelled in this song's key: G♭ major beside E♭ minor, not F♯
    let relative = format!("{} {}", spelled(cl.relative.tonic as i32), cl.relative.quality.as_str());
    theory.push(format!(
        "{key} uses the same notes as {relative}: they are relative keys. Which one you hear depends on which chord the song treats as home."
    ));
    let caution = (cl.clarity < 0.45 || cl.vocab.len() > 12)
        .then(|| "The chords are hard to hear under the other instruments here, so take these as a guide and trust your ears.".to_string());
    let mut job = job;
    if let Some(c) = count_line(&cl.grid) {
        job.insert(0, c);
    }
    Some(SongStory { key, key_feel, chords: names, reps: main.map_or(0, |l| l.reps), story, known, job, theory, caution })
}

// ------------------------------------------------------------------ key changes

pub use crate::types::KeySection;

/// What one more key change costs, in seconds of chords that do not fit: a borrowed chord or two
/// stays a colour in the old key; a few bars of chords from another key are a new key.
const SWITCH_COST: f64 = 3.0;
/// A key has to last this long (seconds) to count as a section of its own.
const MIN_SECTION: f64 = 8.0;
const MAJOR_SCALE: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];

/// How badly a chord sits in the key signature of major key `s` (its relative minor shares it):
/// the share of its notes outside the scale. The minor key's raised seventh, which makes its
/// dominant chord major, costs less: it is part of that key in practice.
fn misfit(c: &Chord, s: usize) -> f64 {
    let tones = chord_tones(c.root, c.q);
    if tones.is_empty() {
        return 0.0;
    }
    let cost: f64 = tones
        .iter()
        .map(|&p| {
            let r = (p as usize + 12 - s) % 12;
            if MAJOR_SCALE.contains(&r) {
                0.0
            } else if r == 8 {
                0.4
            } else {
                1.0
            }
        })
        .sum();
    cost / tones.len() as f64
}

/// The keys the song moves through, in order. One section when it stays in one key; none when
/// no chords were heard.
///
/// A Viterbi pass over the chords with the twelve key signatures as states finds where the
/// notes change; each stretch then picks between its major key and its relative minor on what
/// it treats as home. Stretches shorter than [`MIN_SECTION`] fold into their neighbours.
pub fn key_sections(chords: &[Chord], grid: &BeatGrid) -> Vec<KeySection> {
    let played: Vec<&Chord> = chords.iter().filter(|c| c.q != ChordQuality::N && c.d > 0.0).collect();
    if played.is_empty() {
        return vec![];
    }
    // Viterbi over signatures
    let n = played.len();
    let mut cost = [0.0f64; 12];
    let mut back = vec![[0usize; 12]; n];
    for (i, c) in played.iter().enumerate() {
        let prev = cost;
        let (best_s, best_v) = prev.iter().enumerate().fold((0, f64::INFINITY), |b, (s, &v)| if v < b.1 { (s, v) } else { b });
        for s in 0..12 {
            let (from, v) = if i == 0 || prev[s] <= best_v + SWITCH_COST { (s, prev[s]) } else { (best_s, best_v + SWITCH_COST) };
            back[i][s] = from;
            cost[s] = v + c.d * misfit(c, s);
        }
    }
    let mut s = (0..12).min_by(|&a, &b| cost[a].total_cmp(&cost[b])).unwrap_or(0);
    let mut path = vec![0usize; n];
    for i in (0..n).rev() {
        path[i] = s;
        s = back[i][s];
    }
    // runs of one signature: (signature, first chord, last chord)
    let mut runs: Vec<(usize, usize, usize)> = Vec::new();
    for (i, &sig) in path.iter().enumerate() {
        match runs.last_mut() {
            Some(r) if r.0 == sig => r.2 = i,
            _ => runs.push((sig, i, i)),
        }
    }
    let span = |r: &(usize, usize, usize)| played[r.2].t + played[r.2].d - played[r.1].t;
    // fold the shortest too-short run into its neighbour until every run is long enough
    while runs.len() > 1 {
        let Some((k, _)) = runs.iter().enumerate().filter(|(_, r)| span(r) < MIN_SECTION).min_by(|a, b| span(a.1).total_cmp(&span(b.1)))
        else {
            break;
        };
        // into the longer neighbour (the only one at either end)
        let into = if k == 0 || (k + 1 < runs.len() && span(&runs[k + 1]) > span(&runs[k - 1])) { k + 1 } else { k - 1 };
        let r = runs.remove(k);
        let into = if into > k { into - 1 } else { into };
        runs[into].1 = runs[into].1.min(r.1);
        runs[into].2 = runs[into].2.max(r.2);
        // neighbours that now share a signature become one
        let mut merged: Vec<(usize, usize, usize)> = Vec::new();
        for r in runs.drain(..) {
            match merged.last_mut() {
                Some(m) if m.0 == r.0 => m.2 = r.2,
                _ => merged.push(r),
            }
        }
        runs = merged;
    }
    runs.iter()
        .map(|r| {
            let slice: Vec<Chord> = played[r.1..=r.2].iter().map(|c| (*c).clone()).collect();
            let (major, minor) = (r.0, (r.0 + 9) % 12);
            let (tonic, quality) =
                if home_evidence(&slice, grid, minor, Quality::Minor) > home_evidence(&slice, grid, major, Quality::Major) {
                    (minor, Quality::Minor)
                } else {
                    (major, Quality::Major)
                };
            let t = played[r.1].t;
            KeySection { t, d: played[r.2].t + played[r.2].d - t, tonic, quality }
        })
        .collect()
}

/// How to count a bar that is not in four: said first, since nothing else works until it does.
fn count_line(g: &BeatGrid) -> Option<String> {
    if g.beat_unit == 8 && g.beats_per_bar > 0 {
        let groups = if g.groups.is_empty() { vec![g.beats_per_bar] } else { g.groups.clone() };
        let said: Vec<String> = groups.iter().map(|&n| (1..=n).map(|k| k.to_string()).collect::<Vec<_>>().join("-")).collect();
        let plus: Vec<String> = groups.iter().map(|n| n.to_string()).collect();
        Some(format!(
            "Count it first: {} eighths to the bar, grouped {}. Say \"{}\" with the track, and feel the long group at the end; each new chord lands on the first \"1\".",
            g.beats_per_bar,
            plus.join("+"),
            said.join(", ")
        ))
    } else if g.beats_per_bar != 4 && g.beats_per_bar != 0 {
        let n = g.beats_per_bar;
        Some(format!(
            "Count it first: {n} beats to the bar, not 4. Say \"{}\" with the track; each new chord lands on the \"1\".",
            (1..=n).map(|k| k.to_string()).collect::<Vec<_>>().join(" ")
        ))
    } else {
        None
    }
}

fn clock(t: f64) -> String {
    let s = t.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A place in the song to the tenth of a second, as the app shows it ("1:04.5").
pub fn clock_tenths(t: f64) -> String {
    let s = (t.max(0.0) * 10.0).round() / 10.0;
    format!("{}:{:04.1}", (s / 60.0) as u64, s % 60.0)
}

fn key_name(tonic: usize, quality: Quality) -> String {
    format!("{} {}", tonic_name(tonic, quality), quality.as_str())
}

/// The song's chords told for `part`, for a song that changes key: each key in turn with its own
/// chords, and what changes for the player when the key moves.
fn moving_story(cl: &ChordLesson, part: Part, chords: &[Chord], sections: &[KeySection]) -> SongStory {
    use ChordQuality::*;
    // each section's chords in the order first heard, a power chord told as the full chord on
    // the same root when the section has one
    let per: Vec<Vec<&Chord>> = sections
        .iter()
        .map(|s| {
            let inside: Vec<&Chord> = chords.iter().filter(|c| c.q != N && c.t + 0.01 >= s.t && c.t < s.t + s.d - 0.01).collect();
            let mut out: Vec<&Chord> = Vec::new();
            for c in &inside {
                let c = if c.q == Five {
                    inside.iter().find(|f| f.root == c.root && matches!(f.q, Min | Maj | Min7 | Seven | Maj7)).copied().unwrap_or(*c)
                } else {
                    *c
                };
                if !out.iter().any(|o| o.root == c.root && o.q == c.q) && out.len() < 5 {
                    out.push(c);
                }
            }
            out
        })
        .collect();
    let names: Vec<Vec<String>> =
        per.iter().zip(sections).map(|(cs, s)| cs.iter().map(|c| chord_label(c, s.tonic, s.quality)).collect()).collect();
    let keys: Vec<String> = sections.iter().map(|s| key_name(s.tonic, s.quality)).collect();
    let mut shown: Vec<String> = Vec::new();
    for k in &keys {
        if shown.last() != Some(k) {
            shown.push(k.clone());
        }
    }
    let key = if shown.len() > 3 { format!("{} → …", shown[..3].join(" → ")) } else { shown.join(" → ") };
    let changes: Vec<String> = sections.iter().skip(1).map(|s| format!("{} at {}", key_name(s.tonic, s.quality), clock(s.t))).collect();
    let key_feel = format!(
        "The key changes as the song goes: it starts in {}, then moves to {}. Each new key is a new home, so the same ideas sound fresh again.",
        keys[0],
        list(&changes)
    );
    let story = sections
        .iter()
        .zip(&names)
        .enumerate()
        .map(|(i, (s, n))| {
            let when = if i == 0 { String::new() } else { format!(" (from {})", clock(s.t)) };
            format!("In {}{when}: {}.", key_name(s.tonic, s.quality), n.join(" → "))
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mut all: Vec<String> = Vec::new();
    for n in names.iter().flatten() {
        if !all.contains(n) {
            all.push(n.clone());
        }
    }
    // how far the hand moves for each new key: up n frets or down 12 - n, whichever is closer
    let moves: Vec<String> = sections
        .windows(2)
        .filter(|w| w[0].tonic != w[1].tonic)
        .map(|w| {
            let up = (w[1].tonic + 12 - w[0].tonic) % 12;
            let (n, dir) = if up <= 6 { (up, "up") } else { (12 - up, "down") };
            format!(
                "at {} slide the whole shape {dir} {n} fret{} for {}",
                clock(w[1].t),
                if n == 1 { "" } else { "s" },
                key_name(w[1].tonic, w[1].quality)
            )
        })
        .collect();
    let job = match part {
        Part::Rhythm => vec![
            format!("Learn {} shape{}: {}.", all.len(), if all.len() == 1 { "" } else { "s" }, list(&all)),
            format!("Learn each key's chords as a set: {}.", story),
            "Change chord right on the beat where the next one starts, not after it: move your hand during the last strum.".into(),
        ],
        Part::Bass => {
            let roots: Vec<String> = per
                .iter()
                .zip(sections)
                .zip(&names)
                .flat_map(|((cs, s), ns)| {
                    cs.iter().zip(ns).map(move |(c, n)| {
                        format!("{} under {n}", spell(60.0 + c.root.rem_euclid(12) as f64, s.tonic, s.quality, false, false))
                    })
                })
                .collect();
            let mut v = vec![format!("Play each chord's root as the chord starts: {}.", list(&roots))];
            if !moves.is_empty() {
                v.push(format!("When the key changes, keep the same fingering and move it: {}.", list(&moves)));
            }
            v.push("Get those landing in time with the kick drum first; every other note in the line decorates them.".into());
            v
        }
        _ => {
            let mut v = vec![format!(
                "Start in {}'s scale, then switch when the key moves: the old scale's notes clash after it. Each phrase below is taught in the key it is played in, and the phrase where the key moves says so.",
                keys[0]
            )];
            if !moves.is_empty() {
                v.push(format!("The easy way: learn the scale shape once, then {}.", list(&moves)));
            }
            v.push("Aim for the new home note right where the key changes: it tells the listener you heard the move.".into());
            v
        }
    };
    let numerals: Vec<Vec<String>> =
        per.iter().zip(sections).map(|(cs, s)| cs.iter().map(|c| numeral_in(c.root, c.q, s.tonic)).collect()).collect();
    let mut theory: Vec<String> =
        sections.iter().zip(&numerals).map(|(s, n)| format!("In {}: {}.", key_name(s.tonic, s.quality), n.join(" – "))).collect();
    if numerals.windows(2).any(|w| w[0] == w[1]) {
        theory.push(
            "The same numbers in a new key: the progression itself moved, a favourite way to make a riff feel like it climbs.".into(),
        );
    }
    theory.push(
        "Roman numerals count up from each key's home note, so they show what stays the same when the key moves; lower case means a minor chord."
            .into(),
    );
    let caution = (cl.clarity < 0.45)
        .then(|| "The chords are hard to hear under the other instruments here, so take these as a guide and trust your ears.".to_string());
    let mut job = job;
    if let Some(c) = count_line(&cl.grid) {
        job.insert(0, c);
    }
    SongStory { key, key_feel, chords: all, reps: 0, story, known: None, job, theory, caution }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{BeatGrid, Chord, Settings};

    fn grid(bpm: f64, secs: f64) -> BeatGrid {
        let step = 60.0 / bpm;
        BeatGrid::new(bpm, (0..(secs / step) as usize).map(|i| i as f64 * step).collect(), 0, 4, 1.0)
    }

    fn tr(part: Part, notes: Vec<Note>, chords: Vec<Chord>) -> Transcription {
        let mut t: Transcription = serde_json::from_value(serde_json::json!({
            "v": 1, "id": "t", "title": "t", "created": 0.0, "duration": 32.0, "tuningCents": 0.0, "notes": [], "grid": grid(120.0, 32.0),
            "settings": Settings::for_part(part),
        }))
        .expect("transcription");
        t.notes = notes;
        t.chords = Some(chords);
        t
    }

    fn n(t: f64, d: f64, p: i32) -> Note {
        let mut x = Note::new("n", t, d, p);
        x.conf = 1.0;
        x
    }

    /// Two bars of E♭m, two of D♭, over and over; the chord detector also hears B♭ power chords
    /// from a solo, as much as the E♭m, and the clip ends on a B♭m fragment.
    fn beat_it_like() -> Vec<Chord> {
        let mut c = Vec::new();
        let mut t = 0.0;
        while t < 30.0 {
            c.push(Chord::new(t, 2.0, 3, ChordQuality::Min));
            c.push(Chord::new(t + 2.0, 2.0, 10, ChordQuality::Five));
            c.push(Chord::new(t + 4.0, 4.0, 1, ChordQuality::Maj));
            t += 8.0;
        }
        c.push(Chord::new(t, 0.5, 10, ChordQuality::Min));
        c
    }

    #[test]
    fn the_bass_settles_a_key_the_chords_alone_cannot() {
        let chords = beat_it_like();
        let bass: Vec<Note> = chords.iter().filter(|c| c.root != 10).map(|c| n(c.t, c.d * 0.9, 36 + c.root)).collect();
        let rhythm = tr(Part::Rhythm, vec![], chords.clone());
        let bass = tr(Part::Bass, bass, chords);
        let k = song_key(&[&rhythm, &bass]).expect("a key");
        assert_eq!((k.tonic, k.quality), (3, Quality::Minor), "E♭ minor");
    }

    #[test]
    fn every_order_and_subset_of_parts_gives_one_key() {
        let chords = beat_it_like();
        let bass: Vec<Note> = chords.iter().filter(|c| c.root != 10).map(|c| n(c.t, c.d * 0.9, 36 + c.root)).collect();
        let lead: Vec<Note> = (0..60).map(|i| n(i as f64 * 0.5, 0.4, [63, 66, 68, 70, 73][i % 5])).collect();
        let (r, b, l) = (tr(Part::Rhythm, vec![], chords.clone()), tr(Part::Bass, bass, chords.clone()), tr(Part::Lead, lead, chords));
        let all = song_key(&[&r, &b, &l]).expect("key");
        for set in [vec![&l, &b, &r], vec![&b, &l, &r], vec![&b, &r]] {
            let k = song_key(&set).expect("key");
            assert_eq!((k.tonic, k.quality), (all.tonic, all.quality));
        }
    }

    #[test]
    fn nothing_heard_means_no_key() {
        assert_eq!(song_key(&[]), None);
        assert_eq!(song_key(&[&tr(Part::Lead, vec![], vec![])]), None);
    }

    fn prog(spec: &[(i32, ChordQuality)], start: f64, bar: f64, passes: usize) -> Vec<Chord> {
        (0..passes * spec.len()).map(|k| Chord::new(start + k as f64 * bar, bar, spec[k % spec.len()].0, spec[k % spec.len()].1)).collect()
    }

    #[test]
    fn a_borrowed_chord_is_colour_not_a_new_key() {
        use ChordQuality::*;
        // C G Am F, a bridge with the flat-seven chord (B♭ F C), then the verse again
        let mut c = prog(&[(0, Maj), (7, Maj), (9, Min), (5, Maj)], 0.0, 2.0, 3);
        c.extend(prog(&[(10, Maj), (5, Maj), (0, Maj), (0, Maj)], 24.0, 2.0, 1));
        c.extend(prog(&[(0, Maj), (7, Maj), (9, Min), (5, Maj)], 32.0, 2.0, 3));
        let s = key_sections(&c, &grid(120.0, 60.0));
        assert_eq!(s.len(), 1, "{s:?}");
        assert_eq!((s[0].tonic, s[0].quality), (0, Quality::Major));
    }

    #[test]
    fn the_last_chorus_up_a_step_is_a_key_change() {
        use ChordQuality::*;
        let mut c = prog(&[(0, Maj), (7, Maj), (9, Min), (5, Maj)], 0.0, 2.0, 4);
        c.extend(prog(&[(2, Maj), (9, Maj), (11, Min), (7, Maj)], 32.0, 2.0, 2));
        let s = key_sections(&c, &grid(120.0, 60.0));
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!((s[1].tonic, s[1].quality), (2, Quality::Major));
        assert!((s[1].t - 32.0).abs() < 2.1, "{s:?}");
    }
}
