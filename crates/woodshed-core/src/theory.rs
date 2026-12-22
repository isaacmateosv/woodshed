//! Music theory: spelling, the scale library, key finding, scale fitting, interval facts.

use serde::{Deserialize, Serialize};

use crate::js::{fixed, jround};
use crate::types::Note;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Major,
    Minor,
}

impl Quality {
    pub fn as_str(self) -> &'static str {
        match self {
            Quality::Major => "major",
            Quality::Minor => "minor",
        }
    }
}

pub const LETTERS: [&str; 7] = ["C", "D", "E", "F", "G", "A", "B"];
const NATURAL: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

fn acc_str(acc: i32) -> &'static str {
    match acc {
        -2 => "𝄫",
        -1 => "♭",
        1 => "♯",
        2 => "𝄪",
        _ => "",
    }
}

pub const SHARP_NAMES: [&str; 12] = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
pub const FLAT_NAMES: [&str; 12] = ["C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B"];

/// Pitch class of a (possibly fractional) MIDI pitch, rounding as `Math.round` does.
#[inline]
pub fn pc(p: f64) -> usize {
    (((jround(p) as i64 % 12) + 12) % 12) as usize
}

/// Pitch class of an integer pitch.
#[inline]
pub fn pci(p: i32) -> usize {
    p.rem_euclid(12) as usize
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spelling {
    pub letter: usize,
    pub acc: i32,
}

/// Preferred tonic spelling (letter index + accidental) for a pitch class and quality.
pub fn tonic_spelling(tonic: usize, quality: Quality) -> Spelling {
    const MAJOR: [(usize, i32); 12] = [(0, 0), (1, -1), (1, 0), (2, -1), (2, 0), (3, 0), (3, 1), (4, 0), (5, -1), (5, 0), (6, -1), (6, 0)];
    const MINOR: [(usize, i32); 12] = [(0, 0), (0, 1), (1, 0), (2, -1), (2, 0), (3, 0), (3, 1), (4, 0), (4, 1), (5, 0), (6, -1), (6, 0)];
    let (letter, acc) = if quality == Quality::Major { MAJOR[tonic % 12] } else { MINOR[tonic % 12] };
    Spelling { letter, acc }
}

/// Whether chromatic names in this key read better with flats (follows the tonic's own spelling).
pub fn prefers_flats(tonic: usize, quality: Quality) -> bool {
    let s = tonic_spelling(tonic, quality);
    s.acc < 0 || (s.acc == 0 && if quality == Quality::Minor { [0, 2, 5, 7].contains(&tonic) } else { tonic == 5 })
}

pub fn tonic_name(tonic: usize, quality: Quality) -> String {
    let s = tonic_spelling(tonic, quality);
    format!("{}{}", LETTERS[s.letter], acc_str(s.acc))
}

// degree names by semitone above the tonic, with the letter step they imply
const DEGREES: [&str; 12] = ["1", "♭2", "2", "♭3", "3", "4", "♭5", "5", "♭6", "6", "♭7", "7"];
const DEGREE_STEP: [usize; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];

pub fn degree_name(semis: i32, _quality: Quality, lydian: bool) -> &'static str {
    let s = semis.rem_euclid(12) as usize;
    if s == 6 && lydian {
        return "♯4";
    }
    DEGREES[s]
}

/// Spell a pitch relative to a key so letters follow the degree (E♭ minor -> G♭, not F♯).
pub fn spell(p: f64, tonic: usize, quality: Quality, with_octave: bool, lydian: bool) -> String {
    let ppc = pc(p) as i32;
    let semis = (ppc - tonic as i32 + 12).rem_euclid(12) as usize;
    let ts = tonic_spelling(tonic, quality);
    let mut step = DEGREE_STEP[semis];
    if semis == 6 && lydian {
        step = 3;
    }
    let letter = (ts.letter + step) % 7;
    let mut acc = ppc - NATURAL[letter];
    if acc > 6 {
        acc -= 12;
    }
    if acc < -6 {
        acc += 12;
    }
    let rp = jround(p) as i64;
    if acc.abs() > 1 {
        // avoid double accidentals (the ♭5 of E♭ reads better as A than B𝄫)
        let flats = ts.acc < 0 || (quality == Quality::Minor && [0, 2, 5, 7].contains(&tonic));
        let simple = if flats { FLAT_NAMES[ppc as usize] } else { SHARP_NAMES[ppc as usize] };
        if !with_octave {
            return simple.to_string();
        }
        return format!("{simple}{}", rp.div_euclid(12) - 1);
    }
    let name = format!("{}{}", LETTERS[letter], acc_str(acc));
    if !with_octave {
        return name;
    }
    // octave follows the letter (B♯3 is the same key as C4)
    let octave = (rp - acc as i64).div_euclid(12) - 1;
    format!("{name}{octave}")
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleDef {
    pub id: &'static str,
    pub name: &'static str,
    pub short: &'static str,
    pub steps: &'static [i32],
    pub quality: Quality,
    pub mood: &'static str,
}

const fn sd(
    id: &'static str,
    name: &'static str,
    short: &'static str,
    steps: &'static [i32],
    quality: Quality,
    mood: &'static str,
) -> ScaleDef {
    ScaleDef { id, name, short, steps, quality, mood }
}

pub const SCALES: [ScaleDef; 13] = [
    sd(
        "minpent",
        "minor pentatonic",
        "minor pent.",
        &[0, 3, 5, 7, 10],
        Quality::Minor,
        "the rock and blues workhorse: no wrong notes, tough and vocal",
    ),
    sd(
        "blues",
        "blues scale",
        "blues",
        &[0, 3, 5, 6, 7, 10],
        Quality::Minor,
        "minor pentatonic plus the ♭5 \"blue note\", which adds a wink of tension",
    ),
    sd(
        "minhex",
        "minor hexatonic",
        "minor hexatonic",
        &[0, 2, 3, 5, 7, 10],
        Quality::Minor,
        "minor pentatonic plus the 2: smoother, more melodic, still ambiguous between Dorian and Aeolian",
    ),
    sd(
        "aeolian",
        "natural minor (Aeolian)",
        "natural minor",
        &[0, 2, 3, 5, 7, 8, 10],
        Quality::Minor,
        "dark and dramatic because of the ♭6",
    ),
    sd("dorian", "Dorian mode", "Dorian", &[0, 2, 3, 5, 7, 9, 10], Quality::Minor, "minor with a hopeful glow, because of the natural 6"),
    sd("phrygian", "Phrygian mode", "Phrygian", &[0, 1, 3, 5, 7, 8, 10], Quality::Minor, "Spanish and metal menace, because of the ♭2"),
    sd(
        "harmminor",
        "harmonic minor",
        "harmonic minor",
        &[0, 2, 3, 5, 7, 8, 11],
        Quality::Minor,
        "neo-classical drama: the ♭6 to 7 gap sounds exotic",
    ),
    sd("majpent", "major pentatonic", "major pent.", &[0, 2, 4, 7, 9], Quality::Major, "sweet, open and country-ish"),
    sd(
        "majblues",
        "major blues scale",
        "major blues",
        &[0, 2, 3, 4, 7, 9],
        Quality::Major,
        "major pentatonic with the ♭3 slipping into the 3: Southern rock in one move",
    ),
    sd("ionian", "major scale (Ionian)", "major", &[0, 2, 4, 5, 7, 9, 11], Quality::Major, "bright and resolved"),
    sd(
        "mixolydian",
        "Mixolydian mode",
        "Mixolydian",
        &[0, 2, 4, 5, 7, 9, 10],
        Quality::Major,
        "major with a bluesy ♭7: the classic rock sound",
    ),
    sd("lydian", "Lydian mode", "Lydian", &[0, 2, 4, 6, 7, 9, 11], Quality::Major, "dreamy and floating, because of the ♯4"),
    sd(
        "phrygdom",
        "Phrygian dominant",
        "Phrygian dominant",
        &[0, 1, 4, 5, 7, 8, 10],
        Quality::Major,
        "snake-charmer heat: major 3rd with a ♭2",
    ),
];

pub fn scale_by_id(id: &str) -> &'static ScaleDef {
    SCALES.iter().find(|s| s.id == id).unwrap_or(&SCALES[0])
}

// Krumhansl–Kessler key profiles
const KK_MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const KK_MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

fn corr(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let ma = a.iter().fold(0.0, |x, y| x + y) / n;
    let mb = b.iter().fold(0.0, |x, y| x + y) / n;
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for i in 0..a.len() {
        num += (a[i] - ma) * (b[i] - mb);
        da += (a[i] - ma).powi(2);
        db += (b[i] - mb).powi(2);
    }
    if da != 0.0 && db != 0.0 { num / (da * db).sqrt() } else { 0.0 }
}

/// Duration-weighted pitch-class histogram. Notes that end phrases, ring long or carry vibrato
/// weigh more: they are where the ear decides where "home" is. Bent notes count at the pitch heard.
pub fn pc_histogram(notes: &[Note], phrase_ends: &std::collections::HashSet<usize>) -> Vec<f64> {
    let mut h = [0.0f64; 12];
    for (i, n) in notes.iter().enumerate() {
        let mut w = n.d.min(1.2) * (0.5 + n.conf * 0.5);
        if phrase_ends.contains(&i) {
            w *= 1.6;
        }
        if n.vib.is_some() {
            w *= 1.3;
        }
        if let Some(b) = n.bent() {
            let held = if n.release { 0.5 } else { 0.75 };
            h[pc(n.p as f64 + b)] += w * held;
            h[pci(n.p)] += w * (1.0 - held);
        } else {
            h[pci(n.p)] += w;
        }
    }
    let s = h.iter().fold(0.0, |x, y| x + y);
    let s = if s != 0.0 { s } else { 1.0 };
    h.iter().map(|v| v / s).collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScaleFit {
    pub id: String,
    pub name: String,
    /// pitch class
    pub root: usize,
    /// 0..1 duration-weighted share of notes inside the scale
    pub coverage: f64,
    /// pitch classes used but not in the scale
    pub outside: Vec<usize>,
}

pub fn fit_scale(hist: &[f64], root: usize, scale: &ScaleDef) -> ScaleFit {
    let set: Vec<usize> = scale.steps.iter().map(|s| (root + *s as usize) % 12).collect();
    let mut cov = 0.0;
    let mut outside = Vec::new();
    for (i, h) in hist.iter().enumerate().take(12) {
        if set.contains(&i) {
            cov += h;
        } else if *h > 0.004 {
            outside.push(i);
        }
    }
    ScaleFit { id: scale.id.into(), name: scale.name.into(), root, coverage: fixed(cov, 3), outside }
}

/// Best scale on a given root: coverage first, then the simplest scale that explains the notes.
pub fn best_scale(hist: &[f64], root: usize, quality: Quality, prefer: Option<&str>) -> ScaleFit {
    let mut best: Option<ScaleFit> = None;
    let mut best_score = f64::NEG_INFINITY;
    for sc in SCALES.iter() {
        let f = fit_scale(hist, root, sc);
        // unused scale tones make a scale a less specific explanation
        let used = sc.steps.iter().filter(|s| hist[(root + **s as usize) % 12] > 0.01).count();
        let unused = sc.steps.len() - used;
        let mut score = f.coverage - 0.012 * sc.steps.len() as f64 - 0.02 * unused as f64;
        if sc.quality != quality {
            score -= 0.08;
        }
        if prefer == Some(sc.id) {
            score += 0.025;
        }
        if score > best_score {
            best_score = score;
            best = Some(f);
        }
    }
    best.expect("scale library is not empty")
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KeyCandidate {
    pub tonic: usize,
    pub quality: Quality,
    pub score: f64,
}

/// All 24 keys ranked by how well a pitch-class histogram fits their profile (Krumhansl–Kessler).
pub fn key_scores(hist: &[f64]) -> Vec<KeyCandidate> {
    let mut cands = Vec::with_capacity(24);
    for t in 0..12usize {
        let rot = |prof: &[f64; 12]| -> Vec<f64> { (0..12).map(|i| prof[(i + 12 - t) % 12]).collect() };
        cands.push(KeyCandidate { tonic: t, quality: Quality::Major, score: corr(hist, &rot(&KK_MAJOR)) });
        cands.push(KeyCandidate { tonic: t, quality: Quality::Minor, score: corr(hist, &rot(&KK_MINOR)) });
    }
    cands.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    cands
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyResult {
    pub tonic: usize,
    pub quality: Quality,
    pub confidence: f64,
    /// the scale that best explains the whole line
    pub home: ScaleFit,
    pub alternatives: Vec<KeyCandidate>,
    /// 12, duration-weighted share
    pub pc_weights: Vec<f64>,
    /// spell with flats
    pub flats: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeyOverride {
    pub tonic: Option<usize>,
    pub mode: Option<String>,
    pub quality: Option<Quality>,
}

pub fn find_key(notes: &[Note], phrase_ends: &std::collections::HashSet<usize>, over: Option<&KeyOverride>) -> KeyResult {
    let hist = pc_histogram(notes, phrase_ends);
    let cands = key_scores(&hist);
    let (mut tonic, mut quality) = (cands[0].tonic, cands[0].quality);
    let mode = over.and_then(|o| o.mode.as_deref()).filter(|m| !m.is_empty());
    if let Some(t) = over.and_then(|o| o.tonic) {
        tonic = t;
        quality = match mode {
            Some(m) => scale_by_id(m).quality,
            None => over.and_then(|o| o.quality).unwrap_or_else(|| cands.iter().find(|c| c.tonic == tonic).map_or(quality, |c| c.quality)),
        };
    }
    let home = match mode {
        Some(m) => fit_scale(&hist, tonic, scale_by_id(m)),
        None => best_scale(&hist, tonic, quality, None),
    };
    let top = cands[0].score;
    let second = cands.iter().find(|c| !(c.tonic == cands[0].tonic && c.quality == cands[0].quality)).map_or(top, |c| c.score);
    let confidence = ((top - second) * 4.0 + top * 0.5).clamp(0.0, 1.0);
    KeyResult {
        tonic,
        quality,
        confidence: fixed(confidence, 2),
        home,
        alternatives: cands[1..4].iter().map(|c| KeyCandidate { score: fixed(c.score, 3), ..*c }).collect(),
        pc_weights: hist.iter().map(|v| fixed(*v, 4)).collect(),
        flats: prefers_flats(tonic, quality),
    }
}

// ---- intervals: names, song cues, fretboard geometry ----

pub const INTERVAL_NAMES: [&str; 13] = [
    "unison",
    "minor 2nd",
    "major 2nd",
    "minor 3rd",
    "major 3rd",
    "perfect 4th",
    "tritone",
    "perfect 5th",
    "minor 6th",
    "major 6th",
    "minor 7th",
    "major 7th",
    "octave",
];

/// Widely used ear-training cues (opening intervals of well-known tunes): (rising, falling).
pub fn interval_song(semis: usize) -> (Option<&'static str>, Option<&'static str>) {
    match semis {
        1 => (Some("the \"Jaws\" theme"), Some("the start of \"Für Elise\"")),
        2 => (Some("\"Happy Birthday\" (Hap-py BIRTH-)"), Some("\"Mary Had a Little Lamb\"")),
        3 => (Some("\"Greensleeves\" (A-LAS)"), Some("\"Hey Jude\" (HEY-JUDE)")),
        4 => (Some("\"When the Saints Go Marching In\" (Oh WHEN)"), Some("\"Swing Low, Sweet Chariot\"")),
        5 => (Some("\"Here Comes the Bride\" (HERE COMES)"), Some("\"Eine kleine Nachtmusik\" (opening)")),
        6 => (Some("\"Maria\" from West Side Story (Ma-RI-)"), Some("the riff of Black Sabbath's \"Black Sabbath\"")),
        7 => (Some("\"Twinkle Twinkle Little Star\" (twin-kle LIT-)"), Some("\"The Flintstones\" theme (FLINT-STONES)")),
        8 => (Some("the leap in Joplin's \"The Entertainer\" intro"), None),
        9 => (Some("\"My Bonnie Lies Over the Ocean\" (MY BON-)"), Some("\"Nobody Knows the Trouble I've Seen\"")),
        10 => (Some("the original \"Star Trek\" theme"), None),
        12 => (Some("\"Somewhere Over the Rainbow\" (SOME-WHERE)"), Some("\"Willow Weep for Me\"")),
        _ => (None, None),
    }
}

/// How an interval looks on the neck, in the direction it moves (strings tuned in fourths). On a
/// guitar, a move that crosses the G and B strings needs one more fret, because B is a third above G.
pub fn interval_shape(semis: i32, guitar: bool) -> String {
    let s = semis.unsigned_abs() as usize;
    let down = semis < 0;
    if s == 0 {
        return "the same note again".into();
    }
    let frets = |n: usize| format!("{n} fret{}", if n == 1 { "" } else { "s" });
    let along = if s <= 9 { format!("{} {} the same string", frets(s), if down { "down" } else { "up" }) } else { String::new() };
    // [strings crossed, fret change] for a rising interval; a falling one mirrors both
    let a: Option<(i32, i32, Option<&str>)> = match s {
        1 => Some((1, -4, None)),
        2 => Some((1, -3, None)),
        3 => Some((1, -2, None)),
        4 => Some((1, -1, None)),
        5 => Some((1, 0, None)),
        6 => Some((1, 1, None)),
        7 => Some((1, 2, Some("the power-chord shape"))),
        8 => Some((2, -2, None)),
        9 => Some((2, -1, None)),
        10 => Some((2, 0, None)),
        11 => Some((2, 1, None)),
        12 => Some((2, 2, Some("the octave shape"))),
        _ => None,
    };
    let mut across = String::new();
    if let Some((strings, df, note)) = a {
        let f = if down { -df } else { df };
        let fret = if f == 0 {
            "same fret".to_string()
        } else {
            format!("{} {}", frets(f.unsigned_abs() as usize), if f > 0 { "up" } else { "down" })
        };
        let str_ = if strings == 1 {
            format!("the next {} string", if down { "thicker" } else { "thinner" })
        } else {
            format!("skip a string toward the {} side", if down { "thick" } else { "thin" })
        };
        across = format!("{str_}, {fret}{}", note.map(|n| format!(" ({n})")).unwrap_or_default());
    }
    let gb = if guitar && a.is_some() {
        format!(". Across the G and B strings, go one more fret {}", if down { "down" } else { "up" })
    } else {
        String::new()
    };
    let parts: Vec<&str> = [along.as_str(), across.as_str()].into_iter().filter(|p| !p.is_empty()).collect();
    parts.join(", or ") + &gb
}

pub fn with_article(w: &str) -> String {
    let first = w.chars().next().map(|c| c.to_ascii_lowercase());
    format!("{}{w}", if matches!(first, Some('a' | 'e' | 'i' | 'o' | 'u')) { "an " } else { "a " })
}

/// (character name, role) of a scale degree.
pub fn degree_character(degree: &str) -> Option<(&'static str, &'static str)> {
    Some(match degree {
        "1" => ("Home", "total rest, the end of the sentence"),
        "♭2" => ("Shadow", "a dark half step that leans hard on home"),
        "2" => ("Stepping stone", "a passing step, rarely a place to stop"),
        "♭3" => ("Blue sigh", "the minor colour; sad, tough and vocal"),
        "3" => ("Sunshine", "the major colour; bright and settled"),
        "4" => ("Lift", "suspense that wants to fall to the 3 or rise to the 5"),
        "♯4" => ("Float", "the Lydian sparkle"),
        "♭5" => ("Blue wink", "the blue note; pass through it, do not park on it"),
        "5" => ("Pillar", "strong and stable; a safe place to land"),
        "♭6" => ("Dark cloud", "natural-minor drama, wants to fall to the 5"),
        "6" => ("Warm glow", "the Dorian or major-6th brightness"),
        "♭7" => ("Bluesy pull", "the rock-and-blues 7th, pulling up to home"),
        "7" => ("Itch", "the leading tone, a half step below home"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_follows_the_key() {
        assert_eq!(spell(66.0, 3, Quality::Minor, false, false), "G♭"); // E♭ minor: G♭, not F♯
        assert_eq!(spell(66.0, 4, Quality::Minor, false, false), "F♯");
        assert_eq!(spell(60.0, 1, Quality::Minor, true, false), "B♯3"); // C♯ minor's 7
        assert_eq!(tonic_name(3, Quality::Minor), "E♭");
        assert_eq!(tonic_name(8, Quality::Minor), "G♯");
    }

    #[test]
    fn interval_shapes_mirror_direction() {
        assert_eq!(
            interval_shape(8, true),
            "8 frets up the same string, or skip a string toward the thin side, 2 frets down. Across the G and B strings, go one more fret up"
        );
        assert_eq!(interval_shape(-5, false), "5 frets down the same string, or the next thicker string, same fret");
        assert_eq!(interval_shape(0, true), "the same note again");
    }

    #[test]
    fn articles() {
        assert_eq!(with_article("octave"), "an octave");
        assert_eq!(with_article("Minor"), "a Minor");
    }
}
