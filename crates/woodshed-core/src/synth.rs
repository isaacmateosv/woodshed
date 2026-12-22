//! Karplus–Strong plucked-string synth with continuously variable pitch, so bends, slides,
//! vibrato, dives and legato (no re-pluck) sound like guitar gestures. Pure: renders to a Vec,
//! for playback, tests and the built-in examples.

use crate::dsp::{FilterKind, biquad};
use crate::js::jround;
use crate::types::{Articulation, Instrument, Note, SlideIn, SlideOut, VibKind};

#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub sr: f64,
    /// 1 = original tempo, 0.5 = half speed (pitch unchanged)
    pub speed: f64,
    /// seconds (original timeline) where rendering starts; None = first note
    pub from: Option<f64>,
    /// seconds (original timeline) where it ends; None = last note + 0.3 s
    pub to: Option<f64>,
    /// 0 = clean, 1 = crunchy
    pub drive: f64,
    pub gain: f64,
    /// metronome click times (original timeline)
    pub clicks: Vec<f64>,
    /// indices into clicks that get the accented click
    pub accent: Vec<usize>,
    /// seconds of count-in before `from` (original timeline)
    pub count_in: f64,
    pub seed: u32,
    /// decay while held, dB/s (14: an electric guitar with some gain)
    pub sustain_db: f64,
    /// speaker voicing
    pub instrument: Instrument,
}

impl RenderOptions {
    pub fn new(sr: f64) -> Self {
        RenderOptions {
            sr,
            speed: 1.0,
            from: None,
            to: None,
            drive: 0.35,
            gain: 0.6,
            clicks: vec![],
            accent: vec![],
            count_in: 0.0,
            seed: 12345,
            sustain_db: 14.0,
            instrument: Instrument::Guitar,
        }
    }
}

#[inline]
pub fn midi_hz(m: f64) -> f64 {
    440.0 * 2f64.powf((m - 69.0) / 12.0)
}

/// Pitch (MIDI float) of a note at time `u` seconds after its onset, from its technique tags.
pub fn note_pitch_at(n: &Note, u: f64, speed: f64) -> f64 {
    let d = n.d / speed;
    let mut p = n.p as f64;
    let b = n.bend.unwrap_or(0.0);
    if b != 0.0 && !b.is_nan() {
        if n.prebend {
            let r0 = d * 0.35;
            let r1 = r0 + 0.15f64.min(d * 0.3);
            p += if u < r0 {
                b
            } else if u < r1 {
                b * (1.0 - (u - r0) / (r1 - r0))
            } else {
                0.0
            };
        } else {
            let up0 = 0.05f64.min(d * 0.15);
            let up1 = up0 + (0.14 / speed.sqrt()).min(d * 0.35);
            let mut amt = if u < up0 {
                0.0
            } else if u < up1 {
                b * ((u - up0) / (up1 - up0))
            } else {
                b
            };
            if n.release {
                let r0 = d * 0.65;
                let r1 = d.min(r0 + 0.15f64.min(d * 0.3));
                if u >= r0 {
                    amt = if u < r1 { b * (1.0 - (u - r0) / (r1 - r0)) } else { 0.0 };
                }
            }
            p += amt;
        }
    }
    if let Some(si) = n.slide_in {
        let g = 0.07f64.min(d * 0.3);
        if u < g {
            p += (if si == SlideIn::Below { -2.0 } else { 2.0 }) * (1.0 - u / g);
        }
    }
    if let Some(so) = n.slide_out {
        let g0 = d * 0.7;
        if u > g0 {
            p += (if so == SlideOut::Down { -5.0 } else { 3.0 }) * ((u - g0) / (d - g0));
        }
    }
    if let Some(dive) = n.dive.filter(|v| *v != 0.0 && !v.is_nan()) {
        let g0 = d * 0.25;
        if u > g0 {
            p -= dive * ((u - g0) / (d * 0.6)).min(1.0);
        }
    }
    if let Some(v) = &n.vib {
        let settle = 0.12f64.min(d * 0.25);
        if u > settle {
            let ph = 2.0 * std::f64::consts::PI * v.rate * (u - settle);
            let depth = v.depth;
            p += if v.kind == VibKind::Bar { (depth / 2.0) * ph.sin() } else { (depth / 2.0) * (1.0 - ph.cos()) };
        }
    }
    p
}

fn is_legato(n: &Note) -> bool {
    matches!(n.art, Articulation::Hammer | Articulation::Pull | Articulation::Slide | Articulation::Legato)
}

/// The 16-bit LCG the web engine uses for noise: same seed, same noise.
pub(crate) struct Lcg(pub u32);

impl Lcg {
    #[inline]
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0 as f64 / 4294967296.0 - 0.5
    }
}

/// Metronome clicks mixed onto rendered audio.
pub(crate) fn add_clicks(out: &mut [f32], clicks: &[f64], accent: &[usize], to_out: &dyn Fn(f64) -> f64, sr: f64) {
    let total = out.len() as i64;
    for (k, c) in clicks.iter().enumerate() {
        let s0 = jround(to_out(*c) * sr) as i64;
        if s0 < 0 || s0 >= total {
            continue;
        }
        let f = if accent.contains(&k) { 1760.0 } else { 1320.0 };
        let len = jround(0.03 * sr) as i64;
        let mut j = 0i64;
        while j < len && s0 + j < total {
            let i = (s0 + j) as usize;
            out[i] = (out[i] as f64 + 0.35 * ((2.0 * std::f64::consts::PI * f * j as f64) / sr).sin() * (-(j as f64) / (0.006 * sr)).exp())
                as f32;
            j += 1;
        }
    }
}

struct Ev<'a> {
    n: &'a Note,
    start: f64,
    end: f64,
    excite: bool,
    tap: bool,
    prev: Option<&'a Note>,
}

pub fn render_notes(notes: &[Note], o: &RenderOptions) -> Vec<f32> {
    let sr = o.sr;
    let speed = o.speed;
    let from = o.from.unwrap_or_else(|| notes.first().map_or(0.0, |n| n.t));
    let to = o
        .to
        .unwrap_or_else(|| if notes.is_empty() { 0.5 } else { notes.iter().map(|n| n.t + n.d).fold(f64::NEG_INFINITY, f64::max) + 0.3 });
    let lead = o.count_in;
    let total = (((to - from + lead) / speed) * sr).ceil() as i64 + 1;
    let total_u = total.max(1) as usize;
    let mut out = vec![0f32; total_u];
    let to_out = |t: f64| (t - from + lead) / speed;

    // string state
    let max_delay = (sr / 30.0).ceil() as usize + 4;
    let md = max_delay as i64;
    let mut buf = vec![0f32; max_delay];
    let mut w = 0usize;
    let mut rng = Lcg(o.seed);
    let mut lp = 0.0f64;

    // event list in output time
    let kept: Vec<&Note> = notes.iter().filter(|n| n.t + n.d > from - 0.05 && n.t < to).collect();
    let mut evs: Vec<Ev> = kept
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let prev = if i > 0 { Some(kept[i - 1]) } else { None };
            let attached = prev.is_some_and(|p| n.t - (p.t + p.d) < 0.04);
            Ev {
                n,
                start: to_out(n.t),
                end: to_out(n.t + n.d),
                excite: !(attached && is_legato(n)),
                tap: n.art == Articulation::Tap,
                prev: if attached { prev } else { None },
            }
        })
        .collect();
    // a legato note keeps the string ringing: the fretting hand never lifts between it and its source
    for i in 0..evs.len().saturating_sub(1) {
        if !evs[i + 1].excite && evs[i + 1].prev.is_some() {
            evs[i].end = evs[i].end.max(evs[i + 1].start);
        }
    }

    let mut ei = 0usize;
    let mut cur: Option<usize> = None;
    let (mut excite_pos, mut excite_len, mut excite_amp, mut ex_lp) = (-1i64, 0i64, 0.0f64, 0.0f64);
    let mut next_trem = f64::INFINITY;
    let (mut last_f, mut last_active, mut s_coef, mut g, mut l) = (-1.0f64, false, 0.06f64, 1.0f64, 2.0f64);
    let sustain_db = o.sustain_db;
    for i in 0..total.max(0) as usize {
        let t = i as f64 / sr;
        while ei < evs.len() && evs[ei].start <= t {
            cur = Some(ei);
            let e = &evs[ei];
            ei += 1;
            // picks get a full noise burst; taps, hammers and pull-offs a smaller one (the finger
            // hits or plucks the string); slides get none
            let kick = if e.excite {
                1.0
            } else if e.tap {
                0.55
            } else if e.n.art == Articulation::Hammer {
                0.3
            } else if e.n.art == Articulation::Pull {
                0.25
            } else {
                0.0
            };
            if kick > 0.0 {
                // a pick (not a hammer or tap) touches the ringing string before it releases it
                if e.excite && !e.tap {
                    for v in buf.iter_mut() {
                        *v = (*v as f64 * 0.3) as f32;
                    }
                }
                excite_pos = 0;
                let f = midi_hz(e.n.p as f64);
                excite_len = (jround(sr / f) as i64).max(8);
                excite_amp = kick * (0.55 + 0.45 * e.n.vel);
            }
            next_trem = match e.n.trem.filter(|v| *v != 0.0 && !v.is_nan()) {
                Some(tr) => e.start + 1.0 / (tr * speed),
                None => f64::INFINITY,
            };
        }
        let mut p: f64;
        let mut active = false;
        match cur {
            Some(ci) if t < evs[ci].end + 0.01 => {
                let e = &evs[ci];
                active = true;
                let u = t - e.start;
                p = note_pitch_at(e.n, u, speed);
                if e.n.art == Articulation::Slide
                    && let Some(pv) = e.prev
                {
                    let gs = 0.06f64.min((e.end - e.start) * 0.3);
                    if u < gs {
                        p = pv.p as f64 + (p - pv.p as f64) * (u / gs);
                    }
                }
                if t >= next_trem {
                    excite_pos = 0;
                    excite_len = (jround(sr / midi_hz(p)) as i64).max(8);
                    excite_amp = 0.5;
                    next_trem += 1.0 / (e.n.trem.unwrap_or(1.0) * speed);
                }
            }
            Some(ci) => p = evs[ci].n.p as f64,
            None => p = 60.0,
        }
        // Loop filter y = g·((1−S)·x[n] + S·x[n−1]), chosen so the string loses `dBps` per second
        // at any pitch (plain KS kills high notes far too fast), and the loop length is corrected
        // by the filter's phase delay so the note is in tune.
        let f = midi_hz(p);
        if f != last_f || active != last_active {
            last_f = f;
            last_active = active;
            let wv = (2.0 * std::f64::consts::PI * f) / sr;
            let rho = 10f64.powf(-(if active { sustain_db } else { 700.0 }) / 20.0 / f); // per-period gain target
            let cosw = wv.cos();
            // a bright loop (small S) keeps upper harmonics alive like a steel string; g sets the decay
            s_coef = 0.06;
            let h = (1.0 - 2.0 * s_coef * (1.0 - s_coef) * (1.0 - cosw)).sqrt();
            g = (rho / h).min(1.0);
            let ph = (s_coef * wv.sin()).atan2(1.0 - s_coef + s_coef * cosw) / wv;
            l = (sr / f - ph).max(2.0).min((max_delay - 3) as f64);
        }
        // read delay line with linear interpolation
        let rp = w as f64 - l;
        let i0 = rp.floor();
        let fr = rp - i0;
        let i0 = i0 as i64;
        let a = buf[((i0 + md) % md) as usize] as f64;
        let b = buf[((i0 + 1 + md) % md) as usize] as f64;
        let delayed = a * (1.0 - fr) + b * fr;
        let mut y = g * ((1.0 - s_coef) * delayed + s_coef * lp);
        lp = delayed;
        if excite_pos >= 0 {
            // the pluck: the string's displaced shape is a triangle peaking at the pick position
            // (~0.13 of the length), whose modes fall as sin(nπβ)/n², a strong fundamental like a
            // real string, plus a little low-passed noise for the plectrum's scrape
            let u = excite_pos as f64 / excite_len as f64;
            let beta = 0.13;
            let tri = (if u < beta { u / beta } else { (1.0 - u) / (1.0 - beta) }) - 0.5;
            ex_lp += 0.3 * (rng.next() - ex_lp);
            y += excite_amp * (1.6 * tri + 0.5 * ex_lp);
            excite_pos += 1;
            if excite_pos >= excite_len {
                excite_pos = -1;
            }
        }
        buf[w] = y as f32;
        w = (w + 1) % max_delay;
        out[i] = y as f32;
    }

    // tone: optional drive, then normalise
    let drive = o.drive;
    if drive > 0.0 {
        let k = 1.0 + drive * 6.0;
        let tk = k.tanh();
        for v in out.iter_mut() {
            *v = ((*v as f64 * k).tanh() / tk) as f32;
        }
    }
    if o.instrument == Instrument::Bass {
        // bass cabinet: keep the fundamentals (down to 30 Hz), round off the top above ~2.5 kHz
        biquad(&mut out, FilterKind::Lowpass, 2500f64.min(sr * 0.45), sr, 0.7);
        biquad(&mut out, FilterKind::Highpass, 30.0, sr, std::f64::consts::FRAC_1_SQRT_2);
    } else {
        // speaker cabinet: guitar speakers roll off steeply above ~5 kHz
        biquad(&mut out, FilterKind::Lowpass, 5000f64.min(sr * 0.45), sr, 0.8);
        biquad(&mut out, FilterKind::Lowpass, 6500f64.min(sr * 0.45), sr, 0.6);
        biquad(&mut out, FilterKind::Highpass, 80.0, sr, std::f64::consts::FRAC_1_SQRT_2);
    }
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
