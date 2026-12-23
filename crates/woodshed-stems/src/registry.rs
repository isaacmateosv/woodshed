//! The models Woodshed can download, pinned by content. Changing a URL without its hash (or the
//! other way round) makes every download fail verification, never load a different file.

use crate::credits::{self, Credit};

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

/// A file Woodshed can download, pinned by content.
pub trait Pinned {
    /// file name in the store
    fn file(&self) -> &str;
    fn url(&self) -> &str;
    /// lowercase hex SHA-256
    fn sha256(&self) -> &str;
    fn bytes(&self) -> u64;
}

/// A pinned file that needs nothing else said about it.
#[derive(Debug, Clone, Copy)]
pub struct Asset {
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

impl Pinned for Asset {
    fn file(&self) -> &str {
        self.file
    }
    fn url(&self) -> &str {
        self.url
    }
    fn sha256(&self) -> &str {
        self.sha256
    }
    fn bytes(&self) -> u64 {
        self.bytes
    }
}

impl Pinned for ModelSpec {
    fn file(&self) -> &str {
        self.file
    }
    fn url(&self) -> &str {
        self.url
    }
    fn sha256(&self) -> &str {
        self.sha256
    }
    fn bytes(&self) -> u64 {
        self.bytes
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
    pub credit: &'static Credit,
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
        credit: &credits::MDX_NET,
    },
    ModelSpec {
        stem: Stem::Other,
        file: "kuielab_a_other.onnx",
        url: concat!(base!(), "kuielab_a_other.onnx"),
        sha256: "7b67a1dcb5f232153528c59960b4c7bf8dc736b8114de360af0e719633f53358",
        bytes: 29_703_204,
        n_fft: 8192,
        compensate: 1.035,
        credit: &credits::MDX_NET,
    },
];

/// Hybrid Transformer Demucs, six-stem version: the default separator. Guitars and keys get stems
/// of their own (the four-stem model leaves them together in "other"), which is what a guitar
/// lesson needs from a band with a keyboard player. Built from Meta's official checkpoint by this
/// repository's `models` workflow (tools/models/export_htdemucs.py), with signed build provenance.
/// The export is reproducible: a local run of the same script gives a file with this same hash.
pub const HTDEMUCS: Asset = Asset {
    file: "htdemucs_6s.onnx",
    url: "https://github.com/isaacmateosv/woodshed/releases/download/models-v3/htdemucs_6s.onnx",
    sha256: "8d7008b638ed36a434b54b137cab9f43f1bfca2c2029fedd5b4d75fdfdcf1eb7",
    bytes: 114_560_299,
};

/// Beat This!, small version: follows the beat and the bars. Built from the authors' checkpoint by
/// the `models` workflow (tools/models/export_beats.py) and signed like the above. A rebuild on another kind of processor
/// can differ in the last digit of some weights, so its hash can differ; its answers do not.
pub const BEATS: Asset = Asset {
    file: "beat_this_small.onnx",
    url: "https://github.com/isaacmateosv/woodshed/releases/download/models-v4/beat_this_small.onnx",
    sha256: "8d02a3bf58509a16348deafafffcc3f5e78e5298bea17975e85310e8ed3e8f95",
    bytes: 12_293_872,
};

/// The four-stem model Woodshed 0.1.1 and earlier used; kept for the model tests.
pub const HTDEMUCS_4: Asset = Asset {
    file: "htdemucs.onnx",
    url: "https://github.com/isaacmateosv/woodshed/releases/download/models-v2/htdemucs.onnx",
    sha256: "b1c19cbaafee68b4508c15cd1f8593af46a838909ab8d156181aafa398e33b18",
    bytes: 174_264_717,
};

/// onnxruntime, the inference engine HTDemucs runs on: Microsoft's official release build,
/// downloaded as its release archive and pinned twice, the archive and the library inside it.
#[derive(Debug, Clone, Copy)]
pub struct RuntimeSpec {
    /// e.g. "linux-x64"
    pub platform: &'static str,
    pub archive: Asset,
    /// path of the library inside the archive
    pub member: &'static str,
    /// the library as stored (its url is the archive's)
    pub lib: Asset,
}

pub const ORT_VERSION: &str = "1.31.1";

macro_rules! ort_rel {
    ($f:literal) => {
        concat!("https://github.com/microsoft/onnxruntime/releases/download/v1.31.1/", $f)
    };
}

pub const RUNTIMES: [RuntimeSpec; 5] = [
    RuntimeSpec {
        platform: "linux-x64",
        archive: Asset {
            file: "onnxruntime-linux-x64-1.31.1.tgz",
            url: ort_rel!("onnxruntime-linux-x64-1.31.1.tgz"),
            sha256: "c849e36a1ef3e22d4ff217b9d1ce4a3cf5b9467b975610913ae959ad5b16bdc9",
            bytes: 11_413_655,
        },
        member: "onnxruntime-linux-x64-1.31.1/lib/libonnxruntime.so.1.31.1",
        lib: Asset {
            file: "libonnxruntime.so.1.31.1",
            url: ort_rel!("onnxruntime-linux-x64-1.31.1.tgz"),
            sha256: "a96f132e5eb5ca04e23a7d2fc1078fb95aa591e8d71d0f237702ece3a1e0f4ea",
            bytes: 29_345_384,
        },
    },
    RuntimeSpec {
        platform: "linux-arm64",
        archive: Asset {
            file: "onnxruntime-linux-aarch64-1.31.1.tgz",
            url: ort_rel!("onnxruntime-linux-aarch64-1.31.1.tgz"),
            sha256: "5317505e2da99be65f8e2775ba3c2afd6d2961fd78aba1bd8f56159f48820c78",
            bytes: 10_332_381,
        },
        member: "onnxruntime-linux-aarch64-1.31.1/lib/libonnxruntime.so.1.31.1",
        lib: Asset {
            file: "libonnxruntime.so.1.31.1",
            url: ort_rel!("onnxruntime-linux-aarch64-1.31.1.tgz"),
            sha256: "7e17c55d675be73f67a218dbecb55522395f61dafb3da03ebc7ade56a4c2f813",
            bytes: 25_266_408,
        },
    },
    RuntimeSpec {
        platform: "macos-arm64",
        archive: Asset {
            file: "onnxruntime-osx-arm64-1.31.1.tgz",
            url: ort_rel!("onnxruntime-osx-arm64-1.31.1.tgz"),
            sha256: "2e1344a1926ee50eb25b38153cb6992c3567515aef0e677a1a520a1798896d6f",
            bytes: 36_936_435,
        },
        member: "onnxruntime-osx-arm64-1.31.1/lib/libonnxruntime.1.31.1.dylib",
        lib: Asset {
            file: "libonnxruntime.1.31.1.dylib",
            url: ort_rel!("onnxruntime-osx-arm64-1.31.1.tgz"),
            sha256: "17500d6b1e37e70f43a2c57d94233a1bc29fbcb297be0a5f8c7c13184f3307ba",
            bytes: 44_797_256,
        },
    },
    RuntimeSpec {
        platform: "windows-x64",
        archive: Asset {
            file: "onnxruntime-win-x64-1.31.1.zip",
            url: ort_rel!("onnxruntime-win-x64-1.31.1.zip"),
            sha256: "5869e26bb25314375f2d5ef1877e3ea06b1543d6c710e6e4a1ec2f7177ab4b2c",
            bytes: 82_929_944,
        },
        member: "onnxruntime-win-x64-1.31.1/lib/onnxruntime.dll",
        lib: Asset {
            file: "onnxruntime.dll",
            url: ort_rel!("onnxruntime-win-x64-1.31.1.zip"),
            sha256: "cb2fa518b18356617f6f9f460c012501da2819ec7e5c1d80bd8f5de20492db0c",
            bytes: 17_253_728,
        },
    },
    RuntimeSpec {
        platform: "windows-arm64",
        archive: Asset {
            file: "onnxruntime-win-arm64-1.31.1.zip",
            url: ort_rel!("onnxruntime-win-arm64-1.31.1.zip"),
            sha256: "817f4129073f84f81cde3ff92b1a4e06d007691e7208deed08a8b6d6df143f7f",
            bytes: 85_851_069,
        },
        member: "onnxruntime-win-arm64-1.31.1/lib/onnxruntime.dll",
        lib: Asset {
            file: "onnxruntime.dll",
            url: ort_rel!("onnxruntime-win-arm64-1.31.1.zip"),
            sha256: "3ec71b45c71ed057096f4914fddb379a38b9ec813794052b96fec7de81e2ea20",
            bytes: 17_507_640,
        },
    },
];

/// The onnxruntime build for the machine this runs on, if Microsoft ships one (not Intel Macs).
pub fn runtime_for_host() -> Option<&'static RuntimeSpec> {
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "aarch64") => "macos-arm64",
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        _ => return None,
    };
    RUNTIMES.iter().find(|r| r.platform == platform)
}

pub fn spec(stem: Stem) -> &'static ModelSpec {
    MODELS.iter().find(|m| m.stem == stem).expect("every stem has a model")
}
