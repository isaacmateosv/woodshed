//! Fretboard: tunings, fingering optimisation (Viterbi over string/fret candidates), boxes.

use crate::types::{Articulation, Note, Tuning};

pub const FRETS: i32 = 24;

pub fn tunings() -> Vec<Tuning> {
    let t = |id: &str, name: &str, strings: &[i32]| Tuning { id: id.into(), name: name.into(), strings: strings.to_vec() };
    vec![
        t("std", "Standard E", &[40, 45, 50, 55, 59, 64]),
        t("eb", "Half step down (E♭)", &[39, 44, 49, 54, 58, 63]),
        t("d", "Whole step down (D)", &[38, 43, 48, 53, 57, 62]),
        t("dropd", "Drop D", &[38, 45, 50, 55, 59, 64]),
        t("dropc", "Drop C", &[36, 43, 48, 53, 57, 62]),
        t("7std", "7-string, standard B", &[35, 40, 45, 50, 55, 59, 64]),
        t("7dropa", "7-string, drop A", &[33, 40, 45, 50, 55, 59, 64]),
        t("bass", "Bass, standard E", &[28, 33, 38, 43]),
        t("basseb", "Bass, half step down", &[27, 32, 37, 42]),
        t("bass5", "Bass, 5-string", &[23, 28, 33, 38, 43]),
        t("bass6", "Bass, 6-string", &[23, 28, 33, 38, 43, 48]),
    ]
}

pub fn tuning_by_id(id: &str) -> Tuning {
    let all = tunings();
    all.iter().find(|t| t.id == id).cloned().unwrap_or_else(|| all[0].clone())
}

const SHARP_LETTERS: [&str; 12] = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
const FLAT_LETTERS: [&str; 12] = ["C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B"];

/// Tab line labels, high string first (as tab is printed).
pub fn string_labels(t: &Tuning) -> Vec<String> {
    let top = t.strings.len() - 1;
    let flats = t.strings.iter().any(|p| [1, 3, 6, 8, 10].contains(&p.rem_euclid(12)));
    let mut out: Vec<String> = t
        .strings
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let name = if flats { FLAT_LETTERS } else { SHARP_LETTERS }[p.rem_euclid(12) as usize];
            if i == top && t.strings.len() >= 6 && !is_bass(t) { name.to_lowercase() } else { name.to_string() }
        })
        .collect();
    out.reverse();
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Cand {
    s: usize,
    f: i32,
    harm: bool,
}

fn candidates(n: &Note, t: &Tuning) -> Vec<Cand> {
    if n.locked
        && let (Some(s), Some(f)) = (n.string, n.fret)
        && s < t.strings.len()
        && (0..=FRETS).contains(&f)
    {
        return vec![Cand { s, f, harm: n.harm }];
    }
    let mut out = Vec::new();
    let add = |out: &mut Vec<Cand>, p: i32, harm: bool| {
        for (s, o) in t.strings.iter().enumerate() {
            let f = p - o;
            if (0..=FRETS).contains(&f) {
                out.push(Cand { s, f, harm });
            }
        }
    };
    add(&mut out, n.p, false);
    if out.is_empty() {
        let top = t.strings[t.strings.len() - 1] + FRETS;
        if n.p > top {
            for k in [12, 19, 24, 28] {
                add(&mut out, n.p - k, true);
                if !out.is_empty() {
                    break;
                }
            }
        } else {
            // Accommodate sub-octave errors below the lowest string.
            let mut up = 12;
            while out.is_empty() && up <= 48 {
                add(&mut out, n.p + up, false);
                up += 12;
            }
        }
    }
    // A fretting-hand gesture needs a stopped string. Keep the open option only
    // if there is nowhere else to play this pitch.
    if (n.bent().is_some()
        || n.vib.as_ref().is_some_and(|v| v.kind == crate::types::VibKind::Finger)
        || n.slide_in.is_some()
        || n.slide_out.is_some()
        || n.art == Articulation::Tap)
        && out.iter().any(|c| c.f > 0)
    {
        out.retain(|c| c.f > 0);
    }
    if out.is_empty() {
        out.push(Cand { s: 0, f: 0, harm: false });
    }
    out
}

/// A transition no hand can make. Finite, so a transcription with no playable reading at all
/// still gets the least-bad one instead of none.
const IMPOSSIBLE: f64 = 1e4;
/// Two notes heard as tied that cannot be played that way where they have to go. An amplifier
/// smears picked notes together, so this is weak evidence: cheaper than moving the hand.
const BROKEN_LEGATO: f64 = 0.6;
/// The same for a glide, which was measured, and for the pull-off that has to follow a tap.
const BROKEN_GLIDE: f64 = 2.0;
/// Leaving a position at all, and every fret of the way.
const MOVE: (f64, f64) = (0.7, 0.1);

/// One way to play a note: the string and fret, and where the index finger sits (`p`).
#[derive(Debug, Clone, Copy)]
struct HandState {
    c: Cand,
    p: i32,
    finger: u8, // 0 for open strings and taps
}

/// The fretting hand stays put for these: an open string, or a note the picking hand taps.
fn hand_free(n: &Note, c: &Cand) -> bool {
    c.f == 0 || n.art == Articulation::Tap
}

fn states_for(n: &Note, cands: &[Cand], bass: bool) -> Vec<HandState> {
    let mut v = Vec::new();
    for &c in cands {
        if hand_free(n, &c) {
            for p in 1..=FRETS {
                v.push(HandState { c, p, finger: 0 });
            }
        } else {
            // the index finger at p, the note within the hand's reach above it
            for p in (c.f - 6).max(1)..=c.f {
                if c.f - p <= reach(p, bass).1 {
                    v.push(HandState { c, p, finger: finger_for(c.f, p, bass) });
                    // Three notes on a string can need 1-2-4 or 1-3-4. A bend can
                    // also use the ring finger one fret beyond its usual place.
                    if !bass && matches!(c.f - p, 2 | 3) {
                        v.push(HandState { c, p, finger: (c.f - p) as u8 });
                    }
                }
            }
        }
    }
    v
}

/// Whether note `b` can keep the articulation it was heard with, played from `sa` to `sb`.
fn legato_holds(a: &Note, sa: &HandState, b: &Note, sb: &HandState) -> bool {
    if !hand_legato(b) && b.art != Articulation::Slide {
        return true;
    }
    let (x, y) = (sa.c, sb.c);
    if b.t - a.end() >= 0.06 || b.t - a.t < TOGETHER || x.harm || y.harm || x.s != y.s || x.f == y.f {
        return false;
    }
    if b.art == Articulation::Slide {
        // The same finger carries the hand through exactly the distance of the slide.
        return sa.finger != 0 && sa.finger == sb.finger && sb.p - sa.p == y.f - x.f;
    }
    let up = y.f > x.f;
    if (up && b.art == Articulation::Pull) || (!up && b.art == Articulation::Hammer) {
        return false;
    }
    if a.art == Articulation::Tap {
        return !up;
    }
    // The lower finger has to stay behind the upper one. A pull to an open string
    // needs no receiving finger, and an open string can start a hammer.
    x.f == 0 || y.f == 0 || (sa.p == sb.p && sa.finger.cmp(&sb.finger) == x.f.cmp(&y.f))
}

/// Choose string, fret, hand position and finger together. A small cost for reaching
/// away from the index settles the hand inside the search, so a later adjustment
/// cannot break a slide or turn two fingers of a trill into the same finger.
pub fn assign_fingering(notes: &mut [Note], t: &Tuning) {
    if notes.is_empty() {
        return;
    }
    let bass = is_bass(t);
    let comfy_top = max_fret(t);
    let top_s = t.strings.len() as f64 - 1.0;
    let states: Vec<_> = notes.iter().map(|n| states_for(n, &candidates(n, t), bass)).collect();
    // Keep the ring finger and its helpers in the same grip through the
    // notes immediately around a bend. Allow all four fingers for wide runs.
    let near_bend: Vec<_> = notes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            !bass
                && notes[i.saturating_sub(4)..(i + 5).min(notes.len())]
                    .iter()
                    .any(|b| b.bent().is_some() && b.t - n.end() < 0.75 && n.t - b.end() < 0.75)
        })
        .collect();
    let unary = |i: usize, s: &HandState| -> f64 {
        let n = &notes[i];
        let c = s.c;
        let mut u = 0.04 * (c.f - 19).max(0) as f64 + 1.5 * (c.f - comfy_top).max(0) as f64;
        // Bass lines live in the first frets, guitar solos above them.
        if bass {
            u += 0.04 * (c.f - 4).max(0) as f64;
        } else if c.f > 0 {
            u += 0.012 * (c.f - 4).max(0) as f64 + 0.04 * (5 - c.f).max(0) as f64;
        }
        if n.art == Articulation::Tap {
            u += 0.15 * (top_s - c.s as f64);
        }
        if c.f == 0 {
            u += if near_bend[i] { 0.45 } else { 0.3 };
        }
        if c.harm {
            u += 0.3;
        }
        if s.finger != 0 {
            if near_bend[i] && s.finger == 4 && !n.locked {
                u += 0.22;
            }
            let offset = c.f - s.p;
            let normal = reach(s.p, bass).0.min(3);
            u += 0.012 * offset as f64 + 0.24 * (offset - normal).max(0).pow(2) as f64;
            if s.finger != finger_for(c.f, s.p, bass) {
                u += 0.09;
            }
            if n.bent().is_some() && !bass {
                // Leave room for a supporting finger behind a bend.
                u += match s.finger {
                    3 => 0.0,
                    2 => 0.32,
                    4 => 0.48,
                    _ => 0.85,
                };
                // Most guitar sets have three plain treble strings. A wide bend
                // on a wound string takes more force, even with two helpers.
                if c.s + 3 < t.strings.len() {
                    u += 0.6;
                }
                if c.f < 4 {
                    u += 0.35;
                }
            }
        }
        u
    };
    let pair = |a: &Note, sa: &HandState, b: &Note, sb: &HandState| -> f64 {
        let ioi = b.t - a.t;
        let rest = b.t - a.end();
        let shift = (sb.p - sa.p).abs();
        let ds = sa.c.s.abs_diff(sb.c.s) as f64;
        let strings = 0.08 * ds + 0.12 * (ds - 1.0).max(0.0);
        if ioi < TOGETHER {
            if ds == 0.0 || shift != 0 || (sa.finger != 0 && sa.finger == sb.finger && sa.c.f != sb.c.f) {
                return IMPOSSIBLE;
            }
            return strings;
        }
        let connected = legato_holds(a, sa, b, sb);
        let slide = connected && b.art == Articulation::Slide;
        let mut cost = if connected {
            0.0
        } else if b.art == Articulation::Slide || a.art == Articulation::Tap {
            BROKEN_GLIDE
        } else {
            BROKEN_LEGATO
        };
        if b.art == Articulation::Tap || a.art == Articulation::Tap {
            if ds > 0.0 {
                cost += 0.5;
            }
        } else {
            cost += strings;
        }
        if sa.finger != 0 && sb.finger != 0 && rest < 0.15 && !slide {
            if sa.c == sb.c {
                // Re-pick in place, with the same finger.
                if sa.finger != sb.finger {
                    cost += 0.65;
                }
            } else if sa.finger == sb.finger {
                // Rolling to a neighbouring string is easier than dragging a finger
                // to another fret, especially during a fast run.
                // The ring finger may still be pushing a neighbouring string
                // after a bend. Keep the little finger available for that crossing.
                cost += if sa.c.f == sb.c.f && a.bent().is_none() { 0.05 * ds } else { 0.45 };
            } else if shift == 0 && sa.c.f != sb.c.f {
                let span = sa.c.f.abs_diff(sb.c.f);
                let fingers = sa.finger.abs_diff(sb.finger) as u32;
                // Avoid stretching the ring and little fingers apart.
                if span > fingers && sa.finger.min(sb.finger) >= 3 {
                    cost += 0.35;
                }
                if sa.finger.cmp(&sb.finger) != sa.c.f.cmp(&sb.c.f) {
                    cost += 0.8;
                }
            }
        }
        if shift > 0 {
            let travel = shift_time(shift);
            // Crossing a reach boundary up the neck must still be possible from
            // the wider fret spacing at the low end of the move.
            let need = if sa.finger != 0 && sb.finger != 0 { (sa.c.f - sb.c.f).abs() - reach(sa.c.f.min(sb.c.f), bass).1 } else { 0 };
            if !slide && ioi < shift_time(shift.max(need)) {
                return cost + IMPOSSIBLE;
            }
            let mut mv = MOVE.0 + MOVE.1 * shift as f64;
            if slide {
                mv *= 0.3;
            } else if rest > 0.25 {
                mv *= 0.15;
            } else if sa.finger != 0 {
                // Moving during a ringing note means having to cut it short. A rest,
                // open string or tap gives the hand real time to move.
                mv += 0.65 * ((travel - rest.max(0.0)) / ioi).clamp(0.0, 1.0);
            }
            cost += mv;
        }
        cost
    };
    // Viterbi over hand states
    let mut dist: Vec<f64> = states[0].iter().map(|s| unary(0, s)).collect();
    let mut back: Vec<Vec<usize>> = vec![vec![0; states[0].len()]];
    for i in 1..notes.len() {
        let mut nd = Vec::with_capacity(states[i].len());
        let mut bk = Vec::with_capacity(states[i].len());
        for sb in &states[i] {
            let (mut best, mut arg) = (f64::INFINITY, 0usize);
            for (j, sa) in states[i - 1].iter().enumerate() {
                let v = dist[j] + pair(&notes[i - 1], sa, &notes[i], sb);
                if v < best {
                    best = v;
                    arg = j;
                }
            }
            nd.push(best + unary(i, sb));
            bk.push(arg);
        }
        dist = nd;
        back.push(bk);
    }
    let min = dist.iter().copied().fold(f64::INFINITY, f64::min);
    let mut k = dist.iter().position(|v| *v == min).unwrap_or(0);
    let mut path = vec![0usize; notes.len()];
    for i in (0..notes.len()).rev() {
        path[i] = k;
        k = back[i][k];
    }
    for i in 0..notes.len() {
        let s = states[i][path[i]];
        if !notes[i].locked && (hand_legato(&notes[i]) || notes[i].art == Articulation::Slide) {
            if i == 0 || !legato_holds(&notes[i - 1], &states[i - 1][path[i - 1]], &notes[i], &s) {
                notes[i].art = Articulation::Pick;
            } else if notes[i].art == Articulation::Legato {
                notes[i].art = if s.c.f > states[i - 1][path[i - 1]].c.f { Articulation::Hammer } else { Articulation::Pull };
            }
        }
        notes[i].string = Some(s.c.s);
        notes[i].fret = Some(s.c.f);
        notes[i].harm = s.c.harm;
        notes[i].hand = (s.finger != 0).then_some(s.p);
        notes[i].finger = (s.finger != 0).then_some(s.finger);
    }
}

/// Which finger (1 = index .. 4 = little) frets `fret` with the index finger at `hand`: one
/// finger per fret, the little finger taking the stretches. Low on a bass, where the hand spans
/// three frets, the little finger takes the third.
pub fn finger_for(fret: i32, hand: i32, bass: bool) -> u8 {
    match (fret - hand).max(0) {
        2 if bass && reach(hand, bass).0 <= 2 => 4,
        d => (d + 1).min(4) as u8,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoxFit {
    /// 1..5
    pub box_no: usize,
    pub start: i32,
}

/// Minor-pentatonic box (1..5) that holds a set of fretted positions, or None. Box 1 starts on
/// the root on the low string, box 2 on the ♭3, box 3 on the 4, box 4 on the 5, box 5 on the ♭7;
/// each spans about four frets. The box whose window holds most of the notes wins; ties go to the
/// box whose core (start to start + 3) the notes sit in most snugly.
pub fn pentatonic_box(positions: &[(usize, i32)], minor_tonic: usize, t: &Tuning) -> Option<BoxFit> {
    let fretted: Vec<i32> = positions.iter().filter(|p| p.1 > 0).map(|p| p.1).collect();
    if fretted.is_empty() {
        return None;
    }
    let root = (minor_tonic as i32 - t.strings[0]).rem_euclid(12);
    let steps = [0, 3, 5, 7, 10];
    let (mut best, mut best_score, mut best_in) = (None, f64::NEG_INFINITY, 0usize);
    for (i, st) in steps.iter().enumerate() {
        for base in [-12, 0, 12, 24] {
            let start = root + st + base;
            if !(-2..=FRETS).contains(&start) {
                continue;
            }
            let (mut inside, mut off) = (0usize, 0i32);
            for &f in &fretted {
                if f >= start - 1 && f <= start + 4 {
                    inside += 1;
                }
                off += if f < start {
                    start - f
                } else if f > start + 3 {
                    f - start - 3
                } else {
                    0
                };
            }
            let score = (inside as i32 * 10 - off) as f64;
            if score > best_score {
                best_score = score;
                best_in = inside;
                best = Some(BoxFit { box_no: i + 1, start });
            }
        }
    }
    best.filter(|_| best_in as f64 >= 0.6 * fretted.len() as f64)
}

// ------------------------------------------------------------------ what a hand can do

/// A bass: its frets are about a third wider than a guitar's, so the hand covers fewer of them.
/// Told by the top string, not the bottom one: a seven-string guitar goes as low as a five-string
/// bass, but its top string is still a high E.
pub fn is_bass(t: &Tuning) -> bool {
    t.id.starts_with("bass") || t.strings.last().is_some_and(|&p| p < 55)
}

/// The highest fret worth assuming. Most guitars have 21 or 22 frets, most basses 20 or 21:
/// a note placed above that would be unplayable on the instrument in the player's hands.
pub fn max_fret(t: &Tuning) -> i32 {
    if is_bass(t) { 21 } else { 22 }
}

/// How far the fingers reach from the index finger at fret `pos`, in frets:
/// (comfortable, the most any hand can do). Frets narrow going up the neck, so the reach grows.
pub fn reach(pos: i32, bass: bool) -> (i32, i32) {
    match (bass, pos) {
        // one finger per fret over four frets; a fifth only with a real stretch
        (false, ..=4) => (3, 4),
        (false, 5..=11) => (4, 5),
        (false, _) => (5, 6),
        // low on a bass, three frets (index, middle, little finger) is the norm
        (true, ..=5) => (2, 4),
        (true, 6..=11) => (3, 5),
        (true, _) => (4, 6),
    }
}

/// Seconds the fretting hand needs to move `frets` frets along the neck and land.
pub fn shift_time(frets: i32) -> f64 {
    if frets <= 0 { 0.0 } else { 0.05 + 0.012 * frets as f64 }
}

/// Notes that start within this many seconds of each other are played together.
const TOGETHER: f64 = 0.03;

fn hand_legato(n: &Note) -> bool {
    matches!(n.art, Articulation::Hammer | Articulation::Pull | Articulation::Legato)
}

/// Everything about a fingering that no hand could play, in words. Empty when it is playable.
/// Checks: frets the instrument has, two notes at once on one string or beyond one hand's
/// reach, hammer-ons and pull-offs on another string or beyond the reach, slides that change
/// string, and position jumps too far for the time between the notes.
pub fn fingering_problems(notes: &[Note], t: &Tuning) -> Vec<String> {
    let bass = is_bass(t);
    let mut out = Vec::new();
    let mut last_fretted: Option<usize> = None;
    for (i, b) in notes.iter().enumerate() {
        let (Some(sb), Some(fb)) = (b.string, b.fret) else { continue };
        if sb >= t.strings.len() || fb < 0 {
            out.push(format!("note {i} at {:.2} s: outside the fretboard", b.t));
            continue;
        }
        if let Some(pos) = b.hand
            && (pos < 1 || pos > fb || fb - pos > reach(pos, bass).1 || !matches!(b.finger, Some(1..=4)))
        {
            out.push(format!("note {i} at {:.2} s: invalid finger or reach from position {pos}", b.t));
        }
        if fb > FRETS && !b.harm {
            out.push(format!("note {i} at {:.2} s: fret {fb} is past the {FRETS}th", b.t));
        }
        if i > 0
            && let (Some(sa), Some(fa)) = (notes[i - 1].string, notes[i - 1].fret)
        {
            let a = &notes[i - 1];
            let lo = fa.min(fb).max(1);
            let (_, hard) = reach(lo, bass);
            let legato = b.t - (a.t + a.d) < 0.06;
            if b.t - a.t < TOGETHER {
                if sa == sb {
                    out.push(format!("notes {} and {i} at {:.2} s: two notes at once on one string", i - 1, b.t));
                } else if fa > 0 && fb > 0 && (fa - fb).abs() > hard {
                    out.push(format!("notes {} and {i} at {:.2} s: frets {fa} and {fb} at once, beyond one hand", i - 1, b.t));
                }
            } else if hand_legato(b) || b.art == Articulation::Slide {
                if !legato || sa != sb || fa == fb {
                    out.push(format!("note {i} at {:.2} s: {:?} needs a connected change of fret on one string", b.t, b.art));
                } else if b.art == Articulation::Slide {
                    if fa == 0 || fb == 0 || a.finger != b.finger || a.hand.zip(b.hand).is_some_and(|(x, y)| y - x != fb - fa) {
                        out.push(format!("note {i} at {:.2} s: slide loses contact or changes finger", b.t));
                    }
                } else if (b.art == Articulation::Hammer && fb < fa) || (b.art == Articulation::Pull && fb > fa) {
                    out.push(format!("note {i} at {:.2} s: wrong direction for {:?}", b.t, b.art));
                } else if a.art != Articulation::Tap
                    && fa > 0
                    && fb > 0
                    && ((fa - fb).abs() > hard || a.hand != b.hand || a.finger.zip(b.finger).is_some_and(|(x, y)| x.cmp(&y) != fa.cmp(&fb)))
                {
                    out.push(format!(
                        "note {i} at {:.2} s: {:?} from fret {fa} to {fb} needs two fingers in order within reach",
                        b.t, b.art
                    ));
                }
            }
        }
        if fb > 0 && !b.harm && b.art != Articulation::Tap {
            if let Some(k) = last_fretted {
                let a = &notes[k];
                let (fa, fbb) = (a.fret.unwrap_or(0), fb);
                let (_, hard) = reach(fa.min(fbb), bass);
                let shift = a.hand.zip(b.hand).map_or(0, |(x, y)| (x - y).abs());
                let need = shift.max((fa - fbb).abs() - hard);
                let slide = b.art == Articulation::Slide && k + 1 == i;
                if need > 0 && !slide && b.t - a.t < shift_time(need) - 1e-9 {
                    out.push(format!(
                        "note {i} at {:.2} s: the hand must move {need} frets (from fret {fa}) in {:.0} ms",
                        b.t,
                        (b.t - a.t) * 1000.0
                    ));
                }
            }
            last_fretted = Some(i);
        }
    }
    out
}
