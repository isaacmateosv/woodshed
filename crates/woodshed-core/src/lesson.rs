//! Transcription -> Lesson. Pure and fast: re-runs on every edit.
//! Turns notes into phrases a player can learn: what scale and shape they live in, why the notes
//! work, what to call them so they stick (mnemonics), and how to practise them.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::bassline::{NoteFn, NoteRole, analyse_groove, note_roles};
use crate::chordlesson::{chord_label, resolve_home};
use crate::fretboard::{assign_fingering, pentatonic_box, string_labels, tuning_by_id};
use crate::js::{JsObject, fixed, jround, num};
use crate::rhythm::{Placed, RhythmCell, quantize, rhythm_cells, sub_name, triplet_share};
use crate::tempo::regrid;
use crate::theory::{
    INTERVAL_NAMES, KeyOverride, KeyResult, Quality, ScaleFit, best_scale, degree_character, degree_name, find_key, fit_scale,
    interval_shape, interval_song, pc, pc_histogram, scale_by_id, spell, tonic_name, with_article,
};
use crate::types::{Articulation, BeatGrid, Note, Overrides, Part, Transcription, Tuning, VibKind};

/// (label, plural, how to play it) for a technique id.
pub fn technique_info(id: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match id {
        "pick" => ("picked note", "picked notes", "Pick it."),
        "hammer" => {
            ("hammer-on", "hammer-ons", "Fret a higher note on the same string without picking: snap the finger down just behind the fret.")
        }
        "pull" => (
            "pull-off",
            "pull-offs",
            "Flick the fretting finger off sideways (slightly downward) so it plucks the string, sounding the lower fretted note.",
        ),
        "tap" => (
            "tap",
            "taps",
            "Hammer the note with a picking-hand finger (middle finger keeps the pick ready), then pull off sideways to the fretted note.",
        ),
        "slide" => ("slide", "slides", "Keep pressure on and glide to the target fret without lifting; only the first note is picked."),
        "bend" => (
            "bend",
            "bends",
            "Push (or pull) the string across the fret with 2–3 fingers stacked behind each other; turn the wrist like a door knob rather than pushing with the finger alone.",
        ),
        "release" => ("release", "releases", "Let a held bend come back down to the fretted pitch smoothly, keeping the string ringing."),
        "prebend" => ("pre-bend", "pre-bends", "Bend silently first, pick, then release: the note \"falls\" into place."),
        "vibrato" => (
            "vibrato",
            "vibrato",
            "Rock the wrist so the string bends up and back in an even pulse; the pitch only goes up from the fretted note.",
        ),
        "barvib" => {
            ("whammy vibrato", "whammy vibrato", "Flutter the bar with the picking hand; the pitch wobbles above and below the note.")
        }
        "tremolo" => (
            "tremolo picking",
            "tremolo picking",
            "Very fast alternate picking from a loose wrist, as small a motion as possible, keeping the rate even.",
        ),
        "dive" => ("whammy dive", "whammy dives", "Push the bar down while the note sustains; control the speed, then let it come back."),
        "harmonic" => (
            "harmonic",
            "harmonics",
            "Pinch or tap harmonic: the note squeals an octave or more above the fretted pitch. For a pinch harmonic, let the thumb graze the string right after the pick.",
        ),
        "trill" => ("trill", "trills", "Rapid hammer-on/pull-off alternation between two notes; keep it even and relaxed."),
        "slidein" => ("slide in", "slide-ins", "Start a couple of frets away and glide into the note as you pick."),
        "slideout" => ("slide out", "slide-outs", "Let the note fall away down the neck while easing pressure."),
        _ => return None,
    })
}

// ---------------- lesson types ----------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MnemonicKind {
    Story,
    Chant,
    Rhythm,
    Shape,
    Interval,
    Technique,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mnemonic {
    pub kind: MnemonicKind,
    pub label: String,
    pub text: String,
}

impl Mnemonic {
    pub fn new(kind: MnemonicKind, label: &str, text: &str) -> Self {
        Mnemonic { kind, label: label.into(), text: text.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TechniqueTag {
    /// 'bend' | 'vibrato' | ...
    pub id: String,
    pub count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    /// note index within the phrase (inclusive)
    pub from: usize,
    /// exclusive
    pub to: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MotifKind {
    Repeat,
    Sequence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Motif {
    pub len: usize,
    pub reps: usize,
    pub start: usize,
    pub kind: MotifKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub lo: i32,
    pub hi: i32,
    #[serde(rename = "box", default, skip_serializing_if = "Option::is_none")]
    pub box_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Phrase {
    /// stable: "p" + first note id
    pub id: String,
    pub index: usize,
    /// archetype name, e.g. "Tapping cascade"
    pub name: String,
    /// memorable handle
    pub nickname: String,
    /// indices into transcription.notes
    pub note_idx: Vec<usize>,
    pub t0: f64,
    pub t1: f64,
    pub scale: ScaleFit,
    pub position: Position,
    /// per note, relative to tonic, e.g. "♭3"
    pub degrees: Vec<String>,
    /// per note, spelled note names
    pub names: Vec<String>,
    pub techniques: Vec<TechniqueTag>,
    pub chunks: Vec<Chunk>,
    pub rhythm: Vec<RhythmCell>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motif: Option<Motif>,
    /// indices of other phrases sharing material
    pub echoes: Vec<usize>,
    /// 1..5
    pub difficulty: u8,
    /// peak notes per second
    pub speed: f64,
    pub insight: Vec<String>,
    pub mnemonics: Vec<Mnemonic>,
    pub drills: Vec<String>,
    pub variations: Vec<String>,
    pub conf: f64,
    /// strings used, high to low
    #[serde(rename = "_strings")]
    pub strings: Vec<usize>,
    /// per note, when chords are known: the chord underneath
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<Vec<String>>,
    /// the note's interval over the chord root
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<String>>,
    /// the note's job over the chord
    #[serde(rename = "fn", default, skip_serializing_if = "Option::is_none")]
    pub func: Option<Vec<NoteFn>>,
    /// in a song that changes key: the key this phrase is played in (else the lesson's key)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<KeyResult>,
}

/// A bass line as a whole (bass part only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Groove {
    /// 'pump' | 'anchor' | 'r5' | 'r58' | 'octave' | 'walk' | 'riff' | 'melodic'
    pub archetype: String,
    /// "The L-shape with approach notes"
    pub name: String,
    pub about: String,
    /// share of chord changes where the bass lands the root
    pub root_on_change: f64,
    /// share of notes that are chord tones
    pub chord_tones: f64,
    pub approaches: usize,
    pub chromatic: usize,
    pub per_beat: f64,
    pub on_beat: f64,
    /// share of notes per interval over the chord: R, 5, 8, ...
    pub roles: JsObject<f64>,
    pub text: Vec<String>,
    pub drills: Vec<String>,
    pub mnemonics: Vec<Mnemonic>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MapCell {
    #[serde(rename = "str")]
    pub string: usize,
    pub fret: i32,
    pub w: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub lo: i32,
    pub hi: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lesson {
    pub key: KeyResult,
    pub tuning: Tuning,
    pub grid: BeatGrid,
    pub phrases: Vec<Phrase>,
    pub techniques: Vec<TechniqueTag>,
    pub overview: Vec<String>,
    /// fretboard usage heat
    pub map: Vec<MapCell>,
    pub difficulty: u8,
    pub span: Span,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groove: Option<Groove>,
}

// ---------------- helpers ----------------

fn fmt_list<S: AsRef<str>>(a: &[S]) -> String {
    match a.len() {
        0 => String::new(),
        1 => a[0].as_ref().to_string(),
        n => format!("{} and {}", a[..n - 1].iter().map(|s| s.as_ref()).collect::<Vec<_>>().join(", "), a[n - 1].as_ref()),
    }
}

fn plural(n: usize, w: &str) -> String {
    format!("{n} {w}{}", if n == 1 { "" } else { "s" })
}

/// The pitch you hear at the end of a note: a held bend counts at its target.
fn heard(n: &Note) -> f64 {
    n.p as f64
        + match n.bent() {
            Some(b) if b >= 1.0 && !n.release => jround(b),
            _ => 0.0,
        }
}

fn truthy(x: Option<f64>) -> bool {
    x.is_some_and(|v| v != 0.0 && !v.is_nan())
}

fn art_str(a: Articulation) -> &'static str {
    match a {
        Articulation::Pick => "pick",
        Articulation::Hammer => "hammer",
        Articulation::Pull => "pull",
        Articulation::Tap => "tap",
        Articulation::Slide => "slide",
        Articulation::Legato => "legato",
    }
}

/// Technique counts, most frequent first (ties in the order they first appear).
pub fn technique_counts(notes: &[Note]) -> Vec<TechniqueTag> {
    let mut c: Vec<(&'static str, usize)> = Vec::new();
    let mut inc = |k: &'static str| match c.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 += 1,
        None => c.push((k, 1)),
    };
    for n in notes {
        match n.art {
            Articulation::Hammer => inc("hammer"),
            Articulation::Pull => inc("pull"),
            Articulation::Tap => inc("tap"),
            Articulation::Slide => inc("slide"),
            _ => {}
        }
        if n.bent().is_some() {
            inc(if n.prebend { "prebend" } else { "bend" });
            if n.release && !n.prebend {
                inc("release");
            }
        }
        if let Some(v) = &n.vib {
            inc(if v.kind == VibKind::Bar { "barvib" } else { "vibrato" });
        }
        if truthy(n.trem) {
            inc("tremolo");
        }
        if truthy(n.dive) {
            inc("dive");
        }
        if n.harm {
            inc("harmonic");
        }
        if n.slide_in.is_some() {
            inc("slidein");
        }
        if n.slide_out.is_some() {
            inc("slideout");
        }
    }
    c.sort_by_key(|a| std::cmp::Reverse(a.1));
    c.into_iter().map(|(id, count)| TechniqueTag { id: id.into(), count }).collect()
}

// ---------------- phrase segmentation ----------------

fn split_phrases(notes: &[Note], placed: &[Placed], beat_dur: f64) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        if let Some(&pi) = cur.last() {
            let prev = &notes[pi];
            let gap = n.t - (prev.t + prev.d);
            let ringing = prev.d >= (0.9 * beat_dur).max(0.45)
                && (prev.vib.is_some() || prev.bent().is_some() || truthy(prev.dive) || truthy(prev.trem))
                && cur.len() >= 3;
            if gap >= (0.45 * beat_dur).max(0.2) || (ringing && gap > 0.015) {
                out.push(std::mem::take(&mut cur));
            }
        }
        cur.push(i);
    }
    if !cur.is_empty() {
        out.push(cur);
    }

    // split long phrases at the most natural internal break
    fn split(ph: &[usize], notes: &[Note], placed: &[Placed], beat_dur: f64) -> Vec<Vec<usize>> {
        let pitches: Vec<i32> = ph.iter().map(|&i| notes[i].p).collect();
        let m = motif_of(&pitches);
        let max = if m.is_some_and(|m| m.reps >= 3) { 24 } else { 16 };
        if ph.len() <= max {
            return vec![ph.to_vec()];
        }
        let (mut best, mut at) = (f64::NEG_INFINITY, ph.len() / 2);
        for j in 4..=(ph.len() - 4) {
            let (a, b) = (&notes[ph[j - 1]], &notes[ph[j]]);
            let mut s = (b.t - a.t) / beat_dur;
            if let Some(pb) = placed.get(ph[j]) {
                if pb.slot == 0 {
                    s += 0.3;
                }
                if pb.slot == 0 && pb.beat % 4 == 0 {
                    s += 0.3;
                }
            }
            if let Some(m) = m
                && (j as i64 - m.start as i64) % m.len as i64 == 0
            {
                s += 0.4;
            }
            s -= (j as f64 - ph.len() as f64 / 2.0).abs() / ph.len() as f64 * 0.5; // prefer balanced halves
            if s > best {
                best = s;
                at = j;
            }
        }
        let mut res = split(&ph[..at], notes, placed, beat_dur);
        res.extend(split(&ph[at..], notes, placed, beat_dur));
        res
    }
    let parts: Vec<Vec<usize>> = out.iter().flat_map(|ph| split(ph, notes, placed, beat_dur)).collect();

    // fold stray single notes into a neighbour unless they carry a gesture of their own
    let mut res: Vec<Vec<usize>> = Vec::new();
    for ph in parts {
        let n = &notes[ph[0]];
        let gesture = n.bent().is_some() || n.vib.is_some() || truthy(n.dive) || truthy(n.trem) || n.d > 0.5;
        if ph.len() == 1
            && !gesture
            && let Some(prev) = res.last_mut()
        {
            let last = &notes[prev[prev.len() - 1]];
            if n.t - (last.t + last.d) < 0.6 {
                prev.push(ph[0]);
                continue;
            }
        }
        res.push(ph);
    }
    res
}

// ---------------- motifs ----------------

/// The repeating cell (or sequence) that builds a phrase, if one covers most of it.
pub fn motif_of(p: &[i32]) -> Option<Motif> {
    let n = p.len();
    let (mut best, mut best_cov) = (None, 0.0f64);
    let mut l = 2;
    while l <= 8.min(n / 2) {
        let mut s = 0;
        while s < l && s + 2 * l <= n {
            for kind in [MotifKind::Repeat, MotifKind::Sequence] {
                let mut reps = 1;
                let mut k = s + l;
                while k + l <= n {
                    let mut ok = true;
                    let mut j = 0;
                    while j < l && ok {
                        ok = match kind {
                            MotifKind::Repeat => p[k + j] == p[s + j],
                            MotifKind::Sequence => j == 0 || p[k + j] - p[k + j - 1] == p[s + j] - p[s + j - 1],
                        };
                        j += 1;
                    }
                    if kind == MotifKind::Sequence && ok && p[k] == p[s] {
                        ok = false; // that is a repeat
                    }
                    if !ok {
                        break;
                    }
                    reps += 1;
                    k += l;
                }
                if reps < 2 || (l == 2 && reps < 3) {
                    continue;
                }
                let cov = (reps * l) as f64 / n as f64 + if kind == MotifKind::Repeat { 0.05 } else { 0.0 } - l as f64 * 0.01;
                if (reps * l) as f64 >= 0.55 * n as f64 && cov > best_cov {
                    best_cov = cov;
                    best = Some(Motif { len: l, reps, start: s, kind });
                }
            }
            s += 1;
        }
        l += 1;
    }
    best
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContourShape {
    Rise,
    Fall,
    Arch,
    Valley,
    Wave,
    Flat,
}

fn contour_shape(p: &[i32]) -> ContourShape {
    if p.len() < 2 {
        return ContourShape::Flat;
    }
    let (first, last) = (p[0], p[p.len() - 1]);
    let hi = *p.iter().max().unwrap_or(&0);
    let lo = *p.iter().min().unwrap_or(&0);
    let hi_at = p.iter().position(|v| *v == hi).unwrap_or(0);
    let lo_at = p.iter().position(|v| *v == lo).unwrap_or(0);
    let span = (hi - lo) as f64;
    if span <= 1.0 {
        return ContourShape::Flat;
    }
    let net = (last - first) as f64;
    if net >= span * 0.7 {
        return ContourShape::Rise;
    }
    if -net >= span * 0.7 {
        return ContourShape::Fall;
    }
    if hi_at > 0 && hi_at < p.len() - 1 && hi - first >= 2 && hi - last >= 2 {
        return ContourShape::Arch;
    }
    if lo_at > 0 && lo_at < p.len() - 1 && first - lo >= 2 && last - lo >= 2 {
        return ContourShape::Valley;
    }
    ContourShape::Wave
}

fn shape_nick(s: ContourShape) -> &'static str {
    match s {
        ContourShape::Rise => "The Rise",
        ContourShape::Fall => "The Fall",
        ContourShape::Arch => "The Arch",
        ContourShape::Valley => "The Valley",
        ContourShape::Wave => "The Wave",
        ContourShape::Flat => "The Hover",
    }
}

// ---------------- the lesson ----------------

struct Ctx<'a> {
    tonic: usize,
    quality: Quality,
    home_set: HashSet<usize>,
    lyd: bool,
    labels: &'a [String],
    placed: &'a [Placed],
    /// the beat's note value: 8 when the bar is counted in eighths (7/8)
    unit: u8,
}

impl Ctx<'_> {
    fn name_of(&self, p: f64) -> String {
        spell(p, self.tonic, self.quality, false, self.lyd)
    }
    fn deg_of(&self, p: f64) -> &'static str {
        degree_name(pc(p) as i32 - self.tonic as i32, self.quality, self.lyd)
    }
}

/// Build the lesson for a lead or bass transcription. Assigns strings and frets to the notes in
/// place (the tab and the fretboard read them), so it takes the transcription mutably.
pub fn build_lesson(tr: &mut Transcription, ov: &Overrides) -> Lesson {
    let tuning = tuning_by_id(&tr.settings.tuning);
    let mut grid = tr.grid.clone();
    if let Some(bpm) = ov.bpm.filter(|b| *b != 0.0 && !b.is_nan())
        && (bpm - grid.bpm).abs() > 0.05
    {
        grid = regrid(&grid, bpm, tr.duration);
    }
    if let Some(shift) = ov.downbeat_shift.filter(|s| *s != 0) {
        grid.downbeat = (grid.downbeat as i64 + shift as i64).rem_euclid(grid.beats_per_bar.max(1) as i64) as usize;
    }
    assign_fingering(&mut tr.notes, &tuning);
    let notes = &tr.notes;
    let beat_dur = 60.0 / grid.bpm;
    let placed = quantize(notes, &grid);

    let groups = split_phrases(notes, &placed, beat_dur);
    let ends: HashSet<usize> = groups.iter().map(|g| g[g.len() - 1]).collect();
    let over = KeyOverride { tonic: ov.tonic.map(|t| t.rem_euclid(12) as usize), mode: ov.mode.clone(), quality: ov.quality };
    let mut key = find_key(notes, &ends, Some(&over));
    // the harmony settles which of the keys sharing these notes is home, so all three parts agree
    if ov.tonic.is_none()
        && let Some(chords) = tr.chords.as_deref().filter(|c| !c.is_empty())
    {
        let (t, q) = resolve_home(chords, &grid, &key.pc_weights, key.tonic, key.quality);
        if t != key.tonic || q != key.quality {
            key = find_key(notes, &ends, Some(&KeyOverride { tonic: Some(t), mode: ov.mode.clone(), quality: Some(q) }));
        }
    }
    let (tonic, quality) = (key.tonic, key.quality);
    let labels: Vec<String> = string_labels(&tuning).into_iter().rev().collect(); // low -> high
    // a song that changes key: each section's key, from its own notes, in the key the song chose
    let section_keys: Vec<(f64, KeyResult)> = if ov.sections.len() >= 2 {
        ov.sections
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let end = ov.sections.get(i + 1).map_or(f64::INFINITY, |n| n.t);
                let inside: Vec<Note> = notes.iter().filter(|n| n.t >= s.t - 0.05 && n.t < end - 0.05).cloned().collect();
                let over = KeyOverride { tonic: Some(s.tonic), mode: None, quality: Some(s.quality) };
                let k = find_key(if inside.is_empty() { notes } else { &inside }, &HashSet::new(), Some(&over));
                (s.t, k)
            })
            .collect()
    } else {
        vec![]
    };
    // which key a moment is in: 0 = the lesson's own, k + 1 = section k
    let key_at = |t: f64| section_keys.iter().rposition(|(t0, _)| t + 0.05 >= *t0).map_or(0, |k| k + 1);
    let keys: Vec<&KeyResult> = std::iter::once(&key).chain(section_keys.iter().map(|(_, k)| k)).collect();
    let ctxs: Vec<Ctx> = keys
        .iter()
        .map(|k| {
            let home_scale = scale_by_id(&k.home.id);
            Ctx {
                tonic: k.tonic,
                quality: k.quality,
                home_set: home_scale.steps.iter().map(|s| (k.tonic + *s as usize) % 12).collect(),
                lyd: k.home.id == "lydian",
                labels: &labels,
                placed: &placed,
                unit: grid.beat_unit,
            }
        })
        .collect();

    let mut phrases: Vec<Phrase> = groups
        .iter()
        .enumerate()
        .map(|(index, g)| {
            let ns: Vec<&Note> = g.iter().map(|&i| &notes[i]).collect();
            let pitches: Vec<i32> = ns.iter().map(|n| n.p).collect();
            let owned: Vec<Note> = ns.iter().map(|n| (*n).clone()).collect();
            let hist = pc_histogram(&owned, &HashSet::new());
            let which = key_at((ns[0].t + ns[ns.len() - 1].t) / 2.0);
            let (key, ctx) = (keys[which], &ctxs[which]);
            let (tonic, quality) = (key.tonic, key.quality);
            let minor_tonic = if quality == Quality::Minor { tonic } else { (tonic + 9) % 12 };
            let home_scale = scale_by_id(&key.home.id);
            let home_fit = fit_scale(&hist, tonic, home_scale);
            // stay in the home scale unless the phrase clearly lives elsewhere: fewer scales to remember
            let alt = best_scale(&hist, tonic, quality, Some(home_scale.id));
            let scale = if home_fit.coverage >= 0.75 || alt.coverage - home_fit.coverage < 0.15 { home_fit } else { alt };
            let frets: Vec<i32> =
                ns.iter().filter(|n| n.fret.unwrap_or(0) > 0 && n.art != Articulation::Tap).filter_map(|n| n.fret).collect();
            let lo = frets.iter().copied().min().unwrap_or(0);
            let hi = frets.iter().copied().max().unwrap_or(0);
            let box_info = if ["minpent", "majpent", "blues", "minhex", "majblues"].contains(&key.home.id.as_str()) {
                pentatonic_box(&ns.iter().map(|n| (n.string.unwrap_or(0), n.fret.unwrap_or(0))).collect::<Vec<_>>(), minor_tonic, &tuning)
            } else {
                None
            };
            let techniques = technique_counts(&owned);
            let motif = motif_of(&pitches);
            let t0 = ns[0].t;
            let t1 = ns[ns.len() - 1].t + ns[ns.len() - 1].d;
            let mut speed = 0.0f64;
            let mut i = 0;
            while i + 3 < ns.len() {
                speed = speed.max(3.0 / (ns[i + 3].t - ns[i].t).max(0.05));
                i += 1;
            }
            let has = |id: &str| techniques.iter().any(|t| t.id == id);
            let mut diff: f64 = if speed < 4.0 {
                1.0
            } else if speed < 7.0 {
                2.0
            } else if speed < 10.0 {
                3.0
            } else if speed < 13.0 {
                4.0
            } else {
                5.0
            };
            if has("tap") {
                diff += 1.0;
            }
            if has("trill") || has("tremolo") || has("dive") {
                diff += 0.5;
            }
            if ns.iter().any(|n| n.bend.unwrap_or(0.0) >= 3.0) {
                diff += 1.0;
            } else if has("bend") {
                diff += 0.5;
            }
            let jumps = (1..ns.len())
                .filter(|&i| {
                    (ns[i].fret.unwrap_or(0) - ns[i - 1].fret.unwrap_or(0)).abs() > 5
                        && ns[i].art != Articulation::Tap
                        && ns[i - 1].art != Articulation::Tap
                })
                .count();
            diff += (jumps as f64 * 0.25).min(1.0);
            let difficulty = jround(diff).clamp(1.0, 5.0) as u8;
            let chunks = make_chunks(&ns, &placed[g[0]..=g[g.len() - 1]], motif.as_ref());
            let rhythm = rhythm_cells(&placed, g);
            let conf = ns.iter().fold(0.0, |s, n| s + n.conf) / ns.len() as f64;
            let mut strings: Vec<usize> = Vec::new();
            for n in &ns {
                let s = n.string.unwrap_or(0);
                if !strings.contains(&s) {
                    strings.push(s);
                }
            }
            strings.sort_by(|a, b| b.cmp(a));
            Phrase {
                id: format!("p{}", ns[0].id),
                index,
                name: String::new(),
                nickname: String::new(),
                note_idx: g.clone(),
                t0,
                t1,
                scale,
                position: Position { lo, hi, box_name: box_info.map(|b| format!("box {}", b.box_no)) },
                degrees: pitches.iter().map(|p| ctx.deg_of(*p as f64).to_string()).collect(),
                names: pitches.iter().map(|p| ctx.name_of(*p as f64)).collect(),
                techniques,
                chunks,
                rhythm,
                motif,
                echoes: vec![],
                difficulty,
                speed: fixed(speed, 1),
                insight: vec![],
                mnemonics: vec![],
                drills: vec![],
                variations: vec![],
                conf: fixed(conf, 2),
                strings,
                under: None,
                roles: None,
                func: None,
                key: (which > 0).then(|| key.clone()),
            }
        })
        .collect();

    // echoes: phrases sharing a 4+ note pitch run
    let seqs: Vec<Vec<i32>> = phrases.iter().map(|ph| ph.note_idx.iter().map(|&i| notes[i].p).collect()).collect();
    for a in 0..phrases.len() {
        for b in (a + 1)..phrases.len() {
            if shares_run(&seqs[a], &seqs[b], 4) {
                phrases[a].echoes.push(b);
                phrases[b].echoes.push(a);
            }
        }
    }

    // notes against the chords underneath (when the harmony is known)
    let roles: Option<Vec<Option<NoteRole>>> =
        tr.chords.as_deref().filter(|c| !c.is_empty()).map(|chords| note_roles(notes, chords, &|c| chord_label(c, tonic, quality)));
    if let Some(roles) = &roles {
        for ph in phrases.iter_mut() {
            ph.under = Some(ph.note_idx.iter().map(|&i| roles[i].as_ref().map_or(String::new(), |r| r.chord.clone())).collect());
            ph.roles = Some(ph.note_idx.iter().map(|&i| roles[i].as_ref().map_or(String::new(), |r| r.role.clone())).collect());
            ph.func = Some(ph.note_idx.iter().map(|&i| roles[i].as_ref().map_or(NoteFn::Unknown, |r| r.func)).collect());
        }
    }

    // names, nicknames, words
    let mut used: HashMap<String, usize> = HashMap::new();
    for pi in 0..phrases.len() {
        let ns: Vec<&Note> = phrases[pi].note_idx.iter().map(|&i| &notes[i]).collect();
        let pitches: Vec<i32> = ns.iter().map(|n| n.p).collect();
        let (name, nick) = archetype(&phrases[pi], &ns, &pitches);
        let which = key_at((phrases[pi].t0 + phrases[pi].t1) / 2.0);
        let (key, ctx) = (keys[which], &ctxs[which]);
        let (tonic, quality) = (key.tonic, key.quality);
        let k = used.get(nick).copied().unwrap_or(0) + 1;
        used.insert(nick.to_string(), k);
        const ROMAN: [&str; 11] = ["", "", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"];
        let ph = &mut phrases[pi];
        ph.name = name;
        ph.nickname = if k == 1 { nick.to_string() } else { format!("{nick} {}", ROMAN.get(k).map_or(k.to_string(), |r| r.to_string())) };
        let mut insight = insights(ph, &ns, &pitches, ctx, key);
        if let Some(roles) = &roles {
            let rs: Vec<Option<&NoteRole>> = ph.note_idx.iter().map(|&i| roles[i].as_ref()).collect();
            let extra = chord_insight(ph, &ns, &rs, &placed, ctx);
            let at = insight.len().min(3);
            insight.splice(at..at, extra);
        }
        ph.insight = insight;
        ph.mnemonics = mnemonics(ph, &ns, &pitches, ctx);
        ph.drills = drills(ph, &ns, quarter_bpm(&grid));
        ph.variations = variations(ph, &ns, tonic, quality, tuning.strings.len());
    }

    let techniques = technique_counts(notes);
    let mut map: Vec<MapCell> = Vec::new();
    for n in notes {
        let (Some(s), Some(f)) = (n.string, n.fret) else { continue };
        match map.iter_mut().find(|e| e.string == s && e.fret == f) {
            Some(e) => e.w += n.d.min(1.0),
            None => map.push(MapCell { string: s, fret: f, w: n.d.min(1.0) }),
        }
    }
    let mut frets: Vec<i32> = notes.iter().filter(|n| n.fret.unwrap_or(0) > 0).filter_map(|n| n.fret).collect();
    frets.sort();
    let span = if frets.is_empty() {
        Span { lo: 0, hi: 0 }
    } else {
        Span { lo: frets[(frets.len() as f64 * 0.1) as usize], hi: frets[(frets.len() as f64 * 0.9) as usize] }
    };
    let difficulty =
        if phrases.is_empty() { 1 } else { jround(phrases.iter().fold(0.0, |s, p| s + p.difficulty as f64) / phrases.len() as f64) as u8 };

    let mut lesson = Lesson { key, tuning, grid, phrases, techniques, overview: vec![], map, difficulty, span, groove: None };
    if tr.settings.part() == Part::Bass
        && let (Some(roles), Some(chords)) = (&roles, tr.chords.as_deref())
    {
        let motif_notes =
            lesson.phrases.iter().fold(0usize, |s, ph| s + ph.motif.filter(|m| m.kind == MotifKind::Repeat).map_or(0, |m| m.len * m.reps));
        lesson.groove =
            analyse_groove(notes, roles, chords, &placed, quarter_bpm(&lesson.grid), motif_notes as f64 / (notes.len() as f64).max(1.0));
    }
    lesson.overview = overview(&lesson, tr, &placed);
    if let Some(g) = &lesson.groove {
        let text = g.text.clone();
        lesson.overview.splice(1..1, text);
    }
    lesson
}

fn shares_run(a: &[i32], b: &[i32], k: usize) -> bool {
    if a.len() < k || b.len() < k {
        return false;
    }
    let grams: HashSet<&[i32]> = a.windows(k).collect();
    b.windows(k).any(|w| grams.contains(w))
}

fn make_chunks(ns: &[&Note], placed: &[Placed], motif: Option<&Motif>) -> Vec<Chunk> {
    let n = ns.len();
    if n <= 5 {
        return vec![Chunk { from: 0, to: n }];
    }
    if let Some(m) = motif {
        let l = if m.len < 3 { m.len * 2 } else { m.len };
        let mut out: Vec<Chunk> = Vec::new();
        let mut s = 0;
        if m.start > 0 {
            out.push(Chunk { from: 0, to: m.start });
            s = m.start;
        }
        while s < n {
            out.push(Chunk { from: s, to: n.min(s + l) });
            s += l;
        }
        // tiny tail joins the previous chunk
        if out.len() > 1 && out[out.len() - 1].to - out[out.len() - 1].from < 2 {
            let k = out.len() - 2;
            out[k].to = n;
            out.pop();
        }
        return out;
    }
    // beat-aligned chunks of 3..6 notes
    let mut out: Vec<Chunk> = Vec::new();
    let mut from = 0;
    for i in 1..n {
        let size = i - from;
        let on_beat = placed.get(i).is_some_and(|p| p.slot == 0);
        if (size >= 3 && on_beat) || size >= 6 {
            out.push(Chunk { from, to: i });
            from = i;
        }
    }
    if n - from < 2 && !out.is_empty() {
        let k = out.len() - 1;
        out[k].to = n;
    } else {
        out.push(Chunk { from, to: n });
    }
    out
}

fn archetype(ph: &Phrase, ns: &[&Note], p: &[i32]) -> (String, &'static str) {
    let has = |id: &str| ph.techniques.iter().find(|t| t.id == id).map_or(0, |t| t.count);
    let shape = contour_shape(p);
    let net = p[p.len() - 1] - p[0];
    let m = ph.motif;
    let s = |a: &str| a.to_string();
    if has("dive") > 0 && ns.len() <= 4 {
        return (s("Whammy dive"), "The Dive Bomb");
    }
    if has("tap") >= 2 {
        return (
            s(if net < -3 { "Tapping cascade" } else { "Tapping triplets" }),
            if m.is_some_and(|m| m.kind == MotifKind::Repeat) {
                "The Typewriter"
            } else if net < -3 {
                "The Waterfall"
            } else {
                "The Fountain"
            },
        );
    }
    if has("tremolo") > 0 {
        return (s(if net > 2 { "Tremolo-picked climb" } else { "Tremolo-picked line" }), if net > 2 { "The Siren" } else { "The Hummer" });
    }
    if let Some(m) = m
        && m.len == 2
        && m.reps >= 3
        && (p[1] - p[0]).abs() <= 3
    {
        return (s("Trill"), "The Hummingbird");
    }
    let bends = has("bend") + has("prebend");
    if bends > 0 && (ns.len() <= 5 || bends as f64 / ns.len() as f64 >= 0.3) {
        return (s(if has("release") > 0 || has("prebend") > 0 { "Bend and release" } else { "Bend lick" }), "The Cry");
    }
    let open_pulls = ns.iter().filter(|n| n.fret == Some(0) && n.art == Articulation::Pull).count();
    if open_pulls >= 2 {
        return (s("Open-string pull-offs"), "The Ricochet");
    }
    if let Some(m) = m {
        if m.kind == MotifKind::Repeat {
            return (format!("Repeating {}-note lick", m.len), "The Loop");
        }
        return (
            s(if net >= 0 { "Rising sequence" } else { "Falling sequence" }),
            if net >= 0 { "The Escalator" } else { "The Staircase" },
        );
    }
    // the most frequent pitch (ties: the one heard first)
    let mut counts: Vec<(i32, usize)> = Vec::new();
    for &x in p {
        match counts.iter_mut().find(|e| e.0 == x) {
            Some(e) => e.1 += 1,
            None => counts.push((x, 1)),
        }
    }
    let (pedal, pc2) = counts.iter().fold(counts[0], |best, e| if e.1 > best.1 { *e } else { best });
    let first_at = p.iter().position(|x| *x == pedal).unwrap_or(0);
    if p.len() >= 6
        && pc2 as f64 / p.len() as f64 >= 0.4
        && p.iter().enumerate().filter(|(i, _)| i % 2 == first_at % 2).all(|(_, x)| *x == pedal)
    {
        return (s("Pedal-point lick"), "The Pedal");
    }
    if has("slide") >= 2 || (has("slide") > 0 && ns.len() <= 4) {
        return (s("Slide lick"), "The Glide");
    }
    if ns.len() <= 2 && (ns[0].vib.is_some() || ns[0].d > 0.6) {
        return (s("Singing note"), "The Hold");
    }
    if ns.len() >= 6 && matches!(shape, ContourShape::Rise | ContourShape::Fall) {
        return if shape == ContourShape::Rise { (s("Scale run up"), "The Ladder") } else { (s("Scale run down"), "The Landslide") };
    }
    let sname = scale_by_id(&ph.scale.id).short;
    let mut cs = sname.chars();
    let cap = cs.next().map(|c| c.to_uppercase().collect::<String>() + cs.as_str()).unwrap_or_default();
    (format!("{cap} phrase"), shape_nick(shape))
}

fn outside_colour(deg: &str) -> Option<&'static str> {
    Some(match deg {
        "2" => "the 2, a smooth passing step that hints at natural minor or Dorian",
        "6" => "the natural 6, the Dorian \"glow\"",
        "♭6" => "the ♭6, natural-minor darkness",
        "♭5" => "the ♭5 blue note, tension you pass through",
        "3" => "the major 3rd, a bluesy major/minor rub",
        "7" => "the major 7th, a leading tone pulling up to home",
        "♭2" => "the ♭2, Phrygian menace",
        "♭3" => "the ♭3, a blues \"curl\" against the major sound",
        "4" => "the 4th, a suspension",
        "♭7" => "the ♭7, the Mixolydian/blues 7th",
        _ => return None,
    })
}

fn insights(ph: &Phrase, ns: &[&Note], p: &[i32], c: &Ctx, key: &KeyResult) -> Vec<String> {
    let _ = key;
    let mut out: Vec<String> = Vec::new();
    let sc = scale_by_id(&ph.scale.id);
    let scale_notes = sc.steps.iter().map(|s| c.name_of((c.tonic as i32 + s) as f64)).collect::<Vec<_>>().join(" ");
    let mut used_deg: Vec<usize> = Vec::new();
    for &x in p {
        let xpc = pc(x as f64);
        if c.home_set.contains(&xpc) {
            let s = (xpc + 12 - c.tonic) % 12;
            if !used_deg.contains(&s) {
                used_deg.push(s);
            }
        }
    }
    used_deg.sort();
    let used_names: Vec<&str> = used_deg.iter().map(|s| degree_name(*s as i32, c.quality, false)).collect();
    out.push(format!(
        "Lives in {} {} ({scale_notes}): {}. Here it uses {}.",
        tonic_name(c.tonic, c.quality),
        sc.name,
        sc.mood,
        fmt_list(&used_names)
    ));

    // outside notes and their job
    let scale_set: HashSet<usize> = sc.steps.iter().map(|s| (c.tonic + *s as usize) % 12).collect();
    let mut outside: Vec<usize> = Vec::new();
    for &x in p {
        let xpc = pc(x as f64);
        if !scale_set.contains(&xpc) && !outside.contains(&xpc) {
            outside.push(xpc);
        }
    }
    for &o in outside.iter().take(3) {
        let i = p.iter().position(|x| pc(*x as f64) == o).unwrap_or(0);
        let prev = if i > 0 { p.get(i - 1).copied() } else { None };
        let next = p.get(i + 1).copied();
        let deg = degree_name(o as i32 - c.tonic as i32, c.quality, false);
        let mut job = "a colour note";
        if let (Some(pv), Some(nx)) = (prev, next)
            && (p[i] - pv).abs() <= 2
            && (nx - p[i]).abs() <= 2
            && (p[i] - pv).signum() == (nx - p[i]).signum()
        {
            job = "a passing note between two scale notes";
        } else if let Some(pv) = prev
            && Some(pv) == next
            && (p[i] - pv).abs() <= 2
        {
            job = "a neighbour note: step off and straight back";
        } else if let Some(nx) = next
            && (nx - p[i]).abs() == 1
        {
            job = "a chromatic approach, a half step into the next note";
        } else if ns[i].bent().is_some() {
            job = "a bend start; the bend lands on a scale note";
        }
        out.push(format!("{} ({deg}) is {job}: {}.", c.name_of(p[i] as f64), outside_colour(deg).unwrap_or("outside the scale")));
    }

    // where it starts and lands
    let first = p[0] as f64;
    let last_n = ns[ns.len() - 1];
    let last_heard = heard(last_n);
    let (dl, df) = (c.deg_of(last_heard), c.deg_of(first));
    let role = degree_character(dl).map_or("", |d| d.1);
    out.push(format!("Starts on {df} ({}) and lands on {dl} ({}): {role}.", c.name_of(first), c.name_of(last_heard)));

    // the note that rings longest
    let mut li = 0;
    for (i, n) in ns.iter().enumerate() {
        if n.d > ns[li].d {
            li = i;
        }
    }
    let longest = ns[li];
    if li != ns.len() - 1 && longest.d > 0.3 {
        let lp = heard(longest);
        out.push(format!(
            "The note that rings longest is {} ({}): {}.",
            c.deg_of(lp),
            c.name_of(lp),
            degree_character(c.deg_of(lp)).map_or("a target", |d| d.1)
        ));
    }

    // intervals
    let iv: Vec<i32> = p.windows(2).map(|w| w[1] - w[0]).collect();
    if !iv.is_empty() {
        let steps = iv.iter().filter(|x| x.abs() <= 2).count() as f64 / iv.len() as f64;
        let big = iv.iter().fold(0i32, |a, b| if b.abs() > a.abs() { *b } else { a });
        let leap = if big.abs() >= 3 {
            format!(
                " The widest move is {} {}.",
                with_article(INTERVAL_NAMES[(big.unsigned_abs() as usize).min(12)]),
                if big > 0 { "up" } else { "down" }
            )
        } else {
            String::new()
        };
        out.push(format!("{}% of the moves are steps (2 frets or less).{leap}", jround(steps * 100.0)));
    }

    // rhythm
    let subs: Vec<usize> = ph.rhythm.iter().filter(|r| r.slots.iter().any(|s| s.is_some()) && r.sub > 1).map(|r| r.sub).collect();
    if !subs.is_empty() {
        let mut freq: Vec<(usize, usize)> = Vec::new();
        for s in &subs {
            match freq.iter_mut().find(|e| e.0 == *s) {
                Some(e) => e.1 += 1,
                None => freq.push((*s, 1)),
            }
        }
        let dom = freq.iter().fold(freq[0], |best, e| if e.1 > best.1 { *e } else { best }).0;
        let start_txt = match c.placed.get(ph.note_idx[0]) {
            None => String::new(),
            Some(p0) if p0.slot == 0 => "right on the beat".into(),
            Some(p0) if p0.sub == 2 && p0.slot == 1 => "on the \"and\"".into(),
            Some(p0) => format!("just after the beat ({})", ["", "ka", "di", "mi"].get(p0.slot).copied().unwrap_or("off-beat")),
        };
        out.push(format!(
            "Rhythm: mostly {}{}.",
            // counted in eighths, one note per beat is an 8th note
            sub_name(if c.unit == 8 { dom * 2 } else { dom }),
            if start_txt.is_empty() { String::new() } else { format!(", starting {start_txt}") }
        ));
    }

    // position
    if ph.position.hi > 0 {
        let strs: Vec<&str> = ph.strings.iter().map(|s| c.labels.get(*s).map_or("", |l| l.as_str())).collect();
        let bx = ph.position.box_name.as_ref().map(|b| format!(" ({b} of the minor-pentatonic shapes)")).unwrap_or_default();
        out.push(format!(
            "Position: frets {}–{}{bx} on the {} string{}.",
            ph.position.lo,
            ph.position.hi,
            fmt_list(&strs),
            if strs.len() > 1 { "s" } else { "" }
        ));
    }

    if let Some(m) = ph.motif {
        let cell = p[m.start..m.start + m.len].iter().map(|x| c.name_of(*x as f64)).collect::<Vec<_>>().join("–");
        out.push(match m.kind {
            MotifKind::Repeat => format!(
                "Built from one {}-note cell ({cell}) played {}× in a row: learn the cell and you know {}% of the phrase.",
                m.len,
                m.reps,
                jround((m.len * m.reps * 100) as f64 / p.len() as f64)
            ),
            MotifKind::Sequence => format!("A sequence: the same {}-note shape ({cell}) moved to new starting notes {}×.", m.len, m.reps),
        });
    }
    if !ph.echoes.is_empty() {
        let e: Vec<String> = ph.echoes.iter().map(|e| (e + 1).to_string()).collect();
        out.push(format!("Shares a run of notes with phrase {}, so learning one helps with the other.", fmt_list(&e)));
    }
    out
}

/// Chord-tone targeting: which notes on the beat belong to the chord underneath, where it lands.
fn chord_insight(ph: &Phrase, ns: &[&Note], rs: &[Option<&NoteRole>], placed: &[Placed], c: &Ctx) -> Vec<String> {
    let mut out = Vec::new();
    let known = rs.iter().filter(|r| r.is_some()).count();
    if (known as f64) < (ns.len() as f64 * 0.5).max(2.0) {
        return out;
    }
    let mut chords: Vec<&str> = Vec::new();
    for r in rs.iter().flatten() {
        if !chords.contains(&r.chord.as_str()) {
            chords.push(&r.chord);
        }
    }
    let on_beat: Vec<usize> = ph
        .note_idx
        .iter()
        .enumerate()
        .filter(|(j, gi)| placed.get(**gi).is_some_and(|p| p.slot == 0) && rs[*j].is_some())
        .map(|(j, _)| j)
        .collect();
    if on_beat.len() >= 2 {
        let ct: Vec<usize> = on_beat.iter().copied().filter(|&j| rs[j].is_some_and(|r| r.func == NoteFn::Ct)).collect();
        let mut role_list: Vec<&str> = Vec::new();
        for &j in &ct {
            let r = rs[j].map_or("", |r| r.role.as_str());
            if !role_list.contains(&r) {
                role_list.push(r);
            }
        }
        role_list.truncate(4);
        let ratio = ct.len() as f64 / on_beat.len() as f64;
        out.push(format!(
            "Over {}: {} of {} notes on the beat are chord tones{}{}.",
            fmt_list(&chords[..chords.len().min(4)]),
            ct.len(),
            on_beat.len(),
            if role_list.is_empty() { String::new() } else { format!(" ({} of the chord underneath)", role_list.join(", ")) },
            if ratio >= 0.7 {
                ", so the line spells out the harmony"
            } else if ratio < 0.4 {
                ", so the line floats over the harmony with tension notes"
            } else {
                ""
            }
        ));
    }
    let last = ns[ns.len() - 1];
    if let Some(last_r) = rs[rs.len() - 1] {
        let word = match last_r.role.as_str() {
            "R" | "8" => "root",
            "3" => "3rd",
            "♭3" => "♭3rd",
            "5" => "5th",
            "♭7" => "♭7th",
            "7" => "7th",
            "9" => "9th",
            "6" => "6th",
            "4" => "4th",
            other => other,
        };
        out.push(format!("It ends on the {word} of {} ({}).", last_r.chord, c.name_of(heard(last))));
    }
    let appr = rs.iter().filter(|r| r.is_some_and(|r| r.func == NoteFn::Appr)).count();
    if appr > 0 {
        out.push(format!(
            "{appr} approach note{} lean{} into the next chord by a step.",
            if appr == 1 { "" } else { "s" },
            if appr == 1 { "s" } else { "" }
        ));
    }
    out
}

fn mnemonics(ph: &Phrase, ns: &[&Note], p: &[i32], c: &Ctx) -> Vec<Mnemonic> {
    let mut out: Vec<Mnemonic> = Vec::new();
    // 1. degree story: skeleton notes (first, turning points, long notes, last)
    let hp: Vec<f64> = ns.iter().map(|n| heard(n)).collect();
    let mut key_idx: Vec<usize> = vec![0, ns.len() - 1];
    for (i, &x) in hp.iter().enumerate() {
        if i > 0 && i < hp.len() - 1 && ((x > hp[i - 1] && x > hp[i + 1]) || (x < hp[i - 1] && x < hp[i + 1])) && !key_idx.contains(&i) {
            key_idx.push(i);
        }
        if ns[i].d > 0.35 && !key_idx.contains(&i) {
            key_idx.push(i);
        }
    }
    key_idx.sort();
    key_idx.dedup();
    let raw: Vec<&str> = key_idx.iter().map(|&i| c.deg_of(hp[i])).collect();
    let mut skel: Vec<&str> = raw.iter().enumerate().filter(|(i, d)| *i == 0 || **d != raw[i - 1]).map(|(_, d)| *d).collect();
    if skel.len() > 6 {
        let mid = &skel[1..skel.len() - 1];
        let every = mid.len().div_ceil(4);
        let mut s2 = vec![skel[0]];
        s2.extend(mid.iter().enumerate().filter(|(i, _)| i % every == 0).map(|(_, d)| *d));
        s2.push(skel[skel.len() - 1]);
        skel = s2;
    }
    let story: Vec<&str> = skel.iter().map(|d| degree_character(d).map_or(*d, |x| x.0)).collect();
    out.push(Mnemonic::new(MnemonicKind::Story, "Story", &format!("{}  ({})", story.join(" → "), skel.join(" → "))));

    // 2. chant: the numbers to sing, compressed by the motif
    let degs: Vec<&str> = hp.iter().map(|x| c.deg_of(*x)).collect();
    let chant = match ph.motif {
        Some(m) if m.kind == MotifKind::Repeat => {
            let pre = degs[..m.start].join(" ");
            let cell = degs[m.start..m.start + m.len].join(" ");
            let post = degs[(m.start + m.len * m.reps).min(degs.len())..].join(" ");
            [pre, format!("({cell}) ×{}", m.reps), post].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", then ")
        }
        _ => degs[..degs.len().min(16)].join(" ") + if degs.len() > 16 { " …" } else { "" },
    };
    out.push(Mnemonic::new(MnemonicKind::Chant, "Sing the numbers", &chant));

    // 3. rhythm words
    let cells: Vec<&RhythmCell> = ph.rhythm.iter().filter(|r| r.slots.iter().any(|s| s.is_some())).take(6).collect();
    if !cells.is_empty() {
        let words: Vec<String> = cells.iter().map(|r| r.word.clone().unwrap_or_else(|| r.syllables.replace(' ', "-"))).collect();
        out.push(Mnemonic::new(MnemonicKind::Rhythm, "Say the rhythm", &words.join(" | ")));
    }

    // 4. shape hook
    let fr: Vec<&Note> = ns.iter().copied().filter(|n| n.fret.is_some()).collect();
    if !fr.is_empty() {
        let taps: Vec<usize> = ns.iter().enumerate().filter(|(_, n)| n.art == Articulation::Tap).map(|(i, _)| i).collect();
        if taps.len() >= 2 {
            let i = taps[0];
            let cycle = &ns[i..(i + 3).min(ns.len())];
            let word = |a: Articulation| match a {
                Articulation::Legato => "hammer",
                other => art_str(other),
            };
            let cyc: Vec<String> = cycle
                .iter()
                .map(|n| {
                    let tag = match n.art {
                        Articulation::Tap => "T",
                        Articulation::Pull => "P",
                        Articulation::Hammer => "H",
                        _ => "",
                    };
                    format!("{tag}{}", n.fret.map_or(String::new(), |f| f.to_string()))
                })
                .collect();
            let said: Vec<&str> = cycle.iter().map(|n| word(n.art)).collect();
            out.push(Mnemonic::new(
                MnemonicKind::Shape,
                "Hand pattern",
                &format!(
                    "{} on the {} string: \"{}\". The fretting hand stays put; only the tapping finger travels.",
                    cyc.join(" "),
                    c.labels.get(ns[i].string.unwrap_or(0)).map_or("", |s| s.as_str()),
                    said.join(", ")
                ),
            ));
        } else {
            let fretted: Vec<i32> = fr.iter().filter_map(|n| n.fret).filter(|f| *f > 0).collect();
            let first_str = c.labels.get(fr[0].string.unwrap_or(0)).map_or("", |s| s.as_str());
            let first_fret = fr[0].fret.unwrap_or(0);
            if !fretted.is_empty() {
                // group consecutive notes into hand positions (a 4-fret window each)
                let mut pos: Vec<(i32, i32)> = Vec::new();
                for f in &fretted {
                    match pos.last_mut() {
                        Some(g) if g.1.max(*f) - g.0.min(*f) <= 4 => {
                            g.0 = g.0.min(*f);
                            g.1 = g.1.max(*f);
                        }
                        _ => pos.push((*f, *f)),
                    }
                }
                let merged: Vec<(i32, i32)> =
                    pos.iter().enumerate().filter(|(k, g)| *k == 0 || **g != pos[k - 1]).map(|(_, g)| *g).collect();
                let text = if merged.len() == 1 {
                    format!(
                        "One hand position: index finger at fret {}{}. First note: {first_str} string, fret {first_fret}.",
                        merged[0].0,
                        if merged[0].1 > merged[0].0 { format!(", reaching up to {}", merged[0].1) } else { String::new() }
                    )
                } else {
                    format!(
                        "{} hand positions: {}. First note: {first_str} string, fret {first_fret}.",
                        merged.len(),
                        merged
                            .iter()
                            .take(3)
                            .map(|g| if g.1 > g.0 { format!("frets {}–{}", g.0, g.1) } else { format!("fret {}", g.0) })
                            .collect::<Vec<_>>()
                            .join(", then ")
                    )
                };
                out.push(Mnemonic::new(MnemonicKind::Shape, "Hand map", &text));
            } else {
                out.push(Mnemonic::new(MnemonicKind::Shape, "Hand map", &format!("Open strings, starting on the {first_str} string.")));
            }
        }
    }

    // 5. signature interval
    let iv: Vec<i32> = p.windows(2).map(|w| w[1] - w[0]).filter(|x| (3..=12).contains(&x.abs())).collect();
    if !iv.is_empty() {
        let mut freq: Vec<(i32, usize)> = Vec::new();
        for x in &iv {
            match freq.iter_mut().find(|e| e.0 == *x) {
                Some(e) => e.1 += 1,
                None => freq.push((*x, 1)),
            }
        }
        freq.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.abs().cmp(&a.0.abs())));
        let sig = freq[0].0;
        let s = sig.unsigned_abs() as usize;
        let (up, down) = interval_song(s);
        let cue = if sig > 0 { up } else { down.or(up) };
        out.push(Mnemonic::new(
            MnemonicKind::Interval,
            "Signature leap",
            &format!(
                "{} {}{}. On the neck: {}.",
                INTERVAL_NAMES[s],
                if sig > 0 { "up" } else { "down" },
                cue.map(|q| format!(": sounds like {q}")).unwrap_or_default(),
                interval_shape(sig, c.labels.len() >= 6)
            ),
        ));
    }
    out
}

fn bend_word(b: f64) -> &'static str {
    if b >= 2.75 {
        "a step and a half"
    } else if b >= 1.75 {
        "a whole step"
    } else if b >= 0.75 {
        "a half step"
    } else {
        "a quarter step"
    }
}

/// The tempo in quarter notes, whatever the grid counts: a bar counted in eighths runs at twice
/// the rate.
fn quarter_bpm(g: &BeatGrid) -> f64 {
    if g.beat_unit == 8 { g.bpm / 2.0 } else { g.bpm }
}

fn drills(ph: &Phrase, ns: &[&Note], bpm: f64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let slow = jround(bpm * 0.5).max(40.0);
    let has = |id: &str| ph.techniques.iter().any(|t| t.id == id);
    if let Some(bn) = ns.iter().find(|n| n.bent().is_some() && !n.prebend)
        && let Some(f) = bn.fret
    {
        let target = f + jround(bn.bend.unwrap_or(0.0)) as i32;
        out.push(format!(
            "Pitch-match the bend: play fret {target} (the target), then bend fret {f} until the two sound identical. Five times with the reference, five without."
        ));
    }
    if let Some(pre) = ns.iter().find(|n| n.prebend)
        && let Some(f) = pre.fret
    {
        let b = pre.bend.unwrap_or(f64::NAN);
        out.push(format!(
            "Silent pre-bend: bend fret {f} up {} without picking, check it against fret {}, then pick and release.",
            bend_word(b),
            if b.is_nan() { "NaN".to_string() } else { (f + jround(b) as i32).to_string() }
        ));
    }
    if let Some(v) = ns.iter().find(|n| n.vib.is_some())
        && let (Some(f), Some(vib)) = (v.fret, &v.vib)
    {
        let per_beat = jround((vib.rate * 60.0) / bpm).max(2.0);
        out.push(format!(
            "Vibrato clock: hold fret {f} and pulse {} wobbles per beat at {} BPM (the recording's rate is about {} per second, {}).",
            num(per_beat),
            num(bpm),
            num(vib.rate),
            if vib.depth >= 0.6 { "wide" } else { "narrow" }
        ));
    }
    if has("tap")
        && let Some(i) = ns.iter().position(|n| n.art == Articulation::Tap)
    {
        let cyc: Vec<String> = ns[i..(i + 3).min(ns.len())].iter().map(|n| n.fret.map_or(String::new(), |f| f.to_string())).collect();
        out.push(format!(
            "Tapping loop: {} as triplets at {} BPM, 3 notes per click. Mute the lower strings with the fretting-hand palm; add speed only when every note is equally loud.",
            cyc.join("-"),
            num(slow)
        ));
    }
    if (has("hammer") || has("pull")) && !has("tap") {
        out.push(format!("Legato evenness: play the hammer/pull pairs as 16ths at {} BPM; the hammered and pulled notes should be as loud as the picked ones.", num(slow)));
    }
    if has("slide") {
        out.push("Slide landing: slide into the target and stop exactly on the click; no extra noise, no overshoot.".into());
    }
    if has("tremolo") {
        out.push(format!(
            "Tremolo stamina: pick one note as fast, even strokes for 4 beats, rest 4, five rounds at {} BPM, then move up 10 BPM.",
            num(slow)
        ));
    }
    if has("dive") {
        out.push(
            "Dive control: dive over exactly one beat and come back over one beat; mute the other strings so only one note sings.".into(),
        );
    }
    if has("harmonic") {
        out.push("Harmonic hunt: choke up on the pick so the thumb grazes the string. Slide your picking spot between the neck and bridge pickups until the squeal pops out.".into());
    }
    if out.is_empty() {
        out.push(format!("Chunk drill: loop each chunk at {} BPM until 3 clean takes in a row, then join two chunks.", num(slow)));
    }
    out
}

fn variations(ph: &Phrase, ns: &[&Note], tonic: usize, quality: Quality, strings: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let lo_or = if ph.position.lo != 0 { ph.position.lo } else { 12 };
    let dir: i32 = if lo_or > 12 { -12 } else { 12 };
    if ph.position.hi > 0 && strings >= 4 {
        out.push(format!(
            "Same notes, new place: play it {} frets {} (same shape, one octave {}).",
            dir.abs(),
            if dir < 0 { "lower" } else { "higher" },
            if dir < 0 { "down" } else { "up" }
        ));
    }
    let other = if quality == Quality::Minor {
        if tonic == 9 { 4 } else { 9 }
    } else if tonic == 7 {
        0
    } else {
        7
    };
    let shift = ((other as i32 - tonic as i32 + 18) % 12) - 6;
    out.push(format!(
        "New key: move the whole shape {} fret{} {} to play it in {} {}. Same fingering, new key.",
        shift.abs(),
        if shift.abs() == 1 { "" } else { "s" },
        if shift > 0 { "up" } else { "down" },
        tonic_name(other, quality),
        quality.as_str()
    ));
    out.push(if ph.rhythm.iter().any(|r| r.sub == 3 || r.sub == 6) {
        "Rhythm swap: play the same notes as straight 16ths. The accents land on different notes and it becomes a new lick.".into()
    } else {
        "Rhythm swap: play the same notes as triplets. The accents land on different notes and it becomes a new lick.".into()
    });
    out.push("Call and answer: play the phrase, then make up a 2-beat reply that ends on the root. Do this three times without repeating a reply.".into());
    if ns.len() >= 4 {
        out.push("Cut it down: play only the first and last two notes, keeping the rhythm. That skeleton is the musical idea; everything else decorates it.".into());
    }
    out
}

fn overview(l: &Lesson, tr: &Transcription, placed: &[Placed]) -> Vec<String> {
    let k = &l.key;
    let tn = tonic_name(k.tonic, k.quality);
    let sc = scale_by_id(&k.home.id);
    let mut out: Vec<String> = Vec::new();
    out.push(format!(
        "Tonal centre: {tn} {}. Home scale: {tn} {}, which covers {}% of the playing (by duration).",
        k.quality.as_str(),
        sc.name,
        jround(k.home.coverage * 100.0)
    ));
    if sc.steps.len() == 7 {
        let pent = scale_by_id(if k.quality == Quality::Minor { "minpent" } else { "majpent" });
        let core = fit_scale(&k.pc_weights, k.tonic, pent);
        let extra: Vec<String> = sc
            .steps
            .iter()
            .filter(|st| !pent.steps.contains(st))
            .map(|st| {
                format!(
                    "{} ({})",
                    spell((k.tonic as i32 + st) as f64, k.tonic, k.quality, false, false),
                    degree_name(*st, k.quality, false)
                )
            })
            .collect();
        out.push(format!(
            "Its core is the {tn} {} ({}% of the playing); {} add the {} colour.",
            pent.name,
            jround(core.coverage * 100.0),
            fmt_list(&extra),
            sc.short
        ));
    }
    if !k.home.outside.is_empty() {
        let outs: Vec<String> = k
            .home
            .outside
            .iter()
            .take(4)
            .map(|o| {
                format!(
                    "{} ({})",
                    spell(*o as f64, k.tonic, k.quality, false, false),
                    degree_name(*o as i32 - k.tonic as i32, k.quality, false)
                )
            })
            .collect();
        out.push(format!("Colour notes outside the home scale: {}.", fmt_list(&outs)));
    }
    if [1, 3, 6, 8, 10].contains(&k.tonic) && tr.settings.tuning == "std" && tr.settings.instrument == crate::types::Instrument::Guitar {
        out.push(format!(
            "Many recordings in {tn} are played in half-step-down tuning (Van Halen, Hendrix, SRV, Slash). If the tab looks awkward, switch the tuning to E♭: the shapes often become familiar boxes."
        ));
    }
    if tr.settings.tuning == "eb" {
        out.push(
            "Tab is for half-step-down tuning. On a guitar in standard tuning the same frets work too, a half step higher than the record."
                .into(),
        );
    }
    if tr.tuning_cents.abs() >= 12.0 {
        out.push(format!(
            "The recording sits {} cents {} of A440: tune {} by that much to play along in tune.",
            num(tr.tuning_cents.abs()),
            if tr.tuning_cents > 0.0 { "sharp" } else { "flat" },
            if tr.tuning_cents > 0.0 { "up" } else { "down" }
        ));
    }
    let tech: Vec<String> = l
        .techniques
        .iter()
        .filter(|t| t.id != "pick")
        .take(7)
        .map(|t| plural(t.count, technique_info(&t.id).map_or(t.id.as_str(), |i| i.0)))
        .collect();
    if !tech.is_empty() {
        out.push(format!("Techniques heard: {}.", fmt_list(&tech)));
    }
    let trip = triplet_share(placed);
    if l.grid.beat_unit == 8 {
        let g: Vec<String> = l.grid.groups.iter().map(|n| n.to_string()).collect();
        out.push(format!(
            "An odd meter: {}/8, counted in eighths{}, about {} eighths a minute. Count it out loud before you play it.",
            l.grid.beats_per_bar,
            if g.len() > 1 {
                format!(
                    " grouped {} (say \"{}\")",
                    g.join("+"),
                    l.grid
                        .groups
                        .iter()
                        .map(|&n| (1..=n).map(|k| k.to_string()).collect::<Vec<_>>().join("-"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            } else {
                String::new()
            },
            num(jround(l.grid.bpm))
        ));
    } else if l.grid.beats_per_bar != 4 && l.grid.beats_per_bar != 0 {
        out.push(format!("Counted in {}: {} beats to the bar.", l.grid.beats_per_bar, l.grid.beats_per_bar));
    }
    out.push(format!(
        "Tempo about {} BPM, {}.",
        num(jround(quarter_bpm(&l.grid))),
        if trip > 0.5 {
            "with a triplet/sextuplet feel in the fast runs"
        } else if trip > 0.25 {
            "mixing straight 16ths with triplet runs"
        } else {
            "mostly straight 8ths and 16ths"
        }
    ));
    if l.span.hi > 0 {
        out.push(format!("Most of the playing sits between frets {} and {}.", l.span.lo, l.span.hi));
    }
    if let Some(first) = l.phrases.first() {
        let hardest = l.phrases.iter().fold(first, |a, b| if b.difficulty > a.difficulty { b } else { a });
        out.push(format!(
            "Hardest moment: phrase {}, \"{}\" ({}, difficulty {}/5).",
            hardest.index + 1,
            hardest.nickname,
            hardest.name.to_lowercase(),
            hardest.difficulty
        ));
    }
    out
}

/// Suggested learning order: easy wins first, but keep neighbours close (context helps memory).
pub fn study_order(l: &Lesson) -> Vec<usize> {
    let mut k: Vec<(usize, f64)> = l.phrases.iter().enumerate().map(|(i, p)| (i, p.difficulty as f64 * 10.0 + i as f64 * 0.5)).collect();
    k.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    k.into_iter().map(|x| x.0).collect()
}
