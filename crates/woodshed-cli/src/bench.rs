//! `woodshed bench`: scores the analysis against recordings whose notes are known. What decides
//! whether an engine or a planning rule gets in.

use crate::load_song;
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use woodshed_audio::{Limits, analysis_samples, decode_file};
use woodshed_core::bench::{Marks, beats, notes};
use woodshed_core::engines::{Activity, BeatEngine, EngineId, Engines, Heard, NoteEngine};
use woodshed_core::fretboard::{FRETS, assign_fingering, is_bass, tuning_by_id};
use woodshed_core::transcribe::{ANALYSIS_SR, TranscribeInput, transcribe_with};
use woodshed_core::types::{BeatGrid, ChannelMode, Note, Part, Settings};
use woodshed_stems::{BeatThis, runtime_for_host};

pub struct Options {
    pub dir: PathBuf,
    pub part: Part,
    pub recorded: Option<PathBuf>,
    pub beat_model: Option<PathBuf>,
    pub save: Option<PathBuf>,
    pub against: Option<PathBuf>,
}

/// The largest text file read as truth or as recorded answers.
const MAX_TEXT: u64 = 64 << 20;
/// How much a group's score may fall against a saved run before it counts as worse.
const SLACK: f64 = 0.005;

/// A sounding position observed on video, independent of the audio solver.
/// A hidden finger can be left unlabelled. Time is relative to the input file.
struct Frame {
    t: f64,
    string: usize,
    fret: i32,
    finger: Option<u8>,
}

#[derive(Default)]
struct Truth {
    tuning: Option<String>,
    frames: Vec<Frame>,
    notes: Vec<(f64, i32)>,
    beats: Vec<f64>,
    bars: Vec<f64>,
}

struct Line {
    name: String,
    group: String,
    notes: Option<Marks>,
    beats: Option<Marks>,
    bars: Option<Marks>,
    positions: Option<f64>,
    fingers: Option<f64>,
    how: String,
}

fn read_json(path: &Path) -> Result<Value> {
    let size = std::fs::metadata(path).with_context(|| format!("cannot open {}", path.display()))?.len();
    if size > MAX_TEXT {
        bail!("{} is too large", path.display());
    }
    serde_json::from_str(&std::fs::read_to_string(path)?).with_context(|| format!("{} is not valid JSON", path.display()))
}

fn read_frames(j: &Value, truth: &mut Truth) -> Result<()> {
    let id = j["tuning"].as_str().context("missing tuning")?;
    let tuning = tuning_by_id(id);
    if tuning.id != id || truth.tuning.as_deref().is_some_and(|t| t != id) {
        bail!("unknown or conflicting tuning {id}");
    }
    truth.tuning = Some(tuning.id);
    let frames = j["frames"].as_array().context("expected frames array")?;
    if frames.is_empty() {
        bail!("empty frame list");
    }
    for f in frames {
        let t = f["t"].as_f64().filter(|t| *t >= 0.0).context("invalid frame time")?;
        let string = f["str"].as_u64().filter(|s| *s < tuning.strings.len() as u64).context("invalid string")? as usize;
        let fret = f["fret"].as_u64().filter(|n| *n <= FRETS as u64).context("invalid fret")? as i32;
        let finger = f
            .get("finger")
            .map(|v| v.as_u64().filter(|k| (1..=4).contains(k) && fret > 0).map(|k| k as u8).context("invalid fretting finger"))
            .transpose()?;
        truth.frames.push(Frame { t, string, fret, finger });
    }
    Ok(())
}

fn frame_scores(frames: &[Frame], notes: &[Note]) -> (Option<f64>, Option<f64>) {
    let (mut right, mut labelled, mut fingers) = (0, 0, 0);
    for f in frames {
        let matches = |n: &Note| n.t <= f.t && f.t < n.end() && n.string == Some(f.string) && n.fret == Some(f.fret);
        if notes.iter().any(matches) {
            right += 1;
        }
        if f.finger.is_some() {
            labelled += 1;
            if notes.iter().any(|n| matches(n) && n.finger == f.finger) {
                fingers += 1;
            }
        }
    }
    let ratio = |n: usize, of: usize| if of == 0 { None } else { Some(n as f64 / of as f64) };
    (ratio(right, frames.len()), ratio(fingers, labelled))
}

/// A video annotation can stand alone or accompany JAMS or corrected notes.
fn truth_for(audio: &Path) -> Result<Option<Truth>> {
    let jams = audio.with_extension("jams");
    let song = audio.with_extension("truth.json");
    let frames = audio.with_extension("frames.json");
    let mut truth = if jams.is_file() {
        jams_truth(&read_json(&jams)?).with_context(|| jams.display().to_string())?
    } else if song.is_file() {
        let tr = load_song(&song)?;
        let bars = bar_lines(&tr.grid);
        Truth {
            tuning: Some(tr.settings.tuning),
            notes: tr.notes.iter().map(|n| (n.t, n.p)).collect(),
            beats: tr.grid.beats,
            bars,
            ..Truth::default()
        }
    } else if frames.is_file() {
        Truth::default()
    } else {
        return Ok(None);
    };
    if frames.is_file() {
        read_frames(&read_json(&frames)?, &mut truth).with_context(|| frames.display().to_string())?;
    }
    Ok(Some(truth))
}

fn bar_lines(g: &BeatGrid) -> Vec<f64> {
    g.beats.iter().copied().skip(g.downbeat).step_by(g.beats_per_bar.max(1)).collect()
}

fn jams_truth(j: &Value) -> Result<Truth> {
    let (mut notes, mut beats, mut bars) = (vec![], vec![], vec![]);
    for a in j["annotations"].as_array().context("no annotations")? {
        let space = a["namespace"].as_str().unwrap_or("");
        if space != "note_midi" && space != "beat_position" {
            continue;
        }
        for o in a["data"].as_array().context("annotation without data")? {
            let t = o["time"].as_f64().context("time")?;
            if space == "note_midi" {
                notes.push((t, o["value"].as_f64().context("pitch")?.round() as i32));
            } else {
                beats.push(t);
                if o["value"]["position"].as_f64() == Some(1.0) {
                    bars.push(t);
                }
            }
        }
    }
    beats.sort_by(f64::total_cmp);
    bars.sort_by(f64::total_cmp);
    Ok(Truth { notes, beats, bars, ..Truth::default() })
}

/// An engine's answers worked out beforehand (NAME.heard.json: [[start, length, pitch], …]), so a
/// model can be judged inside Woodshed's plan before anyone ports it.
struct Recorded(Result<Vec<Heard>, String>);

impl NoteEngine for Recorded {
    fn id(&self) -> EngineId {
        "recorded"
    }
    fn plays(&self, _: Part) -> bool {
        true
    }
    fn notes(&mut self, _: &[f32], _: f64) -> Result<Vec<Heard>, String> {
        self.0.clone()
    }
}

/// One loaded beat model, shared by all the recordings.
struct Follower<'a>(&'a Mutex<BeatThis>);

impl BeatEngine for Follower<'_> {
    fn id(&self) -> EngineId {
        "beat-model"
    }
    fn listen(&mut self, x: &[f32], _: f64) -> Result<Activity, String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).activity(x).map_err(|e| e.to_string())
    }
}

fn recorded(dir: &Path, name: &str) -> Recorded {
    Recorded(read_json(&dir.join(format!("{name}.heard.json"))).map_err(|e| format!("{e:#}")).and_then(|j| {
        let rows: Vec<(f64, f64, i32)> = serde_json::from_value(j).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().map(|(t, d, p)| Heard { t, d, p }).collect())
    }))
}

fn score(audio: &Path, truth: &Truth, opt: &Options, beat_model: Option<&Mutex<BeatThis>>) -> Result<Line> {
    let name = audio.file_stem().unwrap_or_default().to_string_lossy().to_string();
    // "blues.distorted.wav" belongs to the group "distorted"
    let group = name.rsplit_once('.').map_or("all", |(_, g)| g).to_string();
    let a = decode_file(audio, Limits::default())?;
    let x = analysis_samples(&a, ChannelMode::Mix, 0.0, 0.0, ANALYSIS_SR);
    let mut settings = Settings::for_part(opt.part);
    if let Some(id) = &truth.tuning {
        let tuning = tuning_by_id(id);
        if !truth.frames.is_empty() && (opt.part == Part::Rhythm || is_bass(&tuning) != (opt.part == Part::Bass)) {
            bail!("frame annotations require a matching lead or bass part");
        }
        if is_bass(&tuning) == (opt.part == Part::Bass) {
            settings.tuning = tuning.id;
        }
    }
    let input = TranscribeInput { samples: &x, settings, title: name.clone(), id: name.clone(), created: 0.0 };
    let mut engine = opt.recorded.as_ref().map(|d| recorded(d, &name));
    let mut engines = Engines::default();
    if let Some(e) = engine.as_mut() {
        engines.notes.push(e);
    }
    let mut follower = beat_model.map(Follower);
    if let Some(f) = follower.as_mut() {
        engines.beats = Some(f);
    }
    let (mut tr, report) = transcribe_with(&input, &mut engines, &mut |_, _| {});
    if !truth.frames.is_empty() {
        if truth.frames.iter().any(|f| f.t >= tr.duration) {
            bail!("frame outside the recording");
        }
        assign_fingering(&mut tr.notes, &tuning_by_id(&tr.settings.tuning));
    }
    let (positions, fingers) = frame_scores(&truth.frames, &tr.notes);
    let found: Vec<(f64, i32)> = tr.notes.iter().map(|n| (n.t, n.p)).collect();
    let clicks = tr.pulse.as_deref().unwrap_or(&tr.grid);
    Ok(Line {
        name,
        group,
        positions,
        fingers,
        notes: (!truth.notes.is_empty() && opt.part != Part::Rhythm).then(|| notes(&truth.notes, &found)),
        beats: (!truth.beats.is_empty()).then(|| beats(&truth.beats, &clicks.beats)),
        bars: (!truth.bars.is_empty()).then(|| beats(&truth.bars, &bar_lines(clicks))),
        how: if report.fell_back.is_empty() { report.plan.why.to_string() } else { format!("left out {}", report.fell_back.join("; ")) },
    })
}

pub fn run(opt: &Options) -> Result<()> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(&opt.dir)
        .with_context(|| format!("cannot open {}", opt.dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| ["wav", "flac", "mp3", "m4a", "ogg"].iter().any(|k| e.eq_ignore_ascii_case(k))))
        .collect();
    files.sort();
    let mut jobs = Vec::new();
    for f in files {
        match truth_for(&f)? {
            Some(t) => jobs.push((f, t)),
            None => eprintln!("skipped (no .jams, .truth.json or .frames.json beside it): {}", f.display()),
        }
    }
    if jobs.is_empty() {
        bail!("no recording in {} has its truth beside it (NAME.jams, NAME.truth.json or NAME.frames.json)", opt.dir.display());
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let beat_model = match &opt.beat_model {
        Some(p) => {
            let size = std::fs::metadata(p).with_context(|| format!("cannot open {}", p.display()))?.len();
            if size > MAX_TEXT {
                bail!("{} is too large", p.display());
            }
            let store = crate::model_store()?;
            let rt = runtime_for_host().context("beat models need onnxruntime, which has no build for this platform")?;
            let lib = store.verified_runtime(rt).context("install onnxruntime first: woodshed models install htdemucs")?;
            Some(Mutex::new(BeatThis::new(&lib, &std::fs::read(p)?, threads).with_context(|| p.display().to_string())?))
        }
        None => None,
    };
    let (next, lines) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let workers = threads.min(8).min(jobs.len());
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                while let Some((f, t)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let r = score(f, t, opt, beat_model.as_ref()).with_context(|| f.display().to_string());
                    lines.lock().unwrap_or_else(|e| e.into_inner()).push(r);
                }
            });
        }
    });
    let mut lines = lines.into_inner().unwrap_or_else(|e| e.into_inner()).into_iter().collect::<Result<Vec<Line>>>()?;
    lines.sort_by(|a, b| (&a.group, &a.name).cmp(&(&b.group, &b.name)));
    report(&lines, opt)
}

fn report(lines: &[Line], opt: &Options) -> Result<()> {
    let show = |v: Option<f64>| v.map_or("-".into(), |v| format!("{v:.3}"));
    out!(
        "{:<36} {:>6} {:>6} {:>6}   {:>6} {:>6}  {:>6} {:>7}   how",
        "recording",
        "right",
        "found",
        "notes",
        "beats",
        "bars",
        "frets",
        "fingers"
    );
    for l in lines {
        let [right, found, f1] = [|m: Marks| m.precision, |m: Marks| m.recall, |m: Marks| m.f1].map(|f| show(l.notes.map(f)));
        let (b, d) = (show(l.beats.map(|m| m.f1)), show(l.bars.map(|m| m.f1)));
        out!("{:<36} {right:>6} {found:>6} {f1:>6}   {b:>6} {d:>6}  {:>6} {:>7}   {}", l.name, show(l.positions), show(l.fingers), l.how);
    }
    let mut groups: BTreeMap<&str, Vec<&Line>> = BTreeMap::new();
    for l in lines {
        groups.entry(&l.group).or_default().push(l);
    }
    let mut summary = Map::new();
    out!("");
    for (g, ls) in &groups {
        let mean = |f: fn(&Line) -> Option<f64>| {
            let v: Vec<f64> = ls.iter().filter_map(|l| f(l)).collect();
            (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
        };
        let (n, b, d) = (mean(|l| l.notes.map(|m| m.f1)), mean(|l| l.beats.map(|m| m.f1)), mean(|l| l.bars.map(|m| m.f1)));
        let (positions, fingers) = (mean(|l| l.positions), mean(|l| l.fingers));
        out!(
            "{g:<20} {:>3} recordings  notes {}  beats {}  bars {}  frets {}  fingers {}",
            ls.len(),
            show(n),
            show(b),
            show(d),
            show(positions),
            show(fingers)
        );
        summary.insert(
            g.to_string(),
            json!({ "recordings": ls.len(), "notes": n, "beats": b, "bars": d, "positions": positions, "fingers": fingers }),
        );
    }
    let summary = Value::Object(summary);
    if let Some(p) = &opt.against {
        let worse = worse(&read_json(p)?, &summary);
        if !worse.is_empty() {
            bail!("worse than {}:\n  {}", p.display(), worse.join("\n  "));
        }
        out!("\nNowhere worse than {}.", p.display());
    }
    if let Some(p) = &opt.save {
        std::fs::write(p, serde_json::to_string_pretty(&summary)?).with_context(|| format!("cannot write {}", p.display()))?;
    }
    Ok(())
}

/// Every score of `old` that `new` misses or falls short of.
fn worse(old: &Value, new: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for (g, was) in old.as_object().into_iter().flatten() {
        for what in ["notes", "beats", "bars", "positions", "fingers"] {
            let Some(was) = was[what].as_f64() else { continue };
            match new[g][what].as_f64() {
                Some(now) if now >= was - SLACK => {}
                Some(now) => out.push(format!("{g}: {what} {was:.3} -> {now:.3}")),
                None => out.push(format!("{g}: {what} not measured this time")),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_checks_score_only_observed_contacts_and_keep_the_end_exclusive() {
        assert_eq!(frame_scores(&[], &[]), (None, None));
        let open = Frame { t: 0.0, string: 0, fret: 0, finger: None };
        assert_eq!(frame_scores(&[open], &[]), (Some(0.0), None));
        let mut truth = Truth::default();
        read_frames(
            &json!({"tuning":"eb","frames":[
                {"t":0.0,"str":3,"fret":4,"finger":3},
                {"t":0.1,"str":3,"fret":4,"finger":2},
                {"t":0.2,"str":3,"fret":4},
                {"t":0.3,"str":2,"fret":9},
            ]}),
            &mut truth,
        )
        .unwrap();
        let mut n = Note::new("bend", 0.0, 0.2, 58);
        (n.string, n.fret, n.finger) = (Some(3), Some(4), Some(3));
        assert_eq!(frame_scores(&truth.frames, &[n]), (Some(0.5), Some(0.5)));
        assert!(read_frames(&json!({"tuning":"eb","frames":[{"t":0,"str":6,"fret":0}]}), &mut Truth::default()).is_err());
        assert_eq!(worse(&json!({"solo":{"positions":0.9,"fingers":0.6}}), &json!({"solo":{"fingers":0.5}})).len(), 2);
    }

    #[test]
    fn jams_notes_and_beats_are_read() {
        let j = json!({"annotations": [
            {"namespace": "note_midi", "data": [{"time": 1.0, "duration": 0.5, "value": 60.2}]},
            {"namespace": "beat_position", "data": [{"time": 1.5, "value": {}}, {"time": 1.0, "value": {"position": 1}}]},
            {"namespace": "pitch_contour", "data": {"time": []}},
        ]});
        let t = jams_truth(&j).unwrap();
        assert_eq!((t.notes, t.beats, t.bars), (vec![(1.0, 60)], vec![1.0, 1.5], vec![1.0]));
        assert!(jams_truth(&json!({"annotations": [{"namespace": "note_midi", "data": [{}]}]})).is_err());
        assert!(jams_truth(&json!([])).is_err());
    }

    #[test]
    fn a_fall_or_a_missing_group_is_worse_and_noise_is_not() {
        let old = json!({"clean": {"notes": 0.8, "beats": null}, "amp": {"notes": 0.7, "beats": 0.9}});
        assert!(worse(&old, &json!({"clean": {"notes": 0.797}, "amp": {"notes": 0.9, "beats": 0.9}})).is_empty());
        assert_eq!(worse(&old, &json!({"clean": {"notes": 0.7}})).len(), 3);
    }
}
