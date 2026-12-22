//! On-device stem separation. Pulls the guitars, the bass, the keys (HTDemucs, six stems), or with
//! MDX-Net the bass or the guitars and keys together ("other"), out of a mix
//! before analysis, and gives the player a backing track with their own part taken out.
//!
//! Two separators: Hybrid Transformer Demucs ([`demucs`], the default: six stems, strong in
//! dense mixes, run by onnxruntime) and MDX-Net ([`mdx`], one stem per model, pure Rust via
//! tract). Models and the onnxruntime library are downloaded only when the caller asks (after the
//! user agreed) and pinned by SHA-256. Nothing leaves the machine.

pub mod beats;
pub mod credits;
pub mod demucs;
pub mod mdx;
pub mod registry;
pub mod store;

pub use beats::BeatThis;
pub use credits::Credit;
pub use mdx::{MODEL_SR, Separator};
pub use registry::{Asset, BEATS, HTDEMUCS, HTDEMUCS_4, MODELS, ModelSpec, Pinned, RUNTIMES, RuntimeSpec, Stem, runtime_for_host, spec};
pub use store::ModelStore;

#[derive(Debug, thiserror::Error)]
pub enum StemError {
    #[error("the {0} model is not installed")]
    Missing(String),
    #[error("model check failed: {0}")]
    Verify(String),
    #[error("download failed: {0}")]
    Download(String),
    #[error("{0}: {1}")]
    Io(String, std::io::Error),
    #[error("inference failed: {0}")]
    Model(String),
}

/// The mix with the stem taken out: a backing track to play your part over.
pub fn minus(mix: &[f32], stem: &[f32]) -> Vec<f32> {
    mix.iter().zip(stem).map(|(m, s)| m - s).collect()
}

/// The track with one stem brought forward: the stem `lift_db` louder than the rest, scaled for
/// both channels together so it peaks no higher than the mix did (no clipping, no loudness jump).
/// Stems that leak a little still sound natural, because the rest of the band stays audible.
pub fn focus_mix(mix: [&[f32]; 2], stem: [&[f32]; 2], lift_db: f32) -> [Vec<f32>; 2] {
    let g = 10f32.powf(lift_db / 20.0);
    let mut out = [0, 1].map(|c| mix[c].iter().zip(stem[c]).map(|(m, s)| s * g + (m - s)).collect::<Vec<f32>>());
    let peak = |x: &[f32]| x.iter().fold(0f32, |a, v| a.max(v.abs()));
    let (pin, pout) = (peak(mix[0]).max(peak(mix[1])), peak(&out[0]).max(peak(&out[1])));
    if pout > 0.0 && pin > 0.0 {
        let k = (pin / pout).min(1.0);
        out.iter_mut().for_each(|x| x.iter_mut().for_each(|v| *v *= k));
    }
    out
}

#[cfg(test)]
mod focus_tests {
    use super::focus_mix;

    #[test]
    fn lifts_the_stem_and_never_peaks_above_the_mix() {
        let stem: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        let rest: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.31).sin() * 0.5).collect();
        let mix: Vec<f32> = stem.iter().zip(&rest).map(|(a, b)| a + b).collect();
        let [l, r] = focus_mix([&mix, &mix], [&stem, &stem], 9.0);
        assert_eq!(l, r);
        let peak = |x: &[f32]| x.iter().fold(0f32, |a, v| a.max(v.abs()));
        assert!(peak(&l) <= peak(&mix) + 1e-6);
        // the stem's share of the energy rose by about the lift
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
        let ratio = |x: &[f32]| dot(x, &stem) / dot(x, &rest);
        assert!(ratio(&l) / ratio(&mix) > 2.5, "{}", ratio(&l) / ratio(&mix));
    }
}
