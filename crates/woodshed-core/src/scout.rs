//! The scout: a quick look at a recording before anything is transcribed. It reports facts, not
//! decisions; [`crate::plan`] turns them into which engines to use. A fact belongs here only when
//! a rule there needs it.

use crate::dsp::{FilterKind, biquad};

/// How the guitar sounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// notes ring and decay: a clean or acoustic guitar
    Clean,
    /// an amplifier holds every note at one level
    Driven,
    /// in between, or not enough to tell
    Unsure,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scene {
    pub tone: Tone,
    /// something plays below a guitar's lowest note: a bass or a kick drum
    pub band: bool,
    /// what `tone` was read from: peak over RMS in one-second windows (dB, median)
    pub crest_db: f64,
    /// what `band` was read from: energy below 65 Hz against the rest (dB)
    pub low_db: f64,
}

/// Crest factors from here up are clean, and up to `DRIVEN_DB` driven.
const CLEAN_DB: f64 = 12.0;
const DRIVEN_DB: f64 = 9.0;
/// More low end than a guitar's body and the room leave behind.
const BAND_DB: f64 = -30.0;

/// Looks at mono samples at rate `sr`.
pub fn scout(x: &[f32], sr: f64) -> Scene {
    let energy = |x: &[f32]| x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
    let total = energy(x);
    let win = (sr as usize).max(1);
    let loud = (total / x.len().max(1) as f64).sqrt();
    let mut crest: Vec<f64> = x
        .chunks_exact(win)
        .filter_map(|w| {
            let rms = (energy(w) / win as f64).sqrt();
            let peak = w.iter().fold(0.0f64, |m, v| m.max((*v as f64).abs()));
            // silence and fades say nothing about the tone
            (rms > 0.25 * loud && rms > 1e-5).then(|| 20.0 * (peak / rms).log10())
        })
        .collect();
    if crest.len() < 3 || !total.is_finite() {
        return Scene { tone: Tone::Unsure, band: false, crest_db: 0.0, low_db: f64::NEG_INFINITY };
    }
    crest.sort_by(f64::total_cmp);
    let crest_db = crest[crest.len() / 2];
    let mut low = x.to_vec();
    for _ in 0..3 {
        biquad(&mut low, FilterKind::Lowpass, 65.0, sr, std::f64::consts::FRAC_1_SQRT_2);
    }
    biquad(&mut low, FilterKind::Highpass, 28.0, sr, std::f64::consts::FRAC_1_SQRT_2);
    let low_db = 10.0 * (energy(&low) / total).max(1e-12).log10();
    let tone = if crest_db >= CLEAN_DB {
        Tone::Clean
    } else if crest_db <= DRIVEN_DB {
        Tone::Driven
    } else {
        Tone::Unsure
    };
    Scene { tone, band: low_db > BAND_DB, crest_db, low_db }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 22050.0;

    /// Plucked notes, four a second, at 196 Hz.
    fn plucks(decay: f64) -> Vec<f32> {
        (0..(6.0 * SR) as usize)
            .map(|i| {
                let t = i as f64 / SR;
                ((std::f64::consts::TAU * 196.0 * t).sin() * (-(t % 0.25) * decay).exp() * ((t % 0.25) / 0.008).min(1.0) * 0.5) as f32
            })
            .collect()
    }

    #[test]
    fn a_ringing_guitar_is_clean_and_a_squashed_one_is_driven() {
        let clean = plucks(25.0);
        let driven: Vec<f32> = clean.iter().map(|v| (v * 400.0).tanh() * 0.4).collect();
        assert_eq!(scout(&clean, SR).tone, Tone::Clean);
        assert_eq!(scout(&driven, SR).tone, Tone::Driven);
        // one loud thump does not make a driven guitar clean
        let mut thump = driven;
        thump[50_000] = 1.0;
        assert_eq!(scout(&thump, SR).tone, Tone::Driven);
    }

    #[test]
    fn a_bass_under_the_guitar_is_a_band() {
        let mut x = plucks(25.0);
        assert!(!scout(&x, SR).band);
        for (i, v) in x.iter_mut().enumerate() {
            *v += 0.1 * (std::f64::consts::TAU * 49.0 * i as f64 / SR).sin() as f32;
        }
        assert!(scout(&x, SR).band);
    }

    #[test]
    fn nothing_to_hear_is_unsure() {
        for x in [vec![], vec![0.0; 100], vec![0.0; 200_000], vec![f32::NAN; 200_000]] {
            let s = scout(&x, SR);
            assert_eq!((s.tone, s.band), (Tone::Unsure, false));
        }
    }
}
