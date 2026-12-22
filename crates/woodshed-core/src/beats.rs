//! From a beat engine's activity (how likely a beat is, frame by frame) to a beat grid. The
//! engine says where beats seem to be; this finds the one regular pulse that explains it best,
//! so a quiet bar leaves no gap and a stray peak adds no beat.

use crate::engines::Activity;
use crate::js::fixed;
use crate::types::BeatGrid;

const SLOWEST: f64 = 55.0;
const FASTEST: f64 = 215.0;
const TEMPI: usize = 40;
/// What a step costs for leaving the tempo (times the squared log ratio).
const TIGHT: f64 = 100.0;
/// One frame counts for no more than this, for or against (log-odds).
const CLIP: f64 = 3.0;
/// Beats that average less than this (log-odds) are guesses.
const CLEAR: f64 = -1.0;

/// The best chain of beats at about `period` frames, and what it scores.
fn chain(level: &[f64], period: f64) -> (f64, Vec<usize>) {
    let n = level.len();
    let (lo, hi) = (((period * 0.6) as usize).max(1), (period * 1.6) as usize);
    let cost: Vec<f64> = (lo..=hi).map(|d| TIGHT * (d as f64 / period).ln().powi(2)).collect();
    let (mut score, mut from) = (vec![0.0f64; n], vec![usize::MAX; n]);
    for t in 0..n {
        let mut best = (f64::NEG_INFINITY, usize::MAX);
        for d in lo..=hi.min(t) {
            let s = score[t - d] - cost[d - lo];
            if s > best.0 {
                best = (s, t - d);
            }
        }
        score[t] = level[t];
        // near the start a chain may begin here; later, it must have come from somewhere
        if best.1 != usize::MAX && (best.0 > 0.0 || t > hi) {
            score[t] += best.0;
            from[t] = best.1;
        }
    }
    let tail = n.saturating_sub((period * 1.2) as usize);
    let Some(end) = (tail..n).max_by(|&a, &b| score[a].total_cmp(&score[b])) else { return (f64::NEG_INFINITY, vec![]) };
    let mut out = vec![end];
    while from[out[out.len() - 1]] != usize::MAX {
        out.push(from[out[out.len() - 1]]);
    }
    out.reverse();
    (score[end], out)
}

/// How much more bar-like the beats of phase `k` in a bar of `bar` are than the others.
fn bar_fit(down: &[f64], bar: usize, k: usize) -> f64 {
    let (mut on, mut off) = ((0.0, 0usize), (0.0, 0usize));
    for (i, v) in down.iter().enumerate() {
        let side = if i % bar == k { &mut on } else { &mut off };
        *side = (side.0 + v, side.1 + 1);
    }
    on.0 / on.1.max(1) as f64 - off.0 / off.1.max(1) as f64
}

/// The beat grid (a bar of three or four), or why there is none to be had.
pub fn decode(a: &Activity, duration: f64) -> Result<BeatGrid, String> {
    let n = a.beat.len();
    if !(0.005..=0.05).contains(&a.hop) || a.down.len() != n || ((n as f64 * a.hop) - duration).abs() > 1.0 {
        return Err(format!("{n} frames of {} s for {duration:.1} s", a.hop));
    }
    if a.beat.iter().chain(&a.down).any(|v| !v.is_finite()) {
        return Err("impossible activity".into());
    }
    let near = |v: &[f32], t: usize| (t.saturating_sub(1)..(t + 2).min(n)).map(|i| v[i] as f64).fold(-CLIP, f64::max).min(CLIP);
    // a frame beside the peak is worth a little less than the peak
    let level: Vec<f64> = (0..n).map(|t| (near(&a.beat, t) - 0.5).max((a.beat[t] as f64).clamp(-CLIP, CLIP))).collect();
    let best = (0..TEMPI)
        .map(|k| SLOWEST * (FASTEST / SLOWEST).powf(k as f64 / (TEMPI - 1) as f64))
        .map(|bpm| chain(&level, 60.0 / bpm / a.hop))
        .fold((f64::NEG_INFINITY, vec![]), |a, b| if b.0 > a.0 { b } else { a })
        .1;
    if best.len() < 8 {
        return Err("too short for a beat".into());
    }
    let clear = best.iter().map(|&t| level[t]).sum::<f64>() / best.len() as f64;
    if clear < CLEAR {
        return Err(format!("no clear beat ({clear:.1})"));
    }
    let down: Vec<f64> = best.iter().map(|&t| near(&a.down, t)).collect();
    let (_, bar, downbeat) = [4usize, 3]
        .iter()
        .flat_map(|&bar| (0..bar).map(move |k| (bar, k)))
        .map(|(bar, k)| (bar_fit(&down, bar, k), bar, k))
        .fold((f64::NEG_INFINITY, 4, 0), |a, b| if b.0 > a.0 { b } else { a });
    // between the frames: the peak of a parabola through the three around each beat
    let mut beats: Vec<f64> = best
        .iter()
        .map(|&t| {
            let shift = if t > 0 && t + 1 < n {
                let (l, m, r) = (a.beat[t - 1] as f64, a.beat[t] as f64, a.beat[t + 1] as f64);
                let bend = l - 2.0 * m + r;
                if m >= l && m >= r && bend < 0.0 { 0.5 * (l - r) / bend } else { 0.0 }
            } else {
                0.0
            };
            (t as f64 + shift) * a.hop
        })
        .collect();
    // over a few bars, so that the coarse frames do not round the tempo
    let span = (beats.len() - 1).min(16);
    let mut gaps: Vec<f64> = beats.windows(span + 1).map(|w| (w[span] - w[0]) / span as f64).collect();
    gaps.sort_by(f64::total_cmp);
    let ibi = gaps[gaps.len() / 2];
    // beats for the notes before the first and after the last
    let mut downbeat = downbeat;
    while beats[0] - ibi > -0.5 * ibi {
        beats.insert(0, beats[0] - ibi);
        downbeat = (downbeat + 1) % bar;
    }
    while beats[beats.len() - 1] < duration {
        beats.push(beats[beats.len() - 1] + ibi);
    }
    let sure = (1.0 / (1.0 + (-clear).exp())).clamp(0.0, 1.0);
    Ok(BeatGrid::new(fixed(60.0 / ibi, 1), beats.iter().map(|b| fixed(*b, 4)).collect(), downbeat, bar, fixed(sure, 2)))
}

/// The same beats evened out for a click: each on the line through its neighbours.
pub fn evened(grid: &BeatGrid) -> BeatGrid {
    let b = &grid.beats;
    let beats = (0..b.len())
        .map(|i| {
            let (lo, hi) = (i.saturating_sub(8), (i + 9).min(b.len()));
            let m = (hi - lo) as f64;
            let (mx, my) = ((lo + hi - 1) as f64 / 2.0, b[lo..hi].iter().sum::<f64>() / m);
            let (xy, xx) = (lo..hi).fold((0.0, 0.0), |(xy, xx), j| (xy + (j as f64 - mx) * (b[j] - my), xx + (j as f64 - mx).powi(2)));
            fixed(my + if xx > 0.0 { xy / xx * (i as f64 - mx) } else { 0.0 }, 4)
        })
        .collect();
    BeatGrid { beats, ..grid.clone() }
}

/// How fast the player counts against the beat as heard. No listener, human or not, can always
/// tell 70 BPM from 140, so the player has the last word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pace {
    Half,
    #[default]
    AsHeard,
    Double,
}

/// The grid counted at `pace`. Bars keep their number of beats and their first beat. A bar
/// counted in eighths has one right pace and stays.
pub fn paced(g: &BeatGrid, pace: Pace) -> BeatGrid {
    if g.beat_unit != 4 || g.beats.len() < 2 {
        return g.clone();
    }
    match pace {
        Pace::AsHeard => g.clone(),
        Pace::Half => BeatGrid {
            bpm: fixed(g.bpm / 2.0, 1),
            beats: g.beats.iter().copied().skip(g.downbeat % 2).step_by(2).collect(),
            downbeat: g.downbeat / 2,
            ..g.clone()
        },
        Pace::Double => {
            let mut beats: Vec<f64> = g.beats.windows(2).flat_map(|w| [w[0], fixed((w[0] + w[1]) / 2.0, 4)]).collect();
            beats.push(g.beats[g.beats.len() - 1]);
            BeatGrid { bpm: fixed(g.bpm * 2.0, 1), beats, downbeat: (g.downbeat * 2) % g.beats_per_bar.max(1), ..g.clone() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: f64 = 0.02;

    /// Peaks at `beats`, every `bar`th from `first` a downbeat.
    fn activity(beats: &[f64], bar: usize, first: usize, secs: f64) -> Activity {
        let n = (secs / HOP) as usize + 1;
        let mut a = Activity { hop: HOP, beat: vec![-6.0; n], down: vec![-6.0; n] };
        for (i, t) in beats.iter().enumerate() {
            let f = (t / HOP).round() as usize;
            a.beat[f] = 3.0;
            if i % bar == first {
                a.down[f] = 2.0;
            }
        }
        a
    }

    fn on(g: &BeatGrid, bpm: f64, t0: f64) -> bool {
        let ibi = 60.0 / bpm;
        g.beats.iter().all(|t| (((t - t0) / ibi + 0.5).rem_euclid(1.0) - 0.5).abs() * ibi < 0.03)
    }

    #[test]
    fn a_gap_is_filled_and_a_stray_peak_ignored() {
        let mut beats: Vec<f64> = (0..60).map(|k| 0.3 + 0.5 * k as f64).collect();
        beats.drain(20..26);
        let mut a = activity(&beats, 1000, 999, 30.5);
        a.beat[(7.55 / HOP) as usize] = 3.0;
        let g = decode(&a, 30.5).unwrap();
        assert!((g.bpm - 120.0).abs() < 1.0, "{}", g.bpm);
        assert!(on(&g, 120.0, 0.3), "{:?}", g.beats);
    }

    #[test]
    fn bars_of_three_and_four_start_where_the_engine_says() {
        for (bar, first) in [(4, 0), (4, 2), (3, 1)] {
            let beats: Vec<f64> = (0..48).map(|k| 0.1 + 0.6 * k as f64).collect();
            let g = decode(&activity(&beats, bar, first, 29.0), 29.0).unwrap();
            assert_eq!(g.beats_per_bar, bar);
            assert!((g.beats[g.downbeat] - beats[first]).abs() < 0.03, "{bar} {first}: {}", g.beats[g.downbeat]);
        }
    }

    #[test]
    fn a_drifting_tempo_is_followed() {
        let mut t = 0.2;
        let beats: Vec<f64> = (0..60)
            .map(|k| {
                let b = t;
                t += 0.5 + 0.0015 * k as f64;
                b
            })
            .collect();
        let g = decode(&activity(&beats, 4, 0, t), t).unwrap();
        assert!(beats.iter().all(|b| g.beats.iter().any(|c| (b - c).abs() < 0.03)));
    }

    #[test]
    fn the_click_is_even() {
        let beats: Vec<f64> = (0..60).map(|k| 0.2 + 60.0 / 138.0 * k as f64).collect();
        let g = evened(&decode(&activity(&beats, 4, 0, 26.5), 26.5).unwrap());
        assert!((g.bpm - 138.0).abs() < 1.0, "{}", g.bpm);
        assert!(g.beats.windows(2).all(|w| ((w[1] - w[0]) * 138.0 / 60.0 - 1.0).abs() < 0.03));
    }

    #[test]
    fn half_and_double_time_keep_the_bar_line() {
        for downbeat in 0..4 {
            let g = BeatGrid::new(120.0, (0..33).map(|k| 0.5 * k as f64).collect(), downbeat, 4, 1.0);
            let bar = g.beats[downbeat];
            for (pace, bpm) in [(Pace::Half, 60.0), (Pace::Double, 240.0), (Pace::AsHeard, 120.0)] {
                let p = paced(&g, pace);
                assert_eq!(p.bpm, bpm);
                assert!(p.beats.windows(2).all(|w| (w[1] - w[0] - 60.0 / bpm).abs() < 1e-9));
                // the bar line as heard is still one
                let k = p.beats.iter().position(|t| (t - bar).abs() < 1e-9).unwrap();
                assert_eq!(k % 4, p.downbeat, "{pace:?} {downbeat}");
            }
        }
        let odd = BeatGrid { beat_unit: 8, ..BeatGrid::new(360.0, vec![0.0, 0.2, 0.4], 0, 7, 1.0) };
        assert_eq!(paced(&odd, Pace::Half), odd);
    }

    #[test]
    fn nonsense_is_refused() {
        let ok = activity(&[1.0, 2.0], 4, 0, 20.0);
        let n = ok.beat.len();
        let bad = [
            Activity { hop: 0.0, ..ok.clone() },
            Activity { hop: f64::NAN, ..ok.clone() },
            Activity { down: vec![], ..ok.clone() },
            Activity { beat: vec![f32::NAN; n], ..ok.clone() },
            Activity { beat: vec![-9.0; n], ..ok.clone() },
            Activity { hop: 0.02, beat: vec![], down: vec![] },
        ];
        for a in bad {
            assert!(decode(&a, 20.0).is_err());
        }
        assert!(decode(&Activity { hop: 0.02, beat: vec![], down: vec![] }, 0.0).is_err());
    }
}
