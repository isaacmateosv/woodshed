//! Development probe: how loud is the sustained low band over time, and where do the bass
//! contours sit? `cargo run --release --example bassprobe -- FILE.wav`
use std::path::Path;
use woodshed_audio::{Limits, analysis_samples, decode_file};
use woodshed_core::pitch::{DEFAULT_TRACK_OPTIONS, analyse_frames, bass_presence, default_params, track_lead};
use woodshed_core::transcribe::ANALYSIS_SR;
use woodshed_core::types::{ChannelMode, Instrument};

fn main() {
    let path = std::env::args().nth(1).expect("a wav file");
    let audio = decode_file(Path::new(&path), Limits::default()).expect("decodes");
    let x = analysis_samples(&audio, ChannelMode::Mix, 0.0, 0.0, ANALYSIS_SR);
    let params = default_params(Instrument::Bass, ANALYSIS_SR);
    let fd = analyse_frames(&x, &params, &mut |_| {});
    let pres = bass_presence(&fd);
    let tr = track_lead(&fd, &DEFAULT_TRACK_OPTIONS);
    let per = (0.5 / (params.hop as f64 / params.sr)) as usize;
    for (k, ch) in pres.chunks(per).enumerate() {
        let mut v = ch.to_vec();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let med = v[v.len() / 2];
        let m: Vec<f64> = tr.midi[k * per..((k + 1) * per).min(tr.midi.len())].iter().copied().filter(|m| !m.is_nan()).collect();
        let mm = if m.is_empty() { f64::NAN } else { m.iter().sum::<f64>() / m.len() as f64 };
        println!("{:5.1}s presence {:7.1} dB  voiced {:3}%  pitch {:5.1}", k as f64 / 2.0, med, 100 * m.len() / ch.len().max(1), mm);
    }
}
