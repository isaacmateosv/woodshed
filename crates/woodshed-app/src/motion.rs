//! What each string is doing right now: where it is stopped, how hard it rings, how far it is bent,
//! and how it was set going. Pure and driven by song time, so the neck moves in step with the
//! music, and in slow motion when the music is slowed down.
//!
//! The drawing ([`crate::neck`]) turns this into motion that teaches:
//! - a ringing string blurs from the fret that stops it to the bridge (its speaking length);
//! - a bend pushes the string sideways at the finger, as far as the pitch rises;
//! - a slide carries the finger along the string;
//! - hammer-ons, pull-offs and taps start the string softly, from the fretting hand;
//! - a strum sweeps across the strings in its direction, one string after another.

use woodshed_core::types::{Articulation, BeatGrid, Note, SlideIn, SlideOut, StrumHit, VibKind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Attack {
    Pick,
    Hammer,
    Pull,
    Tap,
    Slide,
    Strum { down: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct StringMotion {
    /// string, 0 = lowest
    pub s: usize,
    /// where the string is stopped now; fractional while sliding; 0 = open
    pub fret: f64,
    /// how strongly it rings now, 0..1
    pub ring: f32,
    /// how far it is bent now, in semitones
    pub bend: f32,
    pub attack: Attack,
    /// song seconds since the attack
    pub since: f64,
    /// what to call it on the neck, while it matters
    pub label: Option<String>,
}

/// How long a string rings after its attack, and how fast it stops once the note ends (s).
const RING: f64 = 0.9;
const DAMP: f64 = 0.05;
/// After the note ends the string is drawn until it has died away.
const TAIL: f64 = 0.35;
/// How many of the highest played strings an up-stroke reaches.
const UP_STRINGS: usize = 4;
/// Strum: the time between neighbouring strings (s), slow enough to see the sweep.
pub const STRUM_STEP: f64 = 0.018;

/// Guitarists count bends in tones: ½ is one semitone, full is two.
fn bend_label(semis: f64) -> String {
    match semis.round() as i64 {
        ..=1 => "bend ½".into(),
        2 => "bend full".into(),
        3 => "bend 1½".into(),
        n => format!("bend {}", n as f64 / 2.0),
    }
}

/// Sample the pitch trace once. It already includes any vibrato on top of a bend.
fn measured(n: &Note, u: f64) -> Option<f64> {
    let c = n.cont.as_ref().filter(|c| c.len() >= 2)?;
    let x = (u / n.d.max(0.001)).clamp(0.0, 1.0) * (c.len() - 1) as f64;
    let i = (x.floor() as usize).min(c.len() - 2);
    Some(c[i] + (c[i + 1] - c[i]) * (x - i as f64))
}

/// The bend (semitones) of note `n`, `u` seconds after it starts.
fn bend_at(n: &Note, u: f64) -> f64 {
    let d = n.d.max(0.05);
    let vib = n.vib.as_ref().filter(|v| v.kind == VibKind::Finger);
    if let Some(value) = measured(n, u) {
        if let Some(target) = n.bent() {
            return value.clamp(0.0, target + 0.5);
        }
        if let Some(v) = vib {
            return value.clamp(0.0, v.depth);
        }
    }
    let mut b = 0.0;
    if let Some(target) = n.bent() {
        let rise = (0.35 * d).min(0.25);
        b = if n.prebend { target } else { target * (u / rise).clamp(0.0, 1.0) };
        if n.release {
            b *= 1.0 - ((u - 0.7 * d) / (0.3 * d)).clamp(0.0, 1.0);
        }
    }
    if let Some(v) = vib {
        b += v.depth / 2.0 * (1.0 - (2.0 * std::f64::consts::PI * v.rate * u).cos());
    }
    b
}

/// Only the adjacent, connected note can start a slide.
pub fn slide_from(notes: &[Note], i: usize) -> Option<i32> {
    let n = &notes[i];
    let a = notes.get(i.checked_sub(1)?)?;
    if n.art != Articulation::Slide || a.string != n.string || n.t - a.end() >= 0.06 {
        return None;
    }
    a.fret.filter(|&f| f > 0)
}

/// Where the finger is on the string `u` seconds into note `n`.
pub fn fret_at(n: &Note, prev_fret: Option<i32>, u: f64) -> f64 {
    let f = n.fret.unwrap_or(0) as f64;
    if f == 0.0 {
        return 0.0;
    }
    let d = n.d.max(0.001);
    let mut at = f;
    let glide = |from: f64, len: f64| {
        // A slide starts exactly under the previous fingertip. Normalise the small
        // error in the first frame and stop tracking once the target is reached,
        // so vibrato at the destination never moves the finger along the neck.
        if let Some(c) = n.cont.as_ref().filter(|c| c.len() >= 2)
            && c[0].abs() > 0.5
            && (c[0] - (from - f)).abs() < 0.5
            && let Some(end) = c.iter().position(|&v| v / c[0] <= 0.06)
        {
            let x = (u / d).clamp(0.0, 1.0) * (c.len() - 1) as f64;
            let at = |i: usize| if i >= end { 0.0 } else { (c[i] / c[0]).clamp(0.0, 1.0) };
            let j = x.floor() as usize;
            return f + (from - f) * (at(j) + (at(j + 1) - at(j)) * x.fract());
        }
        from + (f - from) * (u / len).clamp(0.0, 1.0)
    };
    if n.art == Articulation::Slide
        && let Some(p) = prev_fret
    {
        at = glide(p as f64, (0.3 * d).min(0.15));
    } else if let Some(si) = n.slide_in {
        let dir = if si == SlideIn::Below { -1.0 } else { 1.0 };
        let delta = measured(n, 0.0).filter(|v| dir * v > 0.5).unwrap_or(dir * 2.0);
        at = glide(f + delta, d.min(0.12));
    }
    if let Some(so) = n.slide_out {
        let dir = if so == SlideOut::Down { -1.0 } else { 1.0 };
        // Follow the final departure from the fretted pitch. Earlier vibrato
        // or an incoming slide belongs to a different part of the gesture.
        if let Some(c) = n.cont.as_ref().filter(|c| c.len() >= 2 && dir * c[c.len() - 1] > 0.5)
            && let Some(start) = c.iter().rposition(|v| dir * v <= 0.2)
        {
            let x = (u / d).clamp(0.0, 1.0) * (c.len() - 1) as f64;
            if x > start as f64 {
                let first = (x - start as f64).min(1.0);
                at += measured(n, u).unwrap_or(0.0) - (1.0 - first) * c[start];
            }
        } else {
            at += dir * 3.0 * ((u - 0.65 * d) / (0.35 * d)).clamp(0.0, 1.0);
        }
    }
    at.clamp(1.0, woodshed_core::fretboard::FRETS as f64)
}

/// The motion of every string that is sounding at song time `t`, from a single-line part.
pub fn for_notes(notes: &[Note], t: f64) -> Vec<StringMotion> {
    let mut out: Vec<StringMotion> = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        let (Some(s), Some(_)) = (n.string, n.fret) else { continue };
        let end = n.t + n.d;
        if t < n.t || t > end + TAIL {
            continue;
        }
        let prev_fret = slide_from(notes, i);
        let u = t - n.t;
        // tremolo picking restarts the string at its rate
        let since = match n.trem {
            Some(r) if r > 0.5 => u % (1.0 / r),
            _ => u,
        };
        let (attack, strength, label) = match n.art {
            Articulation::Pick => (Attack::Pick, 1.0, None),
            Articulation::Hammer | Articulation::Legato => (Attack::Hammer, 0.6, Some("hammer-on")),
            Articulation::Pull => (Attack::Pull, 0.55, Some("pull-off")),
            Articulation::Tap => (Attack::Tap, 0.85, Some("tap")),
            Articulation::Slide => (Attack::Slide, 0.5, Some("slide")),
        };
        let mut ring = strength * (-since / RING).exp();
        if t > end {
            ring *= (-(t - end) / DAMP).exp();
        }
        let bend = if n.fret == Some(0) { 0.0 } else { bend_at(n, u.min(n.d)) * (-(t - end).max(0.0) / DAMP).exp() };
        let label = if let Some(b) = n.bend {
            Some(if n.release && u > 0.7 * n.d { "release".to_string() } else { bend_label(b) })
        } else if n.vib.as_ref().is_some_and(|v| v.kind == VibKind::Finger) && u > 0.15 {
            Some("vibrato".into())
        } else if n.trem.is_some() {
            Some("tremolo".into())
        } else if n.slide_in.is_some() && u < 0.3 {
            Some("slide in".into())
        } else if n.slide_out.is_some() && u > 0.6 * n.d {
            Some("slide off".into())
        } else {
            label.filter(|_| u < 0.6).map(str::to_string)
        };
        let m = StringMotion { s, fret: fret_at(n, prev_fret, u), ring: ring as f32, bend: bend as f32, attack, since, label };
        // a later note on the same string replaces the earlier one: the string can only do one thing
        if let Some(old) = out.iter_mut().find(|o| o.s == s) {
            *old = m;
        } else {
            out.push(m);
        }
    }
    out
}

/// Down or up: a strum on the beat or the half beat is a down-stroke, one between is an up-stroke.
pub fn strum_is_down(t: f64, grid: &BeatGrid) -> bool {
    let b = &grid.beats;
    let Some(i) = b.windows(2).position(|w| w[0] <= t && t < w[1]) else { return true };
    let frac = (t - b[i]) / (b[i + 1] - b[i]).max(1e-6);
    // the nearest eighth: even slots are downs
    ((frac * 2.0).round() as i64) % 2 == 0
}

/// The motion of a strummed chord at song time `t`: `frets` per string (None = muted).
pub fn for_strum(frets: &[Option<i32>], strums: &[StrumHit], grid: &BeatGrid, t: f64) -> Vec<StringMotion> {
    let Some(h) = strums.iter().rev().find(|h| h.t <= t) else { return vec![] };
    let since = t - h.t;
    if since > 2.0 {
        return vec![];
    }
    let down = strum_is_down(h.t, grid);
    let mut played: Vec<usize> = (0..frets.len()).filter(|&s| frets[s].is_some()).collect();
    if !down {
        // an up-stroke is lighter and mostly catches the treble strings
        played.drain(..played.len().saturating_sub(UP_STRINGS));
    }
    let strength = h.a.clamp(0.55, 1.0) as f32;
    played
        .iter()
        .enumerate()
        .filter_map(|(k, &s)| {
            // a down-stroke reaches the low strings first, an up-stroke the high ones
            let order = if down { k } else { played.len() - 1 - k };
            let u = since - order as f64 * STRUM_STEP;
            (u >= 0.0).then(|| StringMotion {
                s,
                fret: frets[s].unwrap_or(0) as f64,
                ring: strength * (-u / (RING * 1.4)).exp() as f32,
                bend: 0.0,
                attack: Attack::Strum { down },
                since: u,
                label: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use woodshed_core::types::Vibrato;

    fn note(t: f64, d: f64, s: usize, f: i32) -> Note {
        let mut n = Note::new("n", t, d, 40 + f);
        n.string = Some(s);
        n.fret = Some(f);
        n
    }

    #[test]
    fn a_picked_note_rings_then_stops_after_it_ends() {
        let n = note(1.0, 0.5, 2, 7);
        assert!(for_notes(std::slice::from_ref(&n), 0.99).is_empty());
        let m = &for_notes(std::slice::from_ref(&n), 1.0)[0];
        assert_eq!((m.s, m.fret, m.attack), (2, 7.0, Attack::Pick));
        assert!((m.ring - 1.0).abs() < 1e-6);
        let later = for_notes(std::slice::from_ref(&n), 1.4)[0].ring;
        assert!(later < 1.0 && later > 0.5, "{later}");
        assert!(for_notes(std::slice::from_ref(&n), 1.6)[0].ring < 0.1);
        assert!(for_notes(&[n], 2.0).is_empty());
    }

    #[test]
    fn a_bend_rises_to_its_target_and_a_release_comes_back() {
        let mut n = note(0.0, 1.0, 3, 7);
        n.bend = Some(2.0);
        n.release = true;
        assert_eq!(for_notes(std::slice::from_ref(&n), 0.0)[0].bend, 0.0);
        assert!((for_notes(std::slice::from_ref(&n), 0.3)[0].bend - 2.0).abs() < 1e-6);
        assert_eq!(for_notes(std::slice::from_ref(&n), 0.3)[0].label.as_deref(), Some("bend full"));
        assert!(for_notes(std::slice::from_ref(&n), 0.85)[0].bend < 1.1);
        assert!(for_notes(std::slice::from_ref(&n), 0.999)[0].bend < 0.05);
        assert_eq!(for_notes(&[n], 0.9)[0].label.as_deref(), Some("release"));
    }

    #[test]
    fn a_measured_bend_follows_the_pitch_curve() {
        let mut n = note(0.0, 1.0, 3, 7);
        n.bend = Some(1.0);
        n.cont = Some(vec![0.0, 0.2, 1.0, 1.0, 0.9]);
        assert!((for_notes(std::slice::from_ref(&n), 0.125)[0].bend - 0.1).abs() < 1e-6);
        assert!((for_notes(&[n], 0.5)[0].bend - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_slide_carries_the_finger_from_the_last_fret() {
        let a = note(0.0, 0.5, 1, 5);
        let mut b = note(0.5, 1.0, 1, 7);
        b.art = Articulation::Slide;
        let start = for_notes(&[a.clone(), b.clone()], 0.5)[0].fret;
        let half = for_notes(&[a.clone(), b.clone()], 0.575)[0].fret;
        let done = for_notes(&[a, b], 0.8)[0].fret;
        assert_eq!((start, done), (5.0, 7.0));
        assert!((half - 6.0).abs() < 1e-6, "{half}");
    }

    #[test]
    fn measured_slide_lands_before_vibrato_and_does_not_slide_back() {
        let mut n = note(0.0, 0.2, 3, 9);
        n.art = Articulation::Slide;
        n.cont = Some(vec![-2.0, -1.75, -1.0, -0.5, 0.02, -0.15, 0.12, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(fret_at(&n, Some(7), 0.0), 7.0);
        assert!((fret_at(&n, Some(7), 0.02) - 7.25).abs() < 0.001);
        assert_eq!(fret_at(&n, Some(7), 0.1), 9.0);
        n.bend = Some(2.0);
        n.vib = Some(Vibrato { rate: 5.0, depth: 0.6, kind: VibKind::Finger });
        n.cont = Some(vec![0.0, 1.9, 2.1]);
        assert_eq!(bend_at(&n, 0.1), 1.9, "the trace already contains the vibrato");
    }

    #[test]
    fn an_exit_slide_follows_the_recorded_distance_and_timing() {
        let mut n = note(0.0, 0.2, 3, 9);
        n.slide_out = Some(SlideOut::Down);
        n.cont = Some(vec![0.0, -0.3, 0.0, -0.6, -2.0]);
        assert_eq!(fret_at(&n, None, 0.05), 9.0);
        assert!((fret_at(&n, None, 0.15) - 8.4).abs() < 0.001);
        assert_eq!(fret_at(&n, None, 0.2), 7.0);
    }

    #[test]
    fn legato_starts_softer_than_a_pick_and_says_what_it_is() {
        let mut h = note(0.0, 0.5, 2, 9);
        h.art = Articulation::Hammer;
        let mut t = note(0.0, 0.5, 4, 12);
        t.art = Articulation::Tap;
        let m = for_notes(&[h, t], 0.0);
        assert!(m[0].ring < 0.7 && m[0].attack == Attack::Hammer);
        assert_eq!(m[0].label.as_deref(), Some("hammer-on"));
        assert_eq!(m[1].attack, Attack::Tap);
    }

    #[test]
    fn finger_vibrato_rocks_the_string_but_whammy_vibrato_does_not() {
        let mut n = note(0.0, 2.0, 2, 7);
        n.vib = Some(Vibrato { rate: 5.0, depth: 0.6, kind: VibKind::Finger });
        let peak = for_notes(std::slice::from_ref(&n), 0.1)[0].bend; // half a cycle at 5 Hz
        let rest = for_notes(std::slice::from_ref(&n), 0.2)[0].bend;
        assert!((peak - 0.6).abs() < 1e-6 && rest.abs() < 1e-6, "{peak} {rest}");
        n.vib = Some(Vibrato { rate: 5.0, depth: 0.6, kind: VibKind::Bar });
        assert_eq!(for_notes(&[n], 0.1)[0].bend, 0.0);
    }

    #[test]
    fn the_newest_note_on_a_string_wins() {
        let a = note(0.0, 1.0, 0, 3);
        let b = note(0.5, 1.0, 0, 5);
        let m = for_notes(&[a, b], 0.6);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].fret, 5.0);
    }

    fn grid() -> BeatGrid {
        BeatGrid::new(120.0, (0..8).map(|i| i as f64 * 0.5).collect(), 0, 4, 1.0)
    }

    #[test]
    fn strums_on_the_beat_go_down_and_between_go_up() {
        let g = grid();
        assert!(strum_is_down(1.0, &g));
        assert!(strum_is_down(1.02, &g));
        assert!(!strum_is_down(1.25, &g));
        assert!(strum_is_down(1.5, &g)); // the next beat
    }

    #[test]
    fn a_down_strum_sweeps_from_the_low_strings_and_skips_muted_ones() {
        let g = grid();
        let c_major = [None, Some(3), Some(2), Some(0), Some(1), Some(0)];
        let hits = [StrumHit { t: 1.0, a: 1.0 }];
        let first = for_strum(&c_major, &hits, &g, 1.0);
        assert_eq!(first.iter().map(|m| m.s).collect::<Vec<_>>(), vec![1]);
        let all = for_strum(&c_major, &hits, &g, 1.0 + 4.0 * STRUM_STEP);
        assert_eq!(all.len(), 5);
        assert!(all.iter().all(|m| m.attack == Attack::Strum { down: true }));
        let up = for_strum(&c_major, &[StrumHit { t: 1.25, a: 1.0 }], &g, 1.25);
        assert_eq!(up.iter().map(|m| m.s).collect::<Vec<_>>(), vec![5]);
        let up_all = for_strum(&c_major, &[StrumHit { t: 1.25, a: 1.0 }], &g, 1.25 + 0.2);
        assert_eq!(up_all.iter().map(|m| m.s).collect::<Vec<_>>(), vec![2, 3, 4, 5]);
    }
}
