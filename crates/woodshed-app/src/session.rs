//! The work behind the window, each job on its own thread: open a track, analyse the three
//! parts, separate the stems, render the synth guide, and score a take. Results come back as
//! [`Msg`]s; nothing here touches the UI.
use crate::engine::SR;
use anyhow::{Context, Result, anyhow, bail};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use woodshed_audio::{Audio, Limits, analysis_samples, decode_file};
use woodshed_core::chordlesson::{ChordLesson, build_chord_lesson};
use woodshed_core::demo::{example_audio, example_transcription};
use woodshed_core::engines::{Activity, BeatEngine, EngineId, Engines};
use woodshed_core::fretboard::tuning_by_id;
use woodshed_core::lesson::{Lesson, build_lesson};
use woodshed_core::rhythm::beat_position;
use woodshed_core::score::{Score, TakeSetup, score_take, transcribe_take};
use woodshed_core::strumsynth::{StrumDir, StrumEvent, StrumRenderOptions, render_strums};
use woodshed_core::synth::{RenderOptions, render_notes};
use woodshed_core::theory::Quality;
use woodshed_core::transcribe::{ANALYSIS_SR, TranscribeInput, transcribe_checked};
use woodshed_core::types::{ChannelMode, Instrument, Overrides, Part, Settings, Transcription};
use woodshed_stems::{BEATS, BeatThis, Credit, HTDEMUCS, ModelStore, Pinned, RuntimeSpec, credits, runtime_for_host};

pub const PARTS: [Part; 3] = [Part::Lead, Part::Rhythm, Part::Bass];
/// The stems the mixer shows, and the separator's source behind each.
pub const STEMS: [&str; 6] = ["Drums", "Bass", "Guitars", "Keys", "Vocals", "Everything else"];
const STEM_SOURCES: [&str; 6] = ["drums", "bass", "guitar", "piano", "vocals", "other"];

pub fn part_label(p: Part) -> &'static str {
    match p {
        Part::Lead => "Solo / lead",
        Part::Rhythm => "Rhythm guitar",
        Part::Bass => "Bass",
    }
}

/// The stem each part lives in (index into [`STEMS`]).
pub fn stem_of(p: Part) -> usize {
    if p == Part::Bass { 1 } else { 2 }
}

pub struct Track {
    pub title: String,
    pub ch: [Arc<[f32]>; 2],
    pub mono: Arc<[f32]>,
    /// set for the built-in examples: each part has its own example track
    pub example: Option<Part>,
    /// what the beat model heard in the whole song, once it has listened: every part shares it
    beat: Arc<Mutex<Option<Activity>>>,
}

impl Track {
    pub fn secs(&self) -> f64 {
        self.mono.len() as f64 / SR as f64
    }
    fn audio(&self) -> Audio {
        Audio { sr: SR, channels: vec![self.ch[0].to_vec(), self.ch[1].to_vec()], truncated: false }
    }
}

pub enum Study {
    Line { tr: Transcription, lesson: Box<Lesson>, plan: Vec<crate::hand::Press> },
    Chords { tr: Transcription, lesson: Box<ChordLesson> },
}

impl Study {
    /// Compute the presses once per lesson, including each harmony and stereo voice.
    pub fn line(mut tr: Transcription, overrides: &Overrides) -> Self {
        let lesson = Box::new(build_lesson(&mut tr, overrides));
        let plan = crate::hand::plan(&tr.notes, woodshed_core::fretboard::is_bass(&lesson.tuning));
        Self::Line { tr, lesson, plan }
    }

    pub fn tr(&self) -> &Transcription {
        match self {
            Study::Line { tr, .. } | Study::Chords { tr, .. } => tr,
        }
    }
    /// The key its notes and chords are spelled in.
    pub fn key(&self) -> (usize, Quality) {
        match self {
            Study::Line { lesson, .. } => (lesson.key.tonic, lesson.key.quality),
            Study::Chords { lesson, .. } => (lesson.key.tonic, lesson.key.quality),
        }
    }
}

pub enum Msg {
    Loaded(Result<Track>),
    Progress(u64, Part, String, f64),
    Analysed(u64, Part, Result<Study>),
    /// Two panned guitars from the current analysis.
    Sides(u64, Vec<(String, Transcription)>),
    Guide(u64, Part, Arc<[f32]>),
    /// the beat model is installed but could not listen
    BeatTrouble(String),
    Install(String, u64, u64),
    Installed(Want, Result<()>),
    SepProgress(usize, usize),
    Separated(Result<Vec<[Arc<[f32]>; 2]>>),
    Scored(Result<Score>),
    /// the answer to an update check; `true` when the user asked for it
    Update(Result<Option<crate::update::Update>, String>, bool),
}

pub type Tx = Sender<Msg>;
type Wake = Arc<dyn Fn() + Send + Sync>;

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).spawn(f);
}

fn stereo_44k(a: &Audio) -> [Arc<[f32]>; 2] {
    let l = &a.channels[0];
    let r = a.channels.get(1).unwrap_or(l);
    let rs = |x: &[f32]| -> Arc<[f32]> {
        if a.sr == SR { x.to_vec().into() } else { woodshed_core::dsp::resample(x, a.sr as f64, SR as f64).into() }
    };
    [rs(l), rs(r)]
}

fn mono_of(ch: &[Arc<[f32]>; 2]) -> Arc<[f32]> {
    ch[0].iter().zip(ch[1].iter()).map(|(l, r)| 0.5 * (l + r)).collect::<Vec<f32>>().into()
}

pub fn load(path: PathBuf, tx: Tx, wake: Wake) {
    spawn("load", move || {
        let r = (|| {
            let a = decode_file(&path, Limits::default()).with_context(|| format!("cannot open {}", path.display()))?;
            if a.frames() < a.sr as usize * 2 {
                bail!("the track is shorter than 2 seconds");
            }
            let ch = stereo_44k(&a);
            let title = path.file_stem().map_or("Track".into(), |s| s.to_string_lossy().to_string());
            Ok(Track { title, mono: mono_of(&ch), ch, example: None, beat: Arc::default() })
        })();
        let _ = tx.send(Msg::Loaded(r));
        wake();
    });
}

pub fn example_track(part: Part) -> Track {
    let x: Arc<[f32]> = example_audio(part, SR as f64).into();
    Track {
        title: woodshed_core::demo::example_title(part).into(),
        ch: [x.clone(), x.clone()],
        mono: x,
        example: Some(part),
        beat: Arc::default(),
    }
}

pub fn study_of(tr: Transcription) -> Study {
    if tr.settings.part() == Part::Rhythm {
        let lesson = Box::new(build_chord_lesson(&tr, &Overrides::default()));
        Study::Chords { tr, lesson }
    } else {
        Study::line(tr, &Overrides::default())
    }
}

/// The beat model listening to the whole song, whichever part is being analysed: the drums tell
/// more about the beat than any stem does. It listens once; the parts share the answer.
struct SongBeat {
    song: Arc<[f32]>,
    heard: Arc<Mutex<Option<Activity>>>,
    tx: Tx,
}

impl BeatEngine for SongBeat {
    fn id(&self) -> EngineId {
        "beat-this-small"
    }
    fn listen(&mut self, _: &[f32], _: f64) -> Result<Activity, String> {
        let mut heard = self.heard.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = heard.as_ref() {
            return Ok(a.clone());
        }
        let run = || -> Result<Activity> {
            let store = model_store()?;
            let rt = runtime_for_host().ok_or_else(|| anyhow!("no onnxruntime build for this computer"))?;
            let mut model = BeatThis::new(&store.verified_runtime(rt)?, &store.load(&BEATS)?, 0)?;
            Ok(model.activity(&woodshed_core::dsp::resample(&self.song, SR as f64, ANALYSIS_SR))?)
        };
        let a = run().map_err(|e| {
            let e = format!("{e:#}");
            let _ = self.tx.send(Msg::BeatTrouble(e.clone()));
            e
        })?;
        *heard = Some(a.clone());
        Ok(a)
    }
}

/// The beat model and what it runs on are installed.
pub fn beat_ready() -> bool {
    model_store().is_ok_and(|s| s.has(&BEATS) && runtime_for_host().is_some_and(|rt| s.has_runtime(rt)))
}

/// Analyse one part in the tuning selected for this recording.
pub fn analyse(epoch: u64, track: &Track, part: Part, tuning: String, stem: Option<[Arc<[f32]>; 2]>, tx: Tx, wake: Wake) {
    if let Some(p) = track.example {
        let _ = tx.send(Msg::Analysed(epoch, part, Ok(study_of(example_transcription(p)))));
        wake();
        return;
    }
    let from_stem = stem.is_some();
    let original = (from_stem && part == Part::Lead).then(|| track.mono.clone());
    let audio = match stem {
        Some(ch) => Audio { sr: SR, channels: vec![ch[0].to_vec(), ch[1].to_vec()], truncated: false },
        None => track.audio(),
    };
    let title = track.title.clone();
    let mut beat = beat_ready().then(|| SongBeat { song: track.mono.clone(), heard: track.beat.clone(), tx: tx.clone() });
    spawn("analyse", move || {
        let mut hear = |input: &TranscribeInput, mix: Option<&[f32]>, progress: &mut dyn FnMut(&str, f64)| {
            let mut engines = Engines::default();
            if let Some(b) = beat.as_mut() {
                engines.beats = Some(b);
            }
            transcribe_checked(input, mix, &mut engines, progress).0
        };
        let settings = Settings { tuning: tuning.clone(), stem: from_stem, ..Settings::for_part(part) };
        let x = analysis_samples(&audio, ChannelMode::Mix, 0.0, 0.0, ANALYSIS_SR);
        let input = TranscribeInput { samples: &x, settings, title: title.clone(), id: format!("{title}-{part:?}"), created: 0.0 };
        let mut last = std::time::Instant::now();
        let mix = original.as_deref().map(|m| woodshed_core::dsp::resample(m, SR as f64, ANALYSIS_SR));
        let tr = hear(&input, mix.as_deref(), &mut |stage, f| {
            if last.elapsed().as_millis() > 120 {
                last = std::time::Instant::now();
                let _ = tx.send(Msg::Progress(epoch, part, stage.to_string(), f));
                wake();
            }
        });
        let used_mix = from_stem && !tr.settings.stem;
        let _ = tx.send(Msg::Analysed(epoch, part, Ok(study_of(tr))));
        wake();
        // two guitars panned apart (one strumming, one playing a riff): each side on its own
        if !used_mix && part == Part::Lead && audio.channels.len() == 2 {
            let side = |mode: ChannelMode| analysis_samples(&audio, mode, 0.0, 0.0, ANALYSIS_SR);
            let (l, r) = (side(ChannelMode::Left), side(ChannelMode::Right));
            if woodshed_core::stereo::side_share(&l, &r, ANALYSIS_SR) > woodshed_core::stereo::PANNED {
                let mut side = |x: &[f32], mode: ChannelMode, name: &str| {
                    let settings = Settings { tuning: tuning.clone(), stem: from_stem, channel: mode, ..Settings::for_part(part) };
                    let input = TranscribeInput {
                        samples: x,
                        settings,
                        title: title.clone(),
                        id: format!("{title}-{part:?}-{name}"),
                        created: 0.0,
                    };
                    hear(&input, None, &mut |_, _| {})
                };
                let (tl, trr) = (side(&l, ChannelMode::Left, "left"), side(&r, ChannelMode::Right, "right"));
                if woodshed_core::stereo::different_parts(&tl.notes, &trr.notes) {
                    let _ = tx.send(Msg::Sides(epoch, vec![("Left guitar".into(), tl), ("Right guitar".into(), trr)]));
                    wake();
                }
            }
        }
    });
}

/// Strum directions from the beat grid: down on the beat, up in between.
fn strum_events(tr: &Transcription) -> Vec<StrumEvent> {
    let beats = &tr.grid.beats;
    match &tr.strums {
        Some(st) if !st.is_empty() => st
            .iter()
            .map(|s| StrumEvent {
                t: s.t,
                dir: if (beat_position(s.t, beats) * 2.0).round() as i64 % 2 == 0 { StrumDir::Down } else { StrumDir::Up },
                acc: Some(s.a),
            })
            .collect(),
        _ => beats.iter().map(|&t| StrumEvent { t, dir: StrumDir::Down, acc: Some(0.6) }).collect(),
    }
}

/// The synth's take on the part, as long as the track, for the guide fader.
pub fn render_guide(epoch: u64, part: Part, tr: &Transcription, secs: f64, tx: Tx, wake: Wake) {
    let tr = tr.clone();
    spawn("guide", move || {
        let sr = SR as f64;
        let mut x = if part == Part::Rhythm {
            let chords = tr.chords.clone().unwrap_or_default();
            let tuning = tuning_by_id(if tr.settings.tuning.starts_with("bass") { "std" } else { &tr.settings.tuning });
            render_strums(&chords, &strum_events(&tr), &tuning, &StrumRenderOptions { to: Some(secs), ..StrumRenderOptions::new(sr) })
        } else {
            let bass = part == Part::Bass;
            let o = RenderOptions {
                from: Some(0.0),
                to: Some(secs),
                instrument: if bass { Instrument::Bass } else { Instrument::Guitar },
                drive: if bass { 0.0 } else { 0.35 },
                sustain_db: if bass { 20.0 } else { 14.0 },
                ..RenderOptions::new(sr)
            };
            render_notes(&tr.notes, &o)
        };
        x.resize((secs * sr).round() as usize, 0.0);
        let _ = tx.send(Msg::Guide(epoch, part, x.into()));
        wake();
    });
}

pub fn model_store() -> Result<ModelStore> {
    if let Some(d) = std::env::var_os("WOODSHED_MODELS") {
        return Ok(ModelStore::new(PathBuf::from(d)));
    }
    let dirs = directories::ProjectDirs::from("", "", "Woodshed").context("no home folder to keep models in")?;
    Ok(ModelStore::new(dirs.data_dir().join("models")))
}

/// Asks GitHub for a newer release, off the UI thread.
pub fn check_update(manual: bool, tx: Tx, wake: Wake) {
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Update(crate::update::check(), manual));
        wake();
    });
}

/// The folders Woodshed writes to on its own: settings, and the downloaded models.
/// (A models folder chosen with `WOODSHED_MODELS` belongs to the user and is not listed.)
pub fn own_dirs() -> Vec<PathBuf> {
    let Some(d) = directories::ProjectDirs::from("", "", "Woodshed") else { return vec![] };
    let mut v = vec![d.config_dir().to_path_buf(), d.data_dir().to_path_buf()];
    v.dedup();
    // never anything but a folder named for the app
    v.retain(|p| p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("woodshed")));
    v
}

/// Bytes under `p` (0 when it does not exist).
pub fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0, // links are not followed
        })
        .sum()
}

/// Deletes Woodshed's own folders. Returns how many bytes were freed.
pub fn remove_own_data() -> Result<u64> {
    let mut freed = 0;
    for d in own_dirs() {
        if d.exists() {
            freed += dir_size(&d);
            std::fs::remove_dir_all(&d).with_context(|| format!("could not remove {}", d.display()))?;
        }
    }
    Ok(freed)
}

/// What a download is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Stems,
    Beat,
}

/// A file to download, and whose work it is.
#[derive(Clone)]
pub struct Need {
    pub url: String,
    pub bytes: u64,
    pub credit: &'static Credit,
}

/// What `want` still needs to download. Empty when ready. The beat model comes along with the
/// separator (it is small), but separation never waits for it.
pub fn missing_downloads(want: Want) -> Result<Vec<Need>> {
    let store = model_store()?;
    let rt = runtime_for_host().ok_or_else(|| anyhow!("this needs onnxruntime, which has no build for this computer"))?;
    let need = |f: &dyn Pinned, credit| Need { url: f.url().into(), bytes: f.bytes(), credit };
    let mut v = Vec::new();
    if want == Want::Stems && !store.has(&HTDEMUCS) {
        v.push(need(&HTDEMUCS, &credits::HTDEMUCS));
    }
    let runtime = !store.has_runtime(rt);
    if !store.has(&BEATS) && (want == Want::Beat || runtime || !v.is_empty()) {
        v.push(need(&BEATS, &credits::BEAT_THIS));
    }
    // what the user asked for comes first, what it runs on last
    if runtime {
        v.push(need(&rt.archive, &credits::ONNXRUNTIME));
    }
    Ok(v)
}

pub fn install(want: Want, tx: Tx, wake: Wake) {
    spawn("install", move || {
        let r = (|| -> Result<()> {
            let store = model_store()?;
            let rt: &RuntimeSpec = runtime_for_host().ok_or_else(|| anyhow!("no onnxruntime build for this computer"))?;
            let say = |what: &str| {
                let tx = tx.clone();
                let wake = wake.clone();
                let what = what.to_string();
                move |got: u64, total: u64| {
                    let _ = tx.send(Msg::Install(what.clone(), got, total));
                    wake();
                }
            };
            if !store.has_runtime(rt) {
                store.download_runtime(rt, &mut say("onnxruntime"))?;
            }
            if !store.has(&BEATS) {
                store.download(&BEATS, &mut say("the beat model"))?;
            }
            if want == Want::Stems {
                if !store.has(&HTDEMUCS) {
                    store.download(&HTDEMUCS, &mut say("the separation model"))?;
                }
                // the four-stem model of 0.1.1 and earlier is no longer used: free its 174 MB
                let old = store.path(&woodshed_stems::HTDEMUCS_4);
                if old.is_file() {
                    let _ = std::fs::remove_file(old);
                }
            }
            Ok(())
        })();
        let _ = tx.send(Msg::Installed(want, r));
        wake();
    });
}

pub fn separate(track: &Track, tx: Tx, wake: Wake) {
    let ch = track.ch.clone();
    spawn("separate", move || {
        let r = (|| -> Result<Vec<[Arc<[f32]>; 2]>> {
            let store = model_store()?;
            let rt = runtime_for_host().ok_or_else(|| anyhow!("no onnxruntime build for this computer"))?;
            let lib = store.verified_runtime(rt)?;
            let model = store.load(&HTDEMUCS)?;
            let mut core = woodshed_stems::demucs::OrtCore::new(&lib, &model, 0)?;
            drop(model);
            let mut sep = woodshed_stems::demucs::separate(&mut core, &ch[0], &ch[1], &mut |k, of| {
                let _ = tx.send(Msg::SepProgress(k, of));
                wake();
            })?;
            let n = ch[0].len().min(ch[1].len());
            // a four-stem model has no guitar or piano: its "other" holds both, and stands in for the guitars
            let four = !sep.sources.contains(&"guitar");
            Ok(STEM_SOURCES
                .iter()
                .map(|&name| {
                    let name = if four && name == "guitar" { "other" } else { name };
                    let [l, r] = match sep.take(name) {
                        Some(s) if !s[0].is_empty() => s,
                        _ => [vec![0.0; n], vec![0.0; n]],
                    };
                    [l.into(), r.into()]
                })
                .collect())
        })();
        let _ = tx.send(Msg::Separated(r));
        wake();
    });
}

/// Scores a take recorded at `rate`. The take's first sample sounded at song time `setup.take_start`.
pub fn score(song: Transcription, take: Vec<f32>, rate: u32, setup: TakeSetup, tx: Tx, wake: Wake) {
    spawn("score", move || {
        let r = (|| -> Result<Score> {
            if take.len() < rate as usize / 2 {
                bail!("the take is too short to score");
            }
            let peak = take.iter().fold(0f32, |m, v| m.max(v.abs()));
            if peak < 0.01 {
                bail!("the take is silent: check that the right input is chosen and turned up");
            }
            let x = woodshed_core::dsp::resample(&take, rate as f64, ANALYSIS_SR);
            let t = transcribe_take(&x, &song);
            Ok(score_take(&song, &t, &setup))
        })();
        let _ = tx.send(Msg::Scored(r));
        wake();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hand, motion};
    use woodshed_core::{fretboard::fingering_problems, transcribe::transcribe, types::Articulation};

    #[test]
    fn the_recording_the_tab_and_the_moving_fingers_agree() {
        // Exercise the decoder and the normal desktop resampling path, bypassing
        // the built-in example shortcut that already knows the written fingering.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/example-lead.wav");
        let source = decode_file(&path, Limits::default()).unwrap();
        let ch = stereo_44k(&source);
        let audio = Audio { sr: SR, channels: ch.iter().map(|c| c.to_vec()).collect(), truncated: false };
        let samples = analysis_samples(&audio, ChannelMode::Mix, 0.0, 0.0, ANALYSIS_SR);
        let input = TranscribeInput {
            samples: &samples,
            settings: Settings::for_part(Part::Lead),
            title: "lead".into(),
            id: "audit".into(),
            created: 0.0,
        };
        let reference = example_transcription(Part::Lead);
        let Study::Line { tr, lesson, plan } = study_of(transcribe(&input, &mut |_, _| {})) else { unreachable!() };
        assert_eq!(tr.notes.len(), reference.notes.len(), "extra attacks or dropped notes");
        let mut matches = 0;
        for (n, expected) in tr.notes.iter().zip(&reference.notes) {
            assert_eq!(n.p, expected.p);
            assert!((n.t - expected.t).abs() < 0.025, "late or early at {}", expected.t);
            matches += usize::from(n.fret == expected.fret && n.string == expected.string);
            if expected.art == Articulation::Tap {
                assert_eq!((n.art, n.finger, n.hand), (Articulation::Tap, None, None));
            }
        }
        assert!(matches >= 39, "{matches} placements agree with the written part");
        assert!(fingering_problems(&tr.notes, &lesson.tuning).is_empty());
        for p in &plan {
            let n = &tr.notes[p.note];
            assert_eq!((Some(p.hand), Some(p.finger)), (n.hand, n.finger));
            for phase in [0.0, 0.25, 0.5] {
                let t = n.t + phase * n.d;
                let h = hand::at(&tr.notes, &plan, lesson.tuning.strings.len(), t).unwrap();
                let tip = h.fingers[p.finger as usize - 1];
                let string = motion::for_notes(&tr.notes, t).into_iter().find(|m| Some(m.s) == n.string).unwrap();
                assert!(tip.sounds && tip.press == 1.0 && tip.string == n.string, "at {t:.3}: {tip:?}");
                assert!((tip.fret - string.fret).abs() < 0.001, "at {t:.3}: {tip:?} vs {string:?}");
            }
        }
    }
}
