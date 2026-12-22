//! Two guitars, one on each side. Bands like the Strokes record two guitars playing different
//! parts (one strumming, one picking a riff) and pan them hard left and right. Folded to mono,
//! the riff and the chords blur into one confused line; each side on its own is nearly clean.
//! This tells when that is the case, so each side can be analysed and taught on its own.

use crate::dsp::{FilterKind, biquad};
use crate::types::Note;

/// How much of the guitar band (150 Hz–5 kHz) differs between the two channels: the side
/// signal's energy over the mid signal's. Near 0 for a mono or centred mix, 0.3–1 for guitars
/// panned apart that play different things.
pub fn side_share(l: &[f32], r: &[f32], sr: f64) -> f64 {
    let n = l.len().min(r.len());
    if n == 0 {
        return 0.0;
    }
    let band = |x: &[f32]| {
        let mut y = x[..n].to_vec();
        biquad(&mut y, FilterKind::Highpass, 150.0, sr, std::f64::consts::FRAC_1_SQRT_2);
        biquad(&mut y, FilterKind::Lowpass, 5000.0, sr, std::f64::consts::FRAC_1_SQRT_2);
        y
    };
    let (l, r) = (band(l), band(r));
    let (mut mid, mut side) = (0.0f64, 0.0f64);
    for i in 0..n {
        let (a, b) = (l[i] as f64, r[i] as f64);
        mid += (0.5 * (a + b)).powi(2);
        side += (0.5 * (a - b)).powi(2);
    }
    if mid <= 0.0 { 0.0 } else { side / mid }
}

/// Worth listening to each side alone: the channels differ clearly in the guitar band.
pub const PANNED: f64 = 0.12;

/// The share of `a`'s notes that `b` also has (onset within 50 ms, same pitch).
pub fn shared(a: &[Note], b: &[Note]) -> f64 {
    if a.is_empty() {
        return 0.0;
    }
    a.iter().filter(|n| b.iter().any(|m| (m.t - n.t).abs() < 0.05 && m.p == n.p)).count() as f64 / a.len() as f64
}

/// Two sides play different parts: each has a line of its own (at least 8 notes), and most of
/// each side's notes are not on the other side. A guitar part double-tracked left and right
/// (the same part twice, as rock records often do) shares most of its notes and is one part.
pub fn different_parts(left: &[Note], right: &[Note]) -> bool {
    left.len() >= 8 && right.len() >= 8 && shared(left, right) < 0.5 && shared(right, left) < 0.5
}
