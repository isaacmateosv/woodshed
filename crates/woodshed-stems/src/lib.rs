//! On-device stem separation. Pulls the bass, or the guitars and keys ("other"), out of a mix
//! before analysis, and gives the player a backing track with their own part taken out.
//!
//! Models are data: downloaded only when the caller asks (after the user agreed), pinned by
//! SHA-256, and run by a pure-Rust inference engine (tract). Nothing leaves the machine.

pub mod mdx;
pub mod registry;
pub mod store;

pub use mdx::{MODEL_SR, Separator};
pub use registry::{MODELS, ModelSpec, Stem, spec};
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
