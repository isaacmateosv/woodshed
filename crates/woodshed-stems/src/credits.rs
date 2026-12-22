//! Whose work Woodshed is built on and what the user may do with it, in plain words first and in
//! full after. The app and the command line both show this, before a download and at any time.

/// A part someone else made, which Woodshed downloads when the user agrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Credit {
    pub name: &'static str,
    /// what the user gets from it
    pub purpose: &'static str,
    pub makers: &'static str,
    pub licence: &'static str,
    /// what that licence means for someone using Woodshed
    pub plain: &'static str,
    /// the makers' own page
    pub page: &'static str,
    /// the licence with its copyright notice
    pub text: &'static str,
}

const MIT_PLAIN: &str = "Free to use, for anything. Only if you pass the file on: keep its notice with it.";

pub const HTDEMUCS: Credit = Credit {
    name: "Hybrid Transformer Demucs",
    purpose: "Splits a song into drums, bass, guitars, keys and vocals",
    makers: "Simon Rouard, Francisco Massa and Alexandre Défossez, Meta AI",
    licence: "MIT",
    plain: MIT_PLAIN,
    page: "https://github.com/facebookresearch/demucs",
    text: include_str!("../../../tools/models/LICENSE-htdemucs"),
};

pub const BEAT_THIS: Credit = Credit {
    name: "Beat This!",
    purpose: "Hears the beat and where each bar starts",
    makers: "Francesco Foscarin, Jan Schlüter and Gerhard Widmer, Johannes Kepler University Linz",
    licence: "MIT",
    plain: MIT_PLAIN,
    page: "https://github.com/CPJKU/beat_this",
    text: include_str!("../../../tools/models/LICENSE-beat-this"),
};

pub const ONNXRUNTIME: Credit = Credit {
    name: "onnxruntime",
    purpose: "The engine that runs the models on this computer",
    makers: "Microsoft",
    licence: "MIT",
    plain: MIT_PLAIN,
    page: "https://github.com/microsoft/onnxruntime",
    text: include_str!("../../../tools/models/LICENSE-onnxruntime"),
};

pub const MDX_NET: Credit = Credit {
    name: "KUIELab-MDX-Net",
    purpose: "Pulls the bass, or the guitars and keys, out of a song (command line only)",
    makers: "Minseok Kim, Woosung Choi, Jaehwa Chung, Daewon Lee and Soonyoung Jung",
    licence: "CC BY 4.0",
    plain: "Free to use, for anything. Only if you pass the file on: name its authors and the licence.",
    page: "https://doi.org/10.5281/zenodo.5717356",
    text: include_str!("../../../tools/models/LICENSE-mdx-net"),
};

/// Everything Woodshed may download.
pub const DOWNLOADS: [&Credit; 4] = [&HTDEMUCS, &BEAT_THIS, &ONNXRUNTIME, &MDX_NET];

/// What someone may do with Woodshed.
pub const YOU_MAY: [&str; 3] = [
    "Practise, learn, study and research with it, on as many computers as you like.",
    "Use it in a school, a charity or another non-profit.",
    "Change it and give it to others for free, with its licence and notices.",
];
pub const NOT_ALLOWED: [&str; 2] = [
    "Selling it, charging people to use it, or putting it in a paid product or service.",
    "Using it to earn money, such as in paid lessons or a studio.",
];
pub const YOUR_MUSIC: [&str; 2] = [
    "Use recordings you have the right to use. Woodshed gives you no rights to a song.",
    "Tabs, stems and backing tracks made from someone else's song are for your own practice. Get permission from its owners before you post, share or sell them.",
];
pub const SUMMARY_ONLY: &str = "This is a summary to help you, not legal advice. The licence texts are what counts.";

/// Woodshed's own licence.
pub const WOODSHED: &str = include_str!("../../../LICENSE");
/// The notices of the fonts, and of the models.
pub const NOTICE: &str = include_str!("../../../NOTICE");
/// Every open-source library compiled into Woodshed, with its licence (packaging/third-party.sh).
pub const LIBRARIES: &str = include_str!("../../../THIRD-PARTY-LICENSES.txt");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_download_carries_its_notice() {
        for c in DOWNLOADS {
            assert!(c.page.starts_with("https://") && !c.plain.is_empty(), "{}", c.name);
            let named = if c.licence == "MIT" { "MIT License" } else { "Creative Commons" };
            assert!(c.text.contains(named), "{}", c.name);
        }
    }

    #[test]
    fn the_library_list_is_whole() {
        // one from each end of the program, and each kind of licence that asks for something
        for name in ["egui", "symphonia", "ort", "realfft", "Mozilla Public License", "Apache License", "Ubuntu Font Licence"] {
            assert!(LIBRARIES.contains(name), "{name}");
        }
    }
}
