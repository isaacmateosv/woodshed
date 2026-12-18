//! Strummed-chord playback: six Karplus–Strong strings plucked in strum order (low to high on a
//! downstroke, high to low on an upstroke) a few milliseconds apart. Strings left out of the next
//! chord are muted. Used for play-along in the rhythm view and for synthetic chord tests.

use serde::{Deserialize, Serialize};

use crate::chordshapes::{chord_shape, shape_pitches};
use crate::dsp::{FilterKind, biquad};
use crate::js::jround;
use crate::synth::{Lcg, add_clicks, midi_hz};
use crate::types::{Chord, ChordQuality, Tuning};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrumDir {
    #[serde(rename = "D")]
    Down,
    #[serde(rename = "U")]
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrumEvent {
    pub t: f64,
    pub dir: StrumDir,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acc: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct StrumRenderOptions {
    pub sr: f64,
    pub from: f64,
    /// None = end of the last chord
    pub to: Option<f64>,
    pub speed: f64,
    pub count_in: f64,
    pub clicks: Vec<f64>,
    pub accent: Vec<usize>,
    pub gain: f64,
    pub drive: f64,
}

impl StrumRenderOptions {
    pub fn new(sr: f64) -> Self {
        StrumRenderOptions { sr, from: 0.0, to: None, speed: 1.0, count_in: 0.0, clicks: vec![], accent: vec![], gain: 0.6, drive: 0.2 }
    }
}

struct Str {
    buf: Vec<f32>,
    w: usize,
    l: f64,
    g: f64,
    s: f64,
    prev: f64,
    on: bool,
    ex_pos: i64,
    ex_len: i64,
    ex_amp: f64,
    ex_lp: f64,
}

struct Ev {
    s: usize,
    at: f64,
    pitch: Option<i32>,
    amp: f64,
}

pub fn render_strums(chords: &[Chord], strums: &[StrumEvent], tuning: &Tuning, o: &StrumRenderOptions) -> Vec<f32> {
    let (sr, speed, lead, from) = (o.sr, o.speed, o.count_in, o.from);
    let to = o.to.unwrap_or_else(|| chords.last().map_or(1.0, |c| c.t + c.d));
    let total = ((((to - from + lead) / speed) * sr).ceil() as i64 + 1).max(1) as usize;
    let mut out = vec![0f32; total];
    let to_out = |t: f64| (t - from + lead) / speed;
    let n_s = tuning.strings.len();
    let max_delay = (sr / 30.0).ceil() as usize + 4;
    let md = max_delay as i64;
    let mut strings: Vec<Str> = (0..n_s)
        .map(|_| Str {
            buf: vec![0f32; max_delay],
            w: 0,
            l: 100.0,
            g: 0.0,
            s: 0.12,
            prev: 0.0,
            on: false,
            ex_pos: -1,
            ex_len: 0,
            ex_amp: 0.0,
            ex_lp: 0.0,
        })
        .collect();
    let mut rng = Lcg(4242);
    let chord_at = |t: f64| chords.iter().find(|c| t >= c.t - 0.03 && t < c.t + c.d - 0.03);

    // schedule string plucks
    let mut evs: Vec<Ev> = Vec::new();
    for st in strums {
        if st.t < from - 0.05 || st.t > to {
            continue;
        }
        let Some(ch) = chord_at(st.t) else { continue };
        if ch.q == ChordQuality::N {
            continue;
        }
        let Some(sh) = chord_shape(ch.root, ch.q, tuning) else { continue };
        let ps = shape_pitches(&sh, tuning);
        let mut order: Vec<usize> = (0..ps.len()).filter(|&i| ps[i].is_some()).collect();
        if st.dir == StrumDir::Up {
            order.reverse();
            order.truncate(4); // upstrokes catch the top strings
        }
        let down = st.dir == StrumDir::Down;
        let base = (if down { 1.0 } else { 0.7 }) * (0.65 + 0.35 * st.acc.unwrap_or(0.5));
        for (k, &s) in order.iter().enumerate() {
            evs.push(Ev { s, at: to_out(st.t) + (k as f64 * if down { 0.009 } else { 0.007 }) / speed, pitch: ps[s], amp: base });
        }
        // strings not in this shape are muted by the fretting hand
        for (s, p) in ps.iter().enumerate() {
            if p.is_none() {
                evs.push(Ev { s, at: to_out(st.t), pitch: None, amp: 0.0 });
            }
        }
    }
    evs.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));

    let mut ei = 0usize;
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 / sr;
        while ei < evs.len() && evs[ei].at <= t {
            let e = &evs[ei];
            ei += 1;
            let st = &mut strings[e.s];
            let Some(pitch) = e.pitch else {
                st.on = false;
                continue;
            };
            let f = midi_hz(pitch as f64);
            let wv = (2.0 * std::f64::consts::PI * f) / sr;
            let cosw = wv.cos();
            let h = (1.0 - 2.0 * st.s * (1.0 - st.s) * (1.0 - cosw)).sqrt();
            st.g = (10f64.powf(-10.0 / 20.0 / f) / h).min(1.0);
            st.l = ((max_delay - 3) as f64).min(sr / f - (st.s * wv.sin()).atan2(1.0 - st.s + st.s * cosw) / wv);
            st.on = true;
            for v in st.buf.iter_mut() {
                *v = (*v as f64 * 0.35) as f32; // the pick meets the ringing string
            }
            st.ex_pos = 0;
            st.ex_len = (jround(sr / f) as i64).max(8);
            st.ex_amp = e.amp;
        }
        let mut mix = 0.0f64;
        for st in strings.iter_mut() {
            let rp = st.w as f64 - st.l;
            let i0f = rp.floor();
            let fr = rp - i0f;
            let i0 = i0f as i64;
            let a = st.buf[((i0 + md).rem_euclid(md)) as usize] as f64;
            let b = st.buf[((i0 + 1 + md).rem_euclid(md)) as usize] as f64;
            let d = a * (1.0 - fr) + b * fr;
            let mut y = (if st.on { st.g } else { 0.985 }) * ((1.0 - st.s) * d + st.s * st.prev);
            st.prev = d;
            if st.ex_pos >= 0 {
                let u = st.ex_pos as f64 / st.ex_len as f64;
                let beta = 0.13;
                let tri = (if u < beta { u / beta } else { (1.0 - u) / (1.0 - beta) }) - 0.5;
                st.ex_lp += 0.3 * (rng.next() - st.ex_lp);
                y += st.ex_amp * (1.4 * tri + 0.4 * st.ex_lp);
                st.ex_pos += 1;
                if st.ex_pos >= st.ex_len {
                    st.ex_pos = -1;
                }
            }
            st.buf[st.w] = y as f32;
            st.w = (st.w + 1) % max_delay;
            mix += y;
        }
        *slot = mix as f32;
    }
    let drive = o.drive;
    if drive > 0.0 {
        let k = 1.0 + drive * 6.0;
        let tk = k.tanh();
        for v in out.iter_mut() {
            *v = ((*v as f64 * 0.4 * k).tanh() / tk) as f32;
        }
    }
    biquad(&mut out, FilterKind::Lowpass, 5000f64.min(sr * 0.45), sr, 0.8);
    biquad(&mut out, FilterKind::Highpass, 70.0, sr, std::f64::consts::FRAC_1_SQRT_2);
    let pk = out.iter().fold(0.0f64, |m, v| m.max((*v as f64).abs()));
    let norm = o.gain / if pk != 0.0 { pk } else { 1.0 };
    for v in out.iter_mut() {
        *v = (*v as f64 * norm) as f32;
    }
    if !o.clicks.is_empty() {
        add_clicks(&mut out, &o.clicks, &o.accent, &to_out, sr);
    }
    out
}
