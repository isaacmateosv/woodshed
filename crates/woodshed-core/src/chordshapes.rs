//! Guitar chord voicings: what to finger for a recognised chord, for diagrams, play-along audio
//! and change drills. Open shapes first (what most players learn first), then movable E-form and
//! A-form barre shapes; power chords on the 6th or 5th string; drop tunings use partial shapes
//! and one-finger power chords. Shapes are written for standard tuning and shifted for the player's tuning.

use serde::{Deserialize, Serialize};

use crate::types::{ChordQuality, Tuning};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Barre {
    pub fret: i32,
    /// string indexes, low -> high
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shape {
    /// per string, low -> high; None = muted
    pub frets: Vec<Option<i32>>,
    /// 1..4 per string; Some(0) = open, None = muted
    pub fingers: Vec<Option<i32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub barre: Option<Barre>,
    /// "open", "E-form barre", ...
    pub form: String,
    /// pitch class of the shape's name in standard tuning
    pub shape_root: usize,
}

type Row = [Option<i32>; 6];
const X: Option<i32> = None;
const fn o(v: i32) -> Option<i32> {
    Some(v)
}

/// Open chords in standard tuning, keyed by (pitch class, quality).
fn open_shape(r: usize, q: ChordQuality) -> Option<(Row, Row)> {
    use ChordQuality::*;
    Some(match (r, q) {
        (0, Maj) => ([X, o(3), o(2), o(0), o(1), o(0)], [X, o(3), o(2), o(0), o(1), o(0)]),
        (9, Maj) => ([X, o(0), o(2), o(2), o(2), o(0)], [X, o(0), o(1), o(2), o(3), o(0)]),
        (7, Maj) => ([o(3), o(2), o(0), o(0), o(0), o(3)], [o(2), o(1), o(0), o(0), o(0), o(3)]),
        (4, Maj) => ([o(0), o(2), o(2), o(1), o(0), o(0)], [o(0), o(2), o(3), o(1), o(0), o(0)]),
        (2, Maj) => ([X, X, o(0), o(2), o(3), o(2)], [X, X, o(0), o(1), o(3), o(2)]),
        (9, Min) => ([X, o(0), o(2), o(2), o(1), o(0)], [X, o(0), o(2), o(3), o(1), o(0)]),
        (4, Min) => ([o(0), o(2), o(2), o(0), o(0), o(0)], [o(0), o(2), o(3), o(0), o(0), o(0)]),
        (2, Min) => ([X, X, o(0), o(2), o(3), o(1)], [X, X, o(0), o(2), o(3), o(1)]),
        (9, Seven) => ([X, o(0), o(2), o(0), o(2), o(0)], [X, o(0), o(2), o(0), o(3), o(0)]),
        (4, Seven) => ([o(0), o(2), o(0), o(1), o(0), o(0)], [o(0), o(2), o(0), o(1), o(0), o(0)]),
        (2, Seven) => ([X, X, o(0), o(2), o(1), o(2)], [X, X, o(0), o(2), o(1), o(3)]),
        (7, Seven) => ([o(3), o(2), o(0), o(0), o(0), o(1)], [o(3), o(2), o(0), o(0), o(0), o(1)]),
        (0, Seven) => ([X, o(3), o(2), o(3), o(1), o(0)], [X, o(3), o(2), o(4), o(1), o(0)]),
        (11, Seven) => ([X, o(2), o(1), o(2), o(0), o(2)], [X, o(2), o(1), o(3), o(0), o(4)]),
        (9, Min7) => ([X, o(0), o(2), o(0), o(1), o(0)], [X, o(0), o(2), o(0), o(1), o(0)]),
        (4, Min7) => ([o(0), o(2), o(0), o(0), o(0), o(0)], [o(0), o(2), o(0), o(0), o(0), o(0)]),
        (2, Min7) => ([X, X, o(0), o(2), o(1), o(1)], [X, X, o(0), o(2), o(1), o(1)]),
        (0, Maj7) => ([X, o(3), o(2), o(0), o(0), o(0)], [X, o(3), o(2), o(0), o(0), o(0)]),
        (9, Maj7) => ([X, o(0), o(2), o(1), o(2), o(0)], [X, o(0), o(2), o(1), o(3), o(0)]),
        (2, Maj7) => ([X, X, o(0), o(2), o(2), o(2)], [X, X, o(0), o(1), o(1), o(1)]),
        (5, Maj7) => ([X, X, o(3), o(2), o(1), o(0)], [X, X, o(3), o(2), o(1), o(0)]),
        (4, Maj7) => ([o(0), o(2), o(1), o(1), o(0), o(0)], [o(0), o(3), o(1), o(2), o(0), o(0)]),
        (9, Sus4) => ([X, o(0), o(2), o(2), o(3), o(0)], [X, o(0), o(1), o(2), o(3), o(0)]),
        (2, Sus4) => ([X, X, o(0), o(2), o(3), o(3)], [X, X, o(0), o(1), o(2), o(3)]),
        (4, Sus4) => ([o(0), o(2), o(2), o(2), o(0), o(0)], [o(0), o(2), o(3), o(4), o(0), o(0)]),
        (9, Sus2) => ([X, o(0), o(2), o(2), o(0), o(0)], [X, o(0), o(1), o(2), o(0), o(0)]),
        (2, Sus2) => ([X, X, o(0), o(2), o(3), o(0)], [X, X, o(0), o(1), o(3), o(0)]),
        (4, Five) => ([o(0), o(2), o(2), X, X, X], [o(0), o(1), o(2), X, X, X]),
        (9, Five) => ([X, o(0), o(2), o(2), X, X], [X, o(0), o(1), o(2), X, X]),
        (2, Five) => ([X, X, o(0), o(2), o(3), X], [X, X, o(0), o(1), o(2), X]),
        _ => return None,
    })
}

/// Movable form with the root on the 6th string: frets relative to the root's fret.
fn e_form(q: ChordQuality) -> Option<(Row, Row)> {
    use ChordQuality::*;
    Some(match q {
        Maj => ([o(0), o(2), o(2), o(1), o(0), o(0)], [o(1), o(3), o(4), o(2), o(1), o(1)]),
        Min => ([o(0), o(2), o(2), o(0), o(0), o(0)], [o(1), o(3), o(4), o(1), o(1), o(1)]),
        Seven => ([o(0), o(2), o(0), o(1), o(0), o(0)], [o(1), o(3), o(1), o(2), o(1), o(1)]),
        Min7 => ([o(0), o(2), o(0), o(0), o(0), o(0)], [o(1), o(3), o(1), o(1), o(1), o(1)]),
        Maj7 => ([o(0), X, o(1), o(1), o(0), X], [o(1), X, o(3), o(4), o(2), X]),
        Sus4 => ([o(0), o(2), o(2), o(2), o(0), o(0)], [o(1), o(2), o(3), o(4), o(1), o(1)]),
        Five => ([o(0), o(2), o(2), X, X, X], [o(1), o(3), o(4), X, X, X]),
        _ => return None,
    })
}

/// Movable form with the root on the 5th string.
fn a_form(q: ChordQuality) -> Option<(Row, Row)> {
    use ChordQuality::*;
    Some(match q {
        Maj => ([X, o(0), o(2), o(2), o(2), o(0)], [X, o(1), o(3), o(3), o(3), o(1)]),
        Min => ([X, o(0), o(2), o(2), o(1), o(0)], [X, o(1), o(3), o(4), o(2), o(1)]),
        Seven => ([X, o(0), o(2), o(0), o(2), o(0)], [X, o(1), o(3), o(1), o(4), o(1)]),
        Min7 => ([X, o(0), o(2), o(0), o(1), o(0)], [X, o(1), o(3), o(1), o(2), o(1)]),
        Maj7 => ([X, o(0), o(2), o(1), o(2), o(0)], [X, o(1), o(3), o(2), o(4), o(1)]),
        Sus4 => ([X, o(0), o(2), o(2), o(3), o(0)], [X, o(1), o(2), o(3), o(4), o(1)]),
        Sus2 => ([X, o(0), o(2), o(2), o(0), o(0)], [X, o(1), o(3), o(4), o(1), o(1)]),
        Five => ([X, o(0), o(2), o(2), X, X], [X, o(1), o(3), o(4), X, X]),
        Dim => ([X, o(0), o(1), o(2), o(1), X], [X, o(1), o(2), o(4), o(3), X]),
        _ => return None,
    })
}

const STD_LOW: i32 = 40;
const STD_HIGH: i32 = 64;

/// How the player's tuning relates to standard: whole-neck shift, and extra frets on the low
/// string (drop tunings).
pub fn tuning_offset(t: &Tuning) -> (i32, i32) {
    let s = &t.strings;
    let shift = s[s.len() - 1] - STD_HIGH; // e.g. -1 for half-step down
    let drop = STD_LOW + shift - s[0]; // 2 for drop D / drop C
    (shift, drop)
}

/// A seven-string guitar's top six strings are a six-string's: its chord shapes are the usual
/// ones with the low string left out.
fn upper_six(t: &Tuning) -> Option<Tuning> {
    (t.strings.len() == 7).then(|| Tuning { strings: t.strings[1..].to_vec(), ..t.clone() })
}

fn with_low_string_muted(mut sh: Shape) -> Shape {
    sh.frets.insert(0, None);
    sh.fingers.insert(0, None);
    if let Some(b) = sh.barre.as_mut() {
        b.from += 1;
        b.to += 1;
    }
    sh
}

/// The shape to finger for a sounding chord. Open shape when one exists (at the shifted name),
/// otherwise the lower of the E-form and A-form barres. None for bass tunings or chord types with
/// no shape here.
pub fn chord_shape(root: i32, q: ChordQuality, t: &Tuning) -> Option<Shape> {
    if let Some(upper) = upper_six(t) {
        return chord_shape(root, q, &upper).map(with_low_string_muted);
    }
    if q == ChordQuality::N || t.strings.len() != 6 {
        return None;
    }
    let (shift, drop) = tuning_offset(t);
    let r = (root - shift).rem_euclid(12) as usize; // shape name in standard tuning
    let adapt = |tpl: (Row, Row), base: i32, form: &str, barre_from: Option<usize>| -> Shape {
        let mut frets: Vec<Option<i32>> = tpl.0.iter().map(|f| f.map(|v| v + base)).collect();
        let mut fingers = tpl.1.to_vec();
        // Moving only the bass end of a barre would put the same finger at two
        // frets. Mute that string and keep the root on the upper strings.
        if drop != 0 {
            frets[0] = None;
            fingers[0] = None;
        }
        let mut sh = Shape { frets, fingers, barre: None, form: form.into(), shape_root: r };
        if barre_from.is_some() && base > 0 {
            let used: Vec<usize> = (0..6).filter(|&i| sh.frets[i] == Some(base) && sh.fingers[i] == Some(1)).collect();
            if used.len() >= 2 {
                sh.barre = Some(Barre { fret: base, from: used[0], to: used[used.len() - 1] });
            }
        }
        sh
    };
    // drop tunings: power chords on the low three strings are one finger across one fret
    if q == ChordQuality::Five && drop == 2 {
        let fr = (root - t.strings[0]).rem_euclid(12);
        let finger = if fr != 0 { Some(1) } else { Some(0) };
        return Some(Shape {
            frets: vec![Some(fr), Some(fr), Some(fr), None, None, None],
            fingers: vec![finger, finger, finger, None, None, None],
            barre: if fr != 0 { Some(Barre { fret: fr, from: 0, to: 2 }) } else { None },
            form: "one-finger drop power chord".into(),
            shape_root: r,
        });
    }
    if let Some(open) = open_shape(r, q)
        && !(drop != 0 && open.0[0].is_some() && open.0[0] != Some(0) && q != ChordQuality::Five)
    {
        return Some(adapt(open, 0, "open", None));
    }
    let f_e = match (r as i32 - 4).rem_euclid(12) {
        0 => 12,
        v => v,
    }; // root fret on the low E string (1..12)
    let f_a = match (r as i32 - 9).rem_euclid(12) {
        0 => 12,
        v => v,
    }; // root fret on the A string
    let (e, a) = (e_form(q), a_form(q));
    if let Some(e) = e
        && (a.is_none() || f_e <= f_a)
        && !(drop != 0 && q == ChordQuality::Maj7)
    {
        return Some(adapt(e, f_e, if q == ChordQuality::Five { "power chord, 6th-string root" } else { "E-form barre" }, Some(0)));
    }
    if let Some(a) = a {
        return Some(adapt(a, f_a, if q == ChordQuality::Five { "power chord, 5th-string root" } else { "A-form barre" }, Some(1)));
    }
    e.map(|e| adapt(e, f_e, "E-form barre", Some(0)))
}

struct Easy {
    label: &'static str,
    note: &'static str,
    frets: Row,
    fingers: Row,
}

// smaller stand-ins for the barre chords learners meet first, keyed like the open shapes
// (standard-tuning names); none of them uses the low string, so they work unchanged in drop tunings
fn easy_shapes(r: usize, q: ChordQuality) -> Vec<Easy> {
    use ChordQuality::*;
    let e = |label, note, frets, fingers| Easy { label, note, frets, fingers };
    match (r, q) {
        (5, Maj) => vec![
            e(
                "mini F",
                "the top four strings only: a two-string barre instead of six",
                [X, X, o(3), o(2), o(1), o(1)],
                [X, X, o(3), o(2), o(1), o(1)],
            ),
            e(
                "Fmaj7",
                "no barre at all; adds a soft major 7th (E) that suits most pop songs",
                [X, X, o(3), o(2), o(1), o(0)],
                [X, X, o(3), o(2), o(1), o(0)],
            ),
        ],
        (5, Min) => vec![e(
            "mini Fm",
            "the top four strings: a three-string barre at fret 1",
            [X, X, o(3), o(1), o(1), o(1)],
            [X, X, o(3), o(1), o(1), o(1)],
        )],
        (11, Min) => vec![
            e("mini Bm", "the top four strings only, no barre", [X, X, o(4), o(4), o(3), o(2)], [X, X, o(3), o(4), o(2), o(1)]),
            e("Bm7", "an open shape with a gentler colour (adds A)", [X, o(2), o(0), o(2), o(0), o(2)], [X, o(1), o(0), o(2), o(0), o(3)]),
        ],
        (11, Maj) => vec![e(
            "mini B",
            "the top four strings, three fingers in a row",
            [X, X, o(4), o(4), o(4), o(2)],
            [X, X, o(2), o(3), o(4), o(1)],
        )],
        (6, Min) => vec![e(
            "mini F♯m",
            "the top four strings: a three-string barre at fret 2",
            [X, X, o(4), o(2), o(2), o(2)],
            [X, X, o(3), o(1), o(1), o(1)],
        )],
        (6, Maj) => vec![e("mini F♯", "the mini F shape one fret higher", [X, X, o(4), o(3), o(2), o(2)], [X, X, o(3), o(2), o(1), o(1)])],
        (7, Min) => vec![e(
            "Gm over D",
            "the open D string carries the bass; one small barre at fret 3",
            [X, X, o(0), o(3), o(3), o(3)],
            [X, X, o(0), o(1), o(1), o(1)],
        )],
        (10, Maj) => vec![e(
            "mini B♭",
            "the top four strings; the index takes the high E at fret 1",
            [X, X, o(3), o(3), o(3), o(1)],
            [X, X, o(2), o(3), o(4), o(1)],
        )],
        (1, Min) => vec![e(
            "C♯m over E",
            "the open high E string rings along; no barre",
            [X, X, o(2), o(1), o(2), o(0)],
            [X, X, o(2), o(1), o(3), o(0)],
        )],
        (3, Maj) => vec![e("mini E♭", "the top four strings, no barre", [X, X, o(1), o(3), o(4), o(3)], [X, X, o(1), o(2), o(4), o(3)])],
        (8, Maj) => vec![e(
            "mini A♭",
            "the top four strings: a short barre at fret 1",
            [X, X, o(1), o(1), o(1), o(4)],
            [X, X, o(1), o(1), o(1), o(4)],
        )],
        _ => vec![],
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EasierShape {
    pub label: String,
    pub note: String,
    pub shape: Shape,
}

/// Smaller stand-ins for a barre chord (none when the regular shape is already easy).
pub fn easier_shapes(root: i32, q: ChordQuality, t: &Tuning) -> Vec<EasierShape> {
    if let Some(upper) = upper_six(t) {
        return easier_shapes(root, q, &upper).into_iter().map(|e| EasierShape { shape: with_low_string_muted(e.shape), ..e }).collect();
    }
    if t.strings.len() != 6 {
        return vec![];
    }
    let Some(main) = chord_shape(root, q, t) else { return vec![] };
    if shape_difficulty(&main) < 3 {
        return vec![];
    }
    let (shift, _) = tuning_offset(t);
    let r = (root - shift).rem_euclid(12) as usize;
    easy_shapes(r, q)
        .into_iter()
        .map(|e| {
            let mut shape =
                Shape { frets: e.frets.to_vec(), fingers: e.fingers.to_vec(), barre: None, form: "small shape".into(), shape_root: r };
            let ones: Vec<usize> = (0..6).filter(|&i| e.frets[i].is_some_and(|f| f > 0) && e.fingers[i] == Some(1)).collect();
            if ones.len() >= 2 {
                shape.barre = Some(Barre { fret: e.frets[ones[0]].unwrap_or(0), from: ones[0], to: ones[ones.len() - 1] });
            }
            EasierShape { label: e.label.into(), note: e.note.into(), shape }
        })
        .collect()
}

/// Sounding MIDI pitches of a shape in the given tuning (for playback).
pub fn shape_pitches(sh: &Shape, t: &Tuning) -> Vec<Option<i32>> {
    sh.frets.iter().enumerate().map(|(i, f)| f.map(|f| t.strings[i] + f)).collect()
}

/// How hard a shape is for a learner: 1 open chord .. 4 full barre with a stretch.
pub fn shape_difficulty(sh: &Shape) -> u8 {
    if sh.form == "open" {
        return if sh.fingers.iter().filter(|f| f.is_some_and(|v| v > 0)).count() >= 4 { 2 } else { 1 };
    }
    if sh.form == "small shape" {
        return if sh.barre.is_some() { 2 } else { 1 };
    }
    if sh.form.starts_with("power") || sh.form.starts_with("one-finger") {
        return 1;
    }
    let hi = sh.frets.iter().flatten().copied().max().unwrap_or(0);
    let lo = sh.frets.iter().flatten().copied().filter(|f| *f > 0).min().unwrap_or(hi);
    let span = hi - lo;
    match sh.barre {
        Some(b) if b.to - b.from >= 4 => {
            if span >= 3 {
                4
            } else {
                3
            }
        }
        _ => 2,
    }
}

/// Fingers that move (or lift) when changing from one shape to the next: a change-drill cost.
pub fn change_cost(a: &Shape, b: &Shape) -> f64 {
    let moves = (0..a.frets.len().max(b.frets.len()))
        .filter(|&i| a.frets.get(i) != b.frets.get(i) || a.fingers.get(i) != b.fingers.get(i))
        .count() as f64;
    let low = |s: &Shape| s.frets.iter().map(|f| f.unwrap_or(99)).min().unwrap_or(99);
    let jump = (low(a) - low(b)).abs() as f64;
    moves + if a.barre.is_some() || b.barre.is_some() { 1.0 } else { 0.0 } + (jump / 3.0).min(3.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fretboard::tuning_by_id;

    #[test]
    fn a_finger_never_frets_two_different_places_in_a_shape() {
        use ChordQuality::*;
        for t in crate::fretboard::tunings().into_iter().filter(|t| !crate::fretboard::is_bass(t)) {
            for root in 0..12 {
                for q in [Maj, Min, Five, Seven, Min7, Maj7, Sus4, Sus2, Dim] {
                    let sh = chord_shape(root, q, &t).unwrap();
                    assert!(shape_pitches(&sh, &t).iter().flatten().any(|p| p % 12 == root), "{t:?} {q:?} {root}: {sh:?}");
                    let mut held = [None; 4];
                    for (&f, &k) in sh.frets.iter().zip(&sh.fingers) {
                        if let Some(fret) = f.filter(|f| *f > 0) {
                            let finger = k.filter(|k| (1..=4).contains(k)).expect("every fretted string needs a finger");
                            let prev = held[finger as usize - 1].replace(fret);
                            assert!(prev.is_none_or(|v| v == fret), "{t:?} {q:?} {root}: {sh:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn open_then_barre() {
        let std = tuning_by_id("std");
        let c = chord_shape(0, ChordQuality::Maj, &std).unwrap();
        assert_eq!(c.form, "open");
        let f = chord_shape(5, ChordQuality::Maj, &std).unwrap();
        assert_eq!(f.form, "E-form barre");
        assert_eq!(f.frets, vec![Some(1), Some(3), Some(3), Some(2), Some(1), Some(1)]);
        assert_eq!(f.barre, Some(Barre { fret: 1, from: 0, to: 5 }));
        assert_eq!(shape_difficulty(&f), 3);
        assert_eq!(easier_shapes(5, ChordQuality::Maj, &std).len(), 2);
        // half step down: an E♭ chord is fingered as the open E shape
        let eb = tuning_by_id("eb");
        assert_eq!(chord_shape(3, ChordQuality::Maj, &eb).unwrap().form, "open");
        // drop D power chord: one finger across the low three strings
        let dropd = tuning_by_id("dropd");
        let p = chord_shape(5, ChordQuality::Five, &dropd).unwrap();
        assert_eq!(p.frets[..3], [Some(3), Some(3), Some(3)]);
    }
}
