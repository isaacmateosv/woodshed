//! What you are playing right now: a YIN pitch tracker for the live readout. The score itself
//! comes afterwards, from the full analysis of the take (woodshed-core's scorer). This is only
//! the "am I on the right note" light while you play.

/// The detected pitch of the last ~85 ms of input, as fractional MIDI, or None when nothing
/// clear is sounding (silence, noise, a strum's wash of notes).
pub fn detect(x: &[f32], sr: f64) -> Option<f64> {
    // lowest note: a 5-string bass's B (31 Hz) needs two periods in the window
    let (fmin, fmax) = (38.0, 1400.0);
    let max_lag = (sr / fmin) as usize;
    let min_lag = (sr / fmax).max(2.0) as usize;
    let w = max_lag;
    if x.len() < w + max_lag + 1 {
        return None;
    }
    let x = &x[x.len() - (w + max_lag + 1)..];
    let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    if rms < 0.004 {
        return None;
    }
    // difference function and its cumulative-mean normalisation
    let mut d = vec![0f32; max_lag + 1];
    for (tau, slot) in d.iter_mut().enumerate().skip(1) {
        let mut s = 0f32;
        for i in 0..w {
            let e = x[i] - x[i + tau];
            s += e * e;
        }
        *slot = s;
    }
    let mut cm = vec![1f32; max_lag + 1];
    let mut run = 0f32;
    for tau in 1..=max_lag {
        run += d[tau];
        cm[tau] = if run > 0.0 { d[tau] * tau as f32 / run } else { 1.0 };
    }
    // first dip under the threshold, then down to its bottom
    let thr = 0.15;
    let mut tau = min_lag;
    while tau < max_lag && cm[tau] >= thr {
        tau += 1;
    }
    if tau >= max_lag {
        return None;
    }
    while tau + 1 < max_lag && cm[tau + 1] < cm[tau] {
        tau += 1;
    }
    // parabolic interpolation for a sub-sample period
    let (a, b, c) = (cm[tau - 1] as f64, cm[tau] as f64, cm[tau + 1] as f64);
    let den = a - 2.0 * b + c;
    let t = tau as f64 + if den.abs() > 1e-12 { 0.5 * (a - c) / den } else { 0.0 };
    let f = sr / t;
    Some(69.0 + 12.0 * (f / 440.0).log2())
}

const NAMES: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
pub fn note_name(midi: i32) -> String {
    format!("{}{}", NAMES[midi.rem_euclid(12) as usize], midi.div_euclid(12) - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pluck(f: f64, sr: f64) -> Vec<f32> {
        // a few harmonics, as a string has
        (0..(sr * 0.2) as usize)
            .map(|i| {
                let t = i as f64 / sr;
                let w = 2.0 * std::f64::consts::PI * f * t;
                (0.5 * w.sin() + 0.3 * (2.0 * w).sin() + 0.15 * (3.0 * w).sin()) as f32 * 0.4
            })
            .collect()
    }

    #[test]
    fn finds_guitar_and_bass_notes() {
        for (midi, sr) in [(28.0, 48000.0), (40.0, 44100.0), (64.0, 48000.0), (88.0, 44100.0)] {
            let f = 440.0 * 2f64.powf((midi - 69.0) / 12.0);
            let got = detect(&pluck(f, sr), sr).expect("a pitch");
            assert!((got - midi).abs() < 0.1, "{midi}: got {got}");
        }
        assert_eq!(note_name(64), "E4");
        assert!(detect(&vec![0.0; 9600], 48000.0).is_none());
    }
}
