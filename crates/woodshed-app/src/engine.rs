//! The playback engine: what the audio callback runs. It plays the track from any point to its
//! end, or repeats a stretch of it, at any speed (pitch kept, see [`crate::stretch`]). It mixes the
//! sources (the mix or its stems, plus the synth guide) at levels the UI can change at any moment,
//! and adds the count-in and the metronome. Nothing is ever cut off: whatever stops or jumps fades
//! into what comes next. Pure and allocation-light: testable without an audio device.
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

#[derive(Debug, Clone, Default)]
pub struct PlaySpec {
    /// the caller's number for this, to recognise it by in [`Shared`]; each one a new number
    pub run: u64,
    /// where it starts (song seconds)
    pub start: f64,
    /// where it stops; the end of the song when this is not after `start`
    pub end: f64,
    /// a stretch to repeat: on reaching its end, it goes on from its beginning
    pub repeat: Option<(f64, f64)>,
    pub speed: f64,
    /// song times of the count-in clicks (before `start`), with accents
    pub count_in: Vec<(f64, bool)>,
    /// song times of all the song's beats in order, with accents (the metronome)
    pub beats: Vec<(f64, bool)>,
}

/// How long the count-in lasts before the music at `start` sounds (seconds): whole hops, so the
/// last click and the music are exactly one beat apart.
pub fn lead_in(count_in: &[(f64, bool)], start: f64, speed: f64) -> f64 {
    lead_hops(count_in, start, speed) as f64 * HOP as f64 / SR as f64
}

fn lead_hops(count_in: &[(f64, bool)], start: f64, speed: f64) -> usize {
    let first = count_in.first().map_or(start, |c| c.0);
    ((start - first).max(0.0) / speed * SR as f64 / HOP as f64 - 1e-6).ceil().max(0.0) as usize
}

pub enum Cmd {
    Sources(Arc<Sources>),
    /// starts, or jumps when something is playing already
    Play(PlaySpec),
    Stop,
    /// what to repeat from now on (None: carry on to the end); what is sounding is not disturbed
    Repeat(Option<(f64, f64)>),
    Speed(f64),
    /// the song's beats, counted differently
    Beats(Vec<(f64, bool)>),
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
    /// the number of what is sounding, or sounded last: position and count-in are about this one
    run: AtomicU64,
    /// the number of the last one that came to its end, rather than being stopped
    ended: AtomicU64,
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
    /// Whether what is sounding is `run`: a request takes a moment to be heard.
    pub fn sounds(&self, run: u64) -> bool {
        self.run.load(Ordering::Acquire) == run && self.playing.load(Ordering::Relaxed)
    }
    /// Whether `run` has played to its end.
    pub fn over(&self, run: u64) -> bool {
        self.ended.load(Ordering::Acquire) == run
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
    /// nobody asked it to stop: it is at its end
    at_end: bool,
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
            at_end: false,
            clicks_only: false,
        }
    }

    fn poll(&mut self) {
        while let Ok(c) = self.rx.try_recv() {
            match c {
                Cmd::Sources(s) => {
                    // the same song with other sources (another part's guide, or its stems) goes on
                    // playing; another song does not
                    if self.src.as_ref().is_none_or(|old| old.len() != s.len()) {
                        self.at_end = true;
                        self.halt();
                    }
                    self.ola.resize_with(s.list.len(), || [vec![0.0; N], vec![0.0; N]]);
                    self.gains.resize(s.list.len(), 1.0);
                    if let Some(old) = self.src.replace(s) {
                        let _ = self.trash.send(old);
                    }
                }
                Cmd::Play(p) => self.start(p),
                Cmd::Stop => self.stop(),
                Cmd::Repeat(r) => {
                    if let Some(s) = &mut self.spec {
                        s.repeat = r.filter(|&(a, b)| b > a);
                    }
                }
                Cmd::Speed(v) => {
                    if let Some(s) = &mut self.spec {
                        s.speed = v.clamp(0.25, 1.0);
                    }
                }
                Cmd::Beats(b) => {
                    if let Some(s) = &mut self.spec {
                        s.beats = b;
                    }
                }
                Cmd::Gains(g) => self.gains = g,
                Cmd::Metronome(on) => self.metronome = on,
                Cmd::Clicks { at, tail } => self.start_clicks(&at, tail),
            }
        }
    }

    fn start(&mut self, p: PlaySpec) {
        let Some(src) = &self.src else {
            // nothing to play is over at once
            self.shared.ended.store(p.run, Ordering::Release);
            return;
        };
        let len = src.len() as f64 / SR as f64;
        let start = p.start.clamp(0.0, len);
        let end = if p.end > start { p.end.min(len) } else { len };
        let speed = p.speed.clamp(0.25, 1.0);
        // the count-in, in output samples from now: it ends exactly when the music starts
        let hops = lead_hops(&p.count_in, start, speed);
        let at = |t: f64| (hops * HOP) as f64 - (start - t) / speed * SR as f64;
        self.count_clicks = p.count_in.iter().map(|&(t, a)| (at(t).max(0.0).round() as usize, a)).collect();
        self.count_left = hops * HOP;
        self.count_pos = 0;
        self.nominal = start * SR as f64;
        self.prev = None;
        if self.spec.is_none() {
            self.out_at = HOP;
        }
        (self.stopping, self.at_end) = (false, false);
        self.clicks_only = false;
        let run = p.run;
        self.spec = Some(PlaySpec { start, end, speed, repeat: p.repeat.filter(|&(a, b)| b > a), ..p });
        self.shared.started.store(false, Ordering::Relaxed);
        self.shared.counting.store(hops > 0, Ordering::Relaxed);
        self.shared.set_pos(start - hops as f64 * HOP as f64 / SR as f64 * speed);
        self.shared.playing.store(true, Ordering::Relaxed);
        // last, so that whoever sees the new number sees the rest of it too
        self.shared.run.store(run, Ordering::Release);
    }

    fn start_clicks(&mut self, at: &[f64], tail: f64) {
        self.halt();
        let last = at.iter().copied().fold(0.0, f64::max);
        self.count_clicks = at.iter().map(|&t| ((t.max(0.0) * SR as f64).round() as usize, true)).collect();
        self.count_left = ((last + tail.max(0.0)) * SR as f64).round() as usize;
        self.count_pos = 0;
        (self.stopping, self.at_end) = (false, false);
        self.clicks_only = true;
        self.spec = Some(PlaySpec { speed: 1.0, ..Default::default() });
        self.shared.started.store(false, Ordering::Relaxed);
        self.shared.counting.store(true, Ordering::Relaxed);
        self.shared.playing.store(true, Ordering::Relaxed);
    }

    /// Stops: at once for whoever asks, while the last frame fades out.
    fn stop(&mut self) {
        (self.stopping, self.at_end) = (true, false);
        self.shared.playing.store(false, Ordering::Relaxed);
        self.shared.counting.store(false, Ordering::Relaxed);
    }

    /// Silence, now.
    fn halt(&mut self) {
        if let Some(spec) = self.spec.take().filter(|_| self.at_end) {
            self.shared.ended.store(spec.run, Ordering::Release);
        }
        self.shared.playing.store(false, Ordering::Relaxed);
        self.shared.counting.store(false, Ordering::Relaxed);
        self.ola.iter_mut().for_each(|o| o.iter_mut().for_each(|c| c.fill(0.0)));
        self.clicks.fill(0.0);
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

    /// Adds the clicks due in `[t0, t1)` song seconds to the hop being made.
    fn beats_due(&mut self, t0: f64, t1: f64, speed: f64) {
        let Some(spec) = self.spec.take() else { return };
        let first = spec.beats.partition_point(|b| b.0 < t0);
        for &(t, acc) in spec.beats[first..].iter().take_while(|b| b.0 < t1) {
            self.click_at((((t - t0) * SR as f64) / speed) as usize, acc);
        }
        self.spec = Some(spec);
    }

    /// Produces the next hop of output into `self.out`.
    fn next_hop(&mut self) {
        let Some(spec) = &self.spec else {
            self.out.iter_mut().for_each(|o| *o = [0.0; 2]);
            return;
        };
        let (start, end, repeat, speed) = (spec.start, spec.end * SR as f64, spec.repeat, spec.speed);
        // the clicks that spill over from the last hop move to the front
        self.clicks.copy_within(HOP.., 0);
        let tail = self.clicks.len() - HOP;
        self.clicks[tail..].fill(0.0);
        let counting = self.count_left > 0;
        if self.stopping {
            // no new frame: the second half of the last one fades out
        } else if counting {
            let (a, b) = (self.count_pos, self.count_pos + HOP);
            for k in 0..self.count_clicks.len() {
                let (o, acc) = self.count_clicks[k];
                if o >= a && o < b {
                    self.click_at(o - a, acc);
                }
            }
            self.count_pos = b;
            self.count_left = self.count_left.saturating_sub(HOP);
            if !self.clicks_only {
                self.shared.set_pos(start - self.count_left as f64 / SR as f64 * speed);
            }
        } else if let Some(src) = self.src.clone() {
            let len = src.len() as i64;
            let nominal = self.nominal.round() as i64;
            let pos = match self.prev {
                Some(p) if (speed - 1.0).abs() > 1e-9 => best_offset(&src.mono, &src.guide, nominal, p + HOP as i64),
                Some(p) => p + HOP as i64,
                None => nominal,
            };
            let pos = pos.clamp(0, (len - 1).max(0)) as usize;
            for (source, ola) in src.list.iter().zip(&mut self.ola) {
                for (c, o) in ola.iter_mut().enumerate() {
                    let ch = &source.chans[c.min(source.chans.len() - 1)];
                    let end = (pos + N).min(ch.len());
                    for (i, x) in ch[pos.min(end)..end].iter().enumerate() {
                        o[i] += self.win[i] * x;
                    }
                }
            }
            // beats inside this hop, for the metronome
            if self.metronome {
                self.beats_due(self.nominal / SR as f64, (self.nominal + HOP as f64 * speed) / SR as f64, speed);
            }
            // what is sounding is the middle of the frame just finished
            self.shared.set_pos((self.nominal - (HOP as f64 / 2.0) * speed) / SR as f64);
            self.shared.started.store(true, Ordering::Relaxed);
            self.prev = Some(pos as i64);
            self.nominal += HOP as f64 * speed;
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
        if self.stopping {
            // the hop just made is still heard; nothing comes after it
            self.halt();
        } else if counting {
            if self.count_left == 0 {
                self.shared.counting.store(false, Ordering::Relaxed);
                self.stopping = self.clicks_only;
            }
        } else if let Some((a, _)) = repeat.filter(|r| self.nominal >= r.1 * SR as f64) {
            self.nominal = a * SR as f64;
            self.prev = None;
        } else if self.nominal >= end {
            (self.stopping, self.at_end) = (true, true);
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
                tx.send(Cmd::Play(PlaySpec { end: 2.0, speed, beats, ..Default::default() })).unwrap();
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
    fn it_says_what_is_sounding_and_whether_it_came_to_its_end() {
        let (mut e, tx) = engine_with(sine(330.0, 3.0));
        let mut out = vec![[0f32; 2]; SR as usize / 2];
        let play = |run, start, end| tx.send(Cmd::Play(PlaySpec { run, start, end, speed: 1.0, ..Default::default() })).unwrap();
        play(1, 0.0, 3.0);
        assert!(!e.shared.sounds(1), "asked for, not heard yet");
        e.render(&mut out);
        assert!(e.shared.sounds(1) && !e.shared.over(1));
        // a jump: from here on the position is the new one's
        play(2, 2.0, 2.3);
        e.render(&mut out[..HOP]);
        assert!(e.shared.sounds(2) && !e.shared.sounds(1) && !e.shared.over(1));
        assert!((e.shared.pos() - 2.0).abs() < 0.05);
        e.render(&mut out);
        assert!(e.shared.over(2) && !e.shared.sounds(2), "it played to its end");
        // stopping is not the end
        play(3, 1.0, 3.0);
        e.render(&mut out);
        tx.send(Cmd::Stop).unwrap();
        e.render(&mut out);
        assert!(!e.shared.sounds(3) && !e.shared.over(3));
        // with another song there is nothing left of it to play
        play(4, 0.0, 3.0);
        e.render(&mut out);
        let a: Arc<[f32]> = vec![0.0; SR as usize].into();
        tx.send(Cmd::Sources(Arc::new(Sources::new(a.clone(), vec![Source { chans: vec![a] }])))).unwrap();
        e.render(&mut out);
        assert!(e.shared.over(4));
    }

    #[test]
    fn plays_a_region_once_at_half_speed_then_stops() {
        let (mut e, tx) = engine_with(sine(330.0, 4.0));
        tx.send(Cmd::Play(PlaySpec { start: 1.0, end: 2.0, speed: 0.5, ..Default::default() })).unwrap();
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
            start: 1.0,
            end: 2.0,
            repeat: Some((1.0, 2.0)),
            speed: 1.0,
            count_in: vec![(0.0, true), (0.5, false)],
            ..Default::default()
        }))
        .unwrap();
        let mut out = vec![[0f32; 2]; SR as usize];
        e.render(&mut out);
        // first second: two clicks then silence, no music
        let music = out[(0.6 * SR as f64) as usize..].iter().filter(|f| f[0].abs() > 0.05).count();
        assert!(out[..HOP + 200].iter().any(|f| f[0].abs() > 0.1), "accented click at the start");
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

    /// A track that says where it is: each second has a pitch of its own (200 Hz, 300 Hz, …).
    fn ladder(secs: usize) -> Vec<f32> {
        let mut ph = 0.0f64;
        (0..secs * SR as usize)
            .map(|i| {
                ph += (200.0 + 100.0 * (i / SR as usize) as f64) / SR as f64;
                (ph * 2.0 * std::f64::consts::PI).sin() as f32 * 0.5
            })
            .collect()
    }

    fn heard(e: &mut Engine, secs: f64) -> Vec<[f32; 2]> {
        let mut out = vec![[0f32; 2]; (secs * SR as f64) as usize];
        e.render(&mut out);
        out
    }

    /// Which second of the [`ladder`] sounds in the middle of `x` (None: silence).
    fn second(x: &[[f32; 2]]) -> Option<usize> {
        let m = &x[x.len() / 4..x.len() * 3 / 4];
        if m.iter().all(|f| f[0].abs() < 0.01) {
            return None;
        }
        let up = m.windows(2).filter(|w| w[0][0] <= 0.0 && w[1][0] > 0.0).count();
        Some(((up as f64 * SR as f64 / m.len() as f64 - 200.0) / 100.0).round() as usize)
    }

    fn largest_step(x: &[[f32; 2]]) -> f32 {
        x.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn plays_from_any_point_to_the_end_of_the_song_and_stops_there() {
        let (mut e, tx) = engine_with(ladder(6));
        tx.send(Cmd::Play(PlaySpec { start: 2.0, speed: 1.0, ..Default::default() })).unwrap();
        for k in 2..6 {
            assert_eq!(second(&heard(&mut e, 1.0)), Some(k), "one second after the other, none twice");
        }
        assert_eq!(second(&heard(&mut e, 1.0)), None);
        assert!(!e.shared.playing.load(Ordering::Relaxed));
    }

    #[test]
    fn a_repeat_can_start_in_its_middle_and_be_switched_off_while_it_plays() {
        let (mut e, tx) = engine_with(ladder(6));
        tx.send(Cmd::Play(PlaySpec { start: 2.0, repeat: Some((1.0, 3.0)), speed: 1.0, ..Default::default() })).unwrap();
        let mut got = Vec::new();
        for _ in 0..4 {
            got.push(second(&heard(&mut e, 1.0)).unwrap());
        }
        assert_eq!(got, [2, 1, 2, 1], "from where it started, then round and round");
        tx.send(Cmd::Repeat(None)).unwrap();
        for k in 2..6 {
            assert_eq!(second(&heard(&mut e, 1.0)), Some(k), "and on to the end");
        }
        heard(&mut e, 0.1);
        assert!(!e.shared.playing.load(Ordering::Relaxed));
    }

    #[test]
    fn stopping_jumping_and_changing_the_sources_never_click() {
        let x = ladder(6);
        let natural = largest_step(&x.iter().map(|&v| [v, v]).collect::<Vec<_>>());
        let (mut e, tx) = engine_with(x.clone());
        let mut out = Vec::new();
        tx.send(Cmd::Play(PlaySpec { start: 1.0, speed: 1.0, ..Default::default() })).unwrap();
        out.extend(heard(&mut e, 0.3711));
        // elsewhere in the song, another speed, other sources, then stop
        tx.send(Cmd::Play(PlaySpec { start: 3.0, speed: 1.0, ..Default::default() })).unwrap();
        out.extend(heard(&mut e, 0.3711));
        assert_eq!(second(&out[out.len() - 8000..]), Some(3), "it jumped");
        tx.send(Cmd::Speed(0.8)).unwrap();
        out.extend(heard(&mut e, 0.3711));
        let a: Arc<[f32]> = x.into();
        let more = (0..2).map(|_| Source { chans: vec![a.clone()] }).collect();
        tx.send(Cmd::Sources(Arc::new(Sources::new(a.clone(), more)))).unwrap();
        tx.send(Cmd::Gains(vec![1.0, 0.0])).unwrap();
        out.extend(heard(&mut e, 0.3711));
        assert!(e.shared.playing.load(Ordering::Relaxed), "the same song goes on playing");
        assert_eq!(second(&out[out.len() - 8000..]), Some(3));
        tx.send(Cmd::Stop).unwrap();
        out.extend(heard(&mut e, 0.001));
        assert!(!e.shared.playing.load(Ordering::Relaxed), "stopped at once, for the screen");
        out.extend(heard(&mut e, 0.1));
        assert!(out[out.len() - 100..].iter().all(|f| f[0] == 0.0), "and silent once it has faded");
        assert!(largest_step(&out) < 1.5 * natural, "a step of {} in a wave whose own is {natural}", largest_step(&out));
    }

    #[test]
    fn the_music_enters_exactly_one_beat_after_the_last_click() {
        // silence, then music from 2 s on
        let mut x = vec![0.0f32; 2 * SR as usize];
        x.extend(sine(500.0, 2.0));
        for speed in [1.0, 0.75, 0.6] {
            let (mut e, tx) = engine_with(x.clone());
            let beat = 0.4371;
            let count_in: Vec<(f64, bool)> = (1..=4).rev().map(|k| (2.0 - beat * k as f64, k == 4)).collect();
            let lead = lead_in(&count_in, 1.9, speed);
            tx.send(Cmd::Play(PlaySpec { start: 1.9, speed, count_in, ..Default::default() })).unwrap();
            let out = heard(&mut e, 4.0);
            let first = |a: usize| (a..out.len()).find(|&i| out[i][0].abs() > 0.05).unwrap();
            let last_click = first(((lead - (1.9 - 2.0 + beat) / speed) * SR as f64) as usize - 400);
            let music = first((lead * SR as f64) as usize + 200);
            let gap = (music - last_click) as f64 / SR as f64;
            assert!((gap - beat / speed).abs() < 0.013, "at {speed}: {gap:.4} s, a beat is {:.4} s", beat / speed);
        }
    }
}
