//! The fretting hand: where it sits on the neck and what each finger does, at song time `t`.
//! Pure, like [`crate::motion`], so the hand moves in step with the music and in slow motion
//! when the music is slowed down.
//!
//! Where the hand sits comes from the fingering solver ([`woodshed_core::fretboard`]), so the
//! hand on the neck plays exactly the fingering of the tab. Everything here is continuous in
//! `t`: a finger never jumps, it travels.

use crate::motion::{fret_at, slide_from};
use woodshed_core::fretboard::finger_for;
use woodshed_core::types::{Articulation, Note};

/// How long before its note a finger starts to come down (s).
const LEAD: f64 = 0.06;
/// The longest glide between positions (s); shorter when the notes leave less time.
const GLIDE: f64 = 0.14;
/// How long a finger takes to lift after its note ends (s).
const LIFT: f64 = 0.05;
/// A finger playing the same place again this soon stays down in between (s).
const STAY: f64 = 0.25;
/// With a rest before the next note, the hand waits this long, then takes its time to get there (s).
const REST: f64 = 0.25;
const STROLL: f64 = 0.4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finger {
    /// the fret it is over; fractional while sliding
    pub fret: f64,
    /// how far across the neck it reaches, in strings (0 = lowest string): the string it presses,
    /// or for a barre the lowest string it holds down
    pub reach: f64,
    /// 0 = lifted and curled back, 1 = pressing the string
    pub press: f32,
    /// the string it presses, when it presses one (a bend pushes the finger with the string)
    pub string: Option<usize>,
    /// it frets the note that sounds now, rather than just staying down
    pub sounds: bool,
    /// how flat it is laid across the strings: 0 = on its tip, 1 = a barre
    pub flat: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hand {
    /// where the index finger sits; fractional while the hand glides
    pub index: f64,
    /// index, middle, ring, little finger
    pub fingers: [Finger; 4],
}

/// One fretted note, as the hand plays it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    /// index of the note
    pub note: usize,
    /// the fret the index finger sits at
    pub hand: i32,
    /// 1 = index .. 4 = little
    pub finger: u8,
    /// the string is bent, which the finger behind this one helps with
    bent: bool,
    /// when the finger is down (a pull-off's lower finger waits under the higher one)
    on: f64,
    /// when it starts to lift
    off: f64,
    /// Time to clear the string before a lower note sounds.
    lift: f64,
    /// The adjacent note of a connected slide.
    prev_fret: Option<i32>,
}

/// Where a lifted finger rests: over its own fret, near the string being played, `depth` strings
/// up from the lowest. The tips lie on a slight arc, the way a relaxed hand holds them.
fn lifted(index: f64, k: usize, depth: f64, s_n: usize) -> Finger {
    const ARC: [f64; 4] = [0.35, 0.1, 0.25, 0.7];
    let reach = (depth + ARC[k]).min(s_n as f64 - 0.8);
    // Low on the neck, relax the idle fingers toward the middle of the grip
    // instead of spanning four wide frets on every note.
    let spacing = (0.68 + 0.026 * index).min(1.0);
    let fret = index + 1.5 + (k as f64 - 1.5) * spacing;
    Finger { fret, reach, press: 0.0, string: None, sounds: false, flat: 0.0 }
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn mix(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

/// How far (0..1) the hand has gone, at `t`, from a note that ended at `end` to its next one. It
/// arrives at `by`, `time` after leaving at the latest; in a rest it leaves early, as players do.
fn on_the_way(t: f64, end: f64, by: f64, time: f64) -> f64 {
    let (late, early) = (by - time, end + REST);
    let (from, time) = if early < late { (early, (by - early).min(STROLL.max(time))) } else { (late, time) };
    smooth((t - from) / time.max(1e-3))
}

/// Move in the silence first. With no gap, keep most of the sounding note
/// fretted and use its last third for the shift and landing.
fn times(a: &Note, by: f64) -> (f64, f64) {
    let gap = (by - a.t).max(0.0);
    let rest = (by - a.end()).max(0.0);
    let total = rest.max(0.32 * gap).min(LEAD + GLIDE);
    (0.3 * total, 0.7 * total)
}

impl Press {
    /// How far the note has carried the finger from its fret, `t` clamped to the note.
    fn drift(&self, n: &Note, t: f64) -> f64 {
        fret_at(n, self.prev_fret, (t - n.t).clamp(0.0, n.d)) - n.fret.unwrap_or(1) as f64
    }
    fn fret(&self, n: &Note, t: f64) -> f64 {
        n.fret.unwrap_or(1) as f64 + self.drift(n, t)
    }
}

/// The solver chooses the finger. Schedule its preparation and release here,
/// without moving the target or changing the finger to suit the animation.
pub fn plan(notes: &[Note], bass: bool) -> Vec<Press> {
    let mut out: Vec<Press> = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        // Clear *all* higher fingers, including one left down by a hammer-on.
        // Open strings have no press of their own, so check before skipping them.
        if n.art != Articulation::Slide {
            for held in out.iter_mut().rev().take(4) {
                let old = &notes[held.note];
                if old.string == n.string && old.fret > n.fret && held.off + held.lift > n.t {
                    held.lift = LIFT.min(0.3 * (n.t - old.t)).max(0.001);
                    held.off = held.off.min(n.t - held.lift);
                }
            }
        }
        let (Some(s), Some(f), Some(hand)) = (n.string, n.fret, n.hand) else { continue };
        let prev_fret = slide_from(notes, i);
        let finger = n.finger.unwrap_or_else(|| finger_for(f, hand, bass));
        let mut on = n.t;
        if let Some(a) = out.last_mut() {
            let b = &notes[a.note];
            let joined = a.note + 1 == i && b.string == Some(s) && n.t - b.end() < 0.06;
            if joined && a.hand == hand {
                if a.finger < finger && matches!(n.art, Articulation::Hammer | Articulation::Legato) {
                    a.off = n.end();
                } else if finger < a.finger && n.art == Articulation::Pull {
                    // A slide must land before another finger can be planted behind it.
                    on = if b.art == Articulation::Slide { b.t + 0.5 * b.d } else { b.t };
                }
            }
            if a.hand != hand && prev_fret.is_none() {
                let (lead, glide) = times(b, n.t);
                let leave = n.t - lead - glide;
                for held in out.iter_mut().rev().take(4) {
                    held.off = held.off.min(leave);
                }
            }
        }
        if i > 0 && n.art == Articulation::Pull && notes[i - 1].art == Articulation::Tap && notes[i - 1].string == Some(s) {
            // Prepare the landing during the tap, even though it has no left-hand press.
            on = n.t - (0.5 * (n.t - notes[i - 1].t)).min(LEAD);
        }
        out.push(Press { note: i, hand, finger, bent: n.bent().is_some(), on, off: n.end(), lift: LIFT, prev_fret });
    }
    out
}

/// Where the index finger is at `t`.
fn index_at(notes: &[Note], plan: &[Press], t: f64) -> Option<f64> {
    let j = plan.partition_point(|p| notes[p.note].t <= t).checked_sub(1);
    let Some(j) = j else {
        let p = plan.first()?;
        return Some((p.hand as f64 + p.drift(&notes[p.note], f64::NEG_INFINITY)).max(1.0));
    };
    let (a, na) = (&plan[j], &notes[plan[j].note]);
    // a slide out carries the hand away; it comes back once the note is over
    let here = (a.hand as f64 + a.drift(na, t) * (1.0 - smooth((t - na.end()) / GLIDE))).max(1.0);
    let Some(b) = plan.get(j + 1) else { return Some(here) };
    let nb = &notes[b.note];
    let there = (b.hand as f64 + b.drift(nb, nb.t)).max(1.0);
    let (lead, glide) = times(na, nb.t);
    Some(mix(here, there, on_the_way(t, na.end(), nb.t - lead, glide)))
}

/// How far across the neck the hand reaches at `t`, in strings from the lowest: from one note's
/// string to the next one's, on the way there as long as there is time.
fn depth_at(notes: &[Note], plan: &[Press], t: f64) -> f64 {
    // Fingers cross strings independently. Keep the palm over the local group
    // of strings instead of chasing every note of a fast alternating passage.
    let string = |j: usize| {
        let t0 = notes[plan[j].note].t;
        let (mut sum, mut weight) = (0.0, 0.0);
        for p in &plan[j.saturating_sub(2)..(j + 3).min(plan.len())] {
            let n = &notes[p.note];
            let w = (1.0 - (n.t - t0).abs() / 0.28).max(0.0);
            sum += w * n.string.unwrap_or(0) as f64;
            weight += w;
        }
        sum / weight
    };
    let Some(j) = plan.partition_point(|p| notes[p.note].t <= t).checked_sub(1) else { return string(0) };
    let Some(b) = plan.get(j + 1) else { return string(j) };
    let (a, tb) = (&notes[plan[j].note], notes[b.note].t);
    mix(string(j), string(j + 1), on_the_way(t, a.end(), tb, (tb - a.t).min(2.0 * GLIDE)))
}

/// The hand at song time `t`, from the plan of [`plan`].
pub fn at(notes: &[Note], plan: &[Press], s_n: usize, t: f64) -> Option<Hand> {
    let index = index_at(notes, plan, t)?;
    let depth = depth_at(notes, plan, t);
    // how far each finger is down on a string to bend
    let mut bends = [0.0; 4];
    let split = plan.partition_point(|p| p.on <= t);
    let mut fingers = std::array::from_fn(|which| {
        let rest = lifted(index, which, depth, s_n);
        let mine = |p: &&Press| p.finger as usize == which + 1;
        let last = plan[..split].iter().rev().find(mine);
        let next = plan[split..].iter().find(mine);
        // where the note it last played leaves the finger: still down, or on its way up
        let mut f = rest;
        if let Some(a) = last {
            let n = &notes[a.note];
            let s = n.string.unwrap_or(0);
            let stays = next.is_some_and(|b| {
                let m = &notes[b.note];
                b.on - a.off < STAY
                    && m.string == Some(s)
                    && (b.fret(m, m.t) - a.fret(n, n.end())).abs() < 0.01
                    && !notes[a.note + 1..b.note]
                        .iter()
                        .any(|mid| (mid.string == Some(s) && mid.fret < n.fret) || mid.hand.is_some_and(|p| p != a.hand))
            });
            let down = if stays { 1.0 } else { 1.0 - smooth((t - a.off) / a.lift) };
            bends[which] = if a.bent { down } else { 0.0 };
            if down > 0.0 {
                f = Finger {
                    fret: mix(rest.fret, a.fret(n, t), down),
                    reach: mix(rest.reach, s as f64, down),
                    press: down as f32,
                    string: Some(s),
                    sounds: t >= n.t && t < n.end(),
                    flat: 0.0,
                };
            }
            if let Some(b) = next.filter(|_| stays) {
                bends[which] = mix(bends[which], if b.bent { 1.0 } else { 0.0 }, smooth((t - (b.on - LEAD)) / LEAD));
                return f;
            }
        }
        // on its way to the next one: from wherever it is, with a little hop if it was down
        if let Some(b) = next {
            let n = &notes[b.note];
            let lead = last.map_or(LEAD, |a| {
                let gap = (b.on - notes[a.note].t).max(0.0);
                LEAD.min(0.3 * gap + 0.7 * (b.on - a.off).max(0.0))
            });
            let k = smooth((t - (b.on - lead)) / lead.max(1e-3));
            if k > 0.0 {
                bends[which] = mix(bends[which], if b.bent { 1.0 } else { 0.0 }, k);
                let s = n.string.unwrap_or(0);
                let hop = 1.0 - 2.4 * k * (1.0 - k) * f.press as f64;
                f = Finger {
                    fret: mix(f.fret, b.fret(n, n.t), k),
                    reach: mix(f.reach, s as f64, k),
                    press: (mix(f.press as f64, 1.0, k) * hop) as f32,
                    string: if k < 0.5 { f.string } else { Some(s) },
                    sounds: false,
                    flat: 0.0,
                };
            }
        }
        f
    });
    // Brace a ring-finger bend with both lower fingers when free. Fade each
    // contact independently at the nut and when another note needs the finger.
    for k in 1..4 {
        let f = fingers[k];
        for back in 1..=if k == 2 { 2 } else { 1 } {
            let help = &mut fingers[k - back];
            let target = f.fret - back as f64;
            let w = bends[k] * (1.0 - help.press as f64) * target.clamp(0.0, 1.0);
            if w > 0.0 {
                help.fret = mix(help.fret, target.max(1.0), w);
                help.reach = mix(help.reach, f.reach, w);
                if w as f32 > help.press {
                    (help.press, help.string) = (w as f32, f.string);
                }
            }
        }
    }
    keep_in_order(&mut fingers);
    Some(Hand { index, fingers })
}

/// Fingers do not trade places: one that is not down makes room for its neighbours.
fn keep_in_order(f: &mut [Finger; 4]) {
    const ROOM: f64 = 0.65;
    for k in 1..4 {
        let from = f[k - 1].fret + ROOM;
        f[k].fret = mix(f[k].fret.max(from), f[k].fret, f[k].press as f64);
    }
    for k in (0..3).rev() {
        let to = f[k + 1].fret - ROOM;
        f[k].fret = mix(f[k].fret.min(to), f[k].fret, f[k].press as f64);
    }
}

/// The hand holding a chord shape: `frets` and `fingers` per string (0 = lowest), as in
/// [`woodshed_core::chordshapes::Shape`]. A finger on several strings at one fret is a barre,
/// laid flat from the highest of them down to the lowest.
pub fn chord(frets: &[Option<i32>], fingers: &[Option<i32>]) -> Option<Hand> {
    let s_n = frets.len();
    let mut held: [Option<(i32, usize, bool)>; 4] = [None; 4];
    for s in 0..s_n {
        let (Some(f), Some(k)) = (frets[s], fingers.get(s).copied().flatten()) else { continue };
        if !(1..=4).contains(&k) || f <= 0 {
            continue;
        }
        let slot = &mut held[(k - 1) as usize];
        // the lowest string it holds is how far it reaches
        *slot = Some(slot.map_or((f, s, false), |(_, lo, _)| (f, lo.min(s), true)));
    }
    let index = held
        .iter()
        .enumerate()
        .filter_map(|(k, h)| h.map(|(f, ..)| f - k as i32))
        .min()
        .or_else(|| frets.iter().flatten().copied().filter(|&f| f > 0).min())?
        .max(1) as f64;
    // fingertips are wider than the strings are apart: side by side in one fret, each stands a
    // little closer to the bridge than the one before
    let beside = |k: usize| matches!((held[k - 1], held[k]), (Some((f, s, false)), Some((g, r, false))) if f == g && s.abs_diff(r) <= 2);
    let mut aside = [0.0; 4];
    let mut k = 0;
    while k < 4 {
        let end = (k + 1..4).take_while(|&j| beside(j)).last().unwrap_or(k);
        for j in k..=end {
            aside[j] = 0.29 * (j as f64 - (k + end) as f64 / 2.0);
        }
        k = end + 1;
    }
    // a finger with nothing to hold waits between its neighbours, or a fret on from the nearest
    let waits = |k: usize| {
        let at = |j: usize| held[j].map(|h| (j, h.0 as f64));
        match ((0..k).rev().find_map(at), (k + 1..4).find_map(at)) {
            (Some((a, f)), Some((b, g))) => mix(f, g, (k - a) as f64 / (b - a) as f64),
            (Some((a, f)), None) => f + (k - a) as f64,
            (None, Some((b, g))) => (g - (b - k) as f64).max(0.7),
            (None, None) => index + k as f64,
        }
    };
    let down: Vec<f64> = held.iter().flatten().filter(|h| !h.2).map(|h| h.1 as f64).collect();
    let depth = if down.is_empty() { s_n as f64 / 2.0 } else { down.iter().sum::<f64>() / down.len() as f64 };
    let fingers = std::array::from_fn(|k| match held[k] {
        Some((f, s, barre)) => Finger {
            fret: f as f64 + aside[k],
            reach: s as f64,
            press: 1.0,
            string: Some(s),
            sounds: true,
            flat: if barre { 1.0 } else { 0.0 },
        },
        None => Finger { fret: waits(k), ..lifted(index, k, depth, s_n) },
    });
    Some(Hand { index, fingers })
}

/// How long before a chord the hand leaves the one before it (s).
const CHANGE: f64 = 0.2;

/// The hand between two chords, at `t`: it holds `a` until shortly before `b` sounds at `then`,
/// and is there when it does. `a` was struck at `since`.
pub fn change(a: Hand, b: &Hand, since: f64, then: f64, t: f64) -> Hand {
    let time = CHANGE.min(0.45 * (then - since)).max(1e-3);
    let k = smooth((t - (then - time)) / time);
    if k <= 0.0 {
        return a;
    }
    let fingers = std::array::from_fn(|i| {
        let (p, q) = (&a.fingers[i], &b.fingers[i]);
        let stays = p.press == 1.0 && q.press == 1.0 && p.flat == q.flat && (p.fret - q.fret).abs() < 0.6 && p.reach == q.reach;
        // off the strings, across, and down again; a finger both chords share stays where it is
        let up = if stays { 1.0 } else { 1.0 - 4.0 * k * (1.0 - k) };
        Finger {
            fret: mix(p.fret, q.fret, k),
            reach: mix(p.reach, q.reach, k),
            press: (mix(p.press as f64, q.press as f64, k) * up) as f32,
            string: if k < 0.5 { p.string } else { q.string },
            sounds: stays && p.sounds,
            flat: mix(p.flat as f64, q.flat as f64, k) as f32,
        }
    });
    Hand { index: mix(a.index, b.index, k), fingers }
}

#[cfg(test)]
mod tests {
    use super::*;
    use woodshed_core::fretboard::{assign_fingering, tuning_by_id};
    use woodshed_core::types::{SlideIn, SlideOut};

    fn note(t: f64, d: f64, s: usize, f: i32, hand: i32) -> Note {
        let mut n = Note::new("n", t, d, 40 + f);
        (n.string, n.fret, n.hand) = (Some(s), Some(f), (f > 0).then_some(hand));
        n
    }

    fn hand(ns: &[Note], t: f64) -> Hand {
        at(ns, &plan(ns, false), 6, t).unwrap()
    }

    #[test]
    fn the_finger_for_the_note_presses_its_string_and_the_others_stay_lifted() {
        let ns = vec![note(0.0, 0.2, 3, 5, 5), note(0.5, 0.2, 1, 7, 5)];
        let h = hand(&ns, 0.6);
        let ring = h.fingers[2];
        assert_eq!((ring.fret, ring.reach, ring.press, ring.string, ring.sounds), (7.0, 1.0, 1.0, Some(1), true));
        // and close to it, not off on another string
        assert!(h.fingers.iter().enumerate().filter(|&(k, _)| k != 2).all(|(_, f)| f.press == 0.0 && (1.0..2.0).contains(&f.reach)));
        let early = hand(&ns, 0.5 - LEAD / 2.0).fingers[2];
        assert!(early.press > 0.0 && early.press < 1.0 && early.reach > 1.0, "on its way down");
    }

    #[test]
    fn the_hand_glides_and_arrives_before_the_note() {
        let ns = vec![note(0.0, 0.2, 3, 5, 5), note(0.5, 0.2, 3, 12, 11)];
        assert_eq!(hand(&ns, 0.29).index, 5.0);
        let mid = hand(&ns, 0.5 - LEAD - GLIDE / 2.0).index;
        assert!(mid > 5.0 && mid < 11.0, "gliding: {mid}");
        assert_eq!(hand(&ns, 0.5 - LEAD / 2.0).index, 11.0);
    }

    #[test]
    fn in_a_rest_the_hand_goes_ahead_and_waits_for_the_next_note() {
        let ns = vec![note(0.0, 0.2, 3, 5, 5), note(9.0, 0.2, 1, 12, 11)];
        assert_eq!(hand(&ns, 0.4).index, 5.0);
        let there = hand(&ns, 0.2 + REST + STROLL + 0.01);
        assert_eq!(there.index, 11.0);
        assert!(there.fingers.iter().all(|f| f.press == 0.0 && (1.0..2.0).contains(&f.reach)), "over the string it will play");
    }

    #[test]
    fn a_finger_on_its_way_does_not_cross_the_one_that_is_down() {
        // the ring finger plays the 16th fret; the little finger comes next, sliding in from there
        let mut ns = vec![note(0.0, 0.3, 4, 16, 14), note(0.3, 0.3, 3, 19, 16)];
        ns[1].slide_in = Some(SlideIn::Below);
        for k in 0..30 {
            let h = hand(&ns, 0.01 * k as f64);
            let (ring, little) = (&h.fingers[2], &h.fingers[3]);
            assert!(ring.press < 1.0 || little.fret > ring.fret, "at {k}: {ring:?} {little:?}");
        }
    }

    #[test]
    fn a_repeated_note_keeps_the_finger_down() {
        let ns: Vec<Note> = (0..4).map(|k| note(0.2 * k as f64, 0.15, 1, 5, 5)).collect();
        for k in 0..70 {
            assert_eq!(hand(&ns, 0.01 * k as f64).fingers[0].press, 1.0, "at {k}");
        }
    }

    #[test]
    fn a_hammer_on_keeps_the_lower_finger_down_and_a_pull_off_finds_it_waiting() {
        let mut ns = vec![note(0.0, 0.2, 3, 5, 5), note(0.2, 0.2, 3, 7, 5), note(0.4, 0.2, 3, 5, 5)];
        ns[1].art = Articulation::Hammer;
        ns[2].art = Articulation::Pull;
        let h = hand(&ns, 0.3);
        assert_eq!((h.fingers[0].press, h.fingers[0].sounds), (1.0, false));
        assert_eq!((h.fingers[2].press, h.fingers[2].sounds), (1.0, true));
        // pulled off from a note picked with the higher finger
        let mut ns = vec![note(0.0, 0.2, 3, 7, 5), note(0.2, 0.2, 3, 5, 5)];
        ns[1].art = Articulation::Pull;
        assert_eq!(hand(&ns, 0.1).fingers[0].press, 1.0);
    }

    #[test]
    fn a_slide_is_one_finger_carrying_the_hand() {
        let mut ns = vec![note(0.0, 0.3, 3, 5, 4), note(0.3, 0.4, 3, 9, 8)];
        ns[1].art = Articulation::Slide;
        let p = plan(&ns, false);
        assert_eq!((p[0].finger, p[1].finger, p[1].hand), (2, 2, 8));
        let h = hand(&ns, 0.35);
        assert!(h.fingers[1].fret > 5.0 && h.fingers[1].fret < 9.0 && h.fingers[1].press == 1.0);
        assert!((h.fingers[1].fret - h.index - 1.0).abs() < 1e-9, "the hand goes with it");
    }

    #[test]
    fn a_bend_is_for_the_ring_finger_and_the_one_behind_it_helps() {
        let bend = |mut n: Note| {
            n.bend = Some(2.0);
            n
        };
        // 8 bent, in the position that has the little finger over that fret
        let mut ns = vec![bend(note(0.0, 0.4, 4, 8, 5))];
        ns[0].finger = Some(3);
        let h = hand(&ns, 0.2);
        let (index, middle, ring, little) = (h.fingers[0], h.fingers[1], h.fingers[2], h.fingers[3]);
        assert_eq!((ring.fret, ring.reach, ring.press, ring.sounds), (8.0, 4.0, 1.0, true));
        assert_eq!((middle.fret, middle.string, middle.press, middle.sounds), (7.0, Some(4), 1.0, false));
        assert_eq!((index.fret, index.string, index.press, index.sounds), (6.0, Some(4), 1.0, false));
        assert_eq!(little.press, 0.0);
        // the same fret of the string before and after it is the ring finger's too, not the next string
        let mut ns = vec![note(0.0, 0.2, 4, 8, 5), bend(note(0.2, 0.3, 4, 8, 5)), note(0.5, 0.2, 4, 8, 5), note(0.7, 0.2, 5, 8, 5)];
        for n in &mut ns {
            n.locked = true;
        }
        ns.push(note(0.9, 0.2, 5, 5, 5));
        ns.last_mut().unwrap().locked = true;
        assign_fingering(&mut ns, &tuning_by_id("std"));
        assert_eq!(plan(&ns, false).iter().map(|p| p.finger).collect::<Vec<_>>(), [3, 3, 3, 4, 1]);
        // with work for the ring finger right before it, the little finger bends and the ring finger helps
        let ns = vec![note(0.0, 0.2, 3, 7, 5), bend(note(0.2, 0.4, 4, 8, 5))];
        assert_eq!(plan(&ns, false)[1].finger, 4);
        let h = hand(&ns, 0.5);
        assert!(h.fingers[3].press == 1.0 && h.fingers[2].fret == 7.0 && h.fingers[2].string == Some(4) && h.fingers[2].press == 1.0);
        // a finger that has to hold another string stays there
        let ns = vec![note(0.0, 0.6, 5, 6, 5), bend(note(0.0, 0.6, 3, 7, 5))];
        assert_eq!(hand(&ns, 0.3).fingers[1].string, Some(5));
    }

    #[test]
    fn open_strings_and_taps_leave_the_hand_alone() {
        let mut tap = note(0.5, 0.2, 1, 17, 5);
        (tap.art, tap.hand) = (Articulation::Tap, None);
        let ns = vec![note(0.0, 0.2, 3, 5, 5), note(0.25, 0.2, 2, 0, 5), tap];
        assert_eq!(plan(&ns, false).len(), 1);
        assert_eq!(hand(&ns, 0.55).index, 5.0);
    }

    /// Nothing may jump, whatever the line: over 2 ms no finger moves further than a fast hand could.
    #[test]
    fn nothing_ever_jumps() {
        use Articulation::*;
        let arts = [Pick, Pick, Hammer, Pull, Slide, Pick, Legato, Tap];
        let mut seed = 7u64;
        let mut rnd = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for case in 0..60 {
            let (mut t, mut p) = (0.0, 60i32);
            let mut ns = Vec::new();
            for _ in 0..16 {
                p = (p + rnd(11) as i32 - 5).clamp(41, 84);
                let ioi = [0.09, 0.12, 0.18, 0.25, 0.5][rnd(5) as usize];
                let mut n = Note::new("n", t, ioi * [0.6, 0.95, 1.0][rnd(3) as usize], p);
                n.art = arts[rnd(8) as usize];
                if rnd(4) == 0 {
                    n.bend = Some(2.0);
                }
                if rnd(8) == 0 {
                    n.slide_out = Some(SlideOut::Down);
                }
                ns.push(n);
                t += ioi;
            }
            assign_fingering(&mut ns, &tuning_by_id("std"));
            let pl = plan(&ns, false);
            let mut before: Option<Hand> = None;
            for k in 0..((t + 0.3) / 0.002) as usize {
                let now = k as f64 * 0.002;
                let Some(h) = at(&ns, &pl, 6, now) else { break };
                if let Some(b) = &before {
                    assert!((h.index - b.index).abs() < 1.5, "case {case} at {now:.3}: hand {} -> {}", b.index, h.index);
                    for (x, y) in h.fingers.iter().zip(&b.fingers) {
                        assert!(
                            (x.fret - y.fret).abs() < 1.5 && (x.reach - y.reach).abs() < 1.0 && (x.press - y.press).abs() < 0.35,
                            "case {case} at {now:.3}: {y:?} -> {x:?}\n{pl:#?}"
                        );
                    }
                }
                before = Some(h);
            }
        }
    }

    #[test]
    fn a_shift_does_not_abandon_the_note_at_its_attack() {
        let mut ns = woodshed_core::demo::example_transcription(woodshed_core::types::Part::Lead).notes;
        assign_fingering(&mut ns, &tuning_by_id("std"));
        let pl = plan(&ns, false);
        for p in &pl {
            let n = &ns[p.note];
            let t = n.t + n.d * 0.5;
            let h = at(&ns, &pl, 6, t).unwrap();
            let tip = h.fingers[p.finger as usize - 1];
            assert!(tip.sounds && tip.string == n.string && tip.press == 1.0, "{t}: {tip:?}");
        }
    }

    #[test]
    fn a_finger_clears_an_open_string_before_returning() {
        let ns = vec![note(0.0, 0.09, 3, 5, 5), note(0.09, 0.09, 3, 0, 5), note(0.18, 0.09, 3, 5, 5)];
        assert_eq!(hand(&ns, 0.09).fingers[0].press, 0.0);
        assert_eq!(hand(&ns, 0.18).fingers[0].press, 1.0);
    }

    #[test]
    fn a_pull_to_open_after_a_hammer_clears_both_fingers() {
        let mut ns = vec![note(0.0, 0.1, 3, 5, 5), note(0.1, 0.1, 3, 7, 5), note(0.2, 0.1, 3, 0, 5)];
        ns[1].art = Articulation::Hammer;
        ns[2].art = Articulation::Pull;
        assert_eq!(hand(&ns, 0.14).fingers.map(|f| f.press), [1.0, 0.0, 1.0, 0.0]);
        assert_eq!(hand(&ns, 0.2).fingers.map(|f| f.press), [0.0; 4]);
    }

    #[test]
    fn the_landing_finger_waits_under_a_tap() {
        let mut ns = vec![note(0.0, 0.1, 5, 12, 5), note(0.1, 0.1, 5, 5, 5)];
        (ns[0].art, ns[0].hand, ns[1].art) = (Articulation::Tap, None, Articulation::Pull);
        let waiting = hand(&ns, 0.075).fingers[0];
        assert_eq!((waiting.fret, waiting.press, waiting.sounds), (5.0, 1.0, false));
        assert!(hand(&ns, 0.1).fingers[0].sounds);
    }

    #[test]
    fn a_barre_chord_lays_the_index_finger_across_the_neck() {
        // F barre: 1 3 3 2 1 1
        let frets = [Some(1), Some(3), Some(3), Some(2), Some(1), Some(1)];
        let fingers = [Some(1), Some(3), Some(4), Some(2), Some(1), Some(1)];
        let h = chord(&frets, &fingers).unwrap();
        assert_eq!(h.index, 1.0);
        assert_eq!((h.fingers[0].fret, h.fingers[0].reach), (1.0, 0.0), "index flat down to the low E");
        assert_eq!((h.fingers[1].fret, h.fingers[1].reach), (2.0, 3.0));
        assert!(h.fingers.iter().all(|f| f.press == 1.0));
    }

    #[test]
    fn fingers_side_by_side_in_one_fret_make_room_for_each_other() {
        // A: x 0 2 2 2 0, with fingers 1 2 3
        let a = chord(&[None, Some(0), Some(2), Some(2), Some(2), Some(0)], &[None, None, Some(1), Some(2), Some(3), None]).unwrap();
        let f = a.fingers.map(|f| f.fret);
        assert!(f[0] < f[1] && f[1] < f[2] && (f[1] - 2.0).abs() < 1e-9, "{f:?}");
        // a finger stands at 0.62 of its fret, and must stay behind the wire
        assert!(f[..3].iter().all(|f| (0.3..0.95).contains(&(f - 2.0 + 0.62))), "each still in its fret: {f:?}");
        // D: x x 0 2 3 2: the two on the second fret are two strings apart, but the middle finger still
        // passes the index finger's tip on its way
        let d = chord(&[None, None, Some(0), Some(2), Some(3), Some(2)], &[None, None, None, Some(1), Some(3), Some(2)]).unwrap();
        let f = d.fingers.map(|f| f.fret);
        assert!(f[0] < f[1] && (f[0] + f[1] - 4.0).abs() < 1e-9 && f[1] - f[0] < 0.5 && f[2] == 3.0, "{f:?}");
    }

    #[test]
    fn an_idle_finger_waits_where_it_is_out_of_the_way() {
        // B5 with the ring and little fingers together: the middle one hangs over the fret between
        let b5 = chord(&[None, Some(2), Some(4), Some(4), None, None], &[None, Some(1), Some(3), Some(4), None, None]).unwrap();
        assert_eq!((b5.fingers[1].fret, b5.fingers[1].press), (3.0, 0.0));
        // E: the little finger, a fret on from the others
        let e = chord(&[Some(0), Some(2), Some(2), Some(1), Some(0), Some(0)], &[None, Some(2), Some(3), Some(1), None, None]).unwrap();
        assert_eq!((e.fingers[3].fret, e.fingers[3].press), (3.0, 0.0));
        // Em with the middle and ring fingers: the index finger stays this side of the nut
        let em = chord(&[Some(0), Some(2), Some(2), Some(0), Some(0), Some(0)], &[None, Some(2), Some(3), None, None, None]).unwrap();
        assert_eq!((em.fingers[0].fret, em.fingers[0].press), (1.0, 0.0));
    }

    #[test]
    fn a_chord_change_is_a_movement_that_arrives_in_time() {
        let am = chord(&[None, Some(0), Some(2), Some(2), Some(1), Some(0)], &[None, None, Some(2), Some(3), Some(1), None]).unwrap();
        let c = chord(&[None, Some(3), Some(2), Some(0), Some(1), Some(0)], &[None, Some(3), Some(2), None, Some(1), None]).unwrap();
        let at = |t: f64| change(am.clone(), &c, 0.0, 2.0, t);
        assert_eq!(at(1.7), am, "it holds the chord");
        assert_eq!(at(2.0).fingers.map(|f| (f.fret, f.reach, f.press)), c.fingers.map(|f| (f.fret, f.reach, f.press)));
        let mid = at(2.0 - CHANGE / 2.0);
        // Am to C: the index finger stays, the ring finger travels
        assert_eq!(mid.fingers[0].press, 1.0);
        assert!(mid.fingers[2].press < 0.1 && mid.fingers[2].reach > 1.0 && mid.fingers[2].reach < 3.0);
        let mut last = at(1.5);
        for k in 0..=250 {
            let h = at(1.5 + 0.002 * k as f64);
            for (x, y) in h.fingers.iter().zip(&last.fingers) {
                assert!(
                    (x.fret - y.fret).abs() < 0.2 && (x.reach - y.reach).abs() < 0.2 && (x.press - y.press).abs() < 0.2,
                    "a jump at {k}"
                );
            }
            last = h;
        }
    }
}
