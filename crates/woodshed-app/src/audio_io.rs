//! The sound card: the engine's output and the microphone or instrument input. The engine runs
//! at its own rate and is converted to the device's rate here (linear interpolation: the
//! stretcher's output is already band-limited by the track's own sample rate).
use crate::engine::{Cmd, Engine, SR, Shared, Sources};
use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample, Stream, StreamConfig};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

pub struct Output {
    _stream: Stream,
    pub tx: Sender<Cmd>,
    pub shared: Arc<Shared>,
    /// buffers the engine is done with, dropped here instead of in the audio callback
    pub trash: Receiver<Arc<Sources>>,
    pub device: String,
    pub rate: u32,
}

pub fn device_names(input: bool) -> Vec<String> {
    let host = cpal::default_host();
    let list = if input { host.input_devices() } else { host.output_devices() };
    list.map(|it| it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect()).unwrap_or_default()
}

fn find(input: bool, name: Option<&str>) -> Result<cpal::Device> {
    let host = cpal::default_host();
    if let Some(n) = name {
        let list = if input { host.input_devices() } else { host.output_devices() };
        if let Some(d) = list.ok().and_then(|mut it| it.find(|d| d.description().is_ok_and(|x| x.name() == n))) {
            return Ok(d);
        }
    }
    let d = if input { host.default_input_device() } else { host.default_output_device() };
    d.ok_or_else(|| anyhow!(if input { "no audio input found" } else { "no audio output found" }))
}

struct Rate {
    engine: Engine,
    step: f64,
    frac: f64,
    a: [f32; 2],
    b: [f32; 2],
    buf: Vec<[f32; 2]>,
}

impl Rate {
    fn next(&mut self) -> [f32; 2] {
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            self.a = self.b;
            let mut one = [[0f32; 2]; 1];
            self.engine.render(&mut one);
            self.b = one[0];
        }
        let f = self.frac as f32;
        self.frac += self.step;
        [self.a[0] + (self.b[0] - self.a[0]) * f, self.a[1] + (self.b[1] - self.a[1]) * f]
    }
    fn fill<T: SizedSample + cpal::FromSample<f32>>(&mut self, data: &mut [T], channels: usize) {
        if (self.step - 1.0).abs() < 1e-12 {
            let frames = data.len() / channels;
            self.buf.resize(frames, [0.0; 2]);
            self.engine.render(&mut self.buf);
            for (f, out) in self.buf.iter().zip(data.chunks_mut(channels)) {
                for (c, s) in out.iter_mut().enumerate() {
                    *s = T::from_sample(f[c.min(1)]);
                }
            }
        } else {
            for out in data.chunks_mut(channels) {
                let f = self.next();
                for (c, s) in out.iter_mut().enumerate() {
                    *s = T::from_sample(f[c.min(1)]);
                }
            }
        }
    }
}

pub fn open_output(name: Option<&str>) -> Result<Output> {
    let dev = find(false, name)?;
    let device = dev.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "output".into());
    let sup = dev.default_output_config().context("the output device has no usable format")?;
    let format = sup.sample_format();
    let mut config: StreamConfig = sup.config();
    // ask for the engine's rate when the device can do it: no conversion at all
    if dev
        .supported_output_configs()
        .is_ok_and(|mut it| it.any(|c| c.channels() == config.channels && c.min_sample_rate() <= SR && c.max_sample_rate() >= SR))
    {
        config.sample_rate = SR;
    }
    let rate = config.sample_rate;
    eprintln!("sound output: {device}, {rate} Hz, {} channels, {format:?}", config.channels);
    let (tx, rx) = channel();
    let (ttx, trx) = channel();
    let engine = Engine::new(rx, ttx);
    let shared = engine.shared.clone();
    let channels = config.channels as usize;
    let mut r = Rate { engine, step: SR as f64 / rate as f64, frac: 1.0, a: [0.0; 2], b: [0.0; 2], buf: Vec::new() };
    let err = |e| eprintln!("audio output: {e}");
    let stream = match format {
        SampleFormat::F32 => dev.build_output_stream(config, move |d: &mut [f32], _| r.fill(d, channels), err, None),
        SampleFormat::I16 => dev.build_output_stream(config, move |d: &mut [i16], _| r.fill(d, channels), err, None),
        SampleFormat::U16 => dev.build_output_stream(config, move |d: &mut [u16], _| r.fill(d, channels), err, None),
        SampleFormat::I32 => dev.build_output_stream(config, move |d: &mut [i32], _| r.fill(d, channels), err, None),
        f => return Err(anyhow!("the output device uses {f:?} samples, which Woodshed does not support")),
    }
    .context("cannot open the audio output")?;
    stream.play().context("cannot start the audio output")?;
    Ok(Output { _stream: stream, tx, shared, trash: trx, device, rate })
}

/// A running input: mono blocks of samples at `rate`.
pub struct Input {
    _stream: Stream,
    pub rx: Receiver<Vec<f32>>,
    pub rate: u32,
    pub device: String,
}

pub fn open_input(name: Option<&str>) -> Result<Input> {
    let dev = find(true, name)?;
    let device = dev.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "input".into());
    let sup = dev.default_input_config().context("the input device has no usable format")?;
    let format = sup.sample_format();
    let config: StreamConfig = sup.config();
    let rate = config.sample_rate;
    let ch = config.channels as usize;
    eprintln!("sound input: {device}, {rate} Hz, {ch} channels, {format:?}");
    let (tx, rx) = channel::<Vec<f32>>();
    fn mono<T: SizedSample>(d: &[T], ch: usize) -> Vec<f32>
    where
        f32: cpal::FromSample<T>,
    {
        // an instrument on input 1 of a two-input interface is silent on input 2:
        // take the louder channel per block instead of averaging it down by half
        let mut chans = vec![Vec::with_capacity(d.len() / ch.max(1)); ch.max(1)];
        for f in d.chunks(ch.max(1)) {
            for (c, s) in f.iter().enumerate() {
                chans[c].push(<f32 as cpal::FromSample<T>>::from_sample_(*s));
            }
        }
        chans
            .into_iter()
            .max_by(|a, b| a.iter().map(|v| v * v).sum::<f32>().total_cmp(&b.iter().map(|v| v * v).sum::<f32>()))
            .unwrap_or_default()
    }
    let err = |e| eprintln!("audio input: {e}");
    let stream = match format {
        SampleFormat::F32 => dev.build_input_stream(config, move |d: &[f32], _| drop(tx.send(mono(d, ch))), err, None),
        SampleFormat::I16 => dev.build_input_stream(config, move |d: &[i16], _| drop(tx.send(mono(d, ch))), err, None),
        SampleFormat::U16 => dev.build_input_stream(config, move |d: &[u16], _| drop(tx.send(mono(d, ch))), err, None),
        SampleFormat::I32 => dev.build_input_stream(config, move |d: &[i32], _| drop(tx.send(mono(d, ch))), err, None),
        f => return Err(anyhow!("the input device uses {f:?} samples, which Woodshed does not support")),
    }
    .context("cannot open the audio input (on macOS, allow microphone access in System Settings)")?;
    stream.play().context("cannot start the audio input")?;
    Ok(Input { _stream: stream, rx, rate, device })
}
