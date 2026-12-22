//! Latency calibration: the app plays a row of clicks and finds them again in what the input
//! heard. With a microphone, the clicks themselves come back, and the delay is exact. With an
//! instrument into an interface (and headphones), the player strums muted strings on each click
//! instead, and the delay includes their own feel.
//!
//! The recording starts and the clicks are scheduled exactly as in a take (the input arms first,
//! then playback starts), so the number measured here is the one the scorer must remove.

/// How many clicks, and how far apart (seconds). The gap bounds the delay we can measure.
pub const CLICKS: usize = 10;
pub const GAP: f64 = 0.6;
/// A strum may land this much before its click; anything may arrive up to `GAP - EARLY` after it.
const EARLY: f64 = 0.2;
/// Each click needs a clear transient, this many times above the quiet floor (energy, about 11 dB;
/// a noise-only window peaks at 2-3 times the floor).
const ABOVE_FLOOR: f32 = 12.0;
/// Fewer than this many clicks found and the measurement is not trusted.
const MIN_HEARD: usize = 6;
/// Spread (ms) above which the hits are too uneven to give one number.
const MAX_SPREAD_MS: f64 = 35.0;
/// Clicks played by the sound card are steady to a millisecond; a person is not.
const STEADY_MS: f64 = 4.0;

/// Song-free times (seconds from the start of playback) of the calibration clicks.
pub fn click_times() -> Vec<f64> {
    (0..CLICKS).map(|i| 0.4 + i as f64 * GAP).collect()
}

/// How long the calibration plays, tail included, so the last click's echo is recorded too.
pub fn duration() -> f64 {
    click_times().last().copied().unwrap_or(0.0) + GAP
}

#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    /// the delay to remove, rounded to a millisecond
    pub ms: f64,
    /// robust spread of the single measurements (ms)
    pub spread_ms: f64,
    pub heard: usize,
    /// true when the hits were a person's (uneven), false when the input heard the clicks
    pub played: bool,
}

/// Finds the delay between the clicks at `clicks` (seconds from the start of `x`) and what the
/// input recorded. `x` is mono at `rate`.
pub fn measure(x: &[f32], rate: u32, clicks: &[f64]) -> Result<Measured, String> {
    let hop = (rate as usize / 2000).max(1); // 0.5 ms blocks
    // first difference: removes hum and DC, sharpens attacks
    let mut e = vec![0f32; x.len() / hop];
    for (b, v) in e.iter_mut().enumerate() {
        let s = b * hop;
        *v = (s.max(1)..s + hop).map(|i| (x[i] - x[i - 1]).powi(2)).sum();
    }
    if e.is_empty() {
        return Err("Nothing was recorded. Check the input in Settings.".into());
    }
    let mut sorted = e.clone();
    sorted.sort_by(f32::total_cmp);
    let floor = sorted[sorted.len() / 5].max(1e-12);
    let block = |t: f64| ((t * rate as f64) / hop as f64).floor().max(0.0) as usize;
    let mut lats = Vec::new();
    for &c in clicks {
        let (b0, b1) = (block(c - EARLY), block(c + GAP - EARLY).min(e.len()));
        if b0 >= b1 {
            continue;
        }
        let (p, &peak) = e[b0..b1].iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, v)| (i + b0, v)).unwrap_or((b0, &0.0));
        if peak < floor * ABOVE_FLOOR {
            continue;
        }
        // the attack starts where the energy first rises out of the floor before the peak
        let mut k = p;
        while k > b0 && e[k - 1] > peak * 0.05 {
            k -= 1;
        }
        lats.push((k * hop) as f64 / rate as f64 - c);
    }
    let heard = lats.len();
    if heard < MIN_HEARD {
        return Err(format!(
            "Heard only {heard} of {} clicks. With a microphone, turn the speakers up. With an interface and headphones, strum muted strings on each click.",
            clicks.len()
        ));
    }
    // drop the odd stray hit, then summarise
    let (m, mad) = median_mad(&lats);
    let keep: Vec<f64> = lats.iter().copied().filter(|l| (l - m).abs() <= 3.0 * mad.max(0.001)).collect();
    let (m, mad) = median_mad(if keep.len() >= MIN_HEARD { &keep } else { &lats });
    let spread_ms = 1.4826 * mad * 1000.0;
    if spread_ms > MAX_SPREAD_MS {
        return Err(format!(
            "The hits were too uneven to measure ({spread_ms:.0} ms apart). Try again, as close to each click as you can."
        ));
    }
    let ms = (m * 1000.0).round();
    if ms > 400.0 {
        return Err(format!(
            "The delay came out at {ms:.0} ms, which is more than Woodshed can use. Check the input and output in Settings."
        ));
    }
    Ok(Measured { ms: ms.max(0.0), spread_ms, heard, played: spread_ms > STEADY_MS })
}

fn median_mad(v: &[f64]) -> (f64, f64) {
    let med = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let n = v.len();
        if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
    };
    let m = med(&mut v.to_vec());
    let mad = med(&mut v.iter().map(|x| (x - m).abs()).collect());
    (m, mad)
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: u32 = 48_000;

    /// small deterministic noise source
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
        }
    }

    fn room(secs: f64, noise: f32, rng: &mut Lcg) -> Vec<f32> {
        (0..(secs * R as f64) as usize).map(|_| noise * rng.next()).collect()
    }

    fn add_click(x: &mut [f32], at: f64, gain: f32) {
        let s = (at * R as f64).round() as usize;
        for j in 0..(0.03 * R as f64) as usize {
            let t = j as f32 / R as f32;
            if let Some(v) = x.get_mut(s + j) {
                *v += gain * (2.0 * std::f32::consts::PI * 1900.0 * t).sin() * (-t / 0.006).exp();
            }
        }
    }

    /// a muted strum: a noisy pick attack and a short low thump, with a bit of ringing
    fn add_strum(x: &mut [f32], at: f64, rng: &mut Lcg) {
        let s = (at * R as f64).round() as usize;
        for j in 0..(0.25 * R as f64) as usize {
            let t = j as f32 / R as f32;
            if let Some(v) = x.get_mut(s + j) {
                *v += 0.3 * rng.next() * (-t / 0.004).exp() + 0.2 * (2.0 * std::f32::consts::PI * 110.0 * t).sin() * (-t / 0.08).exp();
            }
        }
    }

    #[test]
    fn a_microphone_hearing_the_clicks_gives_the_exact_delay() {
        let mut rng = Lcg(7);
        let mut x = room(duration(), 0.002, &mut rng);
        for c in click_times() {
            add_click(&mut x, c + 0.073, 0.05);
        }
        let m = measure(&x, R, &click_times()).unwrap();
        assert!((m.ms - 73.0).abs() <= 1.0, "{m:?}");
        assert_eq!(m.heard, CLICKS);
        assert!(!m.played, "{m:?}");
    }

    #[test]
    fn strums_on_the_clicks_give_the_delay_plus_feel() {
        let mut rng = Lcg(11);
        let mut x = room(duration(), 0.002, &mut rng);
        let jitter = [-12.0, 8.0, 3.0, -6.0, 14.0, -2.0, 0.0, 9.0, -10.0, 5.0];
        for (c, j) in click_times().into_iter().zip(jitter) {
            add_strum(&mut x, c + 0.050 + j / 1000.0, &mut rng);
        }
        let m = measure(&x, R, &click_times()).unwrap();
        assert!((m.ms - 51.0).abs() <= 6.0, "{m:?}");
        assert!(m.played, "{m:?}");
    }

    #[test]
    fn a_player_ahead_of_the_click_is_not_mistaken_for_a_late_one() {
        let mut rng = Lcg(3);
        let mut x = room(duration(), 0.002, &mut rng);
        for c in click_times() {
            add_strum(&mut x, c - 0.030, &mut rng);
        }
        let m = measure(&x, R, &click_times()).unwrap();
        assert_eq!(m.ms, 0.0, "{m:?}");
    }

    #[test]
    fn silence_and_too_few_clicks_are_refused() {
        let mut rng = Lcg(5);
        let x = room(duration(), 0.002, &mut rng);
        assert!(measure(&x, R, &click_times()).is_err());
        let mut y = x.clone();
        for c in click_times().into_iter().take(4) {
            add_click(&mut y, c + 0.02, 0.05);
        }
        let e = measure(&y, R, &click_times()).unwrap_err();
        assert!(e.contains("4 of 10"), "{e}");
    }

    #[test]
    fn uneven_hits_are_refused() {
        let mut rng = Lcg(9);
        let mut x = room(duration(), 0.002, &mut rng);
        for (i, c) in click_times().into_iter().enumerate() {
            add_strum(&mut x, c + if i % 2 == 0 { 0.0 } else { 0.150 }, &mut rng);
        }
        assert!(measure(&x, R, &click_times()).is_err());
    }
}
