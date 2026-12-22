//! The referee: turns two engines' answers into one list of notes.

use crate::engines::Heard;
use crate::types::Note;

/// Two engines mean the same note when they agree on the pitch and start within this (s).
const SAME: f64 = 0.06;
/// Agreement below this share of the built-in notes means one of the two has lost the plot, and
/// there is no telling which: the built-in answer stands.
const LOST: f64 = 0.25;

/// For each of `notes`, the note of `heard` that is the same one. Each is used once; the
/// nearest pairs are matched first.
fn pairs(notes: &[Note], heard: &[Heard]) -> Vec<Option<usize>> {
    let mut near: Vec<(f64, usize, usize)> = Vec::new();
    for (i, n) in notes.iter().enumerate() {
        let a = heard.partition_point(|h| h.t < n.t - SAME);
        let same = heard[a..].iter().enumerate().take_while(|(_, h)| h.t <= n.t + SAME).filter(|(_, h)| h.p == n.p);
        near.extend(same.map(|(j, h)| ((h.t - n.t).abs(), i, a + j)));
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let (mut out, mut used) = (vec![None; notes.len()], vec![false; heard.len()]);
    for (_, i, j) in near {
        if out[i].is_none() && !used[j] {
            out[i] = Some(j);
            used[j] = true;
        }
    }
    out
}

/// The notes both hear, as the built-in listener describes them (it knows the bends and slides).
/// Notes the user edited stay. `Err` when the two hardly agree on anything.
pub fn agree(notes: &[Note], heard: &[Heard]) -> Result<Vec<Note>, String> {
    let m = pairs(notes, heard);
    let both = m.iter().flatten().count();
    if (both as f64) < LOST * notes.len() as f64 {
        return Err(format!("only {both} of {} notes confirmed", notes.len()));
    }
    Ok(notes.iter().zip(&m).filter(|(n, m)| m.is_some() || n.locked).map(|(n, _)| n.clone()).collect())
}

/// The engine's notes. One the built-in listener hears too keeps its techniques.
pub fn lead(notes: &[Note], heard: &[Heard]) -> Result<Vec<Note>, String> {
    let m = pairs(notes, heard);
    let both = m.iter().flatten().count();
    if (both as f64) < LOST * notes.len() as f64 {
        return Err(format!("only {both} of {} notes confirmed", notes.len()));
    }
    let mut out: Vec<Note> = notes.iter().zip(&m).filter(|(n, m)| m.is_some() || n.locked).map(|(n, _)| n.clone()).collect();
    let taken: Vec<usize> = m.into_iter().flatten().collect();
    out.extend(
        heard.iter().enumerate().filter(|(j, _)| !taken.contains(j)).map(|(j, h)| Note::new(format!("e{j}"), h.t.max(0.0), h.d, h.p)),
    );
    out.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.p.cmp(&b.p)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(t: f64, p: i32) -> Note {
        Note::new(format!("n{t}"), t, 0.2, p)
    }
    fn h(t: f64, p: i32) -> Heard {
        Heard { t, d: 0.2, p }
    }
    fn tp(v: &[Note]) -> Vec<(f64, i32)> {
        v.iter().map(|n| (n.t, n.p)).collect()
    }

    #[test]
    fn agreement_keeps_what_both_hear_as_the_listener_described_it() {
        let mut ns = vec![n(0.0, 60), n(0.5, 62), n(1.0, 64)];
        ns[0].bend = Some(2.0);
        let hs = [h(0.03, 60), h(0.5, 74), h(1.02, 64), h(1.5, 65)];
        let out = agree(&ns, &hs).unwrap();
        assert_eq!(tp(&out), [(0.0, 60), (1.0, 64)]);
        assert_eq!(out[0].bend, Some(2.0));
        assert_eq!(tp(&lead(&ns, &hs).unwrap()), [(0.0, 60), (0.5, 74), (1.0, 64), (1.5, 65)]);
    }

    #[test]
    fn one_heard_note_confirms_one_note_only() {
        let out = agree(&[n(0.0, 60), n(0.05, 60)], &[h(0.04, 60)]).unwrap();
        assert_eq!(tp(&out), [(0.05, 60)]);
    }

    #[test]
    fn an_edited_note_is_never_dropped() {
        let mut ns = vec![n(0.0, 60), n(0.5, 62)];
        ns[1].locked = true;
        assert_eq!(agree(&ns, &[h(0.0, 60)]).unwrap().len(), 2);
    }

    #[test]
    fn engines_that_hear_different_music_are_not_combined() {
        let ns: Vec<Note> = (0..20).map(|k| n(k as f64 * 0.3, 60 + k % 7)).collect();
        assert!(agree(&ns, &[h(0.0, 60)]).is_err());
        assert!(lead(&ns, &[]).is_err());
        assert_eq!(agree(&[], &[]).unwrap(), vec![]);
    }
}
