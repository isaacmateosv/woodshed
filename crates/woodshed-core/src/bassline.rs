//! Notes against the chords. For every note: the chord underneath and what the note does there
//! (root, 3rd, 5th, octave; or a chromatic approach, a passing or a neighbour note). For a bass
//! line, the groove as a whole: which archetype it is, how often it lands the root on the chord
//! change, how it walks into the next chord, plus drills and memory hooks for the hands.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::chords::{chord_index_at_time, chord_tones};
use crate::js::{JsObject, fixed, jround, num, to_fixed};
use crate::lesson::{Groove, Mnemonic, MnemonicKind};
use crate::rhythm::Placed;
use crate::types::{Chord, ChordQuality, Note};

/// What a note does over the chord underneath.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteFn {
    /// chord tone
    Ct,
    /// approach into the next chord
    Appr,
    /// passing note between chord tones
    Pass,
    /// neighbour note: step off and back
    Nb,
    /// colour note
    Col,
    /// no chord underneath
    #[serde(rename = "")]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteRole {
    /// chord name underneath
    pub chord: String,
    /// "root:q" of that chord
    pub key: String,
    /// interval over the chord root: R, ♭3, 3, 5, ♭7, 8 ...
    pub role: String,
    #[serde(rename = "fn")]
    pub func: NoteFn,
}

const ROLE: [&str; 12] = ["R", "♭9", "9", "♭3", "3", "4", "♭5", "5", "♭6", "6", "♭7", "7"];

#[inline]
fn pc_of(p: i32) -> i32 {
    p.rem_euclid(12)
}

#[inline]
fn sign(x: i32) -> i32 {
    x.signum()
}

/// What each note does over the chord underneath (None where there is no chord).
pub fn note_roles(notes: &[Note], chords: &[Chord], name: &dyn Fn(&Chord) -> String) -> Vec<Option<NoteRole>> {
    let under: Vec<Option<usize>> = notes.iter().map(|n| chord_index_at_time(chords, n.t + 0.03)).collect();
    let is_ct = |n: &Note, c: Option<usize>| c.is_some_and(|ci| chord_tones(chords[ci].root, chords[ci].q).contains(&pc_of(n.p)));
    // lowest root heard under each chord span, so higher roots read as octaves
    let mut low_root: HashMap<usize, i32> = HashMap::new();
    for (i, n) in notes.iter().enumerate() {
        if let Some(ci) = under[i]
            && pc_of(n.p) == chords[ci].root
        {
            let e = low_root.entry(ci).or_insert(i32::MAX);
            *e = (*e).min(n.p);
        }
    }
    notes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let ci = under[i]?;
            let c = &chords[ci];
            let iv = (pc_of(n.p) - c.root + 12).rem_euclid(12) as usize;
            let mut role = ROLE[iv].to_string();
            if iv == 0 && low_root.get(&ci).is_some_and(|lo| n.p as i64 >= *lo as i64 + 12) {
                role = "8".into();
            }
            let mut func = NoteFn::Col;
            if is_ct(n, Some(ci)) {
                func = NoteFn::Ct;
            } else {
                let prev = if i > 0 { notes.get(i - 1) } else { None };
                let next = notes.get(i + 1);
                let nc = if next.is_some() { under[i + 1] } else { None };
                let gap_ok = next.is_some_and(|nx| nx.t - (n.t + n.d) < 0.3);
                if let Some(nx) = next
                    && gap_ok
                    && (nx.p - n.p).abs() <= 2
                    && is_ct(nx, nc)
                    && nc != Some(ci)
                {
                    func = NoteFn::Appr;
                } else if let (Some(pv), Some(nx)) = (prev, next)
                    && gap_ok
                    && is_ct(pv, under[i - 1])
                    && is_ct(nx, nc)
                    && (n.p - pv.p).abs() <= 2
                    && (nx.p - n.p).abs() <= 2
                    && sign(n.p - pv.p) == sign(nx.p - n.p)
                {
                    func = NoteFn::Pass;
                } else if let (Some(pv), Some(nx)) = (prev, next)
                    && pv.p == nx.p
                    && (n.p - pv.p).abs() <= 2
                {
                    func = NoteFn::Nb;
                }
            }
            Some(NoteRole { chord: name(c), key: format!("{}:{}", c.root, c.q.as_str()), role, func })
        })
        .collect()
}

fn archetype(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "pump" => ("The Train", "steady eighth-note roots, driving like train wheels. Punk, rock and pop run on it"),
        "anchor" => ("The Anchor", "long roots that hold the floor under the chords"),
        "r5" => ("The Seesaw", "root and fifth taking turns, from country two-beat to rock"),
        "r58" => ("The L-shape", "root, fifth and octave: one hand shape that fits every chord"),
        "octave" => ("The Disco Bounce", "root and octave jumping, the disco and funk staple"),
        "walk" => ("The Walk", "a note on every beat, stepping through chord tones into the next chord, the jazz and blues way"),
        "riff" => ("The Riff", "a repeating figure that is a hook in itself"),
        _ => ("The Singer", "a line with its own tune over the chords"),
    }
}

/// The bass line as a whole. `placed` comes from `quantize(notes, grid)`.
pub fn analyse_groove(
    notes: &[Note],
    roles: &[Option<NoteRole>],
    chords: &[Chord],
    placed: &[Placed],
    bpm: f64,
    motif_share: f64,
) -> Option<Groove> {
    let idx: Vec<usize> = (0..notes.len()).filter(|&i| roles[i].is_some()).collect();
    if idx.len() < 8 {
        return None;
    }
    let role = |i: usize| roles[i].as_ref().expect("filtered to notes with a role");
    let n_idx = idx.len() as f64;
    let count = |pred: &dyn Fn(&NoteRole) -> bool| idx.iter().filter(|&&i| pred(role(i))).count() as f64 / n_idx;
    let mut share: JsObject<f64> = JsObject::new();
    for &i in &idx {
        let r = &role(i).role;
        let v = share.get(r).copied().unwrap_or(0.0) + 1.0 / n_idx;
        share.set(r, v);
    }
    let r_share = share.get("R").copied().unwrap_or(0.0);
    let f_share = share.get("5").copied().unwrap_or(0.0);
    let o_share = share.get("8").copied().unwrap_or(0.0);
    let chord_tone_share = count(&|r| r.func == NoteFn::Ct);
    let approaches: Vec<usize> = idx.iter().copied().filter(|&i| role(i).func == NoteFn::Appr).collect();
    let chromatic = approaches.iter().filter(|&&i| notes.get(i + 1).is_some_and(|nx| (nx.p - notes[i].p).abs() == 1)).count();
    let below = approaches.iter().filter(|&&i| notes.get(i + 1).is_some_and(|nx| nx.p > notes[i].p)).count();
    // root on the change: the first note within an eighth of each chord change
    let beat_dur = 60.0 / bpm;
    let changes: Vec<&Chord> = chords
        .iter()
        .enumerate()
        .filter(|(k, c)| {
            c.q != ChordQuality::N
                && *k > 0
                && (chords[k - 1].q == ChordQuality::N || chords[k - 1].root != c.root || chords[k - 1].q != c.q)
        })
        .map(|(_, c)| c)
        .collect();
    let (mut landed, mut judged) = (0usize, 0usize);
    for c in &changes {
        let Some(n) = notes.iter().find(|x| x.t >= c.t - beat_dur * 0.25 && x.t < c.t + beat_dur * 0.5) else { continue };
        judged += 1;
        if pc_of(n.p) == c.root {
            landed += 1;
        }
    }
    let last = &notes[notes.len() - 1];
    let span = last.t + last.d - notes[0].t;
    let per_beat = notes.len() as f64 / (span / beat_dur).max(1.0);
    let on_beat = placed.iter().filter(|p| p.slot == 0).count() as f64 / (placed.len() as f64).max(1.0);
    let steps = (1..notes.len()).filter(|&i| (notes[i].p - notes[i - 1].p).abs() <= 2 && notes[i].p != notes[i - 1].p).count() as f64
        / ((notes.len() as f64) - 1.0).max(1.0);

    let kind = if r_share + o_share >= 0.7 && o_share >= 0.25 {
        "octave"
    } else if r_share >= 0.7 {
        if per_beat >= 1.5 { "pump" } else { "anchor" }
    } else if r_share + f_share + o_share >= 0.7 && o_share >= 0.1 && f_share >= 0.1 {
        "r58"
    } else if r_share + f_share >= 0.7 && f_share >= 0.2 {
        "r5"
    } else if (0.8..=1.4).contains(&per_beat) && steps >= 0.45 && chord_tone_share >= 0.45 {
        "walk"
    } else if motif_share >= 0.6 {
        "riff"
    } else {
        "melodic"
    };
    let (nickname, about) = archetype(kind);
    let bars = (span / (4.0 * beat_dur)).max(1.0);
    let with_appr = approaches.len() as f64 / bars >= 0.25;
    let name = format!("{nickname}{}", if with_appr { " with approach notes" } else { "" });

    let pct = |v: f64| format!("{}%", jround(v * 100.0));
    let mut text: Vec<String> = Vec::new();
    text.push(format!("Groove: {name}, {about}."));
    if judged > 0 {
        let r = landed as f64 / judged as f64;
        text.push(format!(
            "Lands the root on {landed} of {judged} chord changes ({}): {}.",
            pct(r),
            if r >= 0.75 {
                "the bass is telling everyone where the harmony is"
            } else {
                "it often lands elsewhere, which makes the harmony feel lighter or more restless"
            }
        ));
    }
    let mut ranked = share.entries();
    ranked.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal));
    let top: Vec<String> = ranked.iter().take(4).map(|(r, v)| format!("{r} {}", pct(**v))).collect();
    text.push(format!("Notes over the chord: {}. Chord tones make up {} of the notes.", top.join(", "), pct(chord_tone_share)));
    if !approaches.is_empty() {
        text.push(format!(
            "{} approach note{}{}, mostly from {}: the line leans into each new chord instead of jumping to it.",
            approaches.len(),
            if approaches.len() == 1 { "" } else { "s" },
            if chromatic > 0 { format!(" ({chromatic} chromatic, a half step away)") } else { String::new() },
            if below as f64 >= approaches.len() as f64 / 2.0 { "below" } else { "above" }
        ));
    }
    text.push(format!(
        "About {} notes per beat, {} of them on the beat{}.",
        to_fixed(per_beat, 1),
        pct(on_beat),
        if on_beat < 0.5 { ": a syncopated line, so feel the offbeats" } else { "" }
    ));

    let mut drills: Vec<String> = Vec::new();
    let slow = jround(bpm * 0.6).max(50.0);
    drills.push(format!("Roots first: play only the root of each chord on beat 1 and let it ring for the whole bar, at {} BPM. Then roots on every beat. Then the real line.", num(slow)));
    if matches!(kind, "r58" | "r5" | "octave") {
        drills.push(format!("Shape walk: play root, 5th and octave of every chord in the loop as quarter notes at {} BPM without looking. The shape never changes; only its starting fret does.", num(slow)));
    }
    if !approaches.is_empty() {
        drills.push("Approach game: on the last eighth of each bar, play the fret just below the next chord's root, then land the root on beat 1. Say \"and ONE\" as you go.".into());
    }
    if kind == "pump" {
        drills.push(format!("Train stamina: steady eighths on one root for a full minute at {} BPM, every note the same length and volume. Alternate two fingers (or strict down-picks with a pick).", num(bpm)));
    }
    if kind == "walk" {
        drills.push("Walking recipe: beat 1 root, beats 2 and 3 chord tones or scale steps, beat 4 a half step from the next root. Make up a new walk through the loop each pass.".into());
    }
    drills.push("Lock with the drums: loop a section at 70% speed and play only the notes that hit with the kick drum. Then add the rest without losing that lock.".into());
    drills.push("Note length: let the fretting fingers lift slightly to stop each note exactly where the next one starts. Short notes groove; smeared notes blur the kick.".into());

    let mut mnemonics: Vec<Mnemonic> = Vec::new();
    mnemonics.push(Mnemonic::new(
        MnemonicKind::Shape,
        "Root–5th–octave",
        "From any root: the 5th is one string up and two frets higher; the octave is two strings up and two frets higher. One shape, every chord.",
    ));
    if !approaches.is_empty() {
        mnemonics.push(Mnemonic::new(
            MnemonicKind::Story,
            "Approach notes",
            "Like a car slowing into a parking spot: arrive at the new root from one fret below (or above) instead of dropping in from the sky.",
        ));
    }
    let chant: Vec<&str> = idx.iter().take(8).map(|&i| if role(i).func == NoteFn::Appr { "→" } else { role(i).role.as_str() }).collect();
    mnemonics.push(Mnemonic::new(MnemonicKind::Chant, "Say the roles", &chant.join(" ")));

    let mut roles_out: JsObject<f64> = JsObject::new();
    for (k, v) in share.entries() {
        roles_out.set(k, fixed(*v, 2));
    }
    Some(Groove {
        archetype: kind.into(),
        name,
        about: about.into(),
        root_on_change: if judged > 0 { fixed(landed as f64 / judged as f64, 2) } else { 0.0 },
        chord_tones: fixed(chord_tone_share, 2),
        approaches: approaches.len(),
        chromatic,
        per_beat: fixed(per_beat, 2),
        on_beat: fixed(on_beat, 2),
        roles: roles_out,
        text,
        drills,
        mnemonics,
    })
}
