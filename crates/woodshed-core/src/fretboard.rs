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
            // below the lowest string: an octave error; the web engine tries one octave, we keep
            // going so a stray very low note cannot leave a note without a place to sit
            let mut up = 12;
            while out.is_empty() && up <= 48 {
                add(&mut out, n.p + up, false);
                up += 12;
            }
        }
    }
    if out.is_empty() {
        out.push(Cand { s: 0, f: 0, harm: false });
    }
    out
}

/// A transition no hand can make. Finite, so a transcription with no playable reading at all
/// still gets the least-bad one instead of none.
const IMPOSSIBLE: f64 = 1e4;
/// A hammer-on, pull-off or slide that cannot be played as one where the notes have to go.
const BROKEN_LEGATO: f64 = 8.0;

/// One way to play a note: the string and fret, and where the index finger sits (`p`).
#[derive(Debug, Clone, Copy)]
struct HandState {
    c: Cand,
    p: i32,
}

/// The fretting hand stays put for these: an open string, or a note the picking hand taps.
fn hand_free(n: &Note, c: &Cand) -> bool {
    c.f == 0 || n.art == Articulation::Tap
}

fn states_for(n: &Note, cands: &[Cand], bass: bool) -> Vec<HandState> {
    let mut v = Vec::new();
    for &c in cands {
        if hand_free(n, &c) {
            for p in 1..=17 {
                v.push(HandState { c, p });
            }
        } else {
            // the index finger at p, the note within the hand's reach above it
            for p in (c.f - 6).max(1)..=c.f {
                if c.f - p <= reach(p, bass).1 {
                    v.push(HandState { c, p });
                }
            }
        }
    }
    v
}

/// Whether note `b` can keep the articulation it was heard with, played from `sa` to `sb`.
fn legato_holds(a: &Note, sa: &HandState, b: &Note, sb: &HandState) -> bool {
    let legato = b.t - (a.t + a.d) < 0.06;
    if !legato || b.harm || a.harm {
        return true;
    }
    match b.art {
        Articulation::Slide => sa.c.s == sb.c.s,
        Articulation::Hammer | Articulation::Pull | Articulation::Legato => {
            if a.art == Articulation::Tap {
                // the tapping finger pulls off to the fretting hand's note
                return sa.c.s == sb.c.s;
            }
            if sa.c.s != sb.c.s {
                // a hammer-on "from nowhere" is real; a pull-off to another string is not
                return b.art != Articulation::Pull;
            }
            // both notes under one hand: the first is still held when the second sounds
            sa.p == sb.p || sa.c.f == 0 || sb.c.f == 0
        }
        _ => true,
    }
}

/// Assign strings and frets the way a player would: as few and as small hand moves as the
/// music allows, with comfortable stretches, and never a move no hand can make.
///
/// Each note's possible states are (string, fret, index-finger position). A position covers
/// several frets ([`reach`]), so notes inside it cost nothing to move between. A position shift
/// must fit in the time between the notes ([`shift_time`]); notes played together go on
/// different strings under one hand shape; a hammer-on or pull-off keeps both notes under the
/// hand on one string. A legato note that cannot be placed that way anywhere is marked picked:
/// that is how it would have to be played.
pub fn assign_fingering(notes: &mut [Note], t: &Tuning) {
    if notes.is_empty() {
        return;
    }
    let bass = is_bass(t);
    let comfy_top = max_fret(t);
    let top_s = t.strings.len() as f64 - 1.0;
    let states: Vec<Vec<HandState>> = notes
        .iter()
        .map(|n| {
            let st = states_for(n, &candidates(n, t), bass);
            if st.is_empty() { vec![HandState { c: Cand { s: 0, f: 0, harm: false }, p: 1 }] } else { st }
        })
        .collect();
    let unary = |n: &Note, s: &HandState| -> f64 {
        let c = &s.c;
        // lower positions win ties; taps live on the top strings in practice
        let mut u = 0.012 * (c.f - 4).max(0) as f64;
        if n.art == Articulation::Tap {
            u += 0.15 * (top_s - c.s as f64);
        }
        if c.f == 0 {
            u += if n.vib.is_some() || n.bent().is_some() || n.trem.is_some_and(|v| v != 0.0 && !v.is_nan()) { 0.8 } else { 0.15 };
        }
        if n.bent().is_some() && c.s <= 1 && t.strings.len() >= 6 {
            u += 0.6;
        }
        if c.f > 19 {
            u += 0.04 * (c.f - 19) as f64;
        }
        if c.f > comfy_top {
            // most instruments stop here: only where nothing lower can play the note
            u += 1.5 * (c.f - comfy_top) as f64;
        }
        if c.harm {
            u += 0.3;
        }
        if !hand_free(n, c) {
            let (comfortable, _) = reach(s.p, bass);
            let stretch = c.f - s.p - comfortable;
            if stretch > 0 {
                u += 0.35 * stretch as f64;
            }
        }
        u
    };
    let pair = |a: &Note, sa: &HandState, b: &Note, sb: &HandState| -> f64 {
        let ioi = b.t - a.t;
        let shift = (sb.p - sa.p).abs();
        let ds = (sb.c.s as i64 - sa.c.s as i64).abs() as f64;
        let strings = 0.08 * ds + if ds > 1.0 { 0.12 * (ds - 1.0) } else { 0.0 };
        if ioi < TOGETHER {
            // played together: different strings, one hand shape
            if sa.c.s == sb.c.s || shift != 0 {
                return IMPOSSIBLE;
            }
            return strings;
        }
        let mut cost = 0.0;
        if !legato_holds(a, sa, b, sb) {
            cost += BROKEN_LEGATO;
        }
        if b.art == Articulation::Tap || a.art == Articulation::Tap {
            cost += if sa.c.s != sb.c.s { 0.5 } else { 0.0 };
        } else {
            cost += strings;
        }
        if shift > 0 {
            let slide = b.art == Articulation::Slide && sa.c.s == sb.c.s;
            if !slide && ioi < shift_time(shift) {
                return cost + IMPOSSIBLE;
            }
            let rest = b.t - (a.t + a.d);
            let mut mv = 0.25 + 0.1 * shift as f64;
            if slide {
                mv *= 0.3; // a slide is a move by definition
            }
            if ioi < 0.12 {
                mv *= 1.5;
            }
            if rest > 0.25 {
                mv *= 0.15; // the hand can travel during a rest
            }
            cost += mv;
        }
        cost
    };
    // Viterbi over hand states
    let mut dist: Vec<f64> = states[0].iter().map(|s| unary(&notes[0], s)).collect();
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
            nd.push(best + unary(&notes[i], sb));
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
        if i > 0 && !legato_holds(&notes[i - 1], &states[i - 1][path[i - 1]], &notes[i], &s) {
            // no hand plays it legato from there: it has to be picked
            notes[i].art = Articulation::Pick;
        }
        notes[i].string = Some(s.c.s);
        notes[i].fret = Some(s.c.f);
        notes[i].harm = s.c.harm;
        notes[i].hand = (!hand_free(&notes[i], &s.c)).then_some(s.p);
    }
    settle_hand(notes);
}

/// The solver only needs the hand within reach, so it may sit lower than a player's would. Where
/// the hand stays put, bring the index finger up to the lowest fret it has to cover there, unless
/// that would make the hand travel further, or too far for the time there is.
fn settle_hand(notes: &mut [Note]) {
    let held: Vec<usize> = (0..notes.len()).filter(|&i| notes[i].hand.is_some()).collect();
    let mut k = 0;
    // the note before this stay, and where the hand was for it
    let mut before: Option<(f64, i32)> = None;
    while k < held.len() {
        let p = notes[held[k]].hand.unwrap_or(1);
        let mut end = k + 1;
        while end < held.len() && notes[held[end]].hand == Some(p) {
            end += 1;
        }
        let stay = &held[k..end];
        let lowest = stay.iter().filter_map(|&i| notes[i].fret).min().unwrap_or(p);
        let (first, last) = (notes[stay[0]].t, notes[stay[stay.len() - 1]].t);
        let after = held.get(end).map(|&i| (notes[i].t, notes[i].hand.unwrap_or(p)));
        let fits = |q: i32| {
            let far = |q: i32| before.map_or(0, |(_, b)| (q - b).abs()) + after.map_or(0, |(_, a)| (q - a).abs());
            // no move may get longer than its time allows, unless the solver already let it
            let ok = |gap: f64, from: i32| (q - from).abs() <= (p - from).abs() || gap >= shift_time((q - from).abs());
            far(q) <= far(p) && before.is_none_or(|(t, b)| ok(first - t, b)) && after.is_none_or(|(t, a)| ok(t - last, a))
        };
        let q = (p..=lowest).rev().find(|&q| fits(q)).unwrap_or(p);
        for &i in stay {
            notes[i].hand = Some(q);
        }
        before = Some((last, q));
        k = end;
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
            } else if hand_legato(b) && legato && !b.harm && !a.harm && a.art != Articulation::Tap {
                // (after a tap, the tapping hand pulls off: the fretting hand's reach does not apply)
                if sa != sb && fb > 0 {
                    // a hammer-on "from nowhere" is a real technique; a pull-off to another string is not
                    if b.art == Articulation::Pull {
                        out.push(format!("note {i} at {:.2} s: pull-off to another string", b.t));
                    }
                } else if fa > 0 && fb > 0 && (fa - fb).abs() > hard {
                    out.push(format!("note {i} at {:.2} s: {:?} from fret {fa} to {fb}, beyond the hand's reach", b.t, b.art));
                }
            } else if b.art == Articulation::Slide && legato && sa != sb {
                out.push(format!("note {i} at {:.2} s: slide onto another string", b.t));
            }
        }
        if fb > 0 && !b.harm && b.art != Articulation::Tap {
            if let Some(k) = last_fretted {
                let a = &notes[k];
                let (fa, fbb) = (a.fret.unwrap_or(0), fb);
                let (_, hard) = reach(fa.min(fbb), bass);
                let need = (fa - fbb).abs() - hard;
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
