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
use woodshed_core::fretboard::{string_labels, tuning_by_id};
use woodshed_core::lesson::{Lesson, build_lesson, technique_info};
use woodshed_core::score::{Score, TakeSetup, Verdict, score_take, transcribe_take};
use woodshed_core::strumsynth::{StrumRenderOptions, render_strums};
use woodshed_core::synth::{RenderOptions, render_notes};
use woodshed_core::theory::tonic_name;
use woodshed_core::transcribe::{ANALYSIS_SR, TranscribeInput, transcribe};
use woodshed_core::types::{Articulation, ChannelMode, Instrument, Note, Overrides, Part, Settings, Transcription};

/// Prints a line; a closed pipe (`woodshed lesson x | head`) ends the program quietly.
macro_rules! out {
    ($($t:tt)*) => {{
        use std::io::Write;
        if writeln!(std::io::stdout(), $($t)*).is_err() {
            std::process::exit(0);
        }
    }};
}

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
        /// tuning id: std, eb, d, dropd, dropc, bass, basseb, bass5 (default: std, or bass for the bass part)
        #[arg(long)]
        tuning: Option<String>,
        /// section start and end in seconds (end 0 = to the end)
        #[arg(long, default_value_t = 0.0)]
        start: f64,
        #[arg(long, default_value_t = 0.0)]
        end: f64,
        /// where to save the song (default: next to the audio, as NAME.woodshed.json)
        #[arg(short, long)]
        out: Option<PathBuf>,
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
        Cmd::Analyse { audio, part, channel, tuning, start, end, out } => {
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
            let a = decode_file(&audio, Limits::default())?;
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
                settings,
                title: title.clone(),
                id: format!("{title}-{}", part_name(part)),
                created: now_ms(),
            };
            let mut last = String::new();
            let mut tr = transcribe(&input, &mut |stage, _| {
                if stage != last {
                    eprintln!("  {stage}");
                    last = stage.to_string();
                }
            });
            let path = out.unwrap_or_else(|| audio.with_extension("woodshed.json"));
            save_song(&path, &tr)?;
            print_lesson(&mut tr, false)?;
            eprintln!("\nSaved the song to {}. Score a take with:\n  woodshed score {} your-take.wav", path.display(), path.display());
        }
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
            let setup = TakeSetup { take_start: at, from, to, latency: latency / 1000.0, speed: speed / 100.0 };
            let s = score_take(&tr, &played, &setup);
            if json {
                out!("{}", serde_json::to_string_pretty(&s)?);
            } else {
                print_score(&tr, &s, notes);
            }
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
