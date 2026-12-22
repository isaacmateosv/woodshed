//! Chords -> a rhythm-guitar lesson. What a learner needs to play along: the chart bar by bar,
//! the song's form, each chord as a shape on the neck (with smaller stand-ins and a capo that
//! make them easier), the progression's story in Roman numerals, a strumming pattern to start
//! from, and drills for the hardest chord changes. Pure and cheap: re-runs on every edit.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::chords::{chord_at_time, chord_tones, chord_type};
use crate::chordshapes::{EasierShape, Shape, change_cost, chord_shape, easier_shapes, shape_difficulty};
use crate::fretboard::tuning_by_id;
use crate::js::{fixed, jround, num};
use crate::lesson::{Mnemonic, MnemonicKind};
use crate::rhythm::beat_position;
use crate::tempo::regrid;
use crate::theory::{FLAT_NAMES, KeyOverride, Quality, SHARP_NAMES, find_key, key_scores, prefers_flats, spell, tonic_name};
use crate::types::{Articulation, BeatGrid, Chord, ChordQuality, Note, Overrides, Transcription, Tuning};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChordUse {
    /// "9:min" (root:quality): stable id
    pub key: String,
    pub root: i32,
    pub q: ChordQuality,
    /// "Am"
    pub name: String,
    /// "vi"
    pub numeral: String,
    /// story character: "Sad home"
    pub role: String,
    /// fraction of the playing time
    pub share: f64,
    /// how many times it is played
    pub count: usize,
    /// time it is first heard (s)
    pub first: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    /// smaller stand-ins for a barre chord
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easy: Option<Vec<EasierShape>>,
    /// 1..4
    pub difficulty: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarSlot {
    pub beat: i64,
    pub chord: String,
    pub numeral: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarCell {
    /// bar number from 0
    pub index: usize,
    pub t0: f64,
    pub t1: f64,
    /// chord changes inside the bar
    pub slots: Vec<BarSlot>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartLine {
    pub label: String,
    pub bars: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_of: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Loop {
    /// names, in the order the song plays them
    pub chords: Vec<String>,
    /// vocab keys
    pub keys: Vec<String>,
    pub numerals: Vec<String>,
    pub reps: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// the same loop read in the relative key
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative: Option<String>,
    /// "Home → Epic turn → Brighter side → Rock step"
    pub story: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrumPattern {
    /// per slot "D", "U" or "" (rest), one bar
    pub slots: Vec<String>,
    /// 2, 3 or 4
    pub per_beat: usize,
    /// counting syllables per slot: "1", "&", "e", "a", "trip", "let"
    pub count: Vec<String>,
    /// bars that play it (one stroke of difference allowed)
    pub bars: usize,
    /// of bars with strums
    pub share: f64,
    /// strength per slot 0..1
    pub accents: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeDrill {
    pub from: String,
    pub to: String,
    pub times: usize,
    pub cost: f64,
    /// a finger that stays put
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    pub tip: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyInfo {
    pub tonic: usize,
    pub quality: Quality,
    pub name: String,
    pub confidence: f64,
    pub flats: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelativeKey {
    pub tonic: usize,
    pub quality: Quality,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapoShape {
    pub name: String,
    pub shape: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capo {
    pub fret: i32,
    pub saving: f64,
    pub shapes: Vec<CapoShape>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Feel {
    Straight,
    Swing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChordLesson {
    pub key: KeyInfo,
    pub relative: RelativeKey,
    pub tuning: Tuning,
    pub grid: BeatGrid,
    pub vocab: Vec<ChordUse>,
    pub bars: Vec<BarCell>,
    pub lines: Vec<ChartLine>,
    /// "A A B A"
    pub form: String,
    pub loops: Vec<Loop>,
    pub strum: Vec<StrumPattern>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capo: Option<Capo>,
    pub changes: Vec<ChangeDrill>,
    pub drills: Vec<String>,
    pub mnemonics: Vec<Mnemonic>,
    pub overview: Vec<String>,
    pub feel: Feel,
    /// 0..1: how clearly the harmony came through (confidence, vocabulary size)
    pub clarity: f64,
}

const RARE: [&str; 4] = ["C♭", "F♭", "E♯", "B♯"];
const NUMERALS: [&str; 12] = ["I", "♭II", "II", "♭III", "III", "IV", "♯IV", "V", "♭VI", "VI", "♭VII", "VII"];

fn numeral_suffix(q: ChordQuality) -> &'static str {
    use ChordQuality::*;
    match q {
        Dim => "°",
        Seven | Min7 => "7",
        Maj7 => "maj7",
        Sus4 => "sus4",
        Sus2 => "sus2",
        Five => "5",
        Maj | Min | N => "",
    }
}

/// Story characters for chords by their degree, in a major or a minor key.
pub fn role_of(semis: i32, q: ChordQuality, quality: Quality) -> &'static str {
    let minorish = matches!(q, ChordQuality::Min | ChordQuality::Min7);
    if quality == Quality::Major {
        return match semis {
            0 => {
                if q == ChordQuality::Seven {
                    "Home with a push"
                } else {
                    "Home"
                }
            }
            2 => {
                if minorish {
                    "Prep"
                } else {
                    "Bright push"
                }
            }
            4 => {
                if minorish {
                    "Shadow"
                } else {
                    "Pull to the sad home"
                }
            }
            5 => {
                if minorish {
                    "Bittersweet"
                } else {
                    "Lift"
                }
            }
            7 => "Tension",
            9 => {
                if minorish {
                    "Sad home"
                } else {
                    "Bright detour"
                }
            }
            10 => "Rock swagger",
            8 => "Epic turn",
            3 => "Bold detour",
            11 => "Edge",
            1 => "Menace",
            _ => "Colour",
        };
    }
    match semis {
        0 => "Home",
        3 => "Brighter side",
        5 => {
            if minorish {
                "Lament"
            } else {
                "Glow"
            }
        }
        7 => {
            if minorish {
                "Soft tension"
            } else {
                "Strong pull home"
            }
        }
        8 => "Epic turn",
        10 => "Rock step",
        2 => "Edge",
        1 => "Menace",
        _ => "Colour",
    }
}

struct Known {
    seq: &'static [&'static str],
    nickname: &'static str,
    about: &'static str,
}

const KNOWN: [Known; 14] = [
    Known { seq: &["I", "V", "vi", "IV"], nickname: "The axis loop", about: "the most-used loop in pop: home, tension, sad home, lift" },
    Known { seq: &["I", "vi", "IV", "V"], nickname: "The 50s loop", about: "the doo-wop progression: home, sad home, lift, tension" },
    Known {
        seq: &["I", "V", "vi", "iii", "IV", "I", "IV", "V"],
        nickname: "The Canon loop",
        about: "a bass line stepping down under eight chords, the template for countless ballads",
    },
    Known {
        seq: &["I", "vi", "ii", "V"],
        nickname: "The turnaround",
        about: "the jazz and Motown circle back home: home, sad home, prep, tension",
    },
    Known { seq: &["ii", "V", "I"], nickname: "The ii–V–I", about: "the strongest cadence in jazz and soul: prep, tension, home" },
    Known {
        seq: &["I", "IV", "I", "V", "IV", "I"],
        nickname: "The 12-bar blues",
        about: "home, lift, home, then tension, lift, home: the form behind blues and early rock",
    },
    Known { seq: &["I", "IV", "V"], nickname: "Three-chord trick", about: "the backbone of rock and roll, blues and folk" },
    Known {
        seq: &["I", "♭VII", "IV"], nickname: "Mixolydian rock", about: "the ♭VII borrowed from Mixolydian gives classic-rock swagger"
    },
    Known { seq: &["i", "♭VII", "♭VI", "V"], nickname: "The Andalusian cadence", about: "a stepwise fall to a dramatic major V" },
    Known { seq: &["i", "♭VI", "♭VII"], nickname: "The minor march", about: "the epic rock and film loop: home, epic turn, rock step" },
    Known {
        seq: &["i", "♭VII", "♭VI", "♭VII"], nickname: "The minor march", about: "stepping down and back up through the minor key"
    },
    Known { seq: &["i", "iv", "v"], nickname: "Minor three-chord", about: "the minor-key version of the three-chord trick" },
    Known { seq: &["i", "iv"], nickname: "Minor vamp", about: "two chords, all mood" },
    Known { seq: &["I", "IV"], nickname: "Two-chord vamp", about: "two chords swapping home and lift" },
];

/// Eighth-note bar patterns ("x" = stroke) players know by name.
fn known_strum(pattern: &str) -> Option<(&'static str, &'static str)> {
    Some(match pattern {
        "x.xx.xxx" => ("The island strum", "the campfire and pop staple. The missing stroke on beat 3 is what makes it bounce"),
        "x.xxx.xx" => ("The folk strum", "one two-beat cell (down, down-up) played twice"),
        "x.x.x.x." => ("Quarter-note downs", "four even downstrokes: the punk and rock engine"),
        "xxxxxxxx" => ("Straight eighths", "every down and every up: the pendulum fully on"),
        "x..x..x." => ("The 3-3-2", "three, three, two eighths (the tresillo). Pop, reggaeton and rock ballads all lean on it"),
        ".x.x.x.x" => ("The offbeat chop", "only the \"ands\": reggae and ska. Keep it short and muted"),
        "x.x.xxxx" => ("The driving strum", "two downs, then a burst of eighths into the next bar"),
        _ => return None,
    })
}

/// The numeral without its chord-type suffix (V7 -> V).
fn plain_numeral(n: &str) -> &str {
    for suf in ["maj7", "sus4", "sus2", "7", "5"] {
        if let Some(s) = n.strip_suffix(suf) {
            return s;
        }
    }
    n
}

fn id_of(c: &Chord) -> String {
    if c.q == ChordQuality::N {
        return "N".into();
    }
    match c.bass {
        Some(b) => format!("{}:{}/{}", c.root, c.q.as_str(), b),
        None => format!("{}:{}", c.root, c.q.as_str()),
    }
}

fn key_of(root: i32, q: ChordQuality) -> String {
    format!("{root}:{}", q.as_str())
}

fn rel_of(t: usize, q: Quality) -> (usize, Quality) {
    if q == Quality::Major { ((t + 9) % 12, Quality::Minor) } else { ((t + 3) % 12, Quality::Major) }
}

fn lower_the(s: &str) -> String {
    match s.strip_prefix("The ") {
        Some(rest) => format!("the {rest}"),
        None => s.to_string(),
    }
}

/// Notes alone confuse keys that share most of their notes: relative major and minor (C major and
/// A minor), and keys a fourth or fifth apart (E♭ Aeolian and B♭ Phrygian are the same seven
/// notes). The harmony decides where home is: the chord the music starts on, the one it ends on,
/// the one at the top of every four-bar line, and how long each candidate's home chord sounds.
/// Every key the notes allow (profile fit close to the best) is scored on that evidence, minus
/// how much worse its notes fit; the notes' own answer wins ties.
pub fn resolve_home(chords: &[Chord], grid: &BeatGrid, hist: &[f64], tonic: usize, quality: Quality) -> (usize, Quality) {
    if chords.iter().all(|c| c.q == ChordQuality::N) {
        return (tonic, quality);
    }
    let evidence = |t: usize, q: Quality| home_evidence(chords, grid, t, q);
    let ranked = key_scores(hist);
    let fit = |t: usize, q: Quality| ranked.iter().find(|c| c.tonic == t && c.quality == q).map_or(0.0, |c| c.score);
    let top = fit(tonic, quality);
    let (mut best, mut best_s) = ((tonic, quality), evidence(tonic, quality));
    for c in &ranked {
        if c.score < top - 0.15 {
            break;
        }
        if c.tonic == tonic && c.quality == quality {
            continue;
        }
        let s = evidence(c.tonic, c.quality) - 10.0 * (top - c.score);
        if s > best_s + 0.25 {
            best = (c.tonic, c.quality);
            best_s = s;
        }
    }
    best
}

/// Chord tones as pseudo-notes, the root weighted most, for the key finder.
pub fn chord_pseudo_notes(chords: &[Chord]) -> Vec<Note> {
    let mut pseudo = Vec::new();
    for c in chords.iter().filter(|c| c.q != ChordQuality::N) {
        for (i, p) in chord_tones(c.root, c.q).iter().enumerate() {
            let mut n = Note::new("k", c.t, c.d * if i == 0 { 1.6 } else { 1.0 }, 60 + p);
            n.vel = 1.0;
            n.conf = 1.0;
            n.art = Articulation::Pick;
            pseudo.push(n);
        }
    }
    pseudo
}

/// How strongly the harmony says (t, q) is home: the chord the music starts on, the one it ends
/// on, the chord on top of each four-bar line, and how long the home chord sounds (up to 3).
/// The last chord counts by how much of a bar it holds: a recording cut mid-phrase ends on a
/// fragment that says nothing about home.
pub fn home_evidence(chords: &[Chord], grid: &BeatGrid, t: usize, q: Quality) -> f64 {
    let played: Vec<&Chord> = chords.iter().filter(|c| c.q != ChordQuality::N).collect();
    if played.is_empty() {
        return 0.0;
    }
    let (tonic, quality) = (t, q);
    let home_of = |c: &Chord, t: usize, q: Quality| {
        use ChordQuality::*;
        c.root == t as i32
            && if q == Quality::Minor { matches!(c.q, Min | Min7 | Five) } else { matches!(c.q, Maj | Maj7 | Seven | Five | Sus2 | Sus4) }
    };
    let bpb = if grid.beats_per_bar == 0 { 4 } else { grid.beats_per_bar };
    let bar = bpb as f64 * 60.0 / if grid.bpm > 0.0 { grid.bpm } else { 120.0 };
    let last = played[played.len() - 1];
    let mut cues: Vec<(&Chord, f64)> = vec![(played[0], 1.5), (last, (last.d / bar).clamp(0.0, 1.0))];
    let mut b0 = grid.downbeat;
    while b0 < grid.beats.len() && chord_at_time(chords, grid.beats[b0] + 0.03).is_none() {
        b0 += bpb;
    }
    let mut b = b0;
    while b < grid.beats.len() {
        if let Some(c) = chord_at_time(chords, grid.beats[b] + 0.03) {
            cues.push((c, 1.0));
        }
        b += 4 * bpb;
    }
    let total = played.iter().fold(0.0, |a, c| a + c.d);
    let total = if total != 0.0 { total } else { 1.0 };
    let evidence = |t: usize, q: Quality| {
        let mut s = 0.0;
        for (c, w) in &cues {
            if home_of(c, t, q) {
                s += w;
            }
        }
        // time on the home chord: up to 3 points when it sounds the whole time
        s + (3.0 * played.iter().fold(0.0, |a, c| a + if home_of(c, t, q) { c.d } else { 0.0 })) / total
    };
    evidence(tonic, quality)
}

fn root_name(r: i32, tonic: usize, quality: Quality) -> String {
    let flats = prefers_flats(tonic, quality);
    let s = spell(60.0 + r as f64, tonic, quality, false, false);
    if RARE.contains(&s.as_str()) || s.contains('𝄫') || s.contains('𝄪') {
        let r = r.rem_euclid(12) as usize;
        (if flats { FLAT_NAMES[r] } else { SHARP_NAMES[r] }).to_string()
    } else {
        s
    }
}

/// A chord's name spelled for a key (A♭ in E♭ major, G♯ in E major).
pub fn chord_label(c: &Chord, tonic: usize, quality: Quality) -> String {
    chord_name(c.root, c.q, c.bass, tonic, quality)
}

fn chord_name(root: i32, q: ChordQuality, bass: Option<i32>, tonic: usize, quality: Quality) -> String {
    if q == ChordQuality::N {
        return "—".into();
    }
    let mut s = root_name(root, tonic, quality) + chord_type(q).map_or("", |t| t.suffix);
    if let Some(b) = bass {
        s.push('/');
        s.push_str(&root_name(b, tonic, quality));
    }
    s
}

/// A chord as a Roman numeral counted from the tonic `t` ("♭VI", "iv7").
pub fn numeral_in(root: i32, q: ChordQuality, t: usize) -> String {
    if q == ChordQuality::N {
        return "—".into();
    }
    let mut n = NUMERALS[(root - t as i32 + 12).rem_euclid(12) as usize].to_string();
    if matches!(q, ChordQuality::Min | ChordQuality::Min7 | ChordQuality::Dim) {
        n = n.to_lowercase();
    }
    n + numeral_suffix(q)
}

struct RawSlot<'a> {
    beat: i64,
    c: Option<&'a Chord>,
}

struct RawBar<'a> {
    t0: f64,
    t1: f64,
    slots: Vec<RawSlot<'a>>,
}

/// "Down up · · up" -> "Down up (miss) up", as the web strum label reads.
fn say_strum(words: &[&str]) -> String {
    let joined = words.join(" ");
    let mut out = String::new();
    let mut rest = joined.as_str();
    while !rest.is_empty() {
        if rest.starts_with("· ") {
            while let Some(r) = rest.strip_prefix("· ") {
                rest = r;
            }
            out.push_str("(miss) ");
        } else {
            let ch = rest.chars().next().unwrap_or(' ');
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    if let Some(head) = out.strip_suffix(" ·") {
        out = format!("{head} (miss)");
    }
    out.trim().to_string()
}

pub fn build_chord_lesson(tr: &Transcription, ov: &Overrides) -> ChordLesson {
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
    let chords: Vec<Chord> = tr.chords.as_deref().unwrap_or(&[]).iter().filter(|c| c.d > 0.0).cloned().collect();
    let played: Vec<&Chord> = chords.iter().filter(|c| c.q != ChordQuality::N).collect();
    let total = played.iter().fold(0.0, |s, c| s + c.d);
    let total = if total != 0.0 { total } else { 1.0 };
    let beats = &grid.beats;
    let bpb = if grid.beats_per_bar == 0 { 4 } else { grid.beats_per_bar };

    // ---- bars from the grid (chord ids now, names once the key is known)
    let chord_at = |t: f64| chords.iter().find(|c| t >= c.t - 0.02 && t < c.t + c.d - 0.02);
    let mut raw: Vec<RawBar> = Vec::new();
    let mut b = grid.downbeat;
    while b + 1 < beats.len() {
        let t0 = beats[b];
        let t1 = beats[(beats.len() - 1).min(b + bpb)];
        let mut slots: Vec<RawSlot> = Vec::new();
        let mut j = 0;
        while j < bpb && b + j < beats.len() {
            let found = chord_at(beats[b + j] + 0.03);
            let c = found.filter(|f| f.q != ChordQuality::N);
            let differs = match slots.last() {
                None => true,
                Some(last) => last.c.map_or("N".to_string(), id_of) != c.map_or("N".to_string(), id_of),
            };
            if differs {
                slots.push(RawSlot { beat: j as i64, c });
            }
            j += 1;
        }
        raw.push(RawBar { t0, t1, slots });
        b += bpb;
    }
    // a short pickup before the first full bar: keep it only if it holds a chord
    if grid.downbeat > 0
        && !beats.is_empty()
        && let Some(c) = chord_at(beats[0] + 0.03)
        && c.q != ChordQuality::N
        && let Some(first) = raw.first()
        && let Some(fc) = first.slots[0].c
        && id_of(fc) != id_of(c)
    {
        raw.insert(
            0,
            RawBar { t0: beats[0], t1: beats[grid.downbeat], slots: vec![RawSlot { beat: bpb as i64 - grid.downbeat as i64, c: Some(c) }] },
        );
    }
    let silent = |bc: &RawBar| bc.slots.iter().all(|s| s.c.is_none());
    while raw.first().is_some_and(silent) {
        raw.remove(0);
    }
    while raw.last().is_some_and(silent) {
        raw.pop();
    }

    // ---- key: chord tones as weighted pseudo-notes (roots count most), through the same key finder
    let pseudo = chord_pseudo_notes(&chords);
    let over = KeyOverride { tonic: ov.tonic.map(|t| t.rem_euclid(12) as usize), mode: ov.mode.clone(), quality: ov.quality };
    let k = find_key(&pseudo, &Default::default(), Some(&over));
    let (mut tonic, mut quality) = (k.tonic, k.quality);
    if ov.tonic.is_none() {
        (tonic, quality) = resolve_home(&chords, &grid, &k.pc_weights, tonic, quality);
    }
    let flats = prefers_flats(tonic, quality);
    let relative = rel_of(tonic, quality);
    let key_name = format!("{} {}", tonic_name(tonic, quality), quality.as_str());
    let rel_name = format!("{} {}", tonic_name(relative.0, relative.1), relative.1.as_str());
    let name_of = |c: &Chord| chord_name(c.root, c.q, c.bass, tonic, quality);
    let numeral_of = |root: i32, q: ChordQuality| numeral_in(root, q, tonic);

    // ---- vocabulary, in the order the song introduces it
    let mut vocab: Vec<ChordUse> = Vec::new();
    let mut vindex: HashMap<String, usize> = HashMap::new();
    for c in &played {
        let key = key_of(c.root, c.q);
        let at = match vindex.get(&key) {
            Some(&i) => i,
            None => {
                let shape = chord_shape(c.root, c.q, &tuning);
                let easy = easier_shapes(c.root, c.q, &tuning);
                let difficulty = shape.as_ref().map_or(3, shape_difficulty);
                vocab.push(ChordUse {
                    key: key.clone(),
                    root: c.root,
                    q: c.q,
                    name: chord_name(c.root, c.q, None, tonic, quality),
                    numeral: numeral_of(c.root, c.q),
                    role: role_of((c.root - tonic as i32 + 12).rem_euclid(12), c.q, quality).into(),
                    share: 0.0,
                    count: 0,
                    first: fixed(c.t, 2),
                    shape,
                    easy: if easy.is_empty() { None } else { Some(easy) },
                    difficulty,
                });
                vindex.insert(key, vocab.len() - 1);
                vocab.len() - 1
            }
        };
        vocab[at].share += c.d / total;
        vocab[at].count += 1;
    }
    for u in vocab.iter_mut() {
        u.share = fixed(u.share, 3);
    }
    let use_of = |key: &str| -> &ChordUse { &vocab[vindex[key]] };

    let bars: Vec<BarCell> = raw
        .iter()
        .enumerate()
        .map(|(i, bc)| BarCell {
            index: i,
            t0: fixed(bc.t0, 3),
            t1: fixed(bc.t1, 3),
            slots: bc
                .slots
                .iter()
                .map(|s| BarSlot {
                    beat: s.beat,
                    chord: s.c.map_or("—".to_string(), name_of),
                    numeral: s.c.map_or("—".to_string(), |c| numeral_of(c.root, c.q)),
                    key: s.c.map_or("N".to_string(), |c| key_of(c.root, c.q)),
                })
                .collect(),
        })
        .collect();

    // ---- chart lines of four bars; identical lines share a letter: the song's form at a glance
    let mut lines: Vec<ChartLine> = Vec::new();
    let sig = |bs: &[BarCell]| {
        bs.iter()
            .map(|bc| bc.slots.iter().map(|s| format!("{}{}", s.beat, s.chord)).collect::<Vec<_>>().join(","))
            .collect::<Vec<_>>()
            .join("|")
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut letter = 0u8;
    let mut i = 0;
    while i < bars.len() {
        let bs = &bars[i..(i + 4).min(bars.len())];
        let key = sig(bs);
        let idx: Vec<usize> = bs.iter().map(|b| b.index).collect();
        if let Some(&prev) = seen.get(&key) {
            lines.push(ChartLine { label: lines[prev].label.clone(), bars: idx, repeat_of: Some(prev) });
        } else {
            seen.insert(key, lines.len());
            lines.push(ChartLine { label: ((b'A' + letter % 26) as char).to_string(), bars: idx, repeat_of: None });
            letter = letter.wrapping_add(1);
        }
        i += 4;
    }
    let form = lines.iter().map(|l| l.label.as_str()).collect::<Vec<_>>().join(" ");

    // ---- loops: the repeating chord cycle, in the phase the song first plays it
    let mut seq: Vec<&Chord> = Vec::new();
    for c in &played {
        if seq.last().is_some_and(|last| last.root == c.root && last.q == c.q) {
            continue;
        }
        seq.push(c);
    }
    let ids: Vec<String> = seq.iter().map(|c| key_of(c.root, c.q)).collect();
    let mut loops: Vec<Loop> = Vec::new();
    let (mut best_l, mut best_cov) = (0usize, 0.0f64);
    let mut l = 2;
    while l <= 8 && l * 2 <= ids.len() {
        let same = (0..ids.len() - l).filter(|&i| ids[i] == ids[i + l]).count();
        let cov = same as f64 / (ids.len() - l) as f64;
        if cov > best_cov + 0.05 {
            best_cov = cov;
            best_l = l;
        }
        l += 1;
    }
    if best_l > 0 && best_cov >= 0.6 {
        // (window, count, first index), in first-seen order
        let mut counts: Vec<(String, usize, usize)> = Vec::new();
        for i in 0..=(ids.len() - best_l) {
            let w = ids[i..i + best_l].join(" ");
            match counts.iter_mut().find(|e| e.0 == w) {
                Some(e) => e.1 += 1,
                None => counts.push((w, 1, i)),
            }
        }
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
        let top_keys: Vec<String> = counts[0].0.split(' ').map(String::from).collect();
        let us: Vec<&ChordUse> = top_keys.iter().map(|x| use_of(x)).collect();
        let nums: Vec<String> = us.iter().map(|u| u.numeral.clone()).collect();
        let rel_nums: Vec<String> = us.iter().map(|u| numeral_in(u.root, u.q, relative.0)).collect();
        let reps = (jround(ids.len() as f64 / best_l as f64) as usize).max(1);
        let mut lp = Loop {
            chords: us.iter().map(|u| u.name.clone()).collect(),
            keys: top_keys.clone(),
            numerals: nums.clone(),
            reps,
            nickname: None,
            about: None,
            relative: None,
            story: us.iter().map(|u| u.role.as_str()).collect::<Vec<_>>().join(" → "),
        };
        let match_in = |plain: &[&str]| -> Option<(&Known, usize)> {
            for kn in KNOWN.iter() {
                let n = kn.seq.len();
                if plain.len() != n {
                    continue;
                }
                for r in 0..n {
                    if kn.seq.iter().enumerate().all(|(i, x)| *x == plain[(i + r) % n]) {
                        return Some((kn, r));
                    }
                }
            }
            None
        };
        let plain_nums: Vec<&str> = nums.iter().map(|n| plain_numeral(n)).collect();
        let plain_rel: Vec<&str> = rel_nums.iter().map(|n| plain_numeral(n)).collect();
        let direct = match_in(&plain_nums);
        let via_rel = if direct.is_some() { None } else { match_in(&plain_rel) };
        let m = direct.or(via_rel);
        if let Some((kn, r)) = m {
            lp.nickname = Some(kn.nickname.into());
            let from = if via_rel.is_some() { &rel_nums[0] } else { &nums[0] };
            lp.about = Some(format!("{}{}", kn.about, if r != 0 { format!("; here it starts from {from}") } else { String::new() }));
        }
        lp.relative = Some(format!(
            "{} in {key_name} is {} in {rel_name}{}.",
            nums.join("–"),
            rel_nums.join("–"),
            match (via_rel, m) {
                (Some(_), Some((kn, _))) => format!(", where it is {}", lower_the(kn.nickname)),
                _ => String::new(),
            }
        ));
        loops.push(lp);
    }

    // ---- strumming: attacks on the beat grid -> the consensus bar pattern, pendulum strokes
    let hits: Vec<_> = tr.strums.as_deref().unwrap_or(&[]).iter().filter(|s| s.a >= 0.05).collect();
    let pos: Vec<f64> = hits.iter().map(|s| beat_position(s.t, beats)).collect();
    let err = |sub: f64| pos.iter().fold(0.0, |e, p| e + (p * sub - jround(p * sub)).abs() / sub) / (pos.len() as f64).max(1.0);
    let swing = pos.len() >= 8 && err(3.0) < err(4.0) * 0.7;
    // a bar counted in eighths: two slots (16ths) per eighth
    let per_beat = if grid.beat_unit == 8 {
        2
    } else if swing {
        3
    } else {
        4
    };
    // bar -> slot strengths, bars in first-hit order
    let mut bar_slots: Vec<(i64, Vec<f64>)> = Vec::new();
    for (i, s) in hits.iter().enumerate() {
        let q = jround(pos[i] * per_beat as f64) / per_beat as f64;
        if (q - pos[i]).abs() > 0.3 / per_beat as f64 {
            continue;
        }
        let rel = q - grid.downbeat as f64;
        let bar = (rel / bpb as f64 + 1e-6).floor() as i64;
        let slot = jround((rel - bar as f64 * bpb as f64) * per_beat as f64) as i64;
        if bar < 0 {
            continue;
        }
        let at = match bar_slots.iter().position(|e| e.0 == bar) {
            Some(at) => at,
            None => {
                bar_slots.push((bar, vec![0.0; bpb * per_beat]));
                bar_slots.len() - 1
            }
        };
        let arr = &mut bar_slots[at].1;
        let k = slot.rem_euclid(arr.len() as i64) as usize;
        arr[k] = arr[k].max(s.a);
    }
    let full: Vec<&Vec<f64>> = bar_slots.iter().map(|e| &e.1).filter(|arr| arr.iter().filter(|v| **v > 0.0).count() >= 2).collect();
    let all_hits: Vec<usize> = full.iter().flat_map(|a| a.iter().enumerate().filter(|(_, v)| **v > 0.0).map(|(i, _)| i)).collect();
    let eighths = !swing && !all_hits.is_empty() && all_hits.iter().filter(|i| *i % 2 == 0).count() as f64 / all_hits.len() as f64 >= 0.85;
    let step = if eighths { 2 } else { 1 };
    let slots_per_beat = per_beat / step;
    let reduced: Vec<Vec<f64>> =
        full.iter().map(|arr| arr.iter().enumerate().filter(|(i, _)| i % step == 0).map(|(_, v)| *v).collect()).collect();
    let count_word = |i: usize| -> String {
        if i.is_multiple_of(slots_per_beat) {
            return (i / slots_per_beat + 1).to_string();
        }
        let w: &[&str] = match slots_per_beat {
            2 => &["", "&"],
            3 => &["", "trip", "let"],
            _ => &["", "e", "&", "a"],
        };
        w.get(i % slots_per_beat).copied().unwrap_or("").to_string()
    };
    let to_pattern = |key: &str, bars: &[Vec<f64>]| -> StrumPattern {
        let kx: Vec<bool> = key.chars().map(|c| c == 'x').collect();
        let n = kx.len();
        let close: Vec<&Vec<f64>> = bars
            .iter()
            .filter(|r| r.iter().enumerate().filter(|(i, v)| (**v > 0.0) != kx.get(*i).copied().unwrap_or(false)).count() <= 1)
            .collect();
        let acc: Vec<f64> = (0..n)
            .map(|i| {
                let vs: Vec<f64> = close.iter().map(|r| r.get(i).copied().unwrap_or(0.0)).filter(|v| *v > 0.0).collect();
                if vs.is_empty() { 0.0 } else { fixed(vs.iter().fold(0.0, |x, y| x + y) / vs.len() as f64, 2) }
            })
            .collect();
        let top = acc.iter().copied().fold(1e-9, f64::max);
        let (name, about) = if slots_per_beat == 2 && bpb == 4 {
            known_strum(key).map_or((None, None), |(n, a)| (Some(n.to_string()), Some(a.to_string())))
        } else {
            (None, None)
        };
        StrumPattern {
            slots: kx
                .iter()
                .enumerate()
                .map(|(i, x)| {
                    if !x {
                        return String::new();
                    }
                    let down = if slots_per_beat == 3 { i % 3 == 0 } else { i % 2 == 0 };
                    (if down { "D" } else { "U" }).to_string()
                })
                .collect(),
            per_beat: slots_per_beat,
            count: (0..n).map(count_word).collect(),
            bars: close.len(),
            share: fixed(close.len() as f64 / (bars.len() as f64).max(1.0), 2),
            accents: acc.iter().map(|v| fixed(v / top, 2)).collect(),
            name,
            about,
        }
    };
    let mut strum: Vec<StrumPattern> = Vec::new();
    let pattern_of = |r: &Vec<f64>| r.iter().map(|v| if *v > 0.0 { 'x' } else { '.' }).collect::<String>();
    if reduced.len() >= 2 {
        // consensus: a slot belongs to the pattern when at least half the bars strike it
        let n = reduced[0].len();
        let cons: String = (0..n)
            .map(|i| {
                if reduced.iter().filter(|r| r.get(i).copied().unwrap_or(0.0) > 0.0).count() as f64 / reduced.len() as f64 >= 0.5 {
                    'x'
                } else {
                    '.'
                }
            })
            .collect();
        if cons.contains('x') {
            strum.push(to_pattern(&cons, &reduced));
        }
        // a second, exact pattern that several bars share (a variation, e.g. the bar before a change)
        let mut exact: Vec<(String, usize)> = Vec::new();
        for r in &reduced {
            let k2 = pattern_of(r);
            match exact.iter_mut().find(|e| e.0 == k2) {
                Some(e) => e.1 += 1,
                None => exact.push((k2, 1)),
            }
        }
        let cons_chars: Vec<char> = cons.chars().collect();
        let mut alts: Vec<&(String, usize)> = exact
            .iter()
            .filter(|(k2, c)| {
                *c >= 2 && *k2 != cons && k2.chars().enumerate().filter(|(i, ch)| Some(ch) != cons_chars.get(*i)).count() >= 2
            })
            .collect();
        alts.sort_by_key(|x| std::cmp::Reverse(x.1));
        if let Some(alt) = alts.first() {
            strum.push(to_pattern(&alt.0, &reduced));
        }
    } else if reduced.len() == 1 {
        strum.push(to_pattern(&pattern_of(&reduced[0]), &reduced));
    }

    // ---- capo: the fret that turns the most barre chords into open shapes
    let mut capo: Option<Capo> = None;
    let cost = |c: i32| {
        vocab.iter().fold(0.0, |s, u| {
            let sh = chord_shape(u.root - c, u.q, &tuning);
            s + u.share * sh.as_ref().map_or(4.0, |sh| shape_difficulty(sh) as f64)
        })
    };
    if tuning.strings.len() == 6 && !vocab.is_empty() {
        let base = cost(0);
        let (mut best, mut best_cost) = (0, base);
        for c in 1..=7 {
            let v = cost(c);
            if v < best_cost - 1e-9 {
                best_cost = v;
                best = c;
            }
        }
        if best != 0 && (base - best_cost) / base >= 0.25 {
            let order: Vec<&ChordUse> = match loops.first() {
                Some(l0) => l0.keys.iter().map(|x| use_of(x)).chain(vocab.iter().filter(|u| !l0.keys.contains(&u.key))).collect(),
                None => vocab.iter().collect(),
            };
            capo = Some(Capo {
                fret: best,
                saving: fixed((base - best_cost) / base, 2),
                shapes: order
                    .iter()
                    .map(|u| CapoShape {
                        name: u.name.clone(),
                        shape: format!(
                            "{}{}",
                            (if flats { FLAT_NAMES } else { SHARP_NAMES })[(u.root - best + 12).rem_euclid(12) as usize],
                            chord_type(u.q).map_or("", |t| t.suffix)
                        ),
                    })
                    .collect(),
            });
        }
    }

    // ---- chord changes worth drilling
    let mut pair_count: Vec<(String, String, usize)> = Vec::new();
    for i in 1..seq.len() {
        let a = key_of(seq[i - 1].root, seq[i - 1].q);
        let b = key_of(seq[i].root, seq[i].q);
        if a != b {
            match pair_count.iter_mut().find(|e| e.0 == a && e.1 == b) {
                Some(e) => e.2 += 1,
                None => pair_count.push((a, b, 1)),
            }
        }
    }
    const LABELS: [&str; 6] = ["6th", "5th", "4th", "3rd", "2nd", "1st"];
    let mut changes: Vec<ChangeDrill> = pair_count
        .iter()
        .map(|(ka, kb, times)| {
            let (a, b) = (use_of(ka), use_of(kb));
            let c = match (&a.shape, &b.shape) {
                (Some(sa), Some(sb)) => change_cost(sa, sb),
                _ => 6.0,
            };
            let mut anchor: Option<String> = None;
            if let (Some(sa), Some(sb)) = (&a.shape, &b.shape) {
                for s in 0..6 {
                    let (fa, fb) = (sa.frets[s], sb.frets[s]);
                    let (ga, gb) = (sa.fingers[s], sb.fingers[s]);
                    if fa.is_some_and(|f| f != 0) && fa == fb && ga.is_some_and(|g| g != 0) && ga == gb {
                        anchor = Some(format!("finger {} stays on the {} string, fret {}", ga.unwrap_or(0), LABELS[s], fa.unwrap_or(0)));
                        break;
                    }
                }
            }
            let same = match (&a.shape, &b.shape) {
                (Some(sa), Some(sb)) => sa.form == sb.form && sa.form != "open",
                _ => false,
            };
            let shift = if same {
                let lo = |s: &Shape| s.frets.iter().flatten().copied().min().unwrap_or(0);
                lo(b.shape.as_ref().expect("same implies shapes")) - lo(a.shape.as_ref().expect("same implies shapes"))
            } else {
                0
            };
            let tip = if same && shift != 0 {
                format!(
                    "Same shape, moved {} fret{} {} the neck: keep the hand's shape and slide it.",
                    shift.abs(),
                    if shift.abs() == 1 { "" } else { "s" },
                    if shift > 0 { "up" } else { "down" }
                )
            } else if let Some(an) = &anchor {
                format!("Pivot on the anchor: {an}; move the other fingers together as one shape.")
            } else {
                "Lift all fingers together, picture the target shape, and land them at the same time, bass string first.".to_string()
            };
            ChangeDrill { from: a.name.clone(), to: b.name.clone(), times: *times, cost: fixed(c, 1), anchor, tip }
        })
        .collect();
    changes.sort_by(|x, y| {
        let ky = y.cost * (y.times as f64).sqrt();
        let kx = x.cost * (x.times as f64).sqrt();
        ky.partial_cmp(&kx).unwrap_or(std::cmp::Ordering::Equal)
    });

    let bpm = jround(grid.bpm);
    let mut drills: Vec<String> = Vec::new();
    for ch in changes.iter().take(3) {
        drills.push(format!(
            "One-minute changes, {} ⇄ {}: strum each chord once and switch, for 60 seconds. Count the clean changes and try to beat yesterday's number. {}",
            ch.from, ch.to, ch.tip
        ));
    }
    if !strum.is_empty() {
        drills.push(format!(
            "Strum the pattern on muted strings (fretting hand resting on them) at {} BPM, saying it out loud. The hand swings down and up on every {} and only touches the strings on the marked strokes.",
            num(jround(bpm * 0.6).max(50.0)),
            match slots_per_beat {
                2 => "eighth",
                3 => "triplet",
                _ => "sixteenth",
            }
        ));
    }
    for u in vocab.iter().filter(|u| u.difficulty >= 3).take(2) {
        drills.push(format!(
            "Barre check for {}: fret it, then pick each string slowly. For any dead string, roll the index finger slightly onto its bony edge and bring the thumb lower behind the neck.{}",
            u.name,
            u.easy.as_ref().map(|e| format!(" Until it rings, play {} instead.", e[0].label)).unwrap_or_default()
        ));
    }
    drills.push(format!(
        "Play along with the chord synth at {} → {} → {} BPM. Move up only after two clean passes.",
        num(jround(bpm * 0.7)),
        num(jround(bpm * 0.85)),
        num(bpm)
    ));

    // ---- mnemonics
    let mut mnemonics: Vec<Mnemonic> = Vec::new();
    if let Some(l0) = loops.first() {
        mnemonics.push(Mnemonic::new(MnemonicKind::Story, "Story of the loop", &l0.story));
        mnemonics.push(Mnemonic::new(MnemonicKind::Chant, "Say the numbers", &l0.numerals.join(" – ")));
    }
    if let Some(s) = strum.first() {
        let words: Vec<&str> = s
            .slots
            .iter()
            .map(|x| {
                if x == "D" {
                    "Down"
                } else if x == "U" {
                    "up"
                } else {
                    "·"
                }
            })
            .collect();
        let label = match &s.name {
            Some(n) => format!("Say the strum ({})", lower_the(n)),
            None => "Say the strum".into(),
        };
        mnemonics.push(Mnemonic::new(MnemonicKind::Rhythm, &label, &say_strum(&words)));
        let counted: Vec<String> =
            s.count.iter().enumerate().map(|(i, c)| if s.slots[i].is_empty() { format!("({c})") } else { c.clone() }).collect();
        mnemonics.push(Mnemonic::new(MnemonicKind::Rhythm, "Count it", &counted.join(" ")));
    }
    for u in &vocab {
        let Some(sh) = &u.shape else { continue };
        if sh.form == "open" {
            continue;
        }
        let fret = sh.frets.iter().flatten().copied().filter(|f| *f > 0).min();
        let fret_s = fret.map_or("Infinity".to_string(), |f| f.to_string());
        let open = if sh.form.starts_with("E-form") {
            "E"
        } else if sh.form.starts_with("A-form") {
            "A"
        } else {
            ""
        };
        let qs = chord_type(u.q).map_or("", |t| t.suffix);
        if !open.is_empty() {
            mnemonics.push(Mnemonic::new(
                MnemonicKind::Shape,
                &format!("{} shape", u.name),
                &format!("{} is the open {open}{qs} shape slid up to fret {fret_s}, with the index finger as the nut.", u.name),
            ));
        } else if sh.form.starts_with("power") {
            mnemonics.push(Mnemonic::new(
                MnemonicKind::Shape,
                &format!("{} shape", u.name),
                &format!(
                    "{}: root on the {} string at fret {fret_s}, then two frets up on the next two strings. Every power chord is this same three-finger box.",
                    u.name,
                    if sh.form.contains("6th") { "6th" } else { "5th" }
                ),
            ));
        }
        if mnemonics.len() >= 8 {
            break;
        }
    }
    if tuning.id == "eb" {
        mnemonics.push(Mnemonic::new(
            MnemonicKind::Shape,
            "Half-step-down tuning",
            "Shapes are named for standard tuning: tune down a half step and play them as written to sound like the record.",
        ));
    }

    // ---- how much to trust the chart: confidence, and whether the vocabulary is song-sized
    let conf_w = played.iter().fold(0.0, |a, c| a + c.conf * c.d) / total;
    let per_min = vocab.len() as f64 / (total / 60.0).max(0.5);
    let clarity = fixed((conf_w - (vocab.len() as f64 - 8.0).max(0.0) * 0.04 - (per_min - 16.0).max(0.0) * 0.01).clamp(0.0, 1.0), 2);

    // ---- overview
    let mut overview: Vec<String> = Vec::new();
    if clarity < 0.5 || vocab.len() > 12 {
        overview.push(format!(
            "The harmony is hard to hear in this stretch ({} different chords found; a lead part or busy mix may be covering the rhythm guitar). Treat the chart as a rough guide and try trimming to a verse, chorus or riff where the chords are clear.",
            vocab.len()
        ));
    }
    overview.push(format!(
        "Key: {key_name}. {} chord{}: {}.",
        vocab.len(),
        if vocab.len() == 1 { "" } else { "s" },
        vocab.iter().map(|u| format!("{} ({})", u.name, u.numeral)).collect::<Vec<_>>().join(", ")
    ));
    if let Some(l) = loops.first() {
        overview.push(format!(
            "Main loop: {} ({}), about {} times{}.",
            l.chords.join(" – "),
            l.numerals.join(" – "),
            l.reps,
            match (&l.nickname, &l.about) {
                (Some(n), Some(a)) => format!(". {n}: {a}"),
                _ => String::new(),
            }
        ));
        if let Some(rel) = &l.relative {
            overview.push(format!(
                "Same chords, other view: {rel} Relative keys share every chord; the one the song keeps landing on is home."
            ));
        }
    }
    if lines.len() > 1 {
        overview.push(format!("Form in four-bar lines: {form}. Lines with the same letter are the same chords."));
    }
    let barres: Vec<&ChordUse> = vocab.iter().filter(|u| u.difficulty >= 3).collect();
    if !barres.is_empty() {
        let subs: Vec<String> = barres
            .iter()
            .filter_map(|u| {
                u.easy.as_ref().map(|e| format!("{} → {}", u.name, e.iter().map(|x| x.label.as_str()).collect::<Vec<_>>().join(" or ")))
            })
            .collect();
        overview.push(format!(
            "Barre chords: {}.{}{}",
            barres.iter().map(|u| u.name.as_str()).collect::<Vec<_>>().join(", "),
            if subs.is_empty() { String::new() } else { format!(" Smaller stand-ins: {}.", subs.join("; ")) },
            capo.as_ref()
                .map(|c| format!(
                    " Or put a capo on fret {} and play {} shapes.",
                    c.fret,
                    c.shapes.iter().map(|s| s.shape.as_str()).collect::<Vec<_>>().join(" – ")
                ))
                .unwrap_or_default()
        ));
    } else {
        overview.push("Every chord here has an open or power-chord shape.".into());
    }
    if let Some(s0) = strum.first() {
        overview.push(format!(
            "Strumming: {} at about {} BPM{}. The pattern is a starting point taken from the track's attacks: trust your ear over it.",
            if swing {
                "a swung (shuffle) feel"
            } else if eighths {
                "an eighth-note feel"
            } else {
                "a sixteenth-note feel"
            },
            num(bpm),
            match (&s0.name, &s0.about) {
                (Some(n), Some(a)) => format!(", close to {}: {a}", lower_the(n)),
                _ => String::new(),
            }
        ));
    }
    if tuning.id == "eb" {
        overview.push("The record is tuned a half step down: shapes are named as you finger them in that tuning.".into());
    }
    if k.confidence < 0.35 {
        overview.push("The key is ambiguous here: the numerals are a best guess.".into());
    }

    changes.truncate(6);
    ChordLesson {
        key: KeyInfo { tonic, quality, name: key_name, confidence: k.confidence, flats },
        relative: RelativeKey { tonic: relative.0, quality: relative.1, name: rel_name },
        tuning,
        grid,
        vocab,
        bars,
        lines,
        form,
        loops,
        strum,
        capo,
        changes,
        drills,
        mnemonics,
        overview,
        feel: if swing { Feel::Swing } else { Feel::Straight },
        clarity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numerals_and_strum_words() {
        assert_eq!(plain_numeral("Imaj7"), "I");
        assert_eq!(plain_numeral("V7"), "V");
        assert_eq!(plain_numeral("♭VII"), "♭VII");
        assert_eq!(numeral_in(9, ChordQuality::Min, 0), "vi");
        assert_eq!(numeral_in(10, ChordQuality::Maj, 0), "♭VII");
        assert_eq!(say_strum(&["Down", "·", "Down", "up", "·", "up", "Down", "·"]), "Down (miss) Down up (miss) up Down (miss)");
    }
}
