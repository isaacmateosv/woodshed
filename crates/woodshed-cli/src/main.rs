//! `woodshed`: analyse a track, read the lesson, and score your takes, from the terminal.
//!
//!   woodshed example lead                  # writes a demo song, its audio and a practice take
//!   woodshed analyse song.mp3 --part bass  # -> song.woodshed.json and the lesson
//!   woodshed lesson song.woodshed.json
//!   woodshed score song.woodshed.json my-take.wav --latency 12

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use woodshed_audio::{Limits, analysis_samples, decode_file, write_wav};
use woodshed_core::chordlesson::{ChordLesson, build_chord_lesson};
use woodshed_core::demo::{demo_strums, example_audio, example_transcription};
use woodshed_core::engines::{Activity, BeatEngine, EngineId, Engines};
use woodshed_core::fretboard::{string_labels, tuning_by_id};
use woodshed_core::lesson::{Lesson, build_lesson, technique_info};
use woodshed_core::score::{Score, TakeSetup, Verdict, score_take, transcribe_take};
use woodshed_core::strumsynth::{StrumRenderOptions, render_strums};
use woodshed_core::synth::{RenderOptions, render_notes};
use woodshed_core::theory::tonic_name;
use woodshed_core::transcribe::{ANALYSIS_SR, TranscribeInput, transcribe_checked};
use woodshed_core::types::{Articulation, ChannelMode, Instrument, Note, Overrides, Part, Settings, Transcription};
use woodshed_stems::{Asset, BEATS, BeatThis, Credit, HTDEMUCS, MODEL_SR, ModelStore, Separator, Stem, credits, runtime_for_host};

/// Prints a line; a closed pipe (`woodshed lesson x | head`) ends the program quietly.
macro_rules! out {
    ($($t:tt)*) => {{
        use std::io::Write;
        if writeln!(std::io::stdout(), $($t)*).is_err() {
            std::process::exit(0);
        }
    }};
}

mod bench;

/// Song files bigger than this are not Woodshed songs.
const MAX_SONG_BYTES: u64 = 32 << 20;

#[derive(Parser)]
#[command(name = "woodshed", version, about = "Learn what a player does on a track, then get scored as you play it.")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, ValueEnum)]
enum PartArg {
    Lead,
    Rhythm,
    Bass,
}

impl From<PartArg> for Part {
    fn from(p: PartArg) -> Part {
        match p {
            PartArg::Lead => Part::Lead,
            PartArg::Rhythm => Part::Rhythm,
            PartArg::Bass => Part::Bass,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum ChannelArg {
    Mix,
    Left,
    Right,
    /// left minus right: often isolates a hard-panned guitar
    Side,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum StemArg {
    Bass,
    /// the guitars (HTDemucs); with MDX-Net, guitars and keys together
    Guitar,
    /// keyboards and piano (HTDemucs only)
    Keys,
    /// what is left besides drums, bass, vocals, guitars and keys (with MDX-Net: guitars and keys)
    Other,
    Drums,
    Vocals,
}

impl StemArg {
    fn name(self) -> &'static str {
        match self {
            StemArg::Bass => "bass",
            StemArg::Guitar => "guitar",
            StemArg::Keys => "piano",
            StemArg::Other => "other",
            StemArg::Drums => "drums",
            StemArg::Vocals => "vocals",
        }
    }
    /// The MDX-Net model for this stem, if there is one.
    fn mdx(self) -> Option<Stem> {
        match self {
            StemArg::Bass => Some(Stem::Bass),
            StemArg::Other | StemArg::Guitar => Some(Stem::Other),
            _ => None,
        }
    }
}

/// Which separator to run.
#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum EngineArg {
    /// HTDemucs where this platform has onnxruntime, MDX-Net otherwise
    Auto,
    /// Hybrid Transformer Demucs, six stems including guitar and piano (115 MB + onnxruntime)
    Htdemucs,
    /// MDX-Net: one stem per model (30 MB each), pure Rust, runs everywhere
    Mdx,
}

#[derive(Clone, Copy, ValueEnum)]
enum ModelArg {
    /// Hybrid Transformer Demucs and the onnxruntime library it runs on
    Htdemucs,
    /// Beat This!: hears the beat and the bars better (12 MB + the onnxruntime library)
    Beats,
    /// the MDX-Net bass model
    Bass,
    /// the MDX-Net guitars-and-keys model
    Other,
}

#[derive(Subcommand)]
enum ModelsCmd {
    /// Download a model (asks first) or copy one you already have with --from
    Install {
        #[arg(value_enum)]
        model: ModelArg,
        /// a copy you already have (for htdemucs: the .onnx file)
        #[arg(long)]
        from: Option<PathBuf>,
        /// for htdemucs: Microsoft's onnxruntime release archive (or its library) you already have
        #[arg(long)]
        runtime_from: Option<PathBuf>,
        /// agree to the download without being asked
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum Cmd {
    /// Transcribe a part of a track and print its lesson
    Analyse {
        /// audio file (wav, flac, mp3, m4a/aac, alac, ogg)
        audio: PathBuf,
        #[arg(long, value_enum, default_value = "lead")]
        part: PartArg,
        #[arg(long, value_enum, default_value = "mix")]
        channel: ChannelArg,
        /// tuning id: std, eb, d, dropd, dropc, 7std, 7dropa, bass, basseb, bass5, bass6 (default: std, or bass for the bass part)
        #[arg(long)]
        tuning: Option<String>,
        /// section start and end in seconds (end 0 = to the end)
        #[arg(long, default_value_t = 0.0)]
        start: f64,
        #[arg(long, default_value_t = 0.0)]
        end: f64,
        /// separate the part's stem on this device first (the bass stem for bass, the guitar stem for guitar parts)
        #[arg(long)]
        separate: bool,
        /// separator for --separate
        #[arg(long, value_enum, default_value = "auto")]
        engine: EngineArg,
        /// where to save the song (default: next to the audio, as NAME.woodshed.json)
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Split a track into a stem, the backing without it, and a mix with the stem brought forward, on this device
    Separate {
        audio: PathBuf,
        #[arg(long, value_enum)]
        stem: StemArg,
        #[arg(long, value_enum, default_value = "auto")]
        engine: EngineArg,
        /// output folder (default: next to the audio)
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// MDX-Net only: run each chunk twice for a cleaner result (twice as slow)
        #[arg(long)]
        denoise: bool,
        /// how far forward the stem sits in the focus mix, in dB (0 to 24)
        #[arg(long, default_value_t = 9.0, value_parser = focus_db)]
        focus: f32,
    },
    /// List, download or import the separation models
    Models {
        #[command(subcommand)]
        action: Option<ModelsCmd>,
    },
    /// What you may do with Woodshed, and whose work it stands on
    Licences {
        /// the full texts
        #[arg(long)]
        full: bool,
    },
    /// Print the lesson of a saved song
    Lesson {
        song: PathBuf,
        /// print the lesson as JSON instead of text
        #[arg(long)]
        json: bool,
    },
    /// Score a recorded take against a saved song
    Score {
        song: PathBuf,
        take: PathBuf,
        /// song time (s) where the take starts
        #[arg(long, default_value_t = 0.0)]
        at: f64,
        /// only score the song between these times (s)
        #[arg(long, default_value_t = 0.0)]
        from: f64,
        #[arg(long, default_value_t = 0.0)]
        to: f64,
        /// your audio interface's round-trip latency in ms
        #[arg(long, default_value_t = 0.0)]
        latency: f64,
        /// the playback speed you played along at, in percent
        #[arg(long, default_value_t = 100.0)]
        speed: f64,
        /// print every note's verdict
        #[arg(long)]
        notes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Compare notes, beats or observed hand positions (NAME.wav with NAME.jams, NAME.truth.json or NAME.frames.json)
    Bench {
        dir: PathBuf,
        #[arg(long, value_enum, default_value = "lead")]
        part: PartArg,
        /// judge another engine too: a folder with its answers (NAME.heard.json: [[start, length, pitch], …])
        #[arg(long)]
        recorded: Option<PathBuf>,
        /// judge a beat model too: the Beat This! network exported to ONNX (tools/models/export_beats.py)
        #[arg(long)]
        beat_model: Option<PathBuf>,
        /// save the scores
        #[arg(long)]
        save: Option<PathBuf>,
        /// fail when any score is worse than in this saved run
        #[arg(long)]
        against: Option<PathBuf>,
    },
    /// Write a built-in example (original music): the song, its audio and a practice take with mistakes
    Example {
        #[arg(value_enum)]
        part: PartArg,
        /// output folder
        #[arg(short, long, default_value = ".")]
        out: PathBuf,
    },
}

fn main() {
    if let Err(e) = run(Cli::parse()) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.cmd {
        Cmd::Analyse { audio, part, channel, tuning, start, end, separate, engine, out } => {
            let part: Part = part.into();
            let mut settings = Settings::for_part(part);
            settings.channel = match channel {
                ChannelArg::Mix => ChannelMode::Mix,
                ChannelArg::Left => ChannelMode::Left,
                ChannelArg::Right => ChannelMode::Right,
                ChannelArg::Side => ChannelMode::Side,
            };
            if let Some(t) = tuning {
                if tuning_by_id(&t).id != t {
                    bail!("unknown tuning '{t}'");
                }
                settings.tuning = t;
            }
            settings.start = start;
            settings.end = end;
            eprintln!("Decoding {}…", audio.display());
            let mut a = decode_file(&audio, Limits::default())?;
            // the beat is heard in the whole song, drums and all, not in a stem
            // Model initialisation can fail before the core gets an opportunity to
            // fall back (for instance when Core ML cannot create its cache).
            let song = match beat_model() {
                Ok(model) => model.map(|m| (m, analysis_samples(&a, ChannelMode::Mix, start, end, ANALYSIS_SR))),
                Err(e) => {
                    eprintln!("note: using built-in beat tracking because the optional beat model could not load ({e:#})");
                    None
                }
            };
            // Explicit engine selection always analyses that stem, even for a weak result.
            let mix = (separate && part == Part::Lead && engine == EngineArg::Auto)
                .then(|| analysis_samples(&a, settings.channel, start, end, ANALYSIS_SR));
            if separate {
                let stem = if part == Part::Bass { StemArg::Bass } else { StemArg::Guitar };
                let [l, r] = run_separation(&a, stem, engine, false)?;
                a = woodshed_audio::Audio { sr: MODEL_SR, channels: vec![l, r], truncated: a.truncated };
            }
            if a.truncated {
                eprintln!("note: only the first {} minutes are analysed", Limits::default().max_seconds / 60.0);
            }
            let x = analysis_samples(&a, settings.channel, start, end, ANALYSIS_SR);
            if x.len() < (ANALYSIS_SR * 2.0) as usize {
                bail!("the section is shorter than 2 seconds");
            }
            let title = audio.file_stem().map_or("song".into(), |s| s.to_string_lossy().to_string());
            let input = TranscribeInput {
                samples: &x,
                settings: Settings { stem: separate, ..settings },
                title: title.clone(),
                id: format!("{title}-{}", part_name(part)),
                created: now_ms(),
            };
            let mut last = String::new();
            let mut beat = song.map(|(model, song)| SongBeat { model, song });
            let mut engines = Engines::default();
            if let Some(b) = beat.as_mut() {
                engines.beats = Some(b);
            }
            let (mut tr, report) = transcribe_checked(&input, mix.as_deref(), &mut engines, &mut |stage, _| {
                if stage != last {
                    eprintln!("  {stage}");
                    last = stage.to_string();
                }
            });
            for f in &report.fell_back {
                eprintln!("note: left out {f}");
            }
            let path = out.unwrap_or_else(|| audio.with_extension("woodshed.json"));
            save_song(&path, &tr)?;
            print_lesson(&mut tr, false)?;
            eprintln!("\nSaved the song to {}. Score a take with:\n  woodshed score {} your-take.wav", path.display(), path.display());
        }
        Cmd::Separate { audio, stem, engine, out, denoise, focus } => {
            let a = decode_file(&audio, Limits::default())?;
            let [l, r] = run_separation(&a, stem, engine, denoise)?;
            let (ml, mr) = stereo_at_model_rate(&a);
            let dir = out.unwrap_or_else(|| audio.parent().map(Path::to_path_buf).unwrap_or_default());
            std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
            let base = audio.file_stem().map_or("track".into(), |s| s.to_string_lossy().to_string());
            let stem_path = dir.join(format!("{base}.{}.wav", stem.name()));
            let minus_path = dir.join(format!("{base}.no-{}.wav", stem.name()));
            let focus_path = dir.join(format!("{base}.focus-{}.wav", stem.name()));
            write_wav(&stem_path, MODEL_SR, &[&l, &r])?;
            let (bl, br) = (woodshed_stems::minus(&ml, &l), woodshed_stems::minus(&mr, &r));
            write_wav(&minus_path, MODEL_SR, &[&bl, &br])?;
            let [fl, fr] = woodshed_stems::focus_mix([&ml, &mr], [&l, &r], focus);
            write_wav(&focus_path, MODEL_SR, &[&fl, &fr])?;
            out!(
                "Wrote\n  {}  the {} on its own\n  {}  the backing without it, to play along with\n  {}  the whole track with the {} {focus:.0} dB forward, to study it",
                stem_path.display(),
                stem.name(),
                minus_path.display(),
                focus_path.display(),
                stem.name()
            );
        }
        Cmd::Models { action } => {
            let store = model_store()?;
            match action {
                None => {
                    out!("Models folder: {}", store.dir().display());
                    let state = |ok: bool| if ok { "installed" } else { "not installed" };
                    match runtime_for_host() {
                        Some(rt) => {
                            let ok = store.has(&HTDEMUCS) && store.has_runtime(rt);
                            out!(
                                "  htdemucs  {:<22} {:>5.1} MB  {}  (default: drums, bass, guitar, piano, vocals, other)",
                                HTDEMUCS.file,
                                (HTDEMUCS.bytes + rt.lib.bytes) as f64 / 1e6,
                                state(ok)
                            );
                        }
                        None => out!("  htdemucs  not available on this platform (no onnxruntime build); MDX-Net is used"),
                    }
                    if let Some(rt) = runtime_for_host() {
                        let ok = store.has(&BEATS) && store.has_runtime(rt);
                        out!(
                            "  beats     {:<22} {:>5.1} MB  {}  (the beat and the bars, for analyse)",
                            BEATS.file,
                            BEATS.bytes as f64 / 1e6,
                            state(ok)
                        );
                    }
                    for m in woodshed_stems::MODELS.iter() {
                        out!(
                            "  {:<9} {:<22} {:>5.1} MB  {}  (MDX-Net, fallback)",
                            m.stem.name(),
                            m.file,
                            m.bytes as f64 / 1e6,
                            state(store.has(m))
                        );
                    }
                    out!(
                        "\nInstall with: woodshed models install htdemucs   (or: beats, bass, other)\nWhose work they are: woodshed licences"
                    );
                }
                Some(ModelsCmd::Install { model, from, runtime_from, yes }) => match model {
                    ModelArg::Htdemucs => {
                        let rt = runtime_for_host()
                            .context("HTDemucs needs onnxruntime, which has no build for this platform; use the MDX-Net models")?;
                        if let Some(f) = &runtime_from {
                            out!("Installed and verified: {}", store.import_runtime(rt, f)?.display());
                        }
                        if let Some(f) = &from {
                            out!("Installed and verified: {}", store.import(&HTDEMUCS, f)?.display());
                        }
                        install_htdemucs(&store, rt, yes)?;
                        out!("HTDemucs is ready.");
                    }
                    ModelArg::Beats => {
                        let rt = runtime_for_host().context("the beat model needs onnxruntime, which has no build for this platform")?;
                        if let Some(f) = &runtime_from {
                            out!("Installed and verified: {}", store.import_runtime(rt, f)?.display());
                        }
                        if let Some(f) = &from {
                            out!("Installed and verified: {}", store.import(&BEATS, f)?.display());
                        }
                        install(&store, rt, &BEATS, &credits::BEAT_THIS, yes)?;
                        out!("The beat model is ready: `woodshed analyse` uses it from now on.");
                    }
                    ModelArg::Bass | ModelArg::Other => {
                        let spec = woodshed_stems::spec(if matches!(model, ModelArg::Bass) { Stem::Bass } else { Stem::Other });
                        let path = match from {
                            Some(f) => store.import(spec, &f)?,
                            None => {
                                if !yes && !confirm(&[(spec.file, spec.bytes, spec.url, spec.credit)])? {
                                    bail!("nothing downloaded");
                                }
                                store.download(spec, &mut progress_printer())?
                            }
                        };
                        out!("Installed and verified: {}", path.display());
                    }
                },
            }
        }
        Cmd::Licences { full } => print_licences(full),
        Cmd::Lesson { song, json } => {
            let mut tr = load_song(&song)?;
            print_lesson(&mut tr, json)?;
        }
        Cmd::Score { song, take, at, from, to, latency, speed, notes, json } => {
            let tr = load_song(&song)?;
            if !(10.0..=200.0).contains(&speed) {
                bail!("--speed is a percentage between 10 and 200");
            }
            let a = decode_file(&take, Limits::default())?;
            let x = analysis_samples(&a, ChannelMode::Mix, 0.0, 0.0, ANALYSIS_SR);
            eprintln!("Listening to the take ({:.1} s)…", x.len() as f64 / ANALYSIS_SR);
            let played = transcribe_take(&x, &tr);
            let key = build_chord_lesson(&tr, &Overrides::default()).key;
            let key = Some((key.tonic, key.quality));
            let setup = TakeSetup { take_start: at, from, to, latency: latency / 1000.0, speed: speed / 100.0, key };
            let s = score_take(&tr, &played, &setup);
            if json {
                out!("{}", serde_json::to_string_pretty(&s)?);
            } else {
                print_score(&tr, &s, notes);
            }
        }
        Cmd::Bench { dir, part, recorded, beat_model, save, against } => {
            let part: Part = part.into();
            bench::run(&bench::Options { dir, part, recorded, beat_model, save, against })?;
        }
        Cmd::Example { part, out } => {
            let part: Part = part.into();
            std::fs::create_dir_all(&out).with_context(|| format!("cannot create {}", out.display()))?;
            let name = part_name(part);
            let tr = example_transcription(part);
            let song = out.join(format!("example-{name}.woodshed.json"));
            save_song(&song, &tr)?;
            let mix = out.join(format!("example-{name}.wav"));
            write_wav(&mix, ANALYSIS_SR as u32, &[&normalise(example_audio(part, ANALYSIS_SR))])?;
            let take = out.join(format!("example-{name}-take.wav"));
            write_wav(&take, ANALYSIS_SR as u32, &[&normalise(practice_take(&tr))])?;
            out!(
                "Wrote:\n  {}  the song (what the lesson is built from)\n  {}  the track\n  {}  a practice take with a few mistakes\n",
                song.display(),
                mix.display(),
                take.display()
            );
            out!(
                "Try:\n  woodshed lesson {}\n  woodshed score {} {} --notes\n  woodshed analyse {} --part {name}",
                song.display(),
                song.display(),
                take.display(),
                mix.display()
            );
        }
    }
    Ok(())
}

fn model_store() -> Result<ModelStore> {
    if let Some(d) = std::env::var_os("WOODSHED_MODELS") {
        return Ok(ModelStore::new(PathBuf::from(d)));
    }
    let dirs = directories::ProjectDirs::from("", "", "Woodshed").context("no home folder to keep models in")?;
    Ok(ModelStore::new(dirs.data_dir().join("models")))
}

/// Asks before downloading: what, how big, from where, and whose work it is.
fn confirm(items: &[(&str, u64, &str, &Credit)]) -> Result<bool> {
    use std::io::Write;
    eprintln!("Woodshed needs to download:");
    for (file, bytes, url, c) in items {
        eprintln!("  {file} ({:.1} MB)\n    from     {url}", *bytes as f64 / 1e6);
        eprintln!("    what     {}\n    made by  {} ({})\n    licence  {}. {}", c.purpose, c.makers, c.name, c.licence, c.plain);
    }
    eprintln!("The full licences: woodshed licences --full");
    eprintln!("Each file is checked against a pinned SHA-256 before use. Nothing else is sent or received.");
    eprint!("Download now? [y/N] ");
    std::io::stderr().flush().ok();
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes" | "Yes"))
}

fn progress_printer() -> impl FnMut(u64, u64) {
    let mut last = 0;
    move |got, total| {
        let pct = got * 100 / total.max(1);
        if pct >= last + 10 {
            eprintln!("  {pct}%");
            last = pct;
        }
    }
}

/// Downloads whatever `model` still lacks (after asking), then checks both files.
fn install(store: &ModelStore, rt: &woodshed_stems::RuntimeSpec, model: &Asset, credit: &Credit, yes: bool) -> Result<()> {
    let need_rt = !store.has_runtime(rt);
    let need_model = !store.has(model);
    let mut items = Vec::new();
    if need_rt {
        items.push((rt.archive.file, rt.archive.bytes, rt.archive.url, &credits::ONNXRUNTIME));
    }
    if need_model {
        items.push((model.file, model.bytes, model.url, credit));
    }
    if !items.is_empty() {
        if !yes && !confirm(&items)? {
            bail!("nothing downloaded");
        }
        if need_rt {
            eprintln!("Downloading onnxruntime…");
            store.download_runtime(rt, &mut progress_printer())?;
        }
        if need_model {
            eprintln!("Downloading {}…", credit.name);
            store.download(model, &mut progress_printer())?;
        }
    }
    store.verified_runtime(rt)?;
    store.load(model)?;
    Ok(())
}

fn install_htdemucs(store: &ModelStore, rt: &woodshed_stems::RuntimeSpec, yes: bool) -> Result<()> {
    install(store, rt, &HTDEMUCS, &credits::HTDEMUCS, yes).context("`woodshed separate --engine mdx` works without these files")
}

/// The beat model, when it is installed.
fn beat_model() -> Result<Option<BeatThis>> {
    let store = model_store()?;
    match runtime_for_host() {
        Some(rt) if store.has(&BEATS) && store.has_runtime(rt) => {
            Ok(Some(BeatThis::new(&store.verified_runtime(rt)?, &store.load(&BEATS)?, 0)?))
        }
        _ => Ok(None),
    }
}

/// The beat model listening to the whole song while a part is analysed from its stem.
struct SongBeat {
    model: BeatThis,
    song: Vec<f32>,
}

impl BeatEngine for SongBeat {
    fn id(&self) -> EngineId {
        "beat-this-small"
    }
    fn listen(&mut self, _: &[f32], _: f64) -> Result<Activity, String> {
        self.model.activity(&self.song).map_err(|e| e.to_string())
    }
}

fn print_licences(full: bool) {
    let list = |title: &str, items: &[&str]| {
        out!("{title}");
        for i in items {
            out!("  - {i}");
        }
        out!("");
    };
    list("Woodshed is free for you to:", &credits::YOU_MAY);
    list("Not allowed: making money with it (not sure? https://github.com/isaacmateosv/woodshed/issues):", &credits::NOT_ALLOWED);
    list("Your music:", &credits::YOUR_MUSIC);
    out!("{}\n\nWhat Woodshed may download, if you agree. Others made these; they keep their own licences:\n", credits::SUMMARY_ONLY);
    for c in credits::DOWNLOADS {
        out!("  {}\n    {}, by {}\n    {}. {}\n    {}\n", c.purpose, c.name, c.makers, c.licence, c.plain, c.page);
    }
    if full {
        out!("{}\n{}", credits::WOODSHED, credits::NOTICE);
        for c in credits::DOWNLOADS {
            out!("\n---- {} ----\n{}", c.name, c.text);
        }
        out!("\n{}", credits::LIBRARIES);
    } else {
        out!("The full texts, with those of the libraries inside: woodshed licences --full");
    }
}

fn stereo_at_model_rate(a: &woodshed_audio::Audio) -> (Vec<f32>, Vec<f32>) {
    let l = &a.channels[0];
    let r = a.channels.get(1).unwrap_or(l);
    let rs = |x: &[f32]| woodshed_core::dsp::resample(x, a.sr as f64, MODEL_SR as f64);
    (rs(l), rs(r))
}

/// Separates one stem from the track, installing the separator first (after asking) if needed.
fn run_separation(a: &woodshed_audio::Audio, stem: StemArg, engine: EngineArg, denoise: bool) -> Result<[Vec<f32>; 2]> {
    let store = model_store()?;
    let rt = runtime_for_host();
    let use_ht = match engine {
        EngineArg::Htdemucs => true,
        EngineArg::Mdx => false,
        EngineArg::Auto => rt.is_some(),
    };
    let (l, r) = stereo_at_model_rate(a);
    let secs = l.len() as f64 / MODEL_SR as f64;
    if use_ht {
        let rt = rt.context("HTDemucs needs onnxruntime, which has no build for this platform; use --engine mdx")?;
        install_htdemucs(&store, rt, false)?;
        eprintln!("Loading HTDemucs…");
        let lib = store.verified_runtime(rt)?;
        let model = store.load(&HTDEMUCS)?;
        let mut core = woodshed_stems::demucs::OrtCore::new(&lib, &model, 0)?;
        drop(model);
        eprintln!("Separating {secs:.0} s of audio (about half as long as the track on 4 cores)…");
        let mut last = usize::MAX;
        let mut stems = woodshed_stems::demucs::separate(&mut core, &l, &r, &mut |k, of| {
            if k != last {
                eprintln!("  {k}/{of}");
                last = k;
            }
        })?;
        return stems.take(stem.name()).with_context(|| format!("this model has no {} stem", stem.name()));
    }
    let mdx = stem.mdx().with_context(|| format!("MDX-Net has no {} model; use --engine htdemucs", stem.name()))?;
    let spec = woodshed_stems::spec(mdx);
    if !store.has(spec) {
        if !confirm(&[(spec.file, spec.bytes, spec.url, spec.credit)])? {
            bail!("the {} model is needed; install it with `woodshed models install {}`", mdx.name(), mdx.name());
        }
        store.download(spec, &mut progress_printer())?;
    }
    eprintln!("Loading the {} model…", mdx.name());
    let sep = Separator::new(spec, &store.load(spec)?)?;
    eprintln!("Separating the {} ({secs:.0} s of audio; roughly as long as the track on 4 cores)…", mdx.name());
    let mut last = usize::MAX;
    let out = sep.separate(&l, &r, denoise, &mut |k, of| {
        if k != last {
            eprintln!("  {k}/{of}");
            last = k;
        }
    })?;
    Ok(out)
}

fn focus_db(s: &str) -> std::result::Result<f32, String> {
    match s.parse::<f32>() {
        Ok(v) if (0.0..=24.0).contains(&v) => Ok(v),
        _ => Err("give a number of dB from 0 to 24".into()),
    }
}

fn part_name(p: Part) -> &'static str {
    match p {
        Part::Lead => "lead",
        Part::Rhythm => "rhythm",
        Part::Bass => "bass",
    }
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

fn normalise(mut x: Vec<f32>) -> Vec<f32> {
    let pk = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    if pk > 0.0 {
        x.iter_mut().for_each(|v| *v *= 0.89 / pk);
    }
    x
}

/// A student's take of the example: a wrong note, a late note and a skipped one.
fn practice_take(tr: &Transcription) -> Vec<f32> {
    let part = tr.settings.part();
    if part == Part::Rhythm {
        let mut chords = tr.chords.clone().unwrap_or_default();
        if let Some(c) = chords.get_mut(5) {
            c.q = woodshed_core::types::ChordQuality::Min; // F played as Fm in bar 6
        }
        let o = StrumRenderOptions { to: Some(tr.duration), ..StrumRenderOptions::new(ANALYSIS_SR) };
        return render_strums(&chords, &demo_strums(&chords), &tuning_by_id("std"), &o);
    }
    let mut notes: Vec<Note> = tr.notes.clone();
    let k = notes.len();
    if k > 12 {
        notes[k / 4].p += 2;
        notes[k / 2].t += 0.12;
        notes.remove(3 * k / 4);
    }
    let mut o = RenderOptions { from: Some(0.0), to: Some(tr.duration), ..RenderOptions::new(ANALYSIS_SR) };
    if part == Part::Bass {
        o.instrument = Instrument::Bass;
        o.drive = 0.0;
        o.sustain_db = 20.0;
    }
    render_notes(&notes, &o)
}

fn save_song(path: &Path, tr: &Transcription) -> Result<()> {
    let tmp = path.with_extension("json.part");
    std::fs::write(&tmp, serde_json::to_vec(tr)?).with_context(|| format!("cannot write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("cannot write {}", path.display()))
}

/// Loads a song file defensively: size cap, typed parsing, sane values.
fn load_song(path: &Path) -> Result<Transcription> {
    let len = std::fs::metadata(path).with_context(|| format!("cannot open {}", path.display()))?.len();
    if len > MAX_SONG_BYTES {
        bail!("{} is too big to be a Woodshed song", path.display());
    }
    let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let tr: Transcription = serde_json::from_str(&text).with_context(|| format!("{} is not a Woodshed song", path.display()))?;
    let ok = tr.duration.is_finite()
        && (0.0..=7200.0).contains(&tr.duration)
        && tr.notes.len() <= 100_000
        && tr.notes.iter().all(|n| n.t.is_finite() && n.d.is_finite() && n.d >= 0.0 && (0..=127).contains(&n.p))
        && tr.grid.bpm.is_finite();
    if !ok {
        bail!("{} has values out of range", path.display());
    }
    Ok(tr)
}

fn print_lesson(tr: &mut Transcription, json: bool) -> Result<()> {
    if tr.settings.part() == Part::Rhythm {
        let l = build_chord_lesson(tr, &Overrides::default());
        if json {
            out!("{}", serde_json::to_string_pretty(&l)?);
        } else {
            print_chord_lesson(tr, &l);
        }
    } else {
        let l = build_lesson(tr, &Overrides::default());
        if json {
            out!("{}", serde_json::to_string_pretty(&l)?);
        } else {
            print_line_lesson(tr, &l);
        }
    }
    Ok(())
}

fn heading(s: &str) {
    out!("\n{s}\n{}", "─".repeat(s.chars().count()));
}

fn print_line_lesson(tr: &Transcription, l: &Lesson) {
    heading(&format!("{} · {}", tr.title, part_name(tr.settings.part())));
    out!(
        "Key {} {} ({:.0}% sure) · home scale {} · {:.0} BPM · {} · difficulty {}/5",
        tonic_name(l.key.tonic, l.key.quality),
        l.key.quality.as_str(),
        l.key.confidence * 100.0,
        l.key.home.name,
        l.grid.bpm,
        l.tuning.name,
        l.difficulty
    );
    if !l.techniques.is_empty() {
        let t: Vec<String> = l
            .techniques
            .iter()
            .map(|t| format!("{} × {}", t.count, technique_info(&t.id).map_or(t.id.as_str(), |i| if t.count == 1 { i.0 } else { i.1 })))
            .collect();
        out!("Techniques: {}", t.join(", "));
    }
    for o in &l.overview {
        out!("• {o}");
    }
    if let Some(g) = &l.groove {
        heading(&format!("Groove: {}", g.name));
        out!("{}", g.about);
        for d in &g.drills {
            out!("☐ {d}");
        }
        for m in &g.mnemonics {
            out!("✎ {}: {}", m.label, m.text);
        }
    }
    out!("Fretting fingers (F)    1 index · 2 middle · 3 ring · 4 little · 0 open · T tap");
    for p in &l.phrases {
        heading(&format!("Phrase {}: {} “{}” · {:.1}–{:.1} s", p.index + 1, p.name, p.nickname, p.t0, p.t1));
        out!("{} · difficulty {}/5 · up to {:.1} notes per second", p.scale.name, p.difficulty, p.speed);
        print_tab(tr, &p.note_idx);
        out!("Notes:   {}", p.names.join(" "));
        out!("Degrees: {}", p.degrees.join(" "));
        for s in &p.insight {
            out!("• {s}");
        }
        for m in &p.mnemonics {
            out!("✎ {}: {}", m.label, m.text);
        }
        for d in &p.drills {
            out!("☐ {d}");
        }
    }
}

/// Plain-text tab, one column per note, highest string on top.
fn print_tab(tr: &Transcription, idx: &[usize]) {
    let tuning = tuning_by_id(&tr.settings.tuning);
    let labels = string_labels(&tuning);
    let ns = tuning.strings.len();
    let mut rows: Vec<String> = (0..ns).map(|_| String::new()).collect();
    let mut fingers = String::new();
    for &i in idx {
        let n = &tr.notes[i];
        let (Some(st), Some(fr)) = (n.string, n.fret) else { continue };
        let mut cell = match n.art {
            Articulation::Hammer => format!("h{fr}"),
            Articulation::Pull => format!("p{fr}"),
            Articulation::Tap => format!("t{fr}"),
            Articulation::Slide => format!("/{fr}"),
            _ => fr.to_string(),
        };
        if n.bend.is_some() {
            cell.push('b');
        }
        if n.vib.is_some() {
            cell.push('~');
        }
        let w = cell.chars().count() + 1;
        let label = if n.art == Articulation::Tap { 'T' } else { char::from(b'0' + n.finger.unwrap_or(0)) };
        fingers.push_str(&format!("{label:<w$}"));
        for (s, row) in rows.iter_mut().enumerate() {
            if s == st {
                row.push_str(&cell);
                row.push('-');
            } else {
                row.push_str(&"-".repeat(w));
            }
        }
    }
    for s in (0..ns).rev() {
        out!("{:>2}|-{}|", labels.get(ns - 1 - s).map_or("", |l| l.as_str()), rows[s]);
    }
    out!(" F| {fingers}|");
}

fn print_chord_lesson(tr: &Transcription, l: &ChordLesson) {
    heading(&format!("{} · rhythm", tr.title));
    out!("Key {} (relative {}) · {:.0} BPM · form {} · {}", l.key.name, l.relative.name, l.grid.bpm, l.form, l.tuning.name);
    let vocab: Vec<String> = l.vocab.iter().map(|c| format!("{} ({})", c.name, c.numeral)).collect();
    out!("Chords: {}", vocab.join("  "));
    for o in &l.overview {
        out!("• {o}");
    }
    heading("Chart");
    for line in &l.lines {
        let bars: Vec<String> = line
            .bars
            .iter()
            .filter_map(|&b| l.bars.get(b))
            .map(|b| {
                let names: Vec<&str> = b.slots.iter().map(|s| s.chord.as_str()).collect();
                format!("{:<8}", names.join(" "))
            })
            .collect();
        out!("{:>3} | {}|", line.label, bars.join("| "));
    }
    if let Some(s) = l.strum.first() {
        heading("Strum");
        out!("{}", s.slots.join(" "));
        out!("{}", s.count.join(" "));
    }
    for lp in &l.loops {
        out!("↻ {} × {}: {}", lp.chords.join(" – "), lp.reps, lp.story);
    }
    if !l.changes.is_empty() {
        heading("Changes to drill");
        for c in &l.changes {
            out!("☐ {} → {} ({}×): {}", c.from, c.to, c.times, c.tip);
        }
    }
    for d in &l.drills {
        out!("☐ {d}");
    }
    for m in &l.mnemonics {
        out!("✎ {}: {}", m.label, m.text);
    }
}

fn print_score(tr: &Transcription, s: &Score, notes: bool) {
    heading(&format!("Score {} · {}", s.score, s.grade));
    if let (Some(c), Some(st)) = (s.chords_right, s.strums_on_time) {
        out!("Chords right {:.0}% · strums on time {:.0}% · {} strums missed · {} extra", c * 100.0, st * 100.0, s.missed, s.extra);
    } else {
        out!(
            "{} of {} notes right and on time · {} off time · {} wrong · {} missed · {} extra",
            s.hits,
            s.expected,
            s.off_time,
            s.wrong,
            s.missed,
            s.extra
        );
    }
    if s.hits + s.off_time > 0 {
        let dir = if s.timing_mean_ms >= 0.0 { "late" } else { "early" };
        out!("Timing: {:.0} ms {dir} on average, spread ±{:.0} ms", s.timing_mean_ms.abs(), s.timing_spread_ms);
    }
    out!("\nTip: {}", s.tip);
    if notes {
        heading("Notes");
        for n in &s.notes {
            let e = &tr.notes[n.idx];
            let mark = match n.verdict {
                Verdict::Hit => "✓",
                Verdict::Late => "late",
                Verdict::Early => "early",
                Verdict::Octave => "octave",
                Verdict::Wrong => "✗ wrong",
                Verdict::Missed => "✗ missed",
            };
            let timing = n.timing_ms.map_or(String::new(), |t| format!(" {t:+.0} ms"));
            out!("{:>6.2} s  {:<4} {mark}{timing}", e.t, midi_name(e.p));
        }
    }
}

fn midi_name(p: i32) -> String {
    const N: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
    format!("{}{}", N[p.rem_euclid(12) as usize], p.div_euclid(12) - 1)
}
