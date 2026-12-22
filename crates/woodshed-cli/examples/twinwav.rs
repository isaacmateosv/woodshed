//! Writes a twin-guitar test recording (original music): one melody in E minor played by two
//! guitars a diatonic third apart, panned left and right. Usage: twinwav OUT.wav

use woodshed_core::synth::{RenderOptions, render_notes};
use woodshed_core::types::{Instrument, Note};

const SCALE: [i32; 15] = [64, 66, 67, 69, 71, 72, 74, 76, 78, 79, 81, 83, 84, 86, 88];

fn main() {
    let out = std::env::args().nth(1).expect("an output path");
    let sr = 44100.0;
    let degrees = [7, 6, 5, 4, 5, 6, 7, 9, 8, 7, 6, 5, 4, 3, 4, 5, 7, 7, 6, 5, 4, 5, 6, 4, 7, 9, 10, 9, 7, 6, 5, 4];
    let step = 60.0 / 140.0 / 2.0;
    let mut t = 0.4;
    let mut upper = Vec::new();
    let mut lower = Vec::new();
    for (k, &d) in degrees.iter().enumerate() {
        if k > 0 && k % 8 == 0 {
            t += 0.6;
        }
        upper.push(Note::new(format!("u{k}"), t, step * 0.9, SCALE[d]));
        lower.push(Note::new(format!("l{k}"), t, step * 0.9, SCALE[d - 2]));
        t += step;
    }
    let o = RenderOptions {
        from: Some(0.0),
        to: Some(t + 1.0),
        instrument: Instrument::Guitar,
        drive: 0.6,
        sustain_db: 14.0,
        gain: 0.45,
        ..RenderOptions::new(sr)
    };
    let (a, b) = (render_notes(&upper, &o), render_notes(&lower, &o));
    let n = a.len().min(b.len());
    // guitar 1 a little left, guitar 2 a little right
    let l: Vec<f32> = (0..n).map(|i| 0.65 * a[i] + 0.35 * b[i]).collect();
    let r: Vec<f32> = (0..n).map(|i| 0.35 * a[i] + 0.65 * b[i]).collect();
    woodshed_audio::write_wav(std::path::Path::new(&out), sr as u32, &[&l, &r]).expect("writes");
}
