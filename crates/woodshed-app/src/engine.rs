//! The playback engine: what the audio callback runs. It loops a region of the track at any
//! speed (pitch kept, see [`crate::stretch`]), mixes the sources (the mix or its four stems,
//! plus the synth guide) at levels the UI can change at any moment, and adds the count-in
//! and the metronome. Pure and allocation-light: testable without an audio device.
use crate::stretch::{HOP, N, best_offset, guide, hann};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};

/// The engine's own rate: the stems' rate, so they play without conversion.
pub const SR: u32 = 44_100;
const CLICK_LEN: usize = 1400; // 32 ms
/// How far a click pushes the music down (0.7 is about 10 dB), and how it comes back (per sample:
/// about 30 ms).
const DUCK: f32 = 0.7;
const DUCK_RELEASE: f32 = 0.99925;

/// One thing that can be heard: one channel (mono) or two.
pub struct Source {
    pub chans: Vec<Arc<[f32]>>,
}

/// Everything the engine can play, on one timeline at [`SR`].
pub struct Sources {
    /// mono mix: what the alignment search listens to
    pub mono: Arc<[f32]>,
    pub guide: Vec<f32>,
    pub list: Vec<Source>,
}

impl Sources {
    pub fn new(mono: Arc<[f32]>, list: Vec<Source>) -> Self {
        let guide = guide(&mono);
        Sources { mono, guide, list }
    }
    pub fn len(&self) -> usize {
        self.mono.len()
    }
}

#[derive(Debug, Clone)]
pub struct PlaySpec {
    /// song seconds
    pub from: f64,
    pub to: f64,
    pub looped: bool,
    pub speed: f64,
    /// song times of the count-in clicks (before `from`), with accents
    pub count_in: Vec<(f64, bool)>,
    /// song times of the beats, with accents (the metronome)
    pub beats: Vec<(f64, bool)>,
}

pub enum Cmd {
    Sources(Arc<Sources>),
    Play(PlaySpec),
    Stop,
    /// one level per source, 0..1.5
    Gains(Vec<f32>),
    Metronome(bool),
    /// play only clicks at these times (seconds from now), then stop `tail` seconds after the
    /// last one: latency calibration, which needs no track
    Clicks {
        at: Vec<f64>,
        tail: f64,
    },
}

/// What the UI can read back without locking.
#[derive(Default)]
pub struct Shared {
    pos_bits: AtomicU64,
    pub playing: AtomicBool,
    /// true while the count-in is sounding
    pub counting: AtomicBool,
    /// set when the first sample of a play request reaches the output (the take starts here)
    pub started: AtomicBool,
}

impl Shared {
    /// Song time of what is sounding now (seconds), or negative before anything played.
    pub fn pos(&self) -> f64 {
        f64::from_bits(self.pos_bits.load(Ordering::Relaxed))
    }
    fn set_pos(&self, t: f64) {
        self.pos_bits.store(t.to_bits(), Ordering::Relaxed);
    }
}

pub struct Engine {
    rx: Receiver<Cmd>,
    /// big buffers are dropped on the UI side, not in the audio callback
    trash: Sender<Arc<Sources>>,
    pub shared: Arc<Shared>,
    src: Option<Arc<Sources>>,
    gains: Vec<f32>,
    metronome: bool,
    spec: Option<PlaySpec>,
    win: Vec<f32>,
    /// overlap-add state per source and channel (N samples)
    ola: Vec<[Vec<f32>; 2]>,
    nominal: f64,
    prev: Option<i64>,
    count_left: usize,
    count_clicks: Vec<(usize, bool)>,
    count_pos: usize,
    clicks: Vec<f32>,
    /// how much a click is holding the music down now (0..1)
    duck: f32,
    out: Vec<[f32; 2]>,
    out_at: usize,
    stopping: bool,
    /// the request was clicks alone: stop when they are done
    clicks_only: bool,
}

impl Engine {
    pub fn new(rx: Receiver<Cmd>, trash: Sender<Arc<Sources>>) -> Self {
        let shared = Arc::new(Shared::default());
        shared.set_pos(-1.0);
        Engine {
            rx,
            trash,
            shared,
            src: None,
            gains: Vec::new(),
            metronome: false,
            spec: None,
            win: hann(),
            ola: Vec::new(),
            nominal: 0.0,
            prev: None,
            count_left: 0,
            count_clicks: Vec::new(),
            count_pos: 0,
            clicks: vec![0.0; HOP + CLICK_LEN],
            duck: 0.0,
            out: vec![[0.0; 2]; HOP],
            out_at: HOP,
            stopping: false,
            clicks_only: false,
        }
    }

    fn poll(&mut self) {
        while let Ok(c) = self.rx.try_recv() {
            match c {
                Cmd::Sources(s) => {
                    self.stop();
                    self.ola = (0..s.list.len()).map(|_| [vec![0.0; N], vec![0.0; N]]).collect();
                    self.gains.resize(s.list.len(), 1.0);
                    if let Some(old) = self.src.replace(s) {
                        let _ = self.trash.send(old);
                    }
                }
                Cmd::Play(p) => self.start(p),
                Cmd::Stop => self.stop(),
                Cmd::Gains(g) => self.gains = g,
                Cmd::Metronome(on) => self.metronome = on,
                Cmd::Clicks { at, tail } => self.start_clicks(&at, tail),
            }
        }
    }

    fn start(&mut self, p: PlaySpec) {
        let Some(src) = &self.src else { return };
        let len = src.len() as f64 / SR as f64;
        let from = p.from.clamp(0.0, len);
        let to = if p.to > from { p.to.min(len) } else { len };
        let speed = p.speed.clamp(0.25, 1.0);
        // the count-in, in output samples from now
        let first = p.count_in.first().map_or(from, |c| c.0);
        let lead = ((from - first).max(0.0) / speed * SR as f64).round() as usize;
        self.count_clicks = p.count_in.iter().map(|&(t, a)| (((t - first) / speed * SR as f64).round() as usize, a)).collect();
        self.count_left = lead;
        self.count_pos = 0;
        self.nominal = from * SR as f64;
        self.prev = None;
        self.ola.iter_mut().for_each(|o| o.iter_mut().for_each(|c| c.fill(0.0)));
        self.clicks.fill(0.0);
        self.out_at = HOP;
        self.stopping = false;
        self.clicks_only = false;
        self.spec = Some(PlaySpec { from, to, speed, ..p });
        self.shared.started.store(false, Ordering::Relaxed);
        self.shared.counting.store(lead > 0, Ordering::Relaxed);
        self.shared.playing.store(true, Ordering::Relaxed);
    }

    fn start_clicks(&mut self, at: &[f64], tail: f64) {
        let last = at.iter().copied().fold(0.0, f64::max);
        self.count_clicks = at.iter().map(|&t| ((t.max(0.0) * SR as f64).round() as usize, true)).collect();
        self.count_left = ((last + tail.max(0.0)) * SR as f64).round() as usize;
        self.count_pos = 0;
        self.clicks.fill(0.0);
        self.out_at = HOP;
        self.stopping = false;
        self.clicks_only = true;
        self.spec = Some(PlaySpec { from: 0.0, to: 0.0, looped: false, speed: 1.0, count_in: vec![], beats: vec![] });
        self.shared.started.store(false, Ordering::Relaxed);
        self.shared.counting.store(true, Ordering::Relaxed);
        self.shared.playing.store(true, Ordering::Relaxed);
    }

    fn stop(&mut self) {
        self.spec = None;
        self.shared.playing.store(false, Ordering::Relaxed);
        self.shared.counting.store(false, Ordering::Relaxed);
        self.out_at = HOP;
    }

    fn click_at(&mut self, offset: usize, accent: bool) {
        // a woodblock: two partials and a sharp edge, so it is heard through a distorted guitar
        let (f, g) = if accent { (1760.0, 0.85) } else { (1175.0, 0.65) };
        for j in 0..CLICK_LEN {
            if let Some(v) = self.clicks.get_mut(offset + j) {
                let t = j as f32 / SR as f32;
                let w = 2.0 * std::f32::consts::PI * t;
                let body = 0.7 * (w * f).sin() * (-t / 0.012).exp() + 0.3 * (w * f * 2.76).sin() * (-t / 0.004).exp();
                // the last millisecond fades, so the cut makes no tick of its own
                *v += g * body * ((CLICK_LEN - j) as f32 / 44.0).min(1.0);
            }
        }
    }

    /// Produces the next hop of output into `self.out`.
    fn next_hop(&mut self) {
        let Some(spec) = self.spec.clone() else {
            self.out.iter_mut().for_each(|o| *o = [0.0; 2]);
            return;
        };
        // the clicks that spill over from the last hop move to the front
        self.clicks.copy_within(HOP.., 0);
        let tail = self.clicks.len() - HOP;
        self.clicks[tail..].fill(0.0);
        if self.count_left > 0 {
            let (a, b) = (self.count_pos, self.count_pos + HOP);
            let due: Vec<(usize, bool)> = self.count_clicks.iter().copied().filter(|&(o, _)| o >= a && o < b).collect();
            for (o, acc) in due {
                self.click_at(o - a, acc);
            }
            for (o, &c) in self.out.iter_mut().zip(&self.clicks) {
                *o = [c, c];
            }
            self.count_pos = b;
            self.count_left = self.count_left.saturating_sub(HOP);
            if self.count_left == 0 {
                self.shared.counting.store(false, Ordering::Relaxed);
                if self.clicks_only {
                    self.stop();
                    return;
                }
            }
            self.shared.set_pos(spec.from - self.count_left as f64 / SR as f64 * spec.speed);
            return;
        }
        let Some(src) = self.src.clone() else { return };
        let len = src.len() as i64;
        let nominal = self.nominal.round() as i64;
        let pos = match self.prev {
            Some(p) if (spec.speed - 1.0).abs() > 1e-9 => best_offset(&src.mono, &src.guide, nominal, p + HOP as i64),
            Some(p) => p + HOP as i64,
            None => nominal,
        };
        let pos = pos.clamp(0, (len - 1).max(0)) as usize;
        for (s, source) in src.list.iter().enumerate() {
            for c in 0..2 {
                let ch = &source.chans[c.min(source.chans.len() - 1)];
                let o = &mut self.ola[s][c];
                let end = (pos + N).min(ch.len());
                for (i, x) in ch[pos.min(end)..end].iter().enumerate() {
                    o[i] += self.win[i] * x;
                }
            }
        }
        // beats inside this hop, for the metronome
        if self.metronome {
            let (t0, t1) = (self.nominal / SR as f64, (self.nominal + HOP as f64 * spec.speed) / SR as f64);
            let due: Vec<(f64, bool)> = spec.beats.iter().copied().filter(|&(t, _)| t >= t0 && t < t1).collect();
            for (t, acc) in due {
                self.click_at((((t - t0) * SR as f64) / spec.speed) as usize, acc);
            }
        }
        for i in 0..HOP {
            // the music makes room for the click: turned up to full scale, a loud master would
            // bury any click added on top of it
            self.duck = (self.clicks[i].abs() * 2.5).min(1.0).max(self.duck * DUCK_RELEASE);
            let mut lr = [0.0; 2];
            for (s, o) in self.ola.iter().enumerate() {
                let g = self.gains.get(s).copied().unwrap_or(1.0);
                lr[0] += g * o[0][i];
                lr[1] += g * o[1][i];
            }
            self.out[i] = lr.map(|v| (v * (1.0 - DUCK * self.duck) + self.clicks[i]).clamp(-1.0, 1.0));
        }
        for o in self.ola.iter_mut() {
            for c in o.iter_mut() {
                c.copy_within(HOP.., 0);
                c[N - HOP..].fill(0.0);
            }
        }
        // what is sounding is the middle of the frame just finished
        self.shared.set_pos((self.nominal - (HOP as f64 / 2.0) * spec.speed) / SR as f64);
        self.shared.started.store(true, Ordering::Relaxed);
        self.prev = Some(pos as i64);
        self.nominal += HOP as f64 * spec.speed;
        if self.stopping {
            self.stop();
        } else if self.nominal >= spec.to * SR as f64 {
            if spec.looped {
                self.nominal = spec.from * SR as f64;
                self.prev = None;
            } else {
                // one more hop lets the last frame fade out
                self.stopping = true;
            }
        }
    }

    /// Fills interleaved stereo frames at [`SR`].
    pub fn render(&mut self, out: &mut [[f32; 2]]) {
        self.poll();
        for frame in out.iter_mut() {
            if self.out_at >= HOP {
                if self.spec.is_none() {
                    *frame = [0.0; 2];
                    continue;
                }
                self.next_hop();
                self.out_at = 0;
            }
            *frame = self.out[self.out_at];
            self.out_at += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn engine_with(x: Vec<f32>) -> (Engine, Sender<Cmd>) {
        let (tx, rx) = channel();
        let (ttx, _trx) = channel();
        let e = Engine::new(rx, ttx);
        let a: Arc<[f32]> = x.into();
        tx.send(Cmd::Sources(Arc::new(Sources::new(a.clone(), vec![Source { chans: vec![a] }])))).unwrap();
        (e, tx)
    }

    fn sine(f: f64, secs: f64) -> Vec<f32> {
        (0..(secs * SR as f64) as usize).map(|i| (2.0 * std::f64::consts::PI * f * i as f64 / SR as f64).sin() as f32 * 0.5).collect()
    }

    #[test]
    fn clicks_alone_play_on_time_without_a_track_then_stop() {
        let (tx, rx) = channel();
        let (ttx, _trx) = channel();
        let mut e = Engine::new(rx, ttx);
        tx.send(Cmd::Clicks { at: vec![0.1, 0.5], tail: 0.2 }).unwrap();
        let mut out = vec![[0f32; 2]; SR as usize];
        e.render(&mut out);
        assert!(!e.shared.playing.load(Ordering::Relaxed));
        let first = |from: usize| out[from..].iter().position(|f| f[0].abs() > 0.01).map(|i| (i + from) as f64 / SR as f64);
        assert!((first(0).unwrap() - 0.1).abs() < 0.001);
        assert!((first(SR as usize / 4).unwrap() - 0.5).abs() < 0.001);
        assert!(out[(0.75 * SR as f64) as usize..].iter().all(|f| f[0] == 0.0));
    }

    /// The metronome over a loud, dense master: what the click adds must stand out from the music.
    #[test]
    fn the_click_is_heard_over_loud_music() {
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..SR as usize * 3)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = (seed >> 16) as f32 / 32768.0 - 1.0;
                (0.5 * n + 0.5 * (i as f32 * 0.06).sin()).clamp(-0.9, 0.9)
            })
            .collect();
        for speed in [1.0, 0.75] {
            let run = |on: bool| {
                let (mut e, tx) = engine_with(noise.clone());
                tx.send(Cmd::Metronome(on)).unwrap();
                let beats = vec![(0.5, true), (1.0, false), (1.5, false)];
                tx.send(Cmd::Play(PlaySpec { from: 0.0, to: 2.0, looped: false, speed, count_in: vec![], beats })).unwrap();
                let mut out = vec![[0f32; 2]; (SR as f64 * 2.0 / speed) as usize];
                e.render(&mut out);
                out
            };
            let (with, without) = (run(true), run(false));
            for t in [0.5, 1.0, 1.5] {
                let a = (t / speed * SR as f64) as usize;
                // the click's pitch, against the music left around it, in its first 12 ms
                let f = if t == 0.5 { 1760.0 } else { 1175.0 };
                let tone = |x: &[[f32; 2]]| {
                    let (mut re, mut im) = (0.0f32, 0.0f32);
                    for (i, v) in x[a..a + 530].iter().enumerate() {
                        let w = 2.0 * std::f32::consts::PI * f * i as f32 / SR as f32;
                        re += v[0] * w.cos();
                        im += v[0] * w.sin();
                    }
                    (re * re + im * im).sqrt()
                };
                assert!(tone(&with) > 4.0 * tone(&without), "speed {speed}, beat at {t}: {} vs {}", tone(&with), tone(&without));
            }
        }
    }

    #[test]
    fn plays_a_region_once_at_half_speed_then_stops() {
        let (mut e, tx) = engine_with(sine(330.0, 4.0));
        tx.send(Cmd::Play(PlaySpec { from: 1.0, to: 2.0, looped: false, speed: 0.5, count_in: vec![], beats: vec![] })).unwrap();
        let mut out = vec![[0f32; 2]; SR as usize * 3];
        e.render(&mut out);
        assert!(!e.shared.playing.load(Ordering::Relaxed));
        let loud = out.iter().filter(|f| f[0].abs() > 0.05).count() as f64 / SR as f64;
        assert!((loud - 2.0).abs() < 0.1, "sounded for {loud} s");
    }

    #[test]
    fn count_in_comes_first_and_gains_apply_at_once() {
        let (mut e, tx) = engine_with(sine(220.0, 3.0));
        tx.send(Cmd::Play(PlaySpec {
            from: 1.0,
            to: 2.0,
            looped: true,
            speed: 1.0,
            count_in: vec![(0.0, true), (0.5, false)],
            beats: vec![],
        }))
        .unwrap();
        let mut out = vec![[0f32; 2]; SR as usize];
        e.render(&mut out);
        // first second: two clicks then silence, no music
        let music = out[(0.6 * SR as f64) as usize..].iter().filter(|f| f[0].abs() > 0.05).count();
        assert!(out[..200].iter().any(|f| f[0].abs() > 0.1), "accented click at the start");
        assert_eq!(music, 0);
        let mut more = vec![[0f32; 2]; SR as usize / 2];
        e.render(&mut more);
        assert!(more.iter().any(|f| f[0].abs() > 0.3));
        tx.send(Cmd::Gains(vec![0.0])).unwrap();
        let mut quiet = vec![[0f32; 2]; SR as usize / 4];
        e.render(&mut quiet);
        assert!(quiet[N..].iter().all(|f| f[0].abs() < 1e-6), "muted within one frame");
        assert!(e.shared.playing.load(Ordering::Relaxed), "looping");
    }
}
