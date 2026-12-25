//! The window: open a song, pick a part, play it slower from any point, repeat a phrase, hear it
//! brought forward, then play along and get scored. Everything runs on this computer.
//! The screen where all that happens is [`practice`].
use crate::audio_io::{self, Input, Output};
use crate::calib::{self, Measured};
use crate::draw::{self, ACCENT, GOOD, WARN};
use crate::engine::{Cmd, PlaySpec, Source, Sources, lead_in};
use crate::hand;
use crate::live;
use crate::motion;
use crate::neck::{self, Dot, DotKind};
use crate::session::{self, Msg, Need, PARTS, STEMS, Study, Track, Tx, Want, part_label, stem_of};
use crate::theme;
use crate::update::{self, Update};
use eframe::egui::{self, Align, Color32, Key, Layout, RichText, Ui};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use woodshed_core::beats::{Pace, paced};
use woodshed_core::score::{Score, TakeSetup, Verdict};
use woodshed_core::theory::{scale_by_id, spell};
use woodshed_core::types::{Overrides, Part, Transcription};

mod practice;

enum PartState {
    Waiting,
    Running(String, f64),
    Ready(Box<Study>),
    Failed(String),
}

enum Sep {
    Idle,
    Asking(Want, Vec<Need>),
    Installing(String, u64, u64),
    Running(usize, usize),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MixMode {
    Original,
    Focus,
    WithoutMe,
}

impl MixMode {
    fn name(self) -> &'static str {
        match self {
            MixMode::Original => "Original",
            MixMode::Focus => "Focus on my part",
            MixMode::WithoutMe => "Band without me",
        }
    }
    fn short(self) -> &'static str {
        match self {
            MixMode::Original => "Original",
            MixMode::Focus => "Focus",
            MixMode::WithoutMe => "Without me",
        }
    }
    fn help(self, stems: bool) -> &'static str {
        match (self, stems) {
            (MixMode::Original, _) => "The recording as it is.",
            (MixMode::Focus, true) => "Your part forward, the rest of the band behind it.",
            (MixMode::Focus, false) => "A synth doubles your part over the recording. Separate the stems to bring the real part forward.",
            (MixMode::WithoutMe, true) => "Your part muted, so you play it over the band.",
            (MixMode::WithoutMe, false) => "Your part muted, so you play it over the band. Separate the stems first.",
        }
    }
    fn mix(self, part: Part, stems: bool) -> Option<Mix> {
        match self {
            MixMode::Original => Some(Mix::ORIGINAL),
            MixMode::Focus => Some(focus_mix(part, stems)),
            MixMode::WithoutMe => stems.then(|| {
                let mut s = [1.0; STEMS.len()];
                s[stem_of(part)] = 0.0;
                Mix { stems: s, track: 1.0, guide: 0.0 }
            }),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Mix {
    stems: [f32; STEMS.len()],
    track: f32,
    guide: f32,
}

impl Mix {
    const ORIGINAL: Mix = Mix { stems: [1.0; STEMS.len()], track: 1.0, guide: 0.0 };
}

struct Take {
    /// the input is delivering: playback starts only then, so the take and the song line up even
    /// when the input takes a moment to open
    armed: bool,
    /// the engine has started this take's playback (a take ends when that playback ends)
    seen_playing: bool,
    asked: Instant,
    buf: Vec<f32>,
    rate: u32,
    setup: TakeSetup,
    part: Part,
}

/// A latency measurement in progress: recorded and started exactly like a take.
struct Calib {
    armed: bool,
    seen_playing: bool,
    asked: Instant,
    /// when the clicks stopped: the input still has the last echo in flight
    ended: Option<Instant>,
    buf: Vec<f32>,
    rate: u32,
}

/// What the player asked for in the tempo menu.
enum BeatAsk {
    Count(Pace),
    Model,
}

#[derive(Clone, Copy, PartialEq)]
enum Labels {
    Fingers,
    Degrees,
    Names,
}

/// How the neck is shown, and what is on it.
#[derive(Clone, Copy, PartialEq)]
struct Showing {
    view: neck::View,
    /// the fretting hand, and how solid it is drawn (0..1)
    hand: bool,
    solid: f32,
    /// the strings move with the music
    strings: bool,
    /// the rest of the scale around the phrase
    scale: bool,
    labels: Labels,
}

impl Default for Showing {
    fn default() -> Showing {
        Showing { view: neck::View::Across, hand: true, solid: 0.65, strings: true, scale: false, labels: Labels::Degrees }
    }
}

pub struct App {
    tx: Tx,
    rx: Receiver<Msg>,
    wake: Arc<dyn Fn() + Send + Sync>,
    out: Option<Output>,
    out_err: Option<String>,
    input: Option<Input>,
    in_err: Option<String>,
    track: Option<Track>,
    loading: bool,
    analysis_epoch: u64,
    guitar_tuning: String,
    bass_tuning: String,
    parts: [PartState; 3],
    part: Part,
    stems: Option<Vec<[Arc<[f32]>; 2]>>,
    sep: Sep,
    guides: [Option<Arc<[f32]>>; 3],
    /// the song's chords told for each part, in the key all parts agreed on
    stories: [Option<woodshed_core::song::SongStory>; 3],
    /// twin guitars: the lower harmony line as a study of its own, and whether it is shown
    /// other lines of the solo to study, each with its label: the twin guitar's harmony, the two
    /// sides of guitars panned apart
    voices: Vec<(String, Box<Study>)>,
    /// which line of the solo is studied: 0 = the solo as heard, k = voices[k - 1]
    voice: usize,
    /// the solo heard one side at a time, when the two sides play different parts
    sides: Vec<(String, Transcription)>,
    /// the player counts at half or double the beat as heard
    pace: Pace,
    /// the parts and sides as analysed, before `pace`
    heard: [Option<Transcription>; 3],
    heard_sides: Vec<(String, Transcription)>,
    /// the beat model is installed
    beat_ready: bool,
    /// the playhead (song seconds): where it is playing, or will start
    cursor: f64,
    /// the point last chosen: a run that ends by itself comes back here, ready to be played again
    origin: f64,
    /// the timeline is being held here
    scrub: Option<f64>,
    /// the number of the last thing the engine was asked to play, when that was, and whether it
    /// has not been stopped since
    run: u64,
    asked: Instant,
    on: bool,
    /// the phrase (or chart line) on show: the one at the playhead
    sel: usize,
    /// play the phrase on show again and again, instead of going on to the end
    repeat: bool,
    speed: f32,
    count_in: bool,
    metronome: bool,
    mix: Mix,
    showing: Showing,
    /// left-handed: every neck view is mirrored
    lefty: bool,
    take: Option<Take>,
    live: VecDeque<f32>,
    live_rate: u32,
    level: f32,
    scoring: bool,
    score: Option<(Part, Score)>,
    latency_ms: f32,
    /// playing just started: bring the neck into view
    show_neck: bool,
    /// the song moved on to another phrase: bring it into view in the list
    scroll_to_sel: bool,
    /// the latency came from a measurement, not a guess
    latency_measured: bool,
    calib: Option<Calib>,
    calib_result: Option<Result<Measured, String>>,
    show_calib: bool,
    /// None until the user has said whether Woodshed may look for new versions
    check_updates: Option<bool>,
    update: Option<Update>,
    /// the outcome of the last check the user started by hand
    update_status: Option<String>,
    checking: bool,
    show_update: bool,
    /// bytes in Woodshed's own folders, counted when Settings opens
    data_size: u64,
    confirm_remove: bool,
    /// the "measure your latency" tip was shown this session
    nudged: bool,
    toast: Option<(String, Instant)>,
    show_settings: bool,
    show_keys: bool,
    show_licences: bool,
    out_name: Option<String>,
    in_name: Option<String>,
}

/// A phrase is played with a breath before and after it (s).
/// The page is not wider than this: the eye would lose the line, and the neck its proportions.
const WIDEST: f32 = 1360.0;
const BEFORE: f64 = 0.12;
const AFTER: f64 = 0.3;

fn idx(p: Part) -> usize {
    match p {
        Part::Lead => 0,
        Part::Rhythm => 1,
        Part::Bass => 2,
    }
}

fn prefs_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "Woodshed").map(|d| d.config_dir().join("desktop.json"))
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install(&cc.egui_ctx);
        let (tx, rx) = channel();
        let ctx = cc.egui_ctx.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        let mut app = App {
            tx,
            rx,
            wake,
            out: None,
            out_err: None,
            input: None,
            in_err: None,
            track: None,
            loading: false,
            analysis_epoch: 0,
            guitar_tuning: "std".into(),
            bass_tuning: "bass".into(),
            parts: [PartState::Waiting, PartState::Waiting, PartState::Waiting],
            part: Part::Lead,
            stems: None,
            sep: Sep::Idle,
            guides: [None, None, None],
            stories: [None, None, None],
            voices: vec![],
            voice: 0,
            sides: vec![],
            pace: Pace::AsHeard,
            heard: [None, None, None],
            heard_sides: vec![],
            beat_ready: session::beat_ready(),
            cursor: 0.0,
            origin: 0.0,
            scrub: None,
            run: 0,
            asked: Instant::now(),
            on: false,
            sel: 0,
            repeat: false,
            speed: 0.75,
            count_in: false,
            metronome: false,
            mix: Mix::ORIGINAL,
            showing: Showing::default(),
            lefty: false,
            take: None,
            live: VecDeque::new(),
            live_rate: 48_000,
            level: 0.0,
            scoring: false,
            score: None,
            latency_ms: 0.0,
            show_neck: false,
            scroll_to_sel: false,
            latency_measured: false,
            calib: None,
            calib_result: None,
            show_calib: false,
            nudged: false,
            check_updates: None,
            update: None,
            update_status: None,
            checking: false,
            show_update: false,
            data_size: 0,
            confirm_remove: false,
            toast: None,
            show_settings: false,
            show_keys: false,
            show_licences: false,
            out_name: None,
            in_name: None,
        };
        app.load_prefs();
        app.open_output();
        if app.check_updates == Some(true) {
            app.start_update_check(false);
        }
        // "Open with Woodshed", or `woodshed-app song.mp3`
        if let Some(p) = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| p.is_file()) {
            app.load_path(p);
        }
        app
    }

    fn load_prefs(&mut self) {
        let Some(v) = prefs_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        else {
            return;
        };
        let f = |k: &str| v.get(k).and_then(|x| x.as_f64());
        let b = |k: &str| v.get(k).and_then(|x| x.as_bool());
        if let Some(s) = f("speed") {
            self.speed = (s as f32).clamp(0.4, 1.0);
        }
        if let Some(l) = f("latencyMs") {
            self.latency_ms = (l as f32).clamp(0.0, 400.0);
        }
        self.latency_measured = b("latencyMeasured").unwrap_or(false);
        self.check_updates = b("checkUpdates");
        let usual = Showing::default();
        self.showing = Showing {
            // "playerView" is how 0.1.1 and earlier stored the choice
            view: v.get("neckView").and_then(|x| x.as_str()).and_then(neck::View::from_id).unwrap_or(if b("playerView").unwrap_or(false) {
                neck::View::Player
            } else {
                usual.view
            }),
            hand: b("hand").unwrap_or(usual.hand),
            solid: f("handSolid").map_or(usual.solid, |v| (v as f32).clamp(0.2, 1.0)),
            strings: b("motion").unwrap_or(usual.strings),
            scale: b("scale").unwrap_or(usual.scale),
            labels: match v.get("labels").and_then(|x| x.as_str()) {
                Some("names") => Labels::Names,
                Some("fingers") => Labels::Fingers,
                _ => usual.labels,
            },
        };
        self.lefty = b("leftHanded").unwrap_or(false);
        // 0.1.6 and earlier counted in unless told not to, and saved that as "countIn"
        self.count_in = b("countInFirst").unwrap_or(false);
        self.metronome = b("metronome").unwrap_or(false);
        self.out_name = v.get("output").and_then(|x| x.as_str()).map(str::to_string);
        self.in_name = v.get("input").and_then(|x| x.as_str()).map(str::to_string);
    }

    fn save_prefs(&self) {
        let Some(p) = prefs_path() else { return };
        let on = &self.showing;
        let v = serde_json::json!({
            "speed": self.speed, "latencyMs": self.latency_ms, "latencyMeasured": self.latency_measured, "checkUpdates": self.check_updates, "leftHanded": self.lefty,
            "countInFirst": self.count_in, "metronome": self.metronome, "output": self.out_name, "input": self.in_name,
            "neckView": on.view.id(), "hand": on.hand, "handSolid": on.solid, "motion": on.strings, "scale": on.scale,
            "labels": match on.labels { Labels::Names => "names", Labels::Fingers => "fingers", Labels::Degrees => "degrees" },
        });
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, v.to_string());
    }

    fn open_output(&mut self) {
        self.out = None;
        self.on = false;
        match audio_io::open_output(self.out_name.as_deref()) {
            Ok(o) => {
                self.out_err = None;
                self.out = Some(o);
                self.push_sources();
            }
            Err(e) => self.out_err = Some(format!("{e:#}")),
        }
    }

    /// The input is open only while a take runs: release the device and forget what it heard.
    fn close_input(&mut self) {
        self.input = None;
        self.live.clear();
        self.level = 0.0;
    }

    fn open_input(&mut self) -> bool {
        if self.input.is_some() {
            return true;
        }
        match audio_io::open_input(self.in_name.as_deref()) {
            Ok(i) => {
                self.live_rate = i.rate;
                self.in_err = None;
                self.input = Some(i);
                true
            }
            Err(e) => {
                self.in_err = Some(format!("{e:#}"));
                self.say(&format!("No input: {e:#}"));
                false
            }
        }
    }

    fn say(&mut self, s: &str) {
        self.toast = Some((s.to_string(), Instant::now()));
    }

    fn cmd(&self, c: Cmd) {
        if let Some(o) = &self.out {
            let _ = o.tx.send(c);
        }
    }

    /// The song is playing, or was asked to this very moment.
    fn playing(&self) -> bool {
        self.on && self.out.as_ref().is_some_and(|o| !o.shared.over(self.run))
    }

    /// What was asked for can be heard.
    fn sounding(&self) -> bool {
        self.playing() && self.out.as_ref().is_some_and(|o| o.shared.sounds(self.run))
    }

    fn counting(&self) -> bool {
        self.sounding() && self.out.as_ref().is_some_and(|o| o.shared.counting.load(Ordering::Relaxed))
    }

    /// The song time sounding now; None while nothing sounds, and during the count-in.
    fn pos(&self) -> Option<f64> {
        if !self.sounding() || self.counting() {
            return None;
        }
        let t = self.out.as_ref()?.shared.pos();
        (t >= 0.0).then_some(t)
    }

    /// The point of the song the page shows: what is playing, where the timeline is held, or where
    /// playing will start.
    fn here(&self) -> f64 {
        self.scrub.or_else(|| self.pos()).unwrap_or(self.cursor)
    }

    fn secs(&self) -> f64 {
        self.track.as_ref().map_or(0.0, |t| t.secs())
    }

    /// Each phrase (or chart line) of the part on show, as (start, end) in song seconds.
    fn segments(&self) -> Vec<(f64, f64)> {
        match self.study() {
            Some(Study::Line { lesson, .. }) => lesson.phrases.iter().map(|p| (p.t0, p.t1)).collect(),
            Some(Study::Chords { lesson, .. }) => lesson
                .lines
                .iter()
                .filter_map(|l| Some((lesson.bars.get(*l.bars.first()?)?.t0, lesson.bars.get(*l.bars.last()?)?.t1)))
                .collect(),
            None => vec![],
        }
    }

    /// The phrase at song time `t`: the one being played, or the one coming up in a rest.
    fn phrase_at(&self, t: f64) -> usize {
        phrase_at(&self.segments(), t)
    }

    /// From where to where each phrase is played.
    fn regions(&self) -> Vec<(f64, f64)> {
        let line = matches!(self.study(), Some(Study::Line { .. }));
        let secs = self.secs();
        let with_breath = |(a, b): (f64, f64)| if line { ((a - BEFORE).max(0.0), (b + AFTER).min(secs)) } else { (a, b) };
        self.segments().into_iter().map(with_breath).collect()
    }

    fn phrase_region(&self, k: usize) -> Option<(f64, f64)> {
        self.regions().get(k).copied()
    }

    fn phrase_name(&self, k: usize) -> String {
        match self.study() {
            Some(Study::Line { lesson, .. }) => lesson.phrases.get(k).map(|p| format!("{} · {}", k + 1, p.nickname)),
            Some(Study::Chords { lesson, .. }) => lesson.lines.get(k).and_then(|l| {
                let (a, b) = (lesson.bars.get(*l.bars.first()?)?.index + 1, lesson.bars.get(*l.bars.last()?)?.index + 1);
                Some(if a == b { format!("Line {} · bar {a}", l.label) } else { format!("Line {} · bars {a}–{b}", l.label) })
            }),
            None => None,
        }
        .unwrap_or_default()
    }

    /// The page follows the song: the phrase on show is the one at the playhead.
    fn follow_song(&mut self) {
        if self.on && !self.playing() {
            // it came to its end: back to where it was started from, to be played again
            self.on = false;
            self.cursor = self.origin;
        } else if let Some(t) = self.pos() {
            self.cursor = t;
        }
        let here = self.here();
        // a repeated phrase stays on show to its last breath, when the next one is already near
        if self.repeat && self.phrase_region(self.sel).is_some_and(|(a, b)| here > a - 0.1 && here < b + 0.1) {
            return;
        }
        self.show_phrase(self.phrase_at(here));
    }

    /// Phrase `k` is the one on show, in the list too.
    fn show_phrase(&mut self, k: usize) {
        self.scroll_to_sel |= self.sel != k;
        self.sel = k;
    }

    fn study(&self) -> Option<&Study> {
        self.study_of(self.part)
    }

    /// The study shown for a part: for the solo, Guitar 2's when the reader picked it.
    fn study_of(&self, part: Part) -> Option<&Study> {
        match &self.parts[idx(part)] {
            PartState::Ready(s) => Some(self.second_voice(idx(part)).unwrap_or(s)),
            _ => None,
        }
    }

    fn second_voice(&self, i: usize) -> Option<&Study> {
        if i != idx(Part::Lead) || self.voice == 0 {
            return None;
        }
        self.voices.get(self.voice - 1).map(|v| v.1.as_ref())
    }

    /// Switches the solo between its lines (Guitar 1 and 2, left and right): the phrase list, the
    /// lesson, the scoring and the synth guide all follow.
    fn set_voice(&mut self, v: usize) {
        if v == self.voice || v > self.voices.len() {
            return;
        }
        self.voice = v;
        self.regroup();
        if let (Some(t), Some(s)) = (&self.track, self.study_of(Part::Lead)) {
            session::render_guide(self.analysis_epoch, Part::Lead, s.tr(), t.secs(), self.tx.clone(), self.wake.clone());
        }
    }

    // ---------------------------------------------------------------- opening and analysing

    fn open_track(&mut self, t: Track) {
        self.stop();
        self.parts = [PartState::Waiting, PartState::Waiting, PartState::Waiting];
        self.guitar_tuning = "std".into();
        self.bass_tuning = "bass".into();
        self.pace = Pace::AsHeard;
        (self.cursor, self.origin, self.scrub, self.sel) = (0.0, 0.0, None, 0);
        self.score = None;
        if t.example.is_none() {
            self.stems = None;
            self.sep = Sep::Idle;
        }
        self.mix = Mix::ORIGINAL;
        self.track = Some(t);
        self.analyse_all();
    }

    /// Once parts are analysed: one key for the whole song, every lesson rebuilt in it, and the
    /// song's chords told for each part. The built-in examples are three different songs, so
    /// there each part keeps its own key.
    fn agree_on_song(&mut self) {
        use woodshed_core::chordlesson::build_chord_lesson;
        use woodshed_core::song::{key_sections, song_key, song_story_in};
        let example = self.track.as_ref().is_some_and(|t| t.example.is_some());
        let ready: Vec<(usize, Transcription)> = self
            .parts
            .iter()
            .enumerate()
            .filter_map(|(k, p)| if let PartState::Ready(s) = p { Some((k, s.tr().clone())) } else { None })
            .collect();
        let key = if example { None } else { song_key(&ready.iter().map(|(_, t)| t).collect::<Vec<_>>()) };
        // the keys the song moves through, from the band's chords (the rhythm part's when there is one)
        let band = ready.iter().find(|(k, _)| *k == idx(Part::Rhythm)).or(ready.first()).map(|(_, t)| t);
        let sections = match band {
            Some(b) if !example => key_sections(b.chords.as_deref().unwrap_or(&[]), &b.grid),
            _ => vec![],
        };
        let sections = if sections.len() >= 2 { sections } else { vec![] };
        let ov = key.map_or_else(Overrides::default, |k| Overrides {
            tonic: Some(k.tonic as i32),
            quality: Some(k.quality),
            sections: sections.clone(),
            ..Default::default()
        });
        if let Some(k) = key {
            for p in self.parts.iter_mut() {
                let PartState::Ready(s) = p else { continue };
                match s.as_mut() {
                    Study::Line { tr, lesson, plan }
                        if (lesson.key.tonic, lesson.key.quality) != (k.tonic, k.quality)
                            || lesson.phrases.iter().any(|p| p.key.is_some()) != !sections.is_empty() =>
                    {
                        **lesson = woodshed_core::lesson::build_lesson(tr, &ov);
                        *plan = hand::plan(&tr.notes, woodshed_core::fretboard::is_bass(&lesson.tuning));
                    }
                    Study::Chords { tr, lesson } if (lesson.key.tonic, lesson.key.quality) != (k.tonic, k.quality) => {
                        **lesson = build_chord_lesson(tr, &ov);
                    }
                    _ => {}
                }
            }
        }
        // twin guitars: Guitar 2 gets a lesson of its own, in the same key; so does each side of
        // guitars panned apart
        let mut voices: Vec<(String, Box<Study>)> = Vec::new();
        if let PartState::Ready(s) = &self.parts[idx(Part::Lead)]
            && let Some(h) = s.tr().harmony.as_ref().filter(|h| !h.is_empty())
        {
            let mut tr2 = s.tr().clone();
            tr2.notes = h.clone();
            tr2.harmony = None;
            voices.push(("Guitar 2 · lower line".into(), Box::new(Study::line(tr2, &ov))));
        }
        for (label, tr) in &self.sides {
            voices.push((label.clone(), Box::new(Study::line(tr.clone(), &ov))));
        }
        if voices.len() != self.voices.len() {
            self.voice = 0;
        }
        self.voices = voices;
        // the band's chords come from the rhythm part's analysis of the whole mix when there is one
        let rhythm = ready.iter().find(|(k, _)| *k == idx(Part::Rhythm)).map(|(_, t)| t);
        for (k, tr) in &ready {
            let harmony = if example { tr } else { rhythm.unwrap_or(tr) };
            let cl = build_chord_lesson(harmony, &ov);
            // a song that changes key is told key by key
            let chords = harmony.chords.as_deref().unwrap_or(&[]);
            let mut st = song_story_in(&cl, PARTS[*k], chords, &sections);
            // the advice only helps while the parts still come from the full mix
            if self.stems.is_none()
                && !example
                && let Some(c) = st.as_mut().and_then(|s| s.caution.as_mut())
            {
                c.push_str(" Separating the stems makes them clearer.");
            }
            self.stories[*k] = st;
        }
    }

    fn analyse_all(&mut self) {
        // A late guide or panned voice from a previous tuning must never
        // replace the newly requested lesson.
        self.analysis_epoch += 1;
        self.guides = [None, None, None];
        self.stories = [None, None, None];
        self.voices.clear();
        self.voice = 0;
        self.push_sources();
        self.sides.clear();
        self.heard_sides.clear();
        self.heard = [None, None, None];
        let Some(t) = &self.track else { return };
        for p in PARTS {
            if let Some(ex) = t.example {
                // each example is its own little track: only its own part is filled in
                if ex != p {
                    continue;
                }
            }
            self.parts[idx(p)] = PartState::Running("Starting".into(), 0.0);
            let stem = self.stems.as_ref().map(|s| s[stem_of(p)].clone());
            let tuning = if p == Part::Bass { &self.bass_tuning } else { &self.guitar_tuning };
            session::analyse(self.analysis_epoch, t, p, tuning.clone(), stem, self.tx.clone(), self.wake.clone());
        }
    }

    /// Counts the song at another pace: the click, the bars and every lesson follow.
    fn set_pace(&mut self, pace: Pace) {
        if pace == self.pace {
            return;
        }
        self.pace = pace;
        for (k, tr) in self.heard.iter().enumerate() {
            if let (Some(tr), PartState::Ready(_)) = (tr, &self.parts[k]) {
                self.parts[k] = PartState::Ready(Box::new(session::study_of(at_pace(tr, pace))));
            }
        }
        self.sides = self.heard_sides.iter().map(|(l, tr)| (l.clone(), at_pace(tr, pace))).collect();
        self.score = None;
        self.agree_on_song();
        self.regroup();
        self.cmd(Cmd::Beats(self.beats()));
    }

    fn try_example(&mut self, part: Part) {
        self.stems = None;
        self.sep = Sep::Idle;
        self.part = part;
        self.open_track(session::example_track(part));
    }

    fn pick_file(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Open a track")
            .add_filter("Audio", &["wav", "mp3", "flac", "m4a", "aac", "ogg", "oga", "alac", "aiff", "aif"])
            .pick_file()
        {
            self.load_path(p);
        }
    }

    fn load_path(&mut self, p: PathBuf) {
        self.stop();
        self.loading = true;
        session::load(p, self.tx.clone(), self.wake.clone());
    }

    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Progress(id, ..) | Msg::Analysed(id, ..) | Msg::Sides(id, ..) | Msg::Guide(id, ..) if id != self.analysis_epoch => {}
            Msg::Loaded(Ok(t)) => {
                self.loading = false;
                self.open_track(t);
            }
            Msg::Loaded(Err(e)) => {
                self.loading = false;
                self.say(&format!("{e:#}"));
            }
            Msg::Progress(_, p, stage, f) => {
                if matches!(self.parts[idx(p)], PartState::Running(..)) {
                    self.parts[idx(p)] = PartState::Running(stage, f);
                }
            }
            Msg::Analysed(_, p, r) => {
                self.parts[idx(p)] = match r {
                    Ok(mut s) => {
                        self.heard[idx(p)] = Some(s.tr().clone());
                        if self.pace != Pace::AsHeard {
                            s = session::study_of(at_pace(s.tr(), self.pace));
                        }
                        if let Some(t) = &self.track {
                            session::render_guide(self.analysis_epoch, p, s.tr(), t.secs(), self.tx.clone(), self.wake.clone());
                        }
                        PartState::Ready(Box::new(s))
                    }
                    Err(e) => PartState::Failed(format!("{e:#}")),
                };
                self.agree_on_song();
                if p == self.part {
                    self.regroup();
                }
            }
            Msg::Sides(_, v) => {
                self.sides = v.iter().map(|(l, tr)| (l.clone(), at_pace(tr, self.pace))).collect();
                self.heard_sides = v;
                self.agree_on_song();
            }
            Msg::Guide(_, p, g) => {
                self.guides[idx(p)] = Some(g);
                if p == self.part {
                    self.push_sources();
                }
            }
            Msg::Install(what, got, total) => self.sep = Sep::Installing(what, got, total),
            Msg::BeatTrouble(e) => self.say(&format!("The beat model could not listen, so Woodshed used its own ear. {e}")),
            Msg::Installed(Want::Beat, Ok(())) => {
                self.sep = Sep::Idle;
                self.beat_ready = true;
                self.pace = Pace::AsHeard;
                self.say("Listening to the beat again.");
                self.stop();
                self.analyse_all();
            }
            Msg::Installed(Want::Stems, Ok(())) => {
                self.beat_ready = session::beat_ready();
                if let Some(t) = &self.track {
                    self.sep = Sep::Running(0, 1);
                    session::separate(t, self.tx.clone(), self.wake.clone());
                }
            }
            Msg::Installed(_, Err(e)) | Msg::Separated(Err(e)) => self.sep = Sep::Failed(format!("{e:#}")),
            Msg::SepProgress(k, of) => self.sep = Sep::Running(k, of),
            Msg::Separated(Ok(stems)) => {
                self.sep = Sep::Idle;
                self.stems = Some(stems);
                // focus on the studied part by default once the stems exist
                self.mix = focus_mix(self.part, true);
                self.push_sources();
                self.say("Separated. Checking the parts against the new stems.");
                self.analyse_all();
            }
            Msg::Update(r, manual) => {
                self.checking = false;
                match r {
                    Ok(Some(u)) => {
                        self.update_status = Some(format!("Woodshed {} is out.", u.version));
                        if manual {
                            self.show_update = true;
                        }
                        self.update = Some(u);
                    }
                    Ok(None) => self.update_status = Some(format!("You have the latest version ({}).", update::CURRENT)),
                    // a background check that fails stays quiet; one the user asked for says why
                    Err(e) => self.update_status = manual.then_some(e),
                }
            }
            Msg::Scored(r) => {
                self.scoring = false;
                match r {
                    Ok(s) => self.score = Some((self.part, s)),
                    Err(e) => self.say(&format!("{e:#}")),
                }
            }
        }
    }

    // ---------------------------------------------------------------- the mix

    /// What can be heard of this song now. Whatever is playing goes on playing.
    fn push_sources(&mut self) {
        let Some(t) = &self.track else { return };
        let mut list = Vec::new();
        match &self.stems {
            Some(st) => {
                for s in st.iter() {
                    list.push(Source { chans: vec![s[0].clone(), s[1].clone()] });
                }
            }
            None => list.push(Source { chans: vec![t.ch[0].clone(), t.ch[1].clone()] }),
        }
        if let Some(g) = &self.guides[idx(self.part)] {
            list.push(Source { chans: vec![g.clone()] });
        }
        let src = Arc::new(Sources::new(t.mono.clone(), list));
        self.cmd(Cmd::Sources(src));
        self.push_gains();
    }

    fn push_gains(&self) {
        let mut g: Vec<f32> = match &self.stems {
            Some(_) => self.mix.stems.to_vec(),
            None => vec![self.mix.track],
        };
        if self.guides[idx(self.part)].is_some() {
            g.push(self.mix.guide * 0.8);
        }
        self.cmd(Cmd::Gains(g));
    }

    // ---------------------------------------------------------------- playback

    /// The song's beat, one for all its parts: heard in the whole band when that was analysed,
    /// so the click is the same whichever part is on screen.
    fn song_pulse(&self) -> Option<&woodshed_core::types::BeatGrid> {
        [Part::Rhythm, Part::Lead, Part::Bass].iter().find_map(|&p| match &self.parts[idx(p)] {
            PartState::Ready(s) => s.tr().pulse.as_deref(),
            _ => None,
        })
    }

    /// The grid the click and the count-in keep to.
    fn pulse(&self) -> Option<&woodshed_core::types::BeatGrid> {
        self.song_pulse().or_else(|| self.study().map(|s| &s.tr().grid))
    }

    fn beats(&self) -> Clicks {
        self.pulse().map_or_else(Vec::new, beats_of)
    }

    /// Plays from the playhead to the end of the song, or round the repeated phrase.
    fn play(&mut self, with_count: bool) {
        if self.out.is_none() {
            self.say("No audio output: choose one in Settings.");
            return;
        }
        let secs = self.secs();
        let mut start = self.cursor;
        // at the very end, Play means again from the top
        if start >= secs - 0.05 {
            start = 0.0;
        }
        let mut end = secs;
        let mut repeat = None;
        if let Some(t) = &self.take {
            (start, end) = (t.setup.from, t.setup.to);
        } else if self.repeat
            && let Some((a, b)) = self.phrase_region(self.sel)
        {
            if !(a - 0.05..b - 0.05).contains(&start) {
                start = a;
            }
            repeat = Some((a, b));
        }
        self.cursor = start;
        let count = with_count && (self.count_in || self.take.is_some());
        let count_in = self.pulse().filter(|_| count).map_or_else(Vec::new, |g| count_in_for(g, start));
        self.cmd(Cmd::Metronome(self.metronome));
        self.run += 1;
        (self.on, self.asked) = (true, Instant::now());
        self.cmd(Cmd::Play(PlaySpec { run: self.run, start, end, repeat, speed: self.speed as f64, count_in, beats: self.beats() }));
    }

    /// Stops where it is: Play goes on from here.
    fn stop(&mut self) {
        if let Some(t) = self.pos() {
            self.cursor = t;
        }
        self.on = false;
        self.cmd(Cmd::Stop);
    }

    fn toggle_play(&mut self) {
        if self.take.is_some() {
            self.end_take();
        } else if self.playing() {
            self.stop();
        } else {
            self.show_neck = true;
            self.play(true);
        }
    }

    /// Moves the playhead. What is playing goes on from there.
    fn seek(&mut self, t: f64) {
        if self.take.is_some() {
            return;
        }
        let t = t.clamp(0.0, self.secs());
        (self.cursor, self.origin) = (t, t);
        self.show_phrase(self.phrase_at(t));
        if self.playing() {
            self.play(false);
        }
    }

    /// Goes to the start of a phrase.
    fn pick(&mut self, k: usize) {
        if let Some((a, _)) = self.phrase_region(k) {
            self.seek(a);
        }
    }

    /// Next phrase; or back to the start of this one, and from there to the one before.
    fn step(&mut self, d: i64) {
        let n = self.segments().len();
        if n == 0 {
            return;
        }
        let into = self.here() - self.phrase_region(self.sel).map_or(0.0, |r| r.0);
        let k = if d < 0 && into > 0.8 { self.sel } else { (self.sel as i64 + d).clamp(0, n as i64 - 1) as usize };
        self.pick(k);
    }

    /// Repeating can be switched at any moment, and what is sounding is not disturbed: switched
    /// off, the song goes on to its end.
    fn set_repeat(&mut self, on: bool) {
        self.repeat = on;
        self.send_repeat();
    }

    fn send_repeat(&self) {
        if self.take.is_none() {
            self.cmd(Cmd::Repeat(if self.repeat { self.phrase_region(self.sel) } else { None }));
        }
    }

    fn set_click(&mut self, on: bool) {
        self.metronome = on;
        self.cmd(Cmd::Metronome(on));
    }

    /// The phrases are other ones now (another part, another line, another count): the page shows
    /// the one at the playhead.
    fn regroup(&mut self) {
        self.sel = self.phrase_at(self.here());
        self.scroll_to_sel = true;
        self.send_repeat();
    }

    fn set_part(&mut self, p: Part) {
        if p == self.part {
            return;
        }
        self.part = p;
        self.score = None;
        if let Some(ex) = self.track.as_ref().and_then(|t| t.example)
            && ex != p
        {
            self.try_example(p);
            return;
        }
        if self.stems.is_some() && self.mix.stems != Mix::ORIGINAL.stems {
            self.mix = focus_mix(p, true);
        }
        self.push_sources();
        self.regroup();
    }

    fn bump_speed(&mut self, d: f32) {
        self.speed = ((self.speed + d) * 20.0).round() / 20.0;
        self.speed = self.speed.clamp(0.4, 1.0);
        // a take keeps the speed it is scored at
        if self.take.is_none() {
            self.cmd(Cmd::Speed(self.speed as f64));
        }
    }

    // ---------------------------------------------------------------- play along

    /// Records the player over the phrase on show, or from the playhead to the end of the song.
    fn start_take(&mut self, to_the_end: bool) {
        if self.calib.is_some() || self.take.is_some() {
            return;
        }
        if self.study().is_none() {
            self.say("Wait for the analysis of this part to finish.");
            return;
        }
        if !self.open_input() {
            return;
        }
        self.stop();
        let secs = self.secs();
        let phrase = self.phrase_region(self.sel).unwrap_or((0.0, secs));
        let (from, to) = if to_the_end { (if self.cursor > secs - 0.5 { 0.0 } else { self.cursor }, secs) } else { phrase };
        (self.cursor, self.origin) = (from, from);
        self.show_phrase(self.phrase_at(from));
        self.show_neck = true;
        // the take's clock starts with the count-in
        let speed = self.speed as f64;
        let count = self.pulse().map_or_else(Vec::new, |g| count_in_for(g, from));
        let take_start = from - lead_in(&count, from, speed) * speed;
        // drop what the input said before now
        if let Some(i) = &self.input {
            while i.rx.try_recv().is_ok() {}
        }
        self.take = Some(Take {
            armed: false,
            seen_playing: false,
            asked: Instant::now(),
            buf: Vec::new(),
            rate: self.live_rate,
            setup: TakeSetup { take_start, from, to, latency: self.latency_ms as f64 / 1000.0, speed, key: self.study().map(Study::key) },
            part: self.part,
        });
        self.score = None;
        if !self.latency_measured && !self.nudged {
            self.nudged = true;
            self.say("Tip: measure your latency once (Settings, then Measure) so your timing is judged fairly.");
        }
    }

    /// The player ends the take: what they played so far is scored, and what they did not get to is
    /// not held against them.
    fn end_take(&mut self) {
        let reached = self.pos();
        self.stop();
        let Some(t) = &mut self.take else { return };
        match reached {
            Some(at) if at > t.setup.from + 0.5 => {
                t.setup.to = t.setup.to.min(at);
                self.finish_take();
            }
            _ => {
                self.take = None;
                self.close_input();
                self.cursor = self.origin;
                self.say("Stopped before the first notes, so there is nothing to score.");
            }
        }
    }

    // ---------------------------------------------------------------- updates

    fn start_update_check(&mut self, manual: bool) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.update_status = None;
        session::check_update(manual, self.tx.clone(), self.wake.clone());
    }

    fn set_check_updates(&mut self, on: bool) {
        self.check_updates = Some(on);
        self.save_prefs();
        if on {
            self.start_update_check(false);
        }
    }

    fn update_window(&mut self, ui: &mut Ui) {
        let Some(u) = self.update.clone() else { return };
        ui.set_max_width(420.0);
        ui.label(RichText::new(format!("Woodshed {} is out", u.version)).size(20.0).strong());
        ui.label(format!("You have {}. Your settings, latency and downloaded models stay as they are.", update::CURRENT));
        ui.add_space(6.0);
        ui.label(match std::env::consts::OS {
            "windows" => "Download the installer and open it: it replaces this version. Close Woodshed first.",
            "macos" => "Download the disk image, open it and drag Woodshed onto Applications, choosing Replace. Close Woodshed first.",
            _ if std::env::var_os("APPIMAGE").is_some() => "Download the new AppImage, make it executable, and use it instead of this one.",
            _ => "Download the package and open it with your software centre: it updates this one.",
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let target = u.download.clone().unwrap_or_else(|| u.page.clone());
            if ui.add(egui::Button::new(RichText::new("Download").strong()).fill(ACCENT)).on_hover_text(&target).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(target));
            }
            if ui.button("What's new").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(u.page.clone()));
            }
        });
    }

    // ---------------------------------------------------------------- latency calibration

    fn start_calib(&mut self) {
        if self.take.is_some() {
            return;
        }
        if self.out.is_none() {
            self.calib_result = Some(Err("No sound output. Pick one in Settings first.".into()));
            return;
        }
        self.stop();
        if !self.open_input() {
            self.calib_result = Some(Err(self.in_err.clone().unwrap_or_else(|| "The input did not open.".into())));
            return;
        }
        if let Some(i) = &self.input {
            while i.rx.try_recv().is_ok() {}
        }
        self.calib_result = None;
        self.calib =
            Some(Calib { armed: false, seen_playing: false, asked: Instant::now(), ended: None, buf: Vec::new(), rate: self.live_rate });
    }

    fn cancel_calib(&mut self) {
        if self.calib.take().is_some() {
            self.stop();
            self.close_input();
        }
    }

    /// Runs every frame while a measurement is under way.
    fn tick_calib(&mut self) {
        let playing = self.out.as_ref().is_some_and(|o| o.shared.playing.load(Ordering::Relaxed));
        let Some(c) = &mut self.calib else { return };
        if playing {
            c.seen_playing = true;
        } else if c.seen_playing {
            let ended = *c.ended.get_or_insert_with(Instant::now);
            // the last click's echo is still on its way through the input
            if ended.elapsed() > Duration::from_millis(450) {
                let c = self.calib.take().expect("checked above");
                self.close_input();
                self.calib_result = Some(calib::measure(&c.buf, c.rate, &calib::click_times()));
            }
        } else if c.asked.elapsed() > Duration::from_secs(3) {
            let armed = c.armed;
            self.cancel_calib();
            self.calib_result = Some(Err(if armed {
                "The clicks did not start. Check the sound output in Settings.".into()
            } else {
                "No sound is coming in from the input. Check the input in Settings, and on macOS allow microphone access.".into()
            }));
        }
    }

    fn calib_window(&mut self, ui: &mut Ui) {
        ui.set_max_width(440.0);
        ui.label("Every audio setup adds a small delay between the song you hear and the notes you play into it. Woodshed measures it once, so it never marks you late for your sound card.");
        ui.add_space(6.0);
        ui.label(RichText::new("It plays 10 clicks and listens. Choose what fits your setup:").strong());
        ui.label("•  Microphone (laptop, webcam or a mic in the room): turn the speakers up and stay quiet. Woodshed hears the clicks itself. This is the most exact.");
        ui.label("•  Guitar or bass into an audio interface, with headphones: strum muted strings exactly on each click.");
        ui.add_space(8.0);
        if let Some(c) = &self.calib {
            let t = c.asked.elapsed().as_secs_f64();
            let n = if c.armed { calib::click_times().iter().filter(|&&x| x <= t).count() } else { 0 };
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if c.armed { format!("Listening: click {n} of {}", calib::CLICKS) } else { "Opening the input…".into() });
                let (rect, _) = ui.allocate_exact_size(egui::vec2(90.0, 8.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 3.0, ui.visuals().faint_bg_color);
                let mut lv = rect;
                lv.set_width(rect.width() * (self.level * 6.0).min(1.0));
                ui.painter().rect_filled(lv, 3.0, GOOD);
            });
            if ui.button("Cancel").clicked() {
                self.cancel_calib();
            }
            return;
        }
        match self.calib_result.clone() {
            None => {
                if ui.add(egui::Button::new(RichText::new("Start").strong()).fill(ACCENT)).clicked() {
                    self.start_calib();
                }
            }
            Some(Ok(m)) => {
                ui.label(RichText::new(format!("Your delay: {} ms", m.ms)).size(20.0).strong());
                ui.label(if m.played {
                    format!("Measured from your strums ({} of {} heard, ±{:.0} ms). This includes your own feel: if you tend to play ahead of the beat, the number comes out lower. A microphone measurement is exact.", m.heard, calib::CLICKS, m.spread_ms)
                } else {
                    format!("Measured from the clicks themselves ({} of {} heard, steady to {:.1} ms).", m.heard, calib::CLICKS, m.spread_ms)
                });
                ui.label(RichText::new(format!("Now set to {:.0} ms.", self.latency_ms)).weak());
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new(format!("Use {} ms", m.ms)).strong()).fill(ACCENT)).clicked() {
                        self.latency_ms = m.ms as f32;
                        self.latency_measured = true;
                        self.save_prefs();
                        self.calib_result = None;
                        self.show_calib = false;
                        self.say(&format!("Latency set to {} ms.", m.ms));
                    }
                    if ui.button("Measure again").clicked() {
                        self.start_calib();
                    }
                });
            }
            Some(Err(e)) => {
                ui.colored_label(WARN, e);
                if ui.button("Try again").clicked() {
                    self.start_calib();
                }
            }
        }
    }

    fn finish_take(&mut self) {
        let Some(t) = self.take.take() else { return };
        self.close_input();
        let Some(s) = self.study_of(t.part) else { return };
        let song: Transcription = s.tr().clone();
        // for checking the input chain: WOODSHED_TAKE_DIR=folder keeps each take as a WAV
        if let Some(d) = std::env::var_os("WOODSHED_TAKE_DIR") {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let _ = woodshed_audio::write_wav(&PathBuf::from(d).join(format!("take-{stamp}.wav")), t.rate, &[&t.buf]);
        }
        self.scoring = true;
        session::score(song, t.buf, t.rate, t.setup, self.tx.clone(), self.wake.clone());
    }

    fn pump_input(&mut self) {
        let Some(i) = &self.input else { return };
        let mut got = false;
        let mut go = false;
        let mut calib_go = false;
        while let Ok(chunk) = i.rx.try_recv() {
            got = true;
            let rms = (chunk.iter().map(|v| v * v).sum::<f32>() / chunk.len().max(1) as f32).sqrt();
            self.level = self.level.max(rms.min(1.0));
            if let Some(c) = &mut self.calib {
                if c.armed {
                    c.buf.extend_from_slice(&chunk);
                } else {
                    c.armed = true;
                    c.asked = Instant::now();
                    calib_go = true;
                }
            }
            if let Some(t) = &mut self.take {
                if t.armed {
                    t.buf.extend_from_slice(&chunk);
                } else {
                    // the first block proves the input is live: start the song now
                    t.armed = true;
                    t.asked = Instant::now();
                    go = true;
                }
            }
            self.live.extend(chunk);
            let keep = (self.live_rate as usize) / 8;
            while self.live.len() > keep {
                self.live.pop_front();
            }
        }
        if got {
            self.level *= 0.85;
        }
        if go {
            self.play(true);
        }
        if calib_go {
            self.cmd(Cmd::Clicks {
                at: calib::click_times(),
                tail: calib::duration() - calib::click_times().last().copied().unwrap_or(0.0),
            });
        }
    }

    // ---------------------------------------------------------------- keys

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        // with the keys that were held at that moment: a quick Shift+R is over within one frame
        let press = |k: Key| {
            ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } if *key == k => Some(*modifiers),
                    _ => None,
                })
            })
        };
        let pressed = |k: Key| press(k).is_some_and(|m| !m.command && !m.ctrl && !m.alt);
        if pressed(Key::Space) {
            self.toggle_play();
        }
        if pressed(Key::ArrowRight) || pressed(Key::PageDown) {
            self.step(1);
        }
        if pressed(Key::ArrowLeft) || pressed(Key::PageUp) {
            self.step(-1);
        }
        for (k, p) in [(Key::Num1, Part::Lead), (Key::Num2, Part::Rhythm), (Key::Num3, Part::Bass)] {
            if pressed(k) {
                self.set_part(p);
            }
        }
        if pressed(Key::Home) {
            self.seek(0.0);
        }
        if pressed(Key::L) {
            self.set_repeat(!self.repeat);
        }
        if pressed(Key::M) {
            self.set_click(!self.metronome);
        }
        if pressed(Key::C) {
            self.count_in = !self.count_in;
        }
        if pressed(Key::F) {
            self.showing.hand = !self.showing.hand;
            self.save_prefs();
        }
        if pressed(Key::V) {
            self.showing.view = self.showing.view.next();
            self.save_prefs();
        }
        if pressed(Key::H) {
            self.lefty = !self.lefty;
            self.save_prefs();
        }
        if pressed(Key::S) {
            self.showing.strings = !self.showing.strings;
            self.save_prefs();
        }
        if pressed(Key::R) {
            if self.take.is_some() {
                self.end_take();
            } else {
                self.start_take(press(Key::R).is_some_and(|m| m.shift));
            }
        }
        if pressed(Key::Minus) || pressed(Key::OpenBracket) {
            self.bump_speed(-0.05);
        }
        if pressed(Key::Plus) || pressed(Key::Equals) || pressed(Key::CloseBracket) {
            self.bump_speed(0.05);
        }
        // an open menu closes itself
        if pressed(Key::Escape) && !egui::Popup::is_any_open(ctx) && !self.close_window() {
            self.stop();
            if self.take.take().is_some() {
                self.close_input();
            }
        }
        if pressed(Key::Questionmark) || pressed(Key::F1) {
            self.show_keys = !self.show_keys;
        }
        if press(Key::O).is_some_and(|m| m.command) {
            self.pick_file();
        }
    }
}

fn focus_mix(part: Part, stems: bool) -> Mix {
    if stems {
        let mut s = [0.4; STEMS.len()];
        s[stem_of(part)] = 1.15;
        Mix { stems: s, track: 1.0, guide: 0.0 }
    } else {
        Mix { stems: [1.0; STEMS.len()], track: 1.0, guide: 0.55 }
    }
}

const DEG: [&str; 12] = ["1", "♭2", "2", "♭3", "3", "4", "♭5", "5", "♭6", "6", "♭7", "7"];

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(m) = self.rx.try_recv() {
            self.handle(m);
        }
        if let Some(o) = &self.out {
            while o.trash.try_recv().is_ok() {}
        }
        self.pump_input();
        self.tick_calib();
        // a take ends when its one pass ends
        let (playing, sounding) = (self.playing(), self.sounding());
        if let Some(t) = &mut self.take {
            if sounding {
                t.seen_playing = true;
            } else if t.seen_playing && !playing {
                self.finish_take();
            } else if !t.seen_playing && t.asked.elapsed() > Duration::from_secs(3) {
                let armed = t.armed;
                self.take = None;
                self.close_input();
                self.say(if armed {
                    "Playback did not start, so nothing was recorded. Check the sound output in Settings."
                } else {
                    "No sound is coming in from the input. Check the input in Settings, and on macOS allow microphone access."
                });
            }
        } else if playing && !sounding && self.asked.elapsed() > Duration::from_secs(3) {
            self.stop();
            self.say("Nothing is coming out of the sound output. Choose one in Settings.");
        }
        let dropped: Vec<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if let Some(p) = dropped.into_iter().next() {
            self.load_path(p);
        }
        self.keys(ctx);
        if self.playing()
            || self.input.is_some()
            || self.calib.is_some()
            || self.scoring
            || matches!(self.sep, Sep::Running(..) | Sep::Installing(..))
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let edge = egui::Stroke::new(1.0, theme::LINE);
        self.follow_song();
        egui::Panel::top("top").frame(theme::bar(theme::PANEL).stroke(edge)).show(ui, |ui| self.top_bar(ui));
        if self.track.is_some() {
            egui::Panel::bottom("transport")
                .frame(theme::bar(theme::PANEL).stroke(edge).inner_margin(egui::Margin::symmetric(18, 10)))
                .show(ui, |ui| self.transport(ui));
        }
        // in a narrow window the timeline does the list's work
        if self.track.is_some() && ctx.content_rect().width() >= 860.0 {
            egui::Panel::left("steps")
                .frame(theme::bar(theme::PANEL).stroke(edge).inner_margin(egui::Margin::symmetric(10, 14)))
                .default_size(236.0)
                .resizable(true)
                .show(ui, |ui| self.step_list(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 22, right: 22, top: 12, bottom: 28 }).show(ui, |ui| {
                    // on a wide screen a column in the middle
                    let mut column = ui.available_rect_before_wrap();
                    column = column.shrink2(egui::vec2((column.width() - WIDEST).max(0.0) / 2.0, 0.0));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                        if self.track.is_none() {
                            self.welcome(ui);
                        } else {
                            self.lesson(ui);
                        }
                    });
                });
            });
        });
        self.dialogs(&ctx);
        if let Some((msg, at)) = &self.toast {
            if at.elapsed() > Duration::from_secs(6) {
                self.toast = None;
            } else {
                let msg = msg.clone();
                egui::Area::new(egui::Id::unique("toast")).anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -110.0)).show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(520.0);
                        ui.label(msg);
                    });
                });
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_prefs();
    }
}

impl App {
    fn top_bar(&mut self, ui: &mut Ui) {
        let narrow = ui.available_width() < 930.0;
        theme::row(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 30.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 5.0, ACCENT);
            if !narrow {
                ui.label(theme::bold("Woodshed", 18.0));
                ui.add_space(8.0);
            }
            if ui.button("Open…").on_hover_text("Open an audio file (Ctrl/Cmd+O), or drop one on the window").clicked() {
                self.pick_file();
            }
            if self.loading {
                ui.spinner();
                ui.label(theme::meta("Opening…"));
            }
            if let Some(t) = &self.track {
                // the title gives way first when the window is narrow
                let room = (ui.available_width() - if narrow { 600.0 } else { 690.0 }).clamp(0.0, 260.0);
                if room > 40.0 {
                    let wide = ui
                        .fonts_mut(|f| f.layout_no_wrap(t.title.clone(), egui::FontId::new(15.0, theme::semibold()), theme::TEXT).size().x);
                    let size = egui::vec2(wide.min(room) + 1.0, 30.0);
                    ui.add_space(4.0);
                    ui.add_sized(size, egui::Label::new(theme::bold(&t.title, 15.0)).truncate());
                }
                ui.add_space(8.0);
                self.part_tabs(ui, narrow);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Settings").clicked() {
                    self.show_settings = true;
                    self.data_size = session::own_dirs().iter().map(|d| session::dir_size(d)).sum();
                    self.confirm_remove = false;
                }
                if ui.button("?").on_hover_text("Keyboard shortcuts (? or F1)").clicked() {
                    self.show_keys = true;
                }
                if let Some(u) = &self.update
                    && ui
                        .add(theme::primary(&format!("Update to {}", u.version)))
                        .on_hover_text("A new version of Woodshed is out")
                        .clicked()
                {
                    self.show_update = true;
                }
                self.stem_button(ui);
            });
        });
    }

    /// Which part of the song is studied.
    fn part_tabs(&mut self, ui: &mut Ui, narrow: bool) {
        let example = self.track.as_ref().is_some_and(|t| t.example.is_some());
        let mut pick = None;
        theme::group(ui, |ui| {
            for p in PARTS {
                let name = match p {
                    Part::Lead if narrow => "Solo",
                    Part::Rhythm if narrow => "Rhythm",
                    _ => part_label(p),
                };
                let (mut label, about) = (
                    name.to_string(),
                    match &self.parts[idx(p)] {
                        PartState::Ready(s) => match s.as_ref() {
                            Study::Line { tr, .. } => format!("{} notes", tr.notes.len()),
                            Study::Chords { tr, .. } => format!("{} chords", tr.chords.as_ref().map_or(0, |c| c.len())),
                        },
                        PartState::Running(..) => "being worked out".into(),
                        PartState::Failed(_) => "could not be worked out".into(),
                        PartState::Waiting if example => "its own example".into(),
                        PartState::Waiting => "waiting".into(),
                    },
                );
                if let PartState::Running(_, f) = &self.parts[idx(p)] {
                    label += &format!("  {:.0}%", f * 100.0);
                }
                let help = format!("{}: {about} (key {})", part_label(p), idx(p) + 1);
                if theme::chip(ui, self.part == p, &label).on_hover_text(help).clicked() {
                    pick = Some(p);
                }
            }
        });
        if let Some(p) = pick {
            self.set_part(p);
        }
    }

    fn stem_button(&mut self, ui: &mut Ui) {
        let Some(t) = &self.track else { return };
        if t.example.is_some() {
            return;
        }
        match &self.sep {
            Sep::Running(k, of) => {
                ui.label(format!("Separating {k}/{of}"));
                ui.spinner();
            }
            Sep::Installing(what, got, total) => {
                ui.label(format!("Downloading {what} {:.0}%", *got as f64 / (*total).max(1) as f64 * 100.0));
                ui.spinner();
            }
            _ if self.stems.is_some() => {
                ui.label(RichText::new("✓ Stems ready").color(GOOD));
            }
            _ => {
                if ui
                    .button("Separate stems")
                    .on_hover_text("Split the track into drums, bass, guitars, keys and vocals, on this computer (HTDemucs, 6 stems). You can solo, mute or bring forward any part. A very weak lead stem is checked against the original mix.")
                    .clicked()
                {
                    self.start_separation();
                }
            }
        }
    }

    /// Separate the stems, or first ask to download what that needs.
    fn start_separation(&mut self) {
        let Some(t) = &self.track else { return };
        match session::missing_downloads(Want::Stems) {
            Ok(v) if v.is_empty() => {
                self.sep = Sep::Running(0, 1);
                session::separate(t, self.tx.clone(), self.wake.clone());
            }
            Ok(v) => self.sep = Sep::Asking(Want::Stems, v),
            Err(e) => self.sep = Sep::Failed(format!("{e:#}")),
        }
    }

    /// Asks to download the beat model.
    fn want_beat(&mut self) {
        match session::missing_downloads(Want::Beat) {
            Ok(v) if v.is_empty() => self.handle(Msg::Installed(Want::Beat, Ok(()))),
            Ok(v) => self.sep = Sep::Asking(Want::Beat, v),
            Err(e) => self.sep = Sep::Failed(format!("{e:#}")),
        }
    }

    /// The tempo, and what to do when Woodshed counts it wrong.
    fn beat_menu(&self, ui: &mut Ui) -> Option<BeatAsk> {
        let mut ask = None;
        ui.set_min_width(260.0);
        let heard = |k: usize| self.heard[k].as_ref().and_then(|t| t.pulse.as_deref()).filter(|g| g.beat_unit == 4).map(|g| g.bpm);
        let bpm = [Part::Rhythm, Part::Lead, Part::Bass].iter().find_map(|&p| heard(idx(p)));
        ui.label(theme::bold("Does the click feel right?", 14.0));
        for (pace, name, by) in [
            (Pace::AsHeard, "As heard", 1.0),
            (Pace::Half, "Too fast: count at half", 0.5),
            (Pace::Double, "Too slow: count at double", 2.0),
        ] {
            let label = bpm.map_or(name.to_string(), |b| format!("{name}  ·  {:.0} BPM", b * by));
            if ui.add_enabled(bpm.is_some(), egui::Button::selectable(self.pace == pace, label)).clicked() {
                ask = Some(BeatAsk::Count(pace));
                ui.close();
            }
        }
        if self.track.as_ref().is_some_and(|t| t.example.is_some()) {
            return ask;
        }
        ui.separator();
        if self.beat_ready {
            ui.label(theme::meta("Beat and bar lines heard with the beat model."));
        } else {
            ui.label(theme::meta("A small model hears the beat and the first beat of each bar more reliably."));
            let busy = !matches!(self.sep, Sep::Idle);
            if ui.add_enabled(!busy, egui::Button::new("Get the beat model…")).clicked() {
                ask = Some(BeatAsk::Model);
                ui.close();
            }
        }
        ask
    }

    fn welcome(&mut self, ui: &mut Ui) {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(640.0);
            ui.label(theme::eyebrow("Practise any part of any song"));
            ui.add_space(6.0);
            ui.label(theme::h1("Learn a part from a recording").size(34.0));
            ui.add_space(10.0);
            ui.label(RichText::new("Open a song. Woodshed works out what the solo, the rhythm guitar and the bass play, then teaches it phrase by phrase: the notes, where they sit on the neck, why they work, and how to remember them. Slow it down, repeat the hard parts, hear your part brought forward, then play along and get a score.").size(15.5).color(theme::TEXT2));
            ui.add_space(22.0);
            ui.horizontal(|ui| {
                // centre the two buttons
                ui.add_space(((ui.available_width() - 340.0) / 2.0).max(0.0));
                if ui.add(theme::primary("Open a track…").min_size(egui::vec2(160.0, 42.0))).clicked() {
                    self.pick_file();
                }
                if ui
                    .add(egui::Button::new(theme::bold("Try the example", 14.5)).min_size(egui::vec2(160.0, 42.0)).corner_radius(10))
                    .on_hover_text("Original music written for Woodshed")
                    .clicked()
                {
                    self.try_example(Part::Lead);
                }
            });
            ui.add_space(14.0);
            ui.label(RichText::new("WAV, FLAC, MP3, AAC/M4A, ALAC and Ogg. Everything stays on this computer: nothing is uploaded.").size(12.5).color(theme::TEXT3));
            ui.add_space(2.0);
            if ui.link(RichText::new("Free for personal, noncommercial use. What that means").size(12.5)).clicked() {
                self.show_licences = true;
            }
            if let Some(e) = &self.out_err {
                ui.add_space(12.0);
                ui.colored_label(WARN, format!("No sound output: {}. Choose one in Settings.", e.trim_end_matches('.')));
            }
            if self.check_updates.is_none() {
                ui.add_space(30.0);
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(theme::h2("Tell you when a new version is out?"));
                    ui.add_space(2.0);
                    ui.label(theme::meta("When Woodshed starts, it asks GitHub for the latest version number. Nothing about you or your music is sent. You can change this in Settings."));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(((ui.available_width() - 290.0) / 2.0).max(0.0));
                        if ui.add(theme::primary("Yes, check for updates")).clicked() {
                            self.set_check_updates(true);
                        }
                        if ui.button("No thanks").clicked() {
                            self.set_check_updates(false);
                        }
                    });
                });
            }
        });
    }

    /// Closes the window on top. False if there is none.
    fn close_window(&mut self) -> bool {
        if matches!(self.sep, Sep::Asking(..) | Sep::Failed(..)) {
            self.sep = Sep::Idle;
            return true;
        }
        if self.show_calib {
            self.cancel_calib();
            self.show_calib = false;
            return true;
        }
        let windows = [&mut self.show_licences, &mut self.show_update, &mut self.show_keys, &mut self.show_settings];
        windows.into_iter().any(std::mem::take)
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Sep::Asking(want, items) = &self.sep {
            let (want, items) = (*want, items.clone());
            let mut answer = None;
            egui::Modal::new(egui::Id::unique("consent")).show(ctx, |ui| {
                ui.set_max_width(560.0);
                ui.heading(match want {
                    Want::Stems => "Get what stem separation needs?",
                    Want::Beat => "Get the beat model?",
                });
                let total: u64 = items.iter().map(|i| i.bytes).sum();
                ui.label(format!(
                    "A one-time download of {}. It runs on this computer: your music is never sent anywhere.",
                    human_size(total)
                ));
                ui.add_space(6.0);
                let room = (ctx.content_rect().height() - 300.0).max(200.0);
                egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
                    for i in &items {
                        crate::licences::credit(ui, i.credit, Some((human_size(i.bytes), &i.url)));
                    }
                });
                ui.add_space(4.0);
                ui.label(theme::meta(
                    "All free, and nothing for you to sign. Each file is checked before use to be exactly the one named here.",
                ));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new(if want == Want::Stems { "Download and separate" } else { "Download" }).fill(ACCENT))
                        .clicked()
                    {
                        answer = Some(true);
                    }
                    if ui.button("Not now").clicked() {
                        answer = Some(false);
                    }
                });
            });
            match answer {
                Some(true) => {
                    self.sep = Sep::Installing("files".into(), 0, 1);
                    session::install(want, self.tx.clone(), self.wake.clone());
                }
                Some(false) => self.sep = Sep::Idle,
                None => {}
            }
        }
        if let Sep::Failed(e) = &self.sep {
            let e = e.clone();
            let mut close = false;
            egui::Modal::new(egui::Id::unique("sepfail")).show(ctx, |ui| {
                ui.heading("That did not work");
                ui.label(e);
                if ui.button("OK").clicked() {
                    close = true;
                }
            });
            if close {
                self.sep = Sep::Idle;
            }
        }
        let mut open = self.show_settings;
        let tall = (ctx.content_rect().height() - 120.0).max(300.0);
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .min_width(500.0)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 60.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall.min(640.0)).show(ui, |ui| {
                    ui.set_width(500.0);
                    self.settings(ui)
                })
            });
        self.show_settings = open;
        let mut upd = self.show_update;
        let middle = (egui::Align2::CENTER_CENTER, egui::Vec2::ZERO);
        egui::Window::new("Update")
            .open(&mut upd)
            .collapsible(false)
            .resizable(false)
            .anchor(middle.0, middle.1)
            .show(ctx, |ui| self.update_window(ui));
        self.show_update = upd && self.update.is_some();
        let mut calib_open = self.show_calib;
        egui::Window::new("Measure your latency")
            .open(&mut calib_open)
            .collapsible(false)
            .resizable(false)
            .anchor(middle.0, middle.1)
            .show(ctx, |ui| self.calib_window(ui));
        if !calib_open {
            // closed with ×: stop any measurement under way
            self.cancel_calib();
        }
        // "Use" closes the window from inside, so both must still agree it is open
        self.show_calib &= calib_open;
        let mut keys = self.show_keys;
        egui::Window::new("Shortcuts")
            .open(&mut keys)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 60.0))
            .show(ctx, |ui| {
                ui.spacing_mut().interact_size.y = 20.0;
                egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
                    egui::Grid::new("keys").spacing([18.0, 6.0]).show(ui, |ui| {
                        for (k, t) in [
                            ("Space", "Play from the playhead to the end of the song, or pause"),
                            ("← →  or  Page Up / Down", "A phrase back or ahead (a page-turner pedal works too)"),
                            ("Home", "Back to the start of the song"),
                            ("−  +  or  [  ]", "Slower or faster, 5% at a time"),
                            ("1  2  3", "Solo, rhythm or bass"),
                            ("L", "Repeat the phrase, or go on to the end"),
                            ("C", "Count-in"),
                            ("M", "Metronome click"),
                            ("V", "Neck: across, upright or player's eye"),
                            ("H", "Left-handed neck (mirrored)"),
                            ("S", "Moving strings on or off"),
                            ("F", "The fretting hand on or off"),
                            ("R", "Play along with this phrase and get a score (again to stop)"),
                            ("Shift+R", "Play along from here to the end"),
                            ("Esc", "Close what is open, or stop"),
                            ("Ctrl/Cmd+O", "Open a track"),
                        ] {
                            ui.label(RichText::new(k).monospace().strong());
                            ui.label(t);
                            ui.end_row();
                        }
                    });
                });
            });
        self.show_keys = keys;
        let mut lic = self.show_licences;
        egui::Window::new("Licences, in plain words")
            .open(&mut lic)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 40.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall.min(640.0)).show(ui, |ui| {
                    ui.set_width(600.0);
                    // clear of the scroll bar
                    egui::Frame::new().inner_margin(egui::Margin { right: 12, ..Default::default() }).show(ui, crate::licences::window);
                })
            });
        self.show_licences = lic;
    }

    fn settings(&mut self, ui: &mut Ui) {
        const NAME: f32 = 70.0;
        const WIDE: f32 = 330.0;
        ui.label(theme::h2("Sound"));
        let outs = audio_io::device_names(false);
        let cur = self.out.as_ref().map_or("none".to_string(), |o| format!("{} ({} Hz)", o.device, o.rate));
        let mut pick_out = None;
        theme::setting(ui, NAME, "Output", |ui| {
            let menu = egui::ComboBox::from_id_salt("output").width(WIDE).selected_text(cur).show_ui(ui, |ui| {
                for n in outs {
                    if ui.selectable_label(self.out_name.as_deref() == Some(n.as_str()), &n).clicked() {
                        pick_out = Some(n);
                    }
                }
            });
            menu.response
        });
        if let Some(n) = pick_out {
            self.out_name = Some(n);
            self.open_output();
            self.save_prefs();
        }
        let ins = audio_io::device_names(true);
        let cur = match (&self.input, &self.in_name) {
            (Some(i), _) => format!("{} ({} Hz)", i.device, i.rate),
            (None, Some(n)) => n.clone(),
            (None, None) => "The system's default".to_string(),
        };
        let mut pick_in = None;
        theme::setting(ui, NAME, "Input", |ui| {
            let menu = egui::ComboBox::from_id_salt("input").width(WIDE).selected_text(cur).show_ui(ui, |ui| {
                for n in ins {
                    if ui.selectable_label(self.in_name.as_deref() == Some(n.as_str()), &n).clicked() {
                        pick_in = Some(n);
                    }
                }
            });
            menu.response
        });
        ui.label(RichText::new("Your instrument or microphone. It opens when you play along.").weak());
        if let Some(n) = pick_in {
            self.in_name = Some(n);
            self.input = None;
            if self.take.is_some() {
                self.open_input();
            }
            self.save_prefs();
        }
        if let Some(e) = self.out_err.as_ref().or(self.in_err.as_ref()) {
            ui.colored_label(WARN, e);
        }
        ui.add_space(6.0);
        theme::setting(ui, NAME, "Latency", |ui| {
            let slider = ui.add(egui::Slider::new(&mut self.latency_ms, 0.0..=400.0).suffix(" ms"));
            if slider.changed() {
                self.latency_measured = false;
                self.save_prefs();
            }
            if ui.button("Measure…").on_hover_text("Plays 10 clicks and measures the delay of your setup").clicked() {
                self.show_calib = true;
                self.calib_result = None;
            }
            slider
        });
        ui.label(
            RichText::new(if self.latency_measured {
                "Measured on this setup. Measure again when you change the input, the output or the buffer size."
            } else {
                "Not measured yet: press Measure once, so your timing is judged against the song and not your sound card."
            })
            .weak(),
        );
        theme::section(ui, "Your instrument");
        if theme::check(ui, &mut self.lefty, "Left-handed").changed() {
            self.save_prefs();
        }
        ui.label(RichText::new("Mirrors every neck view, so the neck looks like the one in your hands. Shortcut: H.").weak());
        theme::section(ui, "Privacy");
        ui.label(
            "Tracks, takes and analyses never leave this computer. Woodshed goes online only to download a model after you agree, and to check for updates if you allow it.",
        );
        theme::section(ui, "Updates");
        let mut auto = self.check_updates == Some(true);
        if theme::check(ui, &mut auto, "Check for a new version when Woodshed starts")
            .on_hover_text("One request to GitHub for the latest version number. Nothing about you or your music is sent.")
            .changed()
        {
            self.set_check_updates(auto);
        }
        ui.horizontal(|ui| {
            ui.label(format!("This is version {}.", update::CURRENT));
            if self.checking {
                ui.spinner();
            } else if ui.button("Check now").clicked() {
                self.start_update_check(true);
            }
            if self.update.is_some() && ui.button("Download…").clicked() {
                self.show_update = true;
            }
        });
        if let Some(st) = &self.update_status {
            ui.label(RichText::new(st).weak());
        }
        theme::section(ui, "Your data");
        let dirs = session::own_dirs();
        ui.label(format!(
            "Settings and downloaded models take {} on this computer. Uninstalling the app leaves them, so remove them here first if you are done with Woodshed.",
            human_size(self.data_size)
        ));
        for d in &dirs {
            ui.label(RichText::new(d.display().to_string()).monospace().weak());
        }
        if self.confirm_remove {
            ui.horizontal(|ui| {
                ui.label("Remove the models and settings?");
                if ui
                    .add_enabled(!matches!(self.sep, Sep::Running(..) | Sep::Installing(..)), egui::Button::new("Remove").fill(ACCENT))
                    .clicked()
                {
                    match session::remove_own_data() {
                        Ok(n) => {
                            self.say(&format!("Removed {}. Stem separation will ask to download again.", human_size(n)));
                            self.latency_measured = false;
                            self.beat_ready = session::beat_ready();
                        }
                        Err(e) => self.say(&format!("{e:#}")),
                    }
                    self.data_size = dirs.iter().map(|d| session::dir_size(d)).sum();
                    self.confirm_remove = false;
                }
                if ui.button("Keep").clicked() {
                    self.confirm_remove = false;
                }
            });
        } else if ui.add_enabled(self.data_size > 0, egui::Button::new("Remove my data…")).clicked() {
            self.confirm_remove = true;
        }
        theme::section(ui, "Licences");
        ui.label("Woodshed is free for personal, noncommercial use, and stands on work other people share.");
        if ui.button("What you may do, and whose work this is…").clicked() {
            self.show_licences = true;
        }
        ui.hyperlink_to("Source and donations", "https://github.com/isaacmateosv/woodshed");
    }
}

fn human_size(b: u64) -> String {
    match b {
        0..1_000 => format!("{b} bytes"),
        1_000..1_000_000 => format!("{:.0} KB", b as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.0} MB", b as f64 / 1e6),
        _ => format!("{:.1} GB", b as f64 / 1e9),
    }
}

/// The string number a guitarist says (1 = the thinnest).
fn string_no(s: usize, study: Option<&Study>) -> usize {
    let n = study.map_or(6, |st| woodshed_core::fretboard::tuning_by_id(&st.tr().settings.tuning).strings.len());
    n - s
}

/// Song times and accents of clicks.
type Clicks = Vec<(f64, bool)>;

/// A transcription counted at `pace`.
fn at_pace(tr: &Transcription, pace: Pace) -> Transcription {
    let mut tr = tr.clone();
    tr.grid = paced(&tr.grid, pace);
    tr.pulse = tr.pulse.map(|p| Box::new(paced(&p, pace)));
    tr
}

/// Whether beat `k` starts a bar.
fn is_downbeat(g: &woodshed_core::types::BeatGrid, k: i64) -> bool {
    let bpb = if g.beats_per_bar == 0 { 4 } else { g.beats_per_bar } as i64;
    (k - g.downbeat as i64).rem_euclid(bpb) == 0
}

/// The song's beats, as clicks for the metronome.
fn beats_of(g: &woodshed_core::types::BeatGrid) -> Clicks {
    g.beats.iter().enumerate().map(|(k, &t)| (t, is_downbeat(g, k as i64))).collect()
}

/// One bar of clicks that leads into the song at `from`. It runs the song's own grid backwards
/// from the first beat there, so it comes out in time wherever the phrase happens to start, and
/// its accents are the real bar lines.
fn count_in_for(g: &woodshed_core::types::BeatGrid, from: f64) -> Clicks {
    let bpb = if g.beats_per_bar == 0 { 4 } else { g.beats_per_bar } as i64;
    let first = g.beats.iter().position(|&t| t >= from - 0.01);
    // the tempo where the region starts, not the song's average
    let near = first.unwrap_or(g.beats.len());
    let (a, b) = (near.saturating_sub(4), (near + 4).min(g.beats.len().saturating_sub(1)));
    let period = if b > a { (g.beats[b] - g.beats[a]) / (b - a) as f64 } else { 60.0 / g.bpm.max(30.0) };
    let (k0, t0) = first.map_or((0, from), |k| (k as i64, g.beats[k]));
    (1..=bpb).rev().map(|i| (t0 - i as f64 * period, is_downbeat(g, k0 - i))).collect()
}

/// The phrase at song time `t` among `segs` (start, end): it comes on show just before its first
/// note, or early, once the one before has died away.
fn phrase_at(segs: &[(f64, f64)], t: f64) -> usize {
    let Some(k) = segs.iter().rposition(|s| s.0 - BEFORE - 0.08 <= t) else { return 0 };
    if t > segs[k].1 + AFTER + 0.2 && k + 1 < segs.len() { k + 1 } else { k }
}

/// "120 BPM", or for a bar counted in eighths "7/8 (2+2+3) · ♪ = 360".
fn tempo_tag(g: &woodshed_core::types::BeatGrid) -> String {
    if g.beat_unit == 8 {
        let groups = g.groups.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("+");
        let groups = if g.groups.len() > 1 { format!(" ({groups})") } else { String::new() };
        format!("{}/8{groups} · ♪ = {:.0}", g.beats_per_bar, g.bpm)
    } else if g.beats_per_bar != 4 && g.beats_per_bar != 0 {
        format!("{}/4 · {:.0} BPM", g.beats_per_bar, g.bpm)
    } else {
        format!("{:.0} BPM", g.bpm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use woodshed_core::types::BeatGrid;

    #[test]
    fn the_count_in_leads_into_the_songs_own_beat() {
        // 120 BPM, bars from beat 2; the phrase starts 0.12 s before a beat, on beat 3 of the bar
        let g = BeatGrid::new(121.0, (0..40).map(|k| 0.1 + 0.5 * k as f64).collect(), 2, 4, 1.0);
        let count = count_in_for(&g, 5.98);
        assert_eq!(count.len(), 4);
        let all: Vec<(f64, bool)> = count.into_iter().chain(beats_of(&g).into_iter().filter(|b| b.0 > 5.97 && b.0 < 8.0)).collect();
        for w in all.windows(2) {
            assert!((w[1].0 - w[0].0 - 0.5).abs() < 1e-9, "one steady pulse: {all:?}");
        }
        // beats 2, 6, 10, 14 are bar lines: 1.1, 3.1, 5.1, 7.1 s
        assert!(all.iter().all(|&(t, acc)| acc == (((t - 1.1) / 2.0 - ((t - 1.1) / 2.0).round()).abs() < 1e-6)), "{all:?}");
    }

    #[test]
    fn the_phrase_on_show_is_the_one_at_the_playhead() {
        let segs = [(1.0, 3.0), (3.1, 5.0), (9.0, 11.0)];
        let at = |t: f64| phrase_at(&segs, t);
        assert_eq!((at(0.0), at(1.5), at(2.85)), (0, 0, 0), "before the first phrase, it is coming up");
        for (k, s) in segs.iter().enumerate() {
            assert_eq!(at(s.0 - BEFORE), k, "picking a phrase shows that phrase");
        }
        assert_eq!((at(5.2), at(6.0)), (1, 2), "in a long rest, the next one");
        assert_eq!(at(60.0), 2);
        assert_eq!(phrase_at(&[], 1.0), 0);
    }
}
