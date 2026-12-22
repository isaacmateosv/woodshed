//! Runs HTDemucs on a WAV and compares the stems with references (development check).
//!   cargo run -p woodshed-stems --release --example demucs_probe -- LIB MODEL.onnx MIX.wav [REF_DIR] [TRUTH_DIR]
//! REF_DIR holds PyTorch's apply_model output as SOURCE.npy ([2, n] float32); TRUTH_DIR the
//! clean stems the mix was made from as SOURCE.wav.
use woodshed_stems::demucs::{OrtCore, separate};

fn read_wav(p: &str) -> Vec<Vec<f32>> {
    let mut r = hound::WavReader::open(p).unwrap();
    let s = r.spec();
    let ch = s.channels as usize;
    let all: Vec<f32> = match s.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(|v| v.unwrap()).collect(),
        hound::SampleFormat::Int => r.samples::<i32>().map(|v| v.unwrap() as f32 / (1u32 << (s.bits_per_sample - 1)) as f32).collect(),
    };
    (0..ch).map(|c| all.iter().skip(c).step_by(ch).copied().collect()).collect()
}
fn npy(p: &str) -> Vec<f32> {
    let b = std::fs::read(p).unwrap();
    let hl = u16::from_le_bytes([b[8], b[9]]) as usize;
    b[10 + hl..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}
fn snr(want: &[f32], got: &[f32]) -> f64 {
    let n = want.len().min(got.len());
    let num: f64 = (0..n).map(|i| ((want[i] - got[i]) as f64).powi(2)).sum();
    let den: f64 = want[..n].iter().map(|v| (*v as f64).powi(2)).sum();
    10.0 * (den / num.max(1e-30)).log10()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let model = std::fs::read(&a[1]).unwrap();
    let t = std::time::Instant::now();
    let mut core = OrtCore::new(std::path::Path::new(&a[0]), &model, 0).unwrap();
    eprintln!("loaded in {:.1} s", t.elapsed().as_secs_f64());
    let mix = read_wav(&a[2]);
    let (l, r) = (&mix[0], mix.get(1).unwrap_or(&mix[0]));
    let t = std::time::Instant::now();
    let stems = separate(&mut core, l, r, &mut |k, n| eprint!("\r  segment {k}/{n}")).unwrap();
    let secs = l.len() as f64 / 44100.0;
    eprintln!("\nseparated {secs:.1} s of audio in {:.1} s", t.elapsed().as_secs_f64());
    for (s, name) in stems.sources.iter().enumerate() {
        let mut line = format!("{name:<7}");
        if let Some(d) = a.get(3) {
            let want = npy(&format!("{d}/{name}.npy"));
            let n = want.len() / 2;
            line +=
                &format!("  vs PyTorch: L {:.1} dB, R {:.1} dB", snr(&want[..n], &stems.stems[s][0]), snr(&want[n..], &stems.stems[s][1]));
        }
        if let Some(d) = a.get(4)
            && let Ok(m) = std::fs::metadata(format!("{d}/{name}.wav"))
            && m.is_file()
        {
            let truth = read_wav(&format!("{d}/{name}.wav"));
            let mono: Vec<f32> = stems.stems[s][0].iter().zip(&stems.stems[s][1]).map(|(a, b)| (a + b) / 2.0).collect();
            line += &format!("  SDR vs the clean stem: {:.1} dB", snr(&truth[0], &mono));
        }
        println!("{line}");
    }
}
