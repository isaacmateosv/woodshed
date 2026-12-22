//! Scoring a transcription against the truth, with the measures the research papers use, so the
//! numbers can be compared with theirs.

/// Hits, misses and false alarms.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Marks {
    /// share of what was reported that is right
    pub precision: f64,
    /// share of the truth that was found
    pub recall: f64,
    pub f1: f64,
}

fn marks(hits: usize, truth: usize, found: usize) -> Marks {
    let share = |n: usize| if n == 0 { 0.0 } else { hits as f64 / n as f64 };
    Marks {
        precision: share(found),
        recall: share(truth),
        f1: if truth + found == 0 { 0.0 } else { 2.0 * hits as f64 / (truth + found) as f64 },
    }
}

/// The most pairs within `tol`, each time used once. Walking both in order is optimal when every
/// time has the same tolerance.
fn hits(a: &mut [f64], b: &mut [f64], tol: f64) -> usize {
    a.sort_by(f64::total_cmp);
    b.sort_by(f64::total_cmp);
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        // a hair of slack, for times written with a few decimals
        if (a[i] - b[j]).abs() <= tol + 1e-9 {
            (i, j, n) = (i + 1, j + 1, n + 1);
        } else if a[i] < b[j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    n
}

/// Notes as (start, MIDI pitch): right when the pitch is, and the start is within 50 ms.
pub fn notes(truth: &[(f64, i32)], found: &[(f64, i32)]) -> Marks {
    let at = |v: &[(f64, i32)], p: i32| v.iter().filter(|n| n.1 == p).map(|n| n.0).collect::<Vec<f64>>();
    let n = (0..=127).map(|p| hits(&mut at(truth, p), &mut at(found, p), 0.05)).sum();
    marks(n, truth.len(), found.len())
}

/// Beats: right within 70 ms.
pub fn beats(truth: &[f64], found: &[f64]) -> Marks {
    marks(hits(&mut truth.to_vec(), &mut found.to_vec(), 0.07), truth.len(), found.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_count_when_pitch_and_start_are_right() {
        let truth = [(0.0, 60), (0.5, 62), (1.0, 64), (1.5, 65)];
        assert_eq!(notes(&truth, &truth).f1, 1.0);
        // one late, one an octave off, one extra
        let m = notes(&truth, &[(0.04, 60), (0.6, 62), (1.0, 76), (1.5, 65), (1.5, 67)]);
        assert_eq!((m.precision, m.recall), (0.4, 0.5));
        assert_eq!(notes(&truth, &[]), Marks::default());
        // two reports of one note are one hit
        assert_eq!(notes(&[(0.0, 60)], &[(0.0, 60), (0.02, 60)]).precision, 0.5);
    }

    #[test]
    fn close_beats_are_paired_once_each() {
        assert_eq!(beats(&[0.0, 0.1], &[0.06, 0.12]).f1, 1.0);
        assert_eq!(beats(&[0.0, 0.5, 1.0, 1.5], &[0.0, 1.0]).recall, 0.5);
    }
}
