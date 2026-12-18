//! The models Woodshed can download, pinned by content. Changing a URL without its hash (or the
//! other way round) makes every download fail verification, never load a different file.

/// What a model pulls out of the mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stem {
    /// bass guitar / synth bass
    Bass,
    /// everything that is not drums, bass or vocals: guitars, keys
    Other,
}

impl Stem {
    pub fn name(self) -> &'static str {
        match self {
            Stem::Bass => "bass",
            Stem::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ModelSpec {
    pub stem: Stem,
    pub file: &'static str,
    pub url: &'static str,
    /// lowercase hex SHA-256 of the file
    pub sha256: &'static str,
    pub bytes: u64,
    /// STFT size the model was trained with (hop 1024, 2048 bins, 512 frames for all of them)
    pub n_fft: usize,
    /// output gain the model's authors apply
    pub compensate: f32,
    pub licence_note: &'static str,
}

macro_rules! base {
    () => {
        "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/"
    };
}

pub const MODELS: [ModelSpec; 2] = [
    ModelSpec {
        stem: Stem::Bass,
        file: "kuielab_a_bass.onnx",
        url: concat!(base!(), "kuielab_a_bass.onnx"),
        sha256: "0c3e77b9963185b1ea6bb46a4b8924137d9370fc1ccdefec7b1b416ef550dcaa",
        bytes: 29_703_204,
        n_fft: 16384,
        compensate: 1.035,
        licence_note: "KUIELab MDX-Net (MDX Challenge 2021), distributed by the Ultimate Vocal Remover project",
    },
    ModelSpec {
        stem: Stem::Other,
        file: "kuielab_a_other.onnx",
        url: concat!(base!(), "kuielab_a_other.onnx"),
        sha256: "7b67a1dcb5f232153528c59960b4c7bf8dc736b8114de360af0e719633f53358",
        bytes: 29_703_204,
        n_fft: 8192,
        compensate: 1.035,
        licence_note: "KUIELab MDX-Net (MDX Challenge 2021), distributed by the Ultimate Vocal Remover project",
    },
];

pub fn spec(stem: Stem) -> &'static ModelSpec {
    MODELS.iter().find(|m| m.stem == stem).expect("every stem has a model")
}
