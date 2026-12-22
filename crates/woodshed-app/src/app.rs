//! The window: pick a part, learn it phrase by phrase, loop it slower, hear it brought forward,
//! then play along and get scored. Everything runs on this computer.
use crate::audio_io::{self, Input, Output};
use crate::calib::{self, Measured};
use crate::draw::{self, ACCENT, Dot, DotKind, GOOD, WARN};
use crate::engine::{Cmd, PlaySpec, Source, Sources};
use crate::hand;
use crate::live;
use crate::motion;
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
            (MixMode::WithoutMe, _) => "Your part muted, so you play it over the band.",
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
    Degrees,
    Names,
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
    /// the song card shows its explanation (it starts open for each new track)
    story_open: bool,
    sel: [usize; 3],
    whole: bool,
    looped: bool,
    speed: f32,
    count_in: bool,
    metronome: bool,
    mix: Mix,
    neck_view: draw::NeckView,
    /// left-handed: every neck view is mirrored
    lefty: bool,
    labels: Labels,
    take: Option<Take>,
    live: VecDeque<f32>,
    live_rate: u32,
    level: f32,
    scoring: bool,
    score: Option<(Part, Score)>,
    latency_ms: f32,
    /// strings move with the music
    motion_on: bool,
    /// the fretting hand on the neck
    hand_on: bool,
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
            story_open: true,
            sel: [0; 3],
            whole: false,
            looped: true,
            speed: 0.75,
            count_in: true,
            metronome: false,
            mix: Mix::ORIGINAL,
            neck_view: draw::NeckView::Across,
            lefty: false,
            labels: Labels::Degrees,
            take: None,
            live: VecDeque::new(),
            live_rate: 48_000,
            level: 0.0,
            scoring: false,
            score: None,
            latency_ms: 0.0,
            motion_on: true,
            hand_on: true,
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
        self.motion_on = b("motion").unwrap_or(true);
        self.hand_on = b("hand").unwrap_or(true);
        self.check_updates = b("checkUpdates");
        // "playerView" is how 0.1.1 and earlier stored the choice
        self.neck_view = v
            .get("neckView")
            .and_then(|x| x.as_str())
            .and_then(draw::NeckView::from_id)
            .unwrap_or(if b("playerView").unwrap_or(false) { draw::NeckView::Player } else { draw::NeckView::Across });
        self.lefty = b("leftHanded").unwrap_or(false);
        self.count_in = b("countIn").unwrap_or(true);
        self.metronome = b("metronome").unwrap_or(false);
        self.out_name = v.get("output").and_then(|x| x.as_str()).map(str::to_string);
        self.in_name = v.get("input").and_then(|x| x.as_str()).map(str::to_string);
    }

    fn save_prefs(&self) {
        let Some(p) = prefs_path() else { return };
        let v = serde_json::json!({
            "speed": self.speed, "latencyMs": self.latency_ms, "latencyMeasured": self.latency_measured, "checkUpdates": self.check_updates, "motion": self.motion_on, "hand": self.hand_on, "neckView": self.neck_view.id(), "leftHanded": self.lefty,
            "countIn": self.count_in, "metronome": self.metronome, "output": self.out_name, "input": self.in_name,
        });
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, v.to_string());
    }

    fn open_output(&mut self) {
        self.out = None;
        match audio_io::open_output(self.out_name.as_deref()) {
            Ok(o) => {
                self.out_err = None;
                self.out = Some(o);
                self.push_sources(false);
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

    fn playing(&self) -> bool {
        self.out.as_ref().is_some_and(|o| o.shared.playing.load(Ordering::Relaxed))
    }

    fn pos(&self) -> Option<f64> {
        let o = self.out.as_ref()?;
        if !o.shared.playing.load(Ordering::Relaxed) {
            return None;
        }
        let t = o.shared.pos();
        (t >= 0.0).then_some(t)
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

    /// Playing the whole track, the page follows the song: the phrase on show is the one playing.
    fn follow_song(&mut self) {
        if !self.whole || !self.playing() {
            return;
        }
        // counting in (no position yet), and before the first phrase, the first one is coming up
        let t = self.pos().unwrap_or(0.0);
        let segs = self.segments();
        let k = segs.iter().rposition(|&(a, _)| a <= t).unwrap_or(0);
        if self.sel[idx(self.part)] != k {
            self.sel[idx(self.part)] = k;
            self.scroll_to_sel = true;
        }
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
        self.sel[idx(Part::Lead)] = 0;
        if let (Some(t), Some(s)) = (&self.track, self.study_of(Part::Lead)) {
            session::render_guide(Part::Lead, s.tr(), t.secs(), self.tx.clone(), self.wake.clone());
        }
    }

    // ---------------------------------------------------------------- opening and analysing

    fn open_track(&mut self, t: Track) {
        self.stop();
        self.parts = [PartState::Waiting, PartState::Waiting, PartState::Waiting];
        self.guides = [None, None, None];
        self.stories = [None, None, None];
        self.voices.clear();
        self.voice = 0;
        self.sides.clear();
        self.story_open = true;
        self.pace = Pace::AsHeard;
        self.sel = [0; 3];
        self.score = None;
        self.whole = false;
        if t.example.is_none() {
            self.stems = None;
            self.sep = Sep::Idle;
        }
        self.mix = Mix::ORIGINAL;
        self.track = Some(t);
        self.push_sources(false);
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
                    Study::Line { tr, lesson }
                        if (lesson.key.tonic, lesson.key.quality) != (k.tonic, k.quality)
                            || lesson.phrases.iter().any(|p| p.key.is_some()) != !sections.is_empty() =>
                    {
                        **lesson = woodshed_core::lesson::build_lesson(tr, &ov);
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
            let lesson = Box::new(woodshed_core::lesson::build_lesson(&mut tr2, &ov));
            voices.push(("Guitar 2 · lower line".into(), Box::new(Study::Line { tr: tr2, lesson })));
        }
        for (label, tr) in &self.sides {
            let mut tr = tr.clone();
            let lesson = Box::new(woodshed_core::lesson::build_lesson(&mut tr, &ov));
            voices.push((label.clone(), Box::new(Study::Line { tr, lesson })));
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
        // the sides are heard again with the rest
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
            session::analyse(t, p, stem, self.tx.clone(), self.wake.clone());
        }
    }

    /// Counts the song at another pace: the click, the bars and every lesson follow.
    fn set_pace(&mut self, pace: Pace) {
        if pace == self.pace {
            return;
        }
        let playing = self.playing() && self.take.is_none();
        self.pace = pace;
        for (k, tr) in self.heard.iter().enumerate() {
            if let (Some(tr), PartState::Ready(_)) = (tr, &self.parts[k]) {
                self.parts[k] = PartState::Ready(Box::new(session::study_of(at_pace(tr, pace))));
            }
        }
        self.sides = self.heard_sides.iter().map(|(l, tr)| (l.clone(), at_pace(tr, pace))).collect();
        self.sel = [0; 3];
        self.score = None;
        self.agree_on_song();
        if playing {
            self.play_region(false);
        }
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
            Msg::Loaded(Ok(t)) => {
                self.loading = false;
                self.open_track(t);
            }
            Msg::Loaded(Err(e)) => {
                self.loading = false;
                self.say(&format!("{e:#}"));
            }
            Msg::Progress(p, stage, f) => {
                if matches!(self.parts[idx(p)], PartState::Running(..)) {
                    self.parts[idx(p)] = PartState::Running(stage, f);
                }
            }
            Msg::Analysed(p, r) => {
                self.parts[idx(p)] = match r {
                    Ok(mut s) => {
                        self.heard[idx(p)] = Some(s.tr().clone());
                        if self.pace != Pace::AsHeard {
                            s = session::study_of(at_pace(s.tr(), self.pace));
                        }
                        if let Some(t) = &self.track {
                            session::render_guide(p, s.tr(), t.secs(), self.tx.clone(), self.wake.clone());
                        }
                        PartState::Ready(Box::new(s))
                    }
                    Err(e) => PartState::Failed(format!("{e:#}")),
                };
                self.agree_on_song();
            }
            Msg::Sides(v, from_stem) => {
                // only for the analysis on screen (a late answer from before a separation is dropped)
                if from_stem == self.stems.is_some() {
                    self.sides = v.iter().map(|(l, tr)| (l.clone(), at_pace(tr, self.pace))).collect();
                    self.heard_sides = v;
                    self.agree_on_song();
                }
            }
            Msg::Guide(p, g) => {
                self.guides[idx(p)] = Some(g);
                if p == self.part {
                    self.push_sources(true);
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
                self.push_sources(false);
                self.say("Separated. Each part is analysed again from its own stem.");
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

    fn push_sources(&mut self, keep_playing: bool) {
        let Some(t) = &self.track else { return };
        let was = keep_playing && self.playing();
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
        if was {
            self.play_region(false);
        }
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

    fn region(&self) -> (f64, f64, String) {
        let secs = self.track.as_ref().map_or(0.0, |t| t.secs());
        let whole = (0.0, secs, "Whole track".to_string());
        if self.whole {
            return whole;
        }
        let sel = self.sel[idx(self.part)];
        match self.study() {
            Some(Study::Line { lesson, .. }) => lesson.phrases.get(sel).map_or(whole.clone(), |ph| {
                ((ph.t0 - 0.12).max(0.0), (ph.t1 + 0.3).min(secs), format!("Phrase {} · {}", sel + 1, ph.nickname))
            }),
            Some(Study::Chords { lesson, .. }) => lesson
                .lines
                .get(sel)
                .and_then(|line| {
                    let a = lesson.bars.get(*line.bars.first()?)?;
                    let b = lesson.bars.get(*line.bars.last()?)?;
                    Some((a.t0, b.t1, format!("Line {} · bars {}–{}", line.label, a.index + 1, b.index + 1)))
                })
                .unwrap_or(whole),
            None => whole,
        }
    }

    fn steps(&self) -> usize {
        match self.study() {
            Some(Study::Line { lesson, .. }) => lesson.phrases.len(),
            Some(Study::Chords { lesson, .. }) => lesson.lines.len(),
            None => 0,
        }
    }

    /// The song's beat, one for all its parts: heard in the whole band when that was analysed,
    /// so the click is the same whichever part is on screen.
    fn song_pulse(&self) -> Option<&woodshed_core::types::BeatGrid> {
        [Part::Rhythm, Part::Lead, Part::Bass].iter().find_map(|&p| match &self.parts[idx(p)] {
            PartState::Ready(s) => s.tr().pulse.as_deref(),
            _ => None,
        })
    }

    fn grid_clicks(&self, from: f64, to: f64) -> (Vec<(f64, bool)>, Vec<(f64, bool)>) {
        let Some(tr) = self.study().map(|s| s.tr()) else { return (vec![], vec![]) };
        clicks_for(self.song_pulse().unwrap_or(&tr.grid), from, to)
    }

    fn play_region(&mut self, with_count: bool) {
        if self.out.is_none() {
            self.say("No audio output: choose one in Settings.");
            return;
        }
        let (from, to, _) = self.region();
        let (count, beats) = self.grid_clicks(from, to);
        self.cmd(Cmd::Metronome(self.metronome));
        self.cmd(Cmd::Play(PlaySpec {
            from,
            to,
            looped: self.looped && self.take.is_none(),
            speed: self.speed as f64,
            count_in: if with_count && (self.count_in || self.take.is_some()) { count } else { vec![] },
            beats,
        }));
    }

    fn stop(&mut self) {
        self.cmd(Cmd::Stop);
    }

    fn toggle_play(&mut self) {
        if self.playing() {
            self.stop();
            if self.take.is_some() {
                self.finish_take();
            }
        } else {
            self.show_neck = true;
            self.play_region(true);
        }
    }

    fn step(&mut self, d: i64) {
        let n = self.steps();
        if n == 0 {
            return;
        }
        let i = &mut self.sel[idx(self.part)];
        *i = (*i as i64 + d).clamp(0, n as i64 - 1) as usize;
        self.whole = false;
        if self.playing() {
            self.play_region(false);
        }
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
        self.push_sources(true);
    }

    fn bump_speed(&mut self, d: f32) {
        self.speed = ((self.speed + d) * 20.0).round() / 20.0;
        self.speed = self.speed.clamp(0.4, 1.0);
        if self.playing() {
            self.play_region(false);
        }
    }

    // ---------------------------------------------------------------- play along

    fn start_take(&mut self) {
        if self.calib.is_some() {
            return;
        }
        if self.study().is_none() {
            self.say("Wait for the analysis of this part to finish.");
            return;
        }
        if !self.open_input() {
            return;
        }
        let (from, to, _) = self.region();
        let (count, _) = self.grid_clicks(from, to);
        let take_start = count.first().map_or(from, |c| c.0);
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
            setup: TakeSetup { take_start, from, to, latency: self.latency_ms as f64 / 1000.0, speed: self.speed as f64 },
            part: self.part,
        });
        self.score = None;
        if !self.latency_measured && !self.nudged {
            self.nudged = true;
            self.say("Tip: measure your latency once (Settings, then Measure) so your timing is judged fairly.");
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
        let playing = self.playing();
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
            self.play_region(true);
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
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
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
        if pressed(Key::L) {
            self.looped = !self.looped;
        }
        if pressed(Key::W) {
            self.whole = !self.whole;
            if self.playing() {
                self.play_region(false);
            }
        }
        if pressed(Key::M) {
            self.metronome = !self.metronome;
            self.cmd(Cmd::Metronome(self.metronome));
        }
        if pressed(Key::C) {
            self.count_in = !self.count_in;
        }
        if pressed(Key::F) {
            self.hand_on = !self.hand_on;
            self.save_prefs();
        }
        if pressed(Key::V) {
            self.neck_view = self.neck_view.next();
            self.save_prefs();
        }
        if pressed(Key::H) {
            self.lefty = !self.lefty;
            self.save_prefs();
        }
        if pressed(Key::S) {
            self.motion_on = !self.motion_on;
            self.save_prefs();
        }
        if pressed(Key::R) {
            if self.take.is_some() {
                self.stop();
                self.finish_take();
            } else {
                self.start_take();
            }
        }
        if pressed(Key::Minus) || pressed(Key::OpenBracket) {
            self.bump_speed(-0.05);
        }
        if pressed(Key::Plus) || pressed(Key::Equals) || pressed(Key::CloseBracket) {
            self.bump_speed(0.05);
        }
        if pressed(Key::Escape) {
            self.stop();
            if self.take.take().is_some() {
                self.close_input();
            }
        }
        if pressed(Key::Questionmark) || pressed(Key::F1) {
            self.show_keys = !self.show_keys;
        }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::O)) {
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

fn fmt_time(t: f64) -> String {
    let t = t.max(0.0);
    format!("{}:{:04.1}", (t / 60.0) as u32, t % 60.0)
}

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
        let playing = self.playing();
        if let Some(t) = &mut self.take {
            if playing {
                t.seen_playing = true;
            } else if t.seen_playing {
                self.finish_take();
            } else if t.asked.elapsed() > Duration::from_secs(3) {
                let armed = t.armed;
                self.take = None;
                self.close_input();
                self.say(if armed {
                    "Playback did not start, so nothing was recorded. Check the sound output in Settings."
                } else {
                    "No sound is coming in from the input. Check the input in Settings, and on macOS allow microphone access."
                });
            }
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
                .frame(theme::bar(theme::PANEL).stroke(edge).inner_margin(egui::Margin::symmetric(18, 12)))
                .show(ui, |ui| self.transport(ui));
        }
        if self.track.is_some() {
            egui::Panel::left("steps")
                .frame(theme::bar(theme::PANEL).stroke(edge).inner_margin(egui::Margin::symmetric(10, 14)))
                .default_size(260.0)
                .resizable(true)
                .show(ui, |ui| self.step_list(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 28, right: 28, top: 22, bottom: 28 }).show(ui, |ui| {
                    // a readable line length on wide screens; set_max_width sets, it does not cap
                    ui.set_max_width(ui.available_width().min(1120.0));
                    if self.track.is_none() {
                        self.welcome(ui);
                    } else {
                        self.lesson(ui);
                    }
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
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 20.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 5.0, ACCENT);
            ui.label(theme::bold("Woodshed", 18.0));
            ui.add_space(12.0);
            if ui.button("Open track…").on_hover_text("Open an audio file (Ctrl/Cmd+O), or drop one on the window").clicked() {
                self.pick_file();
            }
            if self.loading {
                ui.spinner();
                ui.label(theme::meta("Opening…"));
            }
            if let Some(t) = &self.track {
                ui.add_space(4.0);
                ui.label(theme::meta(&t.title));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Settings").clicked() {
                    self.show_settings = true;
                    self.data_size = session::own_dirs().iter().map(|d| session::dir_size(d)).sum();
                    self.confirm_remove = false;
                }
                if ui.button("Shortcuts").on_hover_text("? or F1").clicked() {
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
        if self.track.is_some() {
            let tabs: Vec<(Part, String)> = PARTS
                .iter()
                .map(|&p| {
                    let state = match &self.parts[idx(p)] {
                        PartState::Ready(s) => match s.as_ref() {
                            Study::Line { tr, .. } => format!("{} notes", tr.notes.len()),
                            Study::Chords { tr, .. } => format!("{} chords", tr.chords.as_ref().map_or(0, |c| c.len())),
                        },
                        PartState::Running(_, f) => format!("decoding {:.0}%", f * 100.0),
                        PartState::Failed(_) => "failed".into(),
                        PartState::Waiting => {
                            if self.track.as_ref().is_some_and(|t| t.example.is_some()) {
                                "example".into()
                            } else {
                                "waiting".into()
                            }
                        }
                    };
                    (p, state)
                })
                .collect();
            ui.add_space(8.0);
            let mut pick = None;
            theme::group(ui, |ui| {
                for (p, state) in &tabs {
                    let k = idx(*p) + 1;
                    if theme::chip(ui, self.part == *p, &format!("{}   {state}", part_label(*p)))
                        .on_hover_text(format!("Study the {} (key {k})", part_label(*p).to_lowercase()))
                        .clicked()
                    {
                        pick = Some(*p);
                    }
                }
            });
            if let Some(p) = pick {
                self.set_part(p);
            }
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
                    .on_hover_text("Split the track into drums, bass, guitars, keys and vocals, on this computer (HTDemucs, 6 stems). Then each part is analysed from its own stem, and you can solo, mute or bring forward any of them.")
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
            ui.label(RichText::new("Open a song. Woodshed works out what the solo, the rhythm guitar and the bass play, then teaches it phrase by phrase: the notes, where they sit on the neck, why they work, and how to remember them. Loop it slower, hear your part brought forward, then play along and get a score.").size(15.5).color(theme::TEXT2));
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
                ui.colored_label(WARN, format!("No sound output: {e}. Choose one in Settings."));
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

    fn step_list(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        let i = idx(self.part);
        let mut pick = None;
        let scroll = std::mem::take(&mut self.scroll_to_sel);
        let second = self.second_voice(i);
        match &self.parts[i] {
            PartState::Ready(s) => match second.unwrap_or(s.as_ref()) {
                Study::Line { lesson, .. } => {
                    ui.label(theme::eyebrow(format!("Phrases · {}", lesson.phrases.len())));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (k, ph) in lesson.phrases.iter().enumerate() {
                            let sub = format!("{}  ·  {} notes", fmt_time(ph.t0), ph.note_idx.len());
                            let row = theme::list_row(
                                ui,
                                (!self.whole || self.playing()) && self.sel[i] == k,
                                &(k + 1).to_string(),
                                &ph.nickname,
                                &sub,
                                Some(ph.difficulty),
                            )
                            .on_hover_text(format!("Difficulty {}/5", ph.difficulty));
                            if scroll && self.sel[i] == k {
                                row.scroll_to_me(Some(Align::Center));
                            }
                            if row.clicked() {
                                pick = Some(k);
                            }
                        }
                    });
                }
                Study::Chords { lesson, .. } => {
                    ui.label(theme::eyebrow("Chart"));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (k, line) in lesson.lines.iter().enumerate() {
                            let chords: Vec<String> = line
                                .bars
                                .iter()
                                .filter_map(|&b| lesson.bars.get(b))
                                .map(|b| b.slots.iter().map(|s| s.chord.as_str()).collect::<Vec<_>>().join(" "))
                                .collect();
                            let sub = format!("{} bars", line.bars.len());
                            let row = theme::list_row(
                                ui,
                                (!self.whole || self.playing()) && self.sel[i] == k,
                                &line.label,
                                &chords.join("  |  "),
                                &sub,
                                None,
                            );
                            if scroll && self.sel[i] == k {
                                row.scroll_to_me(Some(Align::Center));
                            }
                            if row.clicked() {
                                pick = Some(k);
                            }
                        }
                    });
                }
            },
            PartState::Running(stage, f) => {
                ui.label(format!("Decoding the {}…", part_label(self.part).to_lowercase()));
                ui.add(egui::ProgressBar::new(*f as f32).text(stage.clone()));
            }
            PartState::Failed(e) => {
                ui.colored_label(ACCENT, e);
            }
            PartState::Waiting => {
                ui.label("This example has only one part. Try the other parts' examples with 1, 2 and 3.");
            }
        }
        if let Some(k) = pick {
            self.sel[i] = k;
            self.whole = false;
            if self.playing() {
                self.play_region(false);
            }
        }
    }

    fn lesson(&mut self, ui: &mut Ui) {
        let pos = self.pos();
        let i = idx(self.part);
        let sel = self.sel[i];
        let verdicts: HashMap<usize, Verdict> = match &self.score {
            Some((p, s)) if *p == self.part => s.notes.iter().map(|n| (n.idx, n.verdict)).collect(),
            _ => HashMap::new(),
        };
        let mut set_view = None;
        let mut set_labels = None;
        let mut set_shown = None;
        let mut sep_now = false;
        let mut ask = None;
        let pulse = self.song_pulse().cloned();
        let (neck_view, lefty, labels, motion_on, hand_on) = (self.neck_view, self.lefty, self.labels, self.motion_on, self.hand_on);
        let show_neck = std::mem::take(&mut self.show_neck);
        // strings move only while the music plays, in song time (so in slow motion when slowed)
        let now = pos.filter(|_| motion_on && self.playing());
        let second = self.second_voice(i);
        let PartState::Ready(study) = &self.parts[i] else {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.spinner();
                ui.label(format!("Working out the {}…", part_label(self.part).to_lowercase()));
            });
            return;
        };
        let study = second.unwrap_or(study.as_ref());
        let mut flip_story = false;
        if let Some(st) = &self.stories[i] {
            flip_story = song_card(ui, st, self.story_open);
            ui.add_space(14.0);
        }
        let mut pick_voice = None;
        if i == idx(Part::Lead)
            && !self.voices.is_empty()
            && let PartState::Ready(g1) = &self.parts[i]
        {
            pick_voice = voice_switch(ui, g1.tr(), &self.voices, self.voice, !self.sides.is_empty());
            ui.add_space(14.0);
        }
        match study {
            Study::Line { tr, lesson } => {
                let Some(ph) = lesson.phrases.get(sel) else {
                    ui.label("No phrases were found in this part.");
                    return;
                };
                // in a song that changes key, each phrase is taught in its own key
                let pkey = ph.key.as_ref().unwrap_or(&lesson.key);
                let key = woodshed_core::theory::tonic_name(pkey.tonic, pkey.quality);
                let before = sel.checked_sub(1).and_then(|k| lesson.phrases.get(k)).map(|p| p.key.as_ref().unwrap_or(&lesson.key));
                let moved = before.is_some_and(|b| (b.tonic, b.quality) != (pkey.tonic, pkey.quality));
                ui.label(
                    RichText::new(format!("Phrase {} of {}", sel + 1, lesson.phrases.len()).to_uppercase())
                        .family(theme::semibold())
                        .size(11.5)
                        .color(theme::ACCENT_INK),
                );
                ui.label(theme::h1(&ph.nickname));
                ui.label(theme::meta(format!(
                    "{} · {}{} · frets {}–{}",
                    ph.name,
                    ph.scale.name,
                    ph.position.box_name.as_ref().map_or(String::new(), |b| format!(" · {b}")),
                    ph.position.lo,
                    ph.position.hi
                )));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if moved {
                        ui.label(
                            RichText::new(format!("Key change → {key} {}", pkey.quality.as_str()))
                                .family(theme::semibold())
                                .color(theme::ACCENT_INK),
                        );
                    } else {
                        theme::tag(ui, format!("{key} {}", pkey.quality.as_str()));
                    }
                    theme::tag(ui, format!("Home scale: {}", pkey.home.name));
                    ask = theme::tag_menu(
                        ui,
                        tempo_tag(pulse.as_ref().unwrap_or(&lesson.grid)),
                        "The song's tempo. Press it if the click feels too fast or too slow.",
                        |ui| self.beat_menu(ui),
                    );
                    theme::tag(ui, lesson.tuning.name.clone());
                    theme::tag(ui, format!("Part difficulty {}/5", lesson.difficulty));
                });
                ui.add_space(14.0);
                if self.part == Part::Bass && !tr.settings.stem && self.track.as_ref().is_some_and(|t| t.example.is_none()) {
                    let busy = matches!(self.sep, Sep::Running(..) | Sep::Installing(..));
                    theme::card().stroke(egui::Stroke::new(1.0, WARN)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width(ui.available_width() - 190.0);
                                ui.label(theme::h2("Read from the full mix"));
                                ui.label(theme::meta(
                                    "Where the bass is quiet or stops, a low guitar or voice can slip into this line. Separate the stems for an accurate bass line: it is analysed again from the bass alone.",
                                ));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if busy {
                                    ui.spinner();
                                    ui.label(theme::meta("Separating…"));
                                } else if ui.add(theme::primary("Separate stems")).clicked() {
                                    sep_now = true;
                                }
                            });
                        });
                    });
                    ui.add_space(12.0);
                }
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(theme::eyebrow("Tab"));
                    draw::tab(ui, &tr.notes, &ph.note_idx, &lesson.tuning, ph.t0 - 0.1, ph.t1 + 0.2, pos, &verdicts);
                });
                ui.add_space(12.0);
                let neck = theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(theme::eyebrow("On the neck"));
                        ui.add_space(12.0);
                        neck_toolbar(ui, neck_view, (motion_on, hand_on), Some(labels), &mut set_view, &mut set_shown, &mut set_labels);
                    });
                    ui.add_space(4.0);
                    let dots = neck_dots(tr, lesson, sel, labels, pos);
                    let (mut lo, mut hi) = (ph.position.lo.max(1) - 1, ph.position.hi + 1);
                    let motion = now.map_or_else(Vec::new, |t| motion::for_notes(&tr.notes, t));
                    // the fretting hand: until the music plays, it holds the phrase's first note
                    let plan = hand::plan(&tr.notes, woodshed_core::fretboard::is_bass(&lesson.tuning));
                    for p in plan.iter().filter(|p| ph.note_idx.contains(&p.note)) {
                        (lo, hi) = (lo.min(p.hand), hi.max(p.hand + 3));
                    }
                    let hand = hand_on
                        .then(|| {
                            let start = plan.iter().find(|p| ph.note_idx.contains(&p.note)).map_or(ph.t0, |p| tr.notes[p.note].t);
                            hand::at(&tr.notes, &plan, lesson.tuning.strings.len(), pos.unwrap_or(start))
                        })
                        .flatten();
                    let extra = draw::NeckExtra { motion, muted: vec![], hand };
                    draw::neck(ui, &lesson.tuning, &dots, lo.max(1), hi.max(lo + 4), neck_view, lefty, &extra);
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(theme::eyebrow("Notes"));
                        for n in &ph.names {
                            ui.label(theme::bold(n, 15.0));
                        }
                        ui.add_space(20.0);
                        ui.label(theme::eyebrow("Degrees"));
                        for d in &ph.degrees {
                            ui.label(RichText::new(d).family(theme::semibold()).size(15.0).color(theme::ACCENT_INK));
                        }
                    });
                });
                if show_neck {
                    neck.response.scroll_to_me(None);
                }
                ui.add_space(12.0);
                let mnem: Vec<String> = ph.mnemonics.iter().map(|m| format!("{}: {}", m.label, m.text)).collect();
                two_columns(ui, &[("What is going on", &ph.insight)], &[("To remember it", &mnem), ("Drills", &ph.drills)]);
                if sel == 0 {
                    ui.add_space(12.0);
                    let groove: Vec<String> = lesson.groove.iter().map(|g| format!("{}: {}", g.name, g.about)).collect();
                    two_columns(ui, &[("The whole part", &lesson.overview)], &[("Groove", &groove)]);
                }
            }
            Study::Chords { tr, lesson } => {
                // the chord sounding now, big, and the next one
                let chords = tr.chords.as_deref().unwrap_or(&[]);
                let t = pos.unwrap_or_else(|| self.region().0 + 0.01);
                let real = |c: &woodshed_core::types::Chord| c.q != woodshed_core::types::ChordQuality::N;
                let sounding = chords.iter().position(|c| c.t <= t && t < c.t + c.d && real(c));
                // between chords (count-in, a rest) keep showing the one coming up, else the last one:
                // the neck must not vanish and make the page jump
                let now_k = sounding.or_else(|| chords.iter().position(|c| c.t >= t && real(c))).or_else(|| chords.iter().rposition(real));
                let now_chord = now_k.map(|k| &chords[k]);
                let name =
                    |c: &woodshed_core::types::Chord| woodshed_core::chordlesson::chord_label(c, lesson.key.tonic, lesson.key.quality);
                ui.label(theme::eyebrow(if pos.is_some() && sounding.is_none() { "Coming up" } else { "Now playing" }));
                ui.horizontal(|ui| {
                    let big = theme::bold(now_k.map_or("–".into(), |k| name(&chords[k])), 52.0);
                    ui.label(if sounding.is_some() || pos.is_none() { big } else { big.color(theme::TEXT3) });
                    if let Some(n) = now_k.and_then(|k| chords[k + 1..].iter().find(|c| c.q != woodshed_core::types::ChordQuality::N)) {
                        ui.add_space(10.0);
                        ui.label(RichText::new(format!("then  {}", name(n))).size(20.0).color(theme::TEXT3));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    theme::tag(ui, format!("Key {}", lesson.key.name));
                    theme::tag(ui, format!("Relative {}", lesson.relative.name));
                    ask = theme::tag_menu(
                        ui,
                        tempo_tag(pulse.as_ref().unwrap_or(&lesson.grid)),
                        "The song's tempo. Press it if the click feels too fast or too slow.",
                        |ui| self.beat_menu(ui),
                    );
                    theme::tag(ui, format!("Form {}", lesson.form));
                    theme::tag(ui, lesson.tuning.name.clone());
                });
                ui.add_space(14.0);
                // the shape to finger, and the strum crossing it
                let shape = now_chord
                    .and_then(|c| woodshed_core::chordshapes::chord_shape(c.root, c.q, &lesson.tuning))
                    .filter(|sh| sh.frets.len() == lesson.tuning.strings.len());
                if let (Some(sh), Some(c)) = (&shape, now_chord) {
                    let neck = theme::card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(theme::eyebrow(format!("{} shape", sh.form)));
                            ui.add_space(12.0);
                            neck_toolbar(ui, neck_view, (motion_on, hand_on), None, &mut set_view, &mut set_shown, &mut set_labels);
                        });
                        ui.add_space(4.0);
                        let dots: Vec<Dot> = sh
                            .frets
                            .iter()
                            .enumerate()
                            .filter_map(|(s, f)| {
                                let f = (*f)?;
                                let pc = (lesson.tuning.strings[s] + f).rem_euclid(12);
                                Some(Dot {
                                    s,
                                    f,
                                    // which finger: the hand shape is what a chord is learned by
                                    label: sh.fingers.get(s).copied().flatten().filter(|&k| k > 0).map_or(String::new(), |k| k.to_string()),
                                    kind: if pc == c.root.rem_euclid(12) { DotKind::Root } else { DotKind::Play },
                                    active: false,
                                })
                            })
                            .collect();
                        let fretted: Vec<i32> = sh.frets.iter().flatten().copied().filter(|&f| f > 0).collect();
                        let lo = fretted.iter().copied().min().unwrap_or(1).max(1);
                        let hi = fretted.iter().copied().max().unwrap_or(3);
                        let lo = if lo <= 2 { 1 } else { lo - 1 };
                        let strums = tr.strums.as_deref().unwrap_or(&[]);
                        let extra = draw::NeckExtra {
                            motion: now.map_or_else(Vec::new, |t| motion::for_strum(&sh.frets, strums, &lesson.grid, t)),
                            muted: (0..sh.frets.len()).filter(|&s| sh.frets[s].is_none()).collect(),
                            hand: if hand_on { hand::chord(&sh.frets, &sh.fingers) } else { None },
                        };
                        draw::neck(ui, &lesson.tuning, &dots, lo, hi.max(lo + 3), neck_view, lefty, &extra);
                    });
                    if show_neck {
                        neck.response.scroll_to_me(None);
                    }
                    ui.add_space(12.0);
                }
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(theme::eyebrow("Chart"));
                    ui.add_space(4.0);
                    egui::Grid::new("chart").spacing([6.0, 6.0]).show(ui, |ui| {
                        for (k, line) in lesson.lines.iter().enumerate() {
                            let here = (!self.whole || pos.is_some()) && k == sel;
                            ui.label(theme::bold(&line.label, 14.0).color(if here { theme::ACCENT_INK } else { theme::TEXT3 }));
                            for &b in &line.bars {
                                if let Some(bar) = lesson.bars.get(b) {
                                    let txt = bar.slots.iter().map(|s| s.chord.as_str()).collect::<Vec<_>>().join("  ");
                                    let on = pos.is_some_and(|p| p >= bar.t0 && p < bar.t1);
                                    let (fill, ink) = if on {
                                        (ACCENT, Color32::WHITE)
                                    } else if here {
                                        (theme::ACCENT_TINT, theme::TEXT)
                                    } else {
                                        (theme::RAISED, theme::TEXT2)
                                    };
                                    egui::Frame::new().fill(fill).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 6)).show(
                                        ui,
                                        |ui| {
                                            ui.set_min_width(54.0);
                                            ui.label(theme::bold(txt, 15.0).color(ink));
                                        },
                                    );
                                }
                            }
                            ui.end_row();
                        }
                    });
                });
                ui.add_space(12.0);
                let wide = ui.available_width() > 760.0;
                let left = |ui: &mut Ui| {
                    if let Some(s) = lesson.strum.first() {
                        theme::card().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(theme::eyebrow("Strum"));
                            ui.add_space(4.0);
                            // one cell per slot, stroke over count; sized to fit the card, and wrapping
                            // by the bar rather than spilling under the next column when it cannot
                            let n = s.slots.len().max(1) as f32;
                            let cell = (ui.available_width() / n).clamp(24.0, 40.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for (k, x) in s.slots.iter().enumerate() {
                                    let (t, col) = if x.is_empty() { ("·", theme::TEXT3) } else { (x.as_str(), theme::TEXT) };
                                    let count = s.count.get(k).map_or("", String::as_str);
                                    ui.allocate_ui_with_layout(egui::vec2(cell, 44.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                        ui.set_width(cell);
                                        ui.label(theme::bold(t, 20.0).color(col));
                                        ui.label(RichText::new(count).size(12.5).color(theme::TEXT3));
                                    });
                                }
                            });
                        });
                        ui.add_space(12.0);
                    }
                    let vocab: Vec<String> = lesson
                        .vocab
                        .iter()
                        .map(|c| format!("{}  {}  ·  {}  ·  {:.0}% of the time", c.name, c.numeral, c.role, c.share * 100.0))
                        .collect();
                    theme::list_card(ui, "The chords", &vocab);
                };
                let mnem: Vec<String> = lesson.mnemonics.iter().map(|m| format!("{}: {}", m.label, m.text)).collect();
                let right = |ui: &mut Ui| {
                    for (k, (t, items)) in [("What is going on", &lesson.overview), ("To remember it", &mnem), ("Drills", &lesson.drills)]
                        .into_iter()
                        .enumerate()
                    {
                        if k > 0 && !items.is_empty() {
                            ui.add_space(12.0);
                        }
                        theme::list_card(ui, t, items);
                    }
                };
                if wide {
                    ui.columns(2, |c| {
                        left(&mut c[0]);
                        right(&mut c[1]);
                    });
                } else {
                    left(ui);
                    ui.add_space(12.0);
                    right(ui);
                }
            }
        }
        if sep_now {
            self.start_separation();
        }
        if flip_story {
            self.story_open = !self.story_open;
        }
        match ask {
            Some(BeatAsk::Count(p)) => self.set_pace(p),
            Some(BeatAsk::Model) => self.want_beat(),
            None => {}
        }
        if let Some(v) = pick_voice {
            self.set_voice(v);
        }
        if let Some(v) = set_view {
            self.show_neck = true;
            self.neck_view = v;
            self.save_prefs();
        }
        if let Some(l) = set_labels {
            self.labels = l;
        }
        if let Some(shown) = set_shown {
            (self.motion_on, self.hand_on) = shown;
            self.save_prefs();
        }
    }

    fn transport(&mut self, ui: &mut Ui) {
        let playing = self.playing();
        let (from, to, label) = self.region();
        let pos = self.pos();
        let secs = self.track.as_ref().map_or(0.0, |t| t.secs());
        let segs = self.segments();
        let sel = (!self.whole).then(|| self.sel[idx(self.part)]);
        if let Some(k) = draw::timeline(ui, secs, &segs, sel, (from, to), pos) {
            let i = idx(self.part);
            self.sel[i] = k;
            self.whole = false;
            if playing {
                self.play_region(false);
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if theme::play_button(ui, playing, self.track.is_some())
                .on_hover_text(if playing { "Stop (Space)" } else { "Play (Space)" })
                .clicked()
            {
                self.toggle_play();
            }
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.set_width(150.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.add(egui::Label::new(theme::bold(&label, 14.0)).truncate());
                ui.label(
                    RichText::new(match pos {
                        Some(p) if p < from => "count-in…".to_string(),
                        Some(p) => format!("{} / {}", fmt_time(p - from), fmt_time(to - from)),
                        None => fmt_time(to - from),
                    })
                    .size(12.5)
                    .color(theme::TEXT3),
                );
            });
            theme::group(ui, |ui| {
                if theme::chip(ui, false, "◀").on_hover_text("Previous phrase (← or Page Up)").clicked() {
                    self.step(-1);
                }
                if theme::chip(ui, false, "▶").on_hover_text("Next phrase (→ or Page Down)").clicked() {
                    self.step(1);
                }
            });
            theme::group(ui, |ui| {
                if theme::chip(ui, self.looped, "Loop").on_hover_text("Play it again and again (L)").clicked() {
                    self.looped = !self.looped;
                }
                if theme::chip(ui, self.whole, "Whole track").on_hover_text("Play along from start to end (W)").clicked() {
                    self.whole = !self.whole;
                    if playing {
                        self.play_region(false);
                    }
                }
            });
            theme::group(ui, |ui| {
                if theme::chip(ui, false, "−").on_hover_text("Slower (−)").clicked() {
                    self.bump_speed(-0.05);
                }
                ui.menu_button(theme::bold(format!("{:.0}%", self.speed * 100.0), 14.5), |ui| {
                    for pct in [40, 50, 60, 70, 75, 80, 90, 100] {
                        if ui.selectable_label((self.speed * 100.0).round() as i32 == pct, format!("{pct}%")).clicked() {
                            self.bump_speed(pct as f32 / 100.0 - self.speed);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Speed. The pitch stays the same.");
                if theme::chip(ui, false, "+").on_hover_text("Faster (+)").clicked() {
                    self.bump_speed(0.05);
                }
            });
            theme::group(ui, |ui| {
                if theme::chip(ui, self.count_in, "Count-in").on_hover_text("One bar of clicks first (C)").clicked() {
                    self.count_in = !self.count_in;
                }
                if theme::chip(ui, self.metronome, "Click").on_hover_text("Metronome (M)").clicked() {
                    self.metronome = !self.metronome;
                    self.cmd(Cmd::Metronome(self.metronome));
                }
            });
            // short on the button (the transport is crowded); the menu gives the full names
            let sound = format!("Sound: {} ▾", self.mix_mode().map_or("Custom", |m| m.short()));
            ui.menu_button(sound, |ui| self.mixer(ui))
                .response
                .on_hover_text("What you hear: the original recording, your part brought forward, or the band without you");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let rec = if self.take.is_some() { "■  Stop take" } else { "●  Play along and score" };
                if ui
                    .add_enabled(self.study().is_some(), theme::secondary(rec).min_size(egui::vec2(0.0, 36.0)))
                    .on_hover_text("Plays the section once with a count-in while listening to you, then scores every note (R)")
                    .clicked()
                {
                    if self.take.is_some() {
                        self.stop();
                        self.finish_take();
                    } else {
                        self.start_take();
                    }
                }
            });
        });
        self.live_row(ui);
    }

    /// The preset the current levels match, if any.
    fn mix_mode(&self) -> Option<MixMode> {
        let stems = self.stems.is_some();
        [MixMode::Original, MixMode::Focus, MixMode::WithoutMe].into_iter().find(|m| m.mix(self.part, stems).is_some_and(|x| x == self.mix))
    }

    fn mixer(&mut self, ui: &mut Ui) {
        ui.set_min_width(340.0);
        let mut changed = false;
        let stems = self.stems.is_some();
        let now = self.mix_mode();
        for m in [MixMode::Original, MixMode::Focus, MixMode::WithoutMe] {
            let preset = m.mix(self.part, stems);
            let r = ui.add_enabled(
                preset.is_some(),
                egui::Button::selectable(now == Some(m), RichText::new(m.name()).strong()).min_size(egui::vec2(330.0, 0.0)),
            );
            let r = r.on_disabled_hover_text("Press Separate stems in the top bar first");
            ui.label(RichText::new(m.help(stems)).weak());
            if r.clicked()
                && let Some(x) = preset
            {
                self.mix = x;
                changed = true;
            }
            ui.add_space(2.0);
        }
        if self.track.as_ref().is_some_and(|t| t.example.is_some()) {
            ui.label(
                RichText::new("The example's recording is itself synthesised, so Original and Focus sound alike. Open a real song to hear the difference.")
                    .color(WARN),
            );
        }
        ui.add_space(4.0);
        ui.label(theme::eyebrow("Levels"));
        ui.separator();
        if stems {
            for (k, name) in STEMS.iter().enumerate() {
                let mine = k == stem_of(self.part);
                changed |= ui
                    .add(egui::Slider::new(&mut self.mix.stems[k], 0.0..=1.5).fixed_decimals(2).text(if mine {
                        format!("{name} (your part)")
                    } else {
                        name.to_string()
                    }))
                    .changed();
            }
        } else {
            changed |= ui.add(egui::Slider::new(&mut self.mix.track, 0.0..=1.2).fixed_decimals(2).text("Track")).changed();
            ui.label(RichText::new("Separate the stems to mix each instrument on its own.").weak());
        }
        let has_guide = self.guides[idx(self.part)].is_some();
        changed |= ui
            .add_enabled(has_guide, egui::Slider::new(&mut self.mix.guide, 0.0..=1.2).fixed_decimals(2).text("Synth guide"))
            .on_hover_text("The decoded part, played by a synth in time with the track")
            .changed();
        if changed {
            self.push_gains();
        }
    }

    fn live_row(&mut self, ui: &mut Ui) {
        if self.calib.is_some() || (self.input.is_none() && self.score.is_none() && !self.scoring) {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if self.input.is_some() {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(90.0, 8.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 3.0, ui.visuals().faint_bg_color);
                let mut lv = rect;
                lv.set_width(rect.width() * (self.level * 6.0).min(1.0));
                ui.painter().rect_filled(lv, 3.0, if self.level > 0.15 { ACCENT } else { GOOD });
                let live: Vec<f32> = self.live.iter().copied().collect();
                let heard = live::detect(&live, self.live_rate as f64);
                let expected = self.pos().and_then(|t| {
                    self.study()
                        .and_then(|s| s.tr().notes.iter().find(|n| t >= n.t && t < n.t + n.d.max(0.1)).map(|n| (n.p, n.string, n.fret)))
                });
                if let Some((p, s, f)) = expected {
                    let where_ = match (s, f) {
                        (Some(s), Some(f)) => format!(" (string {}, fret {f})", string_no(s, self.study())),
                        _ => String::new(),
                    };
                    ui.label(RichText::new(format!("Play {}{where_}", live::note_name(p))).size(16.0).strong());
                    if let Some(h) = heard {
                        let r = h.round() as i32;
                        let (txt, col) = if r == p {
                            ("✓", GOOD)
                        } else if (r - p) % 12 == 0 {
                            ("octave", WARN)
                        } else {
                            ("✗", ACCENT)
                        };
                        ui.label(RichText::new(format!("You: {} {txt}", live::note_name(r))).size(16.0).color(col));
                    }
                } else if let Some(h) = heard {
                    ui.label(RichText::new(format!("You: {}", live::note_name(h.round() as i32))).size(16.0));
                } else {
                    ui.label(RichText::new("Listening…").weak());
                }
            }
            if self.scoring {
                ui.spinner();
                ui.label("Scoring your take…");
            }
            if let Some((p, s)) = &self.score
                && *p == self.part
            {
                ui.separator();
                ui.label(RichText::new(format!("{} · {}", s.grade, s.score)).size(20.0).strong().color(if s.score >= 80 {
                    GOOD
                } else if s.score >= 50 {
                    WARN
                } else {
                    ACCENT
                }));
                ui.label(format!(
                    "{} of {} right · {} off time · {} wrong · {} missed · timing {:+.0} ms",
                    s.hits, s.expected, s.off_time, s.wrong, s.missed, s.timing_mean_ms
                ));
                ui.label(RichText::new(&s.tip).italics());
            }
        });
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
        egui::Window::new("Update").open(&mut upd).collapsible(false).resizable(false).show(ctx, |ui| self.update_window(ui));
        self.show_update = upd && self.update.is_some();
        let mut calib_open = self.show_calib;
        egui::Window::new("Measure your latency")
            .open(&mut calib_open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| self.calib_window(ui));
        if !calib_open {
            // closed with ×: stop any measurement under way
            self.cancel_calib();
        }
        // "Use" closes the window from inside, so both must still agree it is open
        self.show_calib &= calib_open;
        let mut keys = self.show_keys;
        egui::Window::new("Shortcuts").open(&mut keys).collapsible(false).resizable(false).show(ctx, |ui| {
            egui::Grid::new("keys").spacing([18.0, 6.0]).show(ui, |ui| {
                for (k, t) in [
                    ("Space", "Play or stop"),
                    ("← →  or  Page Up / Down", "Previous or next phrase (pedals send Page Up/Down)"),
                    ("−  +  or  [  ]", "Slower or faster, 5% at a time"),
                    ("1  2  3", "Solo, rhythm or bass"),
                    ("L", "Loop"),
                    ("W", "Whole track or the phrase"),
                    ("C", "Count-in"),
                    ("M", "Metronome click"),
                    ("V", "Neck: across, upright or player's eye"),
                    ("H", "Left-handed neck (mirrored)"),
                    ("S", "Moving strings on or off"),
                    ("F", "The fretting hand on or off"),
                    ("R", "Play along and score (again to stop)"),
                    ("Esc", "Stop"),
                    ("Ctrl/Cmd+O", "Open a track"),
                ] {
                    ui.label(RichText::new(k).monospace().strong());
                    ui.label(t);
                    ui.end_row();
                }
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
        ui.label(theme::h2("Sound"));
        let outs = audio_io::device_names(false);
        let cur = self.out.as_ref().map_or("none".to_string(), |o| format!("{} ({} Hz)", o.device, o.rate));
        let mut pick_out = None;
        egui::ComboBox::from_label("Output").selected_text(cur).show_ui(ui, |ui| {
            for n in outs {
                if ui.selectable_label(self.out_name.as_deref() == Some(n.as_str()), &n).clicked() {
                    pick_out = Some(n);
                }
            }
        });
        if let Some(n) = pick_out {
            self.out_name = Some(n);
            self.open_output();
            self.save_prefs();
        }
        let ins = audio_io::device_names(true);
        let cur = self.input.as_ref().map_or("opens when you play along".to_string(), |i| format!("{} ({} Hz)", i.device, i.rate));
        let mut pick_in = None;
        egui::ComboBox::from_label("Input (your instrument or microphone)").selected_text(cur).show_ui(ui, |ui| {
            for n in ins {
                if ui.selectable_label(self.in_name.as_deref() == Some(n.as_str()), &n).clicked() {
                    pick_in = Some(n);
                }
            }
        });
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
        ui.horizontal(|ui| {
            if ui.add(egui::Slider::new(&mut self.latency_ms, 0.0..=400.0).suffix(" ms").text("Latency")).changed() {
                self.latency_measured = false;
                self.save_prefs();
            }
            if ui.button("Measure…").on_hover_text("Plays 10 clicks and measures the delay of your setup").clicked() {
                self.show_calib = true;
                self.calib_result = None;
            }
        });
        ui.label(
            RichText::new(if self.latency_measured {
                "Measured on this setup. Measure again when you change the input, the output or the buffer size."
            } else {
                "Not measured yet: press Measure once, so your timing is judged against the song and not your sound card."
            })
            .weak(),
        );
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(4.0);
        ui.label(theme::h2("Your instrument"));
        if ui.checkbox(&mut self.lefty, "Left-handed").changed() {
            self.save_prefs();
        }
        ui.label(RichText::new("Mirrors every neck view, so the neck looks like the one in your hands. Shortcut: H.").weak());
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(4.0);
        ui.label(theme::h2("Privacy"));
        ui.label(
            "Tracks, takes and analyses never leave this computer. Woodshed goes online only to download a model after you agree, and to check for updates if you allow it.",
        );
        ui.add_space(10.0);
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(4.0);
        ui.label(theme::h2("Updates"));
        let mut auto = self.check_updates == Some(true);
        if ui
            .checkbox(&mut auto, "Check for a new version when Woodshed starts")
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
        ui.add_space(10.0);
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(4.0);
        ui.label(theme::h2("Your data"));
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
        ui.add_space(10.0);
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(4.0);
        ui.label(theme::h2("Licences"));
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

/// Cards in two columns when there is room, one under the other when not.
/// The solo's other lines: Guitar 2 of a twin-guitar harmony, and the left and right guitars when
/// two guitars panned apart play different parts. Which to study, and what was heard. Returns the
/// reader's pick (0 = the solo as heard).
fn voice_switch(ui: &mut Ui, g1: &Transcription, voices: &[(String, Box<Study>)], current: usize, sides: bool) -> Option<usize> {
    let mut pick = None;
    let twin = voices.iter().position(|v| v.0.starts_with("Guitar 2"));
    theme::card().stroke(egui::Stroke::new(1.0, theme::ACCENT_TINT)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::eyebrow("Two guitars"));
            ui.add_space(6.0);
            theme::group(ui, |ui| {
                let main = if twin.is_some() { "Guitar 1 · upper line" } else { "Both sides" };
                if theme::chip(ui, current == 0, main).clicked() {
                    pick = Some(0);
                }
                for (k, (label, _)) in voices.iter().enumerate() {
                    if theme::chip(ui, current == k + 1, label).clicked() {
                        pick = Some(k + 1);
                    }
                }
            });
        });
        ui.add_space(4.0);
        if let Some(t) = twin {
            let g2 = voices[t].1.tr();
            // how far apart they play, by the commonest interval between the lines
            let mut gaps: Vec<i32> =
                g2.notes.iter().filter_map(|n| g1.notes.iter().find(|m| (m.t - n.t).abs() < 0.01).map(|m| m.p - n.p)).collect();
            gaps.sort_unstable();
            let common = gaps.get(gaps.len() / 2).copied().unwrap_or(4);
            let apart = match common {
                3 | 4 => "a third",
                8 | 9 => "a sixth",
                _ => "an interval",
            };
            ui.label(RichText::new(format!(
                "A second guitar plays in harmony, {apart} below, in {} notes of this solo: the twin-lead sound. Learn either line; with a friend, play both.",
                g2.notes.len()
            )).color(theme::TEXT2));
        }
        if sides {
            ui.label(
                RichText::new(
                    "Two guitars play different parts, one in each speaker. Heard together they blur, so each side is also worked out on its own: pick the left or the right guitar to learn its part exactly.",
                )
                .color(theme::TEXT2),
            );
        }
    });
    pick
}

/// The song's chords: always one line (key and progression), and on request the plain-English
/// story, what this part does over it, and the theory for the curious. Returns true when the
/// reader asks to open or close it.
fn song_card(ui: &mut Ui, st: &woodshed_core::song::SongStory, open: bool) -> bool {
    let mut flip = false;
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::eyebrow("The song's chords"));
            ui.add_space(6.0);
            ui.label(theme::bold(&st.key, 16.0));
            ui.add_space(10.0);
            for (k, c) in st.chords.iter().enumerate() {
                if k > 0 {
                    ui.label(RichText::new("→").color(theme::TEXT3));
                }
                theme::tag(ui, c.clone());
            }
            if st.reps > 1 {
                ui.label(theme::meta(format!("× {}", st.reps)));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::chip(ui, open, if open { "Hide ▴" } else { "Explain ▾" })
                    .on_hover_text("What these chords do, in plain words")
                    .clicked()
                {
                    flip = true;
                }
            });
        });
        if !open {
            return;
        }
        ui.add_space(6.0);
        ui.label(RichText::new(&st.key_feel).color(theme::TEXT2));
        ui.label(&st.story);
        if let Some(k) = &st.known {
            ui.label(RichText::new(k).color(theme::TEXT2));
        }
        if let Some(c) = &st.caution {
            ui.add_space(4.0);
            ui.colored_label(WARN, c);
        }
        ui.add_space(8.0);
        ui.label(theme::eyebrow("Your job over these chords"));
        for j in &st.job {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("•").color(theme::ACCENT));
                ui.label(j);
            });
        }
        ui.add_space(4.0);
        egui::CollapsingHeader::new(RichText::new("The theory").color(theme::TEXT2)).id_salt("song-theory").show(ui, |ui| {
            for t in &st.theory {
                ui.label(RichText::new(t).color(theme::TEXT2));
            }
        });
    });
    flip
}

fn two_columns(ui: &mut Ui, left: &[(&str, &Vec<String>)], right: &[(&str, &Vec<String>)]) {
    let stack = |ui: &mut Ui, cards: &[(&str, &Vec<String>)]| {
        let mut first = true;
        for (t, items) in cards {
            if items.is_empty() {
                continue;
            }
            if !first {
                ui.add_space(12.0);
            }
            first = false;
            theme::list_card(ui, t, items);
        }
    };
    let any = |cards: &[(&str, &Vec<String>)]| cards.iter().any(|(_, v)| !v.is_empty());
    if !any(left) || !any(right) {
        stack(ui, left);
        stack(ui, right);
    } else if ui.available_width() > 760.0 {
        ui.columns(2, |c| {
            stack(&mut c[0], left);
            stack(&mut c[1], right);
        });
    } else {
        stack(ui, left);
        ui.add_space(12.0);
        stack(ui, right);
    }
}

/// View, moving strings, the hand and (for single notes) labels, as chip groups.
fn neck_toolbar(
    ui: &mut Ui,
    view: draw::NeckView,
    (motion_on, hand_on): (bool, bool),
    labels: Option<Labels>,
    set_view: &mut Option<draw::NeckView>,
    set_shown: &mut Option<(bool, bool)>,
    set_labels: &mut Option<Labels>,
) {
    theme::group(ui, |ui| {
        use draw::NeckView::*;
        for (v, label, help) in [
            (Across, "Across", "Flat, nut on the left, like the tab (V)"),
            (Upright, "Upright", "Standing up, nut at the top: the guitar held up in front of you, as in chord charts (V)"),
            (Player, "Player's eye", "The neck as you see it looking down at your guitar (V)"),
        ] {
            if theme::chip(ui, view == v, label).on_hover_text(help).clicked() {
                *set_view = Some(v);
            }
        }
    });
    theme::group(ui, |ui| {
        if theme::chip(ui, motion_on, if motion_on { "✓ Moving strings" } else { "Moving strings" })
            .on_hover_text("While it plays, the strings ring, bend, slide, get tapped and strummed the way the part is played (S)")
            .clicked()
        {
            *set_shown = Some((!motion_on, hand_on));
        }
        if theme::chip(ui, hand_on, if hand_on { "✓ Hand" } else { "Hand" })
            .on_hover_text("The fretting hand: where it sits, and which finger plays each note. Hide it to read the labels underneath (F)")
            .clicked()
        {
            *set_shown = Some((motion_on, !hand_on));
        }
    });
    if let Some(l) = labels {
        theme::group(ui, |ui| {
            if theme::chip(ui, l == Labels::Degrees, "Degrees").clicked() {
                *set_labels = Some(Labels::Degrees);
            }
            if theme::chip(ui, l == Labels::Names, "Note names").clicked() {
                *set_labels = Some(Labels::Names);
            }
        });
    }
}

fn neck_dots(tr: &Transcription, lesson: &woodshed_core::lesson::Lesson, sel: usize, labels: Labels, pos: Option<f64>) -> Vec<Dot> {
    let Some(ph) = lesson.phrases.get(sel) else { return vec![] };
    let t = &lesson.tuning;
    let key = ph.key.as_ref().unwrap_or(&lesson.key);
    let tonic = key.tonic as i32;
    let lyd = key.home.id == "lydian";
    let mut seen: HashMap<(usize, i32), Dot> = HashMap::new();
    for (k, &i) in ph.note_idx.iter().enumerate() {
        let n = &tr.notes[i];
        let (Some(s), Some(f)) = (n.string, n.fret) else { continue };
        let active = pos.is_some_and(|p| p >= n.t && p < n.t + n.d.max(0.08));
        if let Some(d) = seen.get_mut(&(s, f)) {
            d.active |= active;
            continue;
        }
        let label = match labels {
            Labels::Degrees => ph.degrees.get(k).cloned().unwrap_or_default(),
            Labels::Names => ph.names.get(k).cloned().unwrap_or_default(),
        };
        let root = n.p.rem_euclid(12) == tonic;
        seen.insert((s, f), Dot { s, f, label, kind: if root { DotKind::Root } else { DotKind::Play }, active });
    }
    let steps: Vec<i32> = scale_by_id(&ph.scale.id).steps.iter().map(|x| (ph.scale.root as i32 + x).rem_euclid(12)).collect();
    let (lo, hi) = (ph.position.lo, ph.position.hi);
    for (s, open) in t.strings.iter().enumerate() {
        for f in (lo - 1).max(0)..=(hi + 1) {
            let p = open + f;
            let q = p.rem_euclid(12);
            if !steps.contains(&q) || seen.contains_key(&(s, f)) || (f == 0 && lo > 2) {
                continue;
            }
            let label = match labels {
                Labels::Degrees => DEG[(q - tonic).rem_euclid(12) as usize].replace("♭5", if lyd { "♯4" } else { "♭5" }),
                Labels::Names => spell(p as f64, key.tonic, key.quality, false, lyd),
            };
            seen.insert((s, f), Dot { s, f, label, kind: if q == tonic { DotKind::GhostRoot } else { DotKind::Ghost }, active: false });
        }
    }
    seen.into_values().collect()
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

/// The count-in and the metronome for a region. Both are the song's own beats: the count-in
/// runs the grid backwards from the first beat of the region, so it leads into the music in
/// time wherever the phrase happens to start, and its accents are the real bar lines.
fn clicks_for(g: &woodshed_core::types::BeatGrid, from: f64, to: f64) -> (Clicks, Clicks) {
    let bpb = if g.beats_per_bar == 0 { 4 } else { g.beats_per_bar } as i64;
    let accent = |k: i64| (k - g.downbeat as i64).rem_euclid(bpb) == 0;
    let first = g.beats.iter().position(|&t| t >= from - 0.01);
    // the tempo where the region starts, not the song's average
    let near = first.unwrap_or(g.beats.len());
    let (a, b) = (near.saturating_sub(4), (near + 4).min(g.beats.len().saturating_sub(1)));
    let period = if b > a { (g.beats[b] - g.beats[a]) / (b - a) as f64 } else { 60.0 / g.bpm.max(30.0) };
    let (k0, t0) = first.map_or((0, from), |k| (k as i64, g.beats[k]));
    let count = (1..=bpb).rev().map(|i| (t0 - i as f64 * period, accent(k0 - i))).collect();
    let beats =
        (g.beats.iter().enumerate()).filter(|&(_, &t)| t >= from - 0.01 && t < to).map(|(k, &t)| (t.max(from), accent(k as i64))).collect();
    (count, beats)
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
        let (count, beats) = clicks_for(&g, 5.98, 8.0);
        assert_eq!(count.len(), 4);
        let all: Vec<(f64, bool)> = count.into_iter().chain(beats).collect();
        for w in all.windows(2) {
            assert!((w[1].0 - w[0].0 - 0.5).abs() < 1e-9, "one steady pulse: {all:?}");
        }
        // beats 2, 6, 10, 14 are bar lines: 1.1, 3.1, 5.1, 7.1 s
        assert!(all.iter().all(|&(t, acc)| acc == (((t - 1.1) / 2.0 - ((t - 1.1) / 2.0).round()).abs() < 1e-6)), "{all:?}");
    }
}
