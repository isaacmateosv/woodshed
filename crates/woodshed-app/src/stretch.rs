//! Slowing a recording down without changing its pitch: WSOLA (waveform-similarity overlap-add).
//!
//! Output is built from Hann-windowed frames at a fixed hop. Each frame is read from the source
//! near where the slowed-down clock says it should be (the "nominal" position). It is then
//! nudged, by up to [`TOL`] samples, to wherever the waveform best continues the previous frame.
//! That nudge keeps the phase continuous, so the result has no flanging and no pitch change.
//! The search runs on a 4x decimated mono guide, then is refined at full rate. That makes it
//! cheap enough to run inside the audio callback, one hop at a time.
//!
//! Every source (the mix, or each stem, plus the synth guide) is cut at the same positions.
//! The mixer can therefore change their levels at any moment without re-processing anything.

/// Frame length (46 ms at 44.1 kHz): long enough for a bass note's period, short enough for attacks.
pub const N: usize = 2048;
/// Output hop: 50% overlap, where periodic Hann windows sum to exactly one.
pub const HOP: usize = N / 2;
/// How far a frame may move to line up with the previous one (±11.6 ms).
pub const TOL: usize = 512;
const DEC: usize = 4;

pub fn hann() -> Vec<f32> {
    (0..N).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos()) as f32).collect()
}

/// A mono guide decimated by [`DEC`] (box filter), for the alignment search.
pub fn guide(mono: &[f32]) -> Vec<f32> {
    mono.chunks(DEC).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect()
}

/// Picks the read position for the next frame: near `nominal`, continuing from `natural`
/// (where the previous frame's next frame would have started). Positions are full-rate
/// samples; `g` is [`guide`] of the source.
pub fn best_offset(mono: &[f32], g: &[f32], nominal: i64, natural: i64) -> i64 {
    let len = mono.len() as i64;
    // the region compared: the first half of the frame, where it overlaps the previous one
    let span = HOP as i64;
    if natural < 0 || natural + span > len {
        return nominal.clamp(0, (len - 1).max(0));
    }
    let lo = (nominal - TOL as i64).max(0);
    let hi = (nominal + TOL as i64).min(len - span);
    if hi <= lo {
        return nominal.clamp(0, (len - 1).max(0));
    }
    // coarse: on the decimated guide
    let (gs, gn) = ((span as usize) / DEC, natural as usize / DEC);
    let corr = |a: &[f32], b: &[f32]| -> f32 {
        let (mut ab, mut bb) = (0f32, 1e-9f32);
        for (x, y) in a.iter().zip(b) {
            ab += x * y;
            bb += y * y;
        }
        ab / bb.sqrt()
    };
    let target = &g[gn.min(g.len())..(gn + gs).min(g.len())];
    let mut best = (f32::MIN, nominal.clamp(lo, hi));
    let mut k = lo as usize / DEC;
    while k * DEC <= hi as usize {
        if k + target.len() <= g.len() {
            let c = corr(target, &g[k..k + target.len()]);
            if c > best.0 {
                best = (c, (k * DEC) as i64);
            }
        }
        k += 1;
    }
    // fine: ±DEC samples at full rate, on every 2nd sample of the span (no allocation: this runs
    // in the audio callback)
    let n0 = natural as usize;
    let at = |p: usize| -> f32 {
        let (mut ab, mut bb) = (0f32, 1e-9f32);
        let mut i = 0;
        while i < span as usize {
            let y = mono[p + i];
            ab += mono[n0 + i] * y;
            bb += y * y;
            i += 2;
        }
        ab / bb.sqrt()
    };
    let (mut fbest, mut fpos) = (f32::MIN, best.1);
    for p in (best.1 - DEC as i64).max(lo)..=(best.1 + DEC as i64).min(hi) {
        let c = at(p as usize);
        if c > fbest {
            fbest = c;
            fpos = p;
        }
    }
    fpos
}

#[cfg(test)]
/// Offline stretch of one or more channels that share a timeline (used by tests and exports).
/// `speed` < 1 slows down. Returns the channels, each about `len / speed` long.
pub fn stretch(channels: &[&[f32]], mono: &[f32], speed: f64) -> Vec<Vec<f32>> {
    let len = mono.len();
    let w = hann();
    let g = guide(mono);
    let frames = ((len as f64 / speed) / HOP as f64).ceil() as usize + 1;
    let mut out = vec![vec![0f32; frames * HOP + N]; channels.len()];
    let mut prev: Option<i64> = None;
    for k in 0..frames {
        let nominal = (k as f64 * HOP as f64 * speed).round() as i64;
        if nominal >= len as i64 {
            break;
        }
        let pos = match prev {
            Some(p) if (speed - 1.0).abs() > 1e-9 => best_offset(mono, &g, nominal, p + HOP as i64),
            _ => nominal,
        };
        for (c, ch) in channels.iter().enumerate() {
            let o = &mut out[c][k * HOP..k * HOP + N];
            for i in 0..N {
                let j = pos as usize + i;
                if j < ch.len() {
                    o[i] += w[i] * ch[j];
                }
            }
        }
        prev = Some(pos);
    }
    let n_out = (len as f64 / speed).round() as usize;
    out.iter_mut().for_each(|c| c.truncate(n_out));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn freq(x: &[f32], sr: f64) -> f64 {
        // zero crossings over the steady middle
        let m = &x[x.len() / 4..x.len() * 3 / 4];
        let z = m.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        z as f64 * sr / m.len() as f64
    }

    #[test]
    fn identity_at_full_speed() {
        let x: Vec<f32> = (0..44100).map(|i| (i as f32 * 0.013).sin() * 0.5 + (i as f32 * 0.0021).cos() * 0.2).collect();
        let y = &stretch(&[&x], &x, 1.0)[0];
        // away from the first half-frame (where the window fades in), the signal is untouched
        let err = x[N..x.len() - N].iter().zip(&y[N..x.len() - N]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(err < 1e-4, "{err}");
    }

    #[test]
    fn half_speed_keeps_pitch_and_doubles_length() {
        let sr = 44100.0;
        for f0 in [82.4, 220.0, 659.3] {
            let x: Vec<f32> =
                (0..(sr as usize * 2)).map(|i| (2.0 * std::f64::consts::PI * f0 * i as f64 / sr).sin() as f32 * 0.6).collect();
            let y = &stretch(&[&x], &x, 0.5)[0];
            assert!((y.len() as f64 / x.len() as f64 - 2.0).abs() < 0.01);
            let f = freq(y, sr);
            assert!((f / f0 - 1.0).abs() < 0.01, "{f0} Hz came out at {f}");
            // no holes: the level stays even (WSOLA's failure mode is a beating, dipping level)
            let rms: Vec<f32> =
                y[N..y.len() - N].chunks(2048).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect();
            let (lo, hi) = rms.iter().fold((f32::MAX, 0f32), |(a, b), &v| (a.min(v), b.max(v)));
            assert!(lo / hi > 0.85, "{f0} Hz: level swings {lo}..{hi}");
        }
    }
}
