//! The fretting hand: where it sits on the neck and what each finger does, at song time `t`.
//! Pure, like [`crate::motion`], so the hand moves in step with the music and in slow motion
//! when the music is slowed down.
//!
//! Where the hand sits comes from the fingering solver ([`woodshed_core::fretboard`]), so the
//! hand on the neck plays exactly the fingering of the tab. Everything here is continuous in
//! `t`: a finger never jumps, it travels.

use crate::motion::fret_at;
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
    /// laid flat over several strings
    pub barre: bool,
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
    /// when the finger is down (a pull-off's lower finger waits under the higher one)
    on: f64,
    /// when it starts to lift
    off: f64,
    /// the last fret played on this string, where a slide comes from
    prev_fret: Option<i32>,
}

/// Where a lifted finger rests: curled, hovering over the highest strings.
fn lifted(index: f64, k: usize, s_n: usize) -> Finger {
    Finger { fret: index + k as f64, reach: s_n as f64 - 1.5, press: 0.0, string: None, sounds: false, barre: false }
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn mix(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

/// The time to come down for a note `gap` seconds after the last one, and to glide before that.
/// Together they always fit in the gap.
fn times(gap: f64) -> (f64, f64) {
    (LEAD.min(0.4 * gap), GLIDE.min(0.6 * gap))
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

/// The fretting hand's plan for a line, in time order. Open strings and tapped notes leave the
/// hand where it is. The notes must carry a fingering (`assign_fingering`).
pub fn plan(notes: &[Note], bass: bool) -> Vec<Press> {
    let mut out: Vec<Press> = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        let (Some(s), Some(f), Some(mut hand)) = (n.string, n.fret, n.hand) else { continue };
        let prev_fret = notes[..i].iter().rev().find(|p| p.string == Some(s)).and_then(|p| p.fret);
        let mut finger = finger_for(f, hand, bass);
        let mut on = n.t;
        if let Some(a) = out.last_mut() {
            let b = &notes[a.note];
            let (same_string, fa) = (b.string == Some(s), b.fret.unwrap_or(1));
            let joined = same_string && n.t - b.end() < 0.06;
            if joined && n.art == Articulation::Slide {
                // the finger that is down does the sliding, and takes the hand along
                finger = a.finger;
                hand = (a.hand + f - fa).max(1);
            } else if joined && a.hand == hand && a.finger < finger && matches!(n.art, Articulation::Hammer | Articulation::Legato) {
                // hammered on: the lower finger stays down
                a.off = n.end();
            } else if joined && a.hand == hand && finger < a.finger && n.art == Articulation::Pull {
                // pulled off to a finger that was already waiting there
                on = b.t;
            }
            if a.hand != hand {
                // the hand leaves for the next position: the finger cannot stay behind
                let (lead, glide) = times(n.t - b.t);
                if n.art != Articulation::Slide {
                    a.off = a.off.min(n.t - lead - glide);
                }
            }
        }
        out.push(Press { note: i, hand, finger, on, off: n.end(), prev_fret });
    }
    out
}

/// Where the index finger is at `t`.
fn index_at(notes: &[Note], plan: &[Press], t: f64) -> Option<f64> {
    let j = plan.iter().rposition(|p| notes[p.note].t <= t);
    let Some(j) = j else {
        let p = plan.first()?;
        return Some(p.hand as f64 + p.drift(&notes[p.note], f64::NEG_INFINITY));
    };
    let (a, na) = (&plan[j], &notes[plan[j].note]);
    // a slide out carries the hand away; it comes back once the note is over
    let here = a.hand as f64 + a.drift(na, t) * (1.0 - smooth((t - na.end()) / GLIDE));
    let Some(b) = plan.get(j + 1) else { return Some(here) };
    let nb = &notes[b.note];
    let there = b.hand as f64 + b.drift(nb, nb.t);
    let (lead, glide) = times(nb.t - na.t);
    Some(mix(here, there, smooth((t - (nb.t - lead - glide)) / glide.max(1e-3))))
}

/// The hand at song time `t`, from the plan of [`plan`].
pub fn at(notes: &[Note], plan: &[Press], s_n: usize, t: f64) -> Option<Hand> {
    let index = index_at(notes, plan, t)?;
    let fingers = std::array::from_fn(|k| {
        let rest = lifted(index, k, s_n);
        let mine = |p: &&Press| p.finger as usize == k + 1;
        let last = plan.iter().filter(mine).take_while(|p| p.on <= t).last();
        let next = plan.iter().filter(mine).find(|p| p.on > t);
        // where the note it last played leaves the finger: still down, or on its way up
        let mut f = rest;
        if let Some(a) = last {
            let n = &notes[a.note];
            let s = n.string.unwrap_or(0);
            let stays = next.is_some_and(|b| {
                let m = &notes[b.note];
                b.on - a.off < STAY && m.string == Some(s) && (b.fret(m, m.t) - a.fret(n, n.end())).abs() < 0.01
            });
            let down = if stays { 1.0 } else { 1.0 - smooth((t - a.off) / LIFT) };
            if down > 0.0 {
                f = Finger {
                    fret: mix(rest.fret, a.fret(n, t), down),
                    reach: mix(rest.reach, s as f64, down),
                    press: down as f32,
                    string: Some(s),
                    sounds: t >= n.t && t < n.end(),
                    barre: false,
                };
            }
            if stays {
                return f;
            }
        }
        // on its way to the next one: from wherever it is, with a little hop if it was down
        if let Some(b) = next {
            let n = &notes[b.note];
            let lead = LEAD.min(last.map_or(LEAD, |a| 0.6 * (b.on - a.on)));
            let k = smooth((t - (b.on - lead)) / lead.max(1e-3));
            if k > 0.0 {
                let s = n.string.unwrap_or(0);
                let hop = 1.0 - 2.4 * k * (1.0 - k) * f.press as f64;
                f = Finger {
                    fret: mix(f.fret, b.fret(n, n.t), k),
                    reach: mix(f.reach, s as f64, k),
                    press: (mix(f.press as f64, 1.0, k) * hop) as f32,
                    string: if k < 0.5 { f.string } else { Some(s) },
                    sounds: false,
                    barre: false,
                };
            }
        }
        f
    });
    Some(Hand { index, fingers })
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
    let fingers = std::array::from_fn(|k| match held[k] {
        Some((f, s, barre)) => Finger { fret: f as f64, reach: s as f64, press: 1.0, string: Some(s), sounds: true, barre },
        None => lifted(index, k, s_n),
    });
    Some(Hand { index, fingers })
}

#[cfg(test)]
mod tests {
    use super::*;
    use woodshed_core::fretboard::{assign_fingering, tuning_by_id};
    use woodshed_core::types::SlideOut;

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
        assert!(h.fingers.iter().enumerate().filter(|&(k, _)| k != 2).all(|(_, f)| f.press == 0.0 && f.reach > 4.0));
        let early = hand(&ns, 0.5 - LEAD / 2.0).fingers[2];
        assert!(early.press > 0.0 && early.press < 1.0 && early.reach > 1.0, "on its way down");
    }

    #[test]
    fn the_hand_glides_and_arrives_before_the_note() {
        let ns = vec![note(0.0, 0.2, 3, 5, 5), note(1.0, 0.2, 3, 12, 11)];
        assert_eq!(hand(&ns, 0.6).index, 5.0);
        let mid = hand(&ns, 1.0 - LEAD - GLIDE / 2.0).index;
        assert!(mid > 5.0 && mid < 11.0, "gliding: {mid}");
        assert_eq!(hand(&ns, 1.0 - LEAD / 2.0).index, 11.0);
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
        let mut ns = vec![note(0.0, 0.3, 3, 5, 4), note(0.3, 0.4, 3, 9, 7)];
        ns[1].art = Articulation::Slide;
        let p = plan(&ns, false);
        assert_eq!((p[0].finger, p[1].finger, p[1].hand), (2, 2, 8));
        let h = hand(&ns, 0.35);
        assert!(h.fingers[1].fret > 5.0 && h.fingers[1].fret < 9.0 && h.fingers[1].press == 1.0);
        assert!((h.fingers[1].fret - h.index - 1.0).abs() < 1e-9, "the hand goes with it");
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
}
