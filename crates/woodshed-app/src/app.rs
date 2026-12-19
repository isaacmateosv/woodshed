//! The window: pick a part, learn it phrase by phrase, loop it slower, hear it brought forward,
//! then play along and get scored. Everything runs on this computer.
use crate::audio_io::{self, Input, Output};
use crate::calib::{self, Measured};
use crate::draw::{self, ACCENT, Dot, DotKind, GOOD, WARN};
use crate::engine::{Cmd, PlaySpec, Source, Sources};
use crate::live;
use crate::session::{self, Msg, PARTS, STEMS, Study, Track, Tx, part_label, stem_of};
use crate::update::{self, Update};
use eframe::egui::{self, Align, Color32, Key, Layout, RichText, Ui};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use woodshed_core::score::{Score, TakeSetup, Verdict};
use woodshed_core::theory::{scale_by_id, spell};
use woodshed_core::types::{Part, Transcription};

enum PartState {
    Waiting,
    Running(String, f64),
    Ready(Box<Study>),
    Failed(String),
}

enum Sep {
    Idle,
    Asking(Vec<(String, u64, String, String)>),
    Installing(String, u64, u64),
    Running(usize, usize),
    Failed(String),
}

#[derive(Clone, Copy)]
struct Mix {
    stems: [f32; 4],
    track: f32,
    guide: f32,
}

impl Mix {
    const ORIGINAL: Mix = Mix { stems: [1.0; 4], track: 1.0, guide: 0.0 };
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
    sel: [usize; 3],
    whole: bool,
    looped: bool,
    speed: f32,
    count_in: bool,
    metronome: bool,
    mix: Mix,
    player_view: bool,
    labels: Labels,
    take: Option<Take>,
    live: VecDeque<f32>,
    live_rate: u32,
    level: f32,
    scoring: bool,
    score: Option<(Part, Score)>,
    latency_ms: f32,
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
        install_fonts(&cc.egui_ctx);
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
            sel: [0; 3],
            whole: false,
            looped: true,
            speed: 0.75,
            count_in: true,
            metronome: false,
            mix: Mix::ORIGINAL,
            player_view: false,
            labels: Labels::Degrees,
            take: None,
            live: VecDeque::new(),
            live_rate: 48_000,
            level: 0.0,
            scoring: false,
            score: None,
            latency_ms: 0.0,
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
        self.player_view = b("playerView").unwrap_or(false);
        self.count_in = b("countIn").unwrap_or(true);
        self.metronome = b("metronome").unwrap_or(false);
        self.out_name = v.get("output").and_then(|x| x.as_str()).map(str::to_string);
        self.in_name = v.get("input").and_then(|x| x.as_str()).map(str::to_string);
    }

    fn save_prefs(&self) {
        let Some(p) = prefs_path() else { return };
        let v = serde_json::json!({
            "speed": self.speed, "latencyMs": self.latency_ms, "latencyMeasured": self.latency_measured, "checkUpdates": self.check_updates, "playerView": self.player_view,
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

    fn study(&self) -> Option<&Study> {
        match &self.parts[idx(self.part)] {
            PartState::Ready(s) => Some(s),
            _ => None,
        }
    }

    // ---------------------------------------------------------------- opening and analysing

    fn open_track(&mut self, t: Track) {
        self.stop();
        self.parts = [PartState::Waiting, PartState::Waiting, PartState::Waiting];
        self.guides = [None, None, None];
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

    fn analyse_all(&mut self) {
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
                    Ok(s) => {
                        if let Some(t) = &self.track {
                            session::render_guide(p, s.tr(), t.secs(), self.tx.clone(), self.wake.clone());
                        }
                        PartState::Ready(Box::new(s))
                    }
                    Err(e) => PartState::Failed(format!("{e:#}")),
                };
            }
            Msg::Guide(p, g) => {
                self.guides[idx(p)] = Some(g);
                if p == self.part {
                    self.push_sources(true);
                }
            }
            Msg::Install(what, got, total) => self.sep = Sep::Installing(what, got, total),
            Msg::Installed(Ok(())) => {
                if let Some(t) = &self.track {
                    self.sep = Sep::Running(0, 1);
                    session::separate(t, self.tx.clone(), self.wake.clone());
                }
            }
            Msg::Installed(Err(e)) | Msg::Separated(Err(e)) => self.sep = Sep::Failed(format!("{e:#}")),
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

    fn grid_clicks(&self, from: f64, to: f64) -> (Vec<(f64, bool)>, Vec<(f64, bool)>) {
        let Some(tr) = self.study().map(|s| s.tr()) else { return (vec![], vec![]) };
        let g = &tr.grid;
        let bpb = if g.beats_per_bar == 0 { 4 } else { g.beats_per_bar };
        let period = 60.0 / g.bpm.max(30.0);
        let count = (0..bpb).map(|i| (from - (bpb - i) as f64 * period, i == 0)).collect();
        let beats = g
            .beats
            .iter()
            .enumerate()
            .filter(|(_, t)| **t >= from - 0.01 && **t < to)
            .map(|(k, &t)| (t, (k as i64 - g.downbeat as i64).rem_euclid(bpb as i64) == 0))
            .collect();
        (count, beats)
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
        let Some(PartState::Ready(s)) = self.parts.get(idx(t.part)) else { return };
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
        if pressed(Key::V) {
            self.player_view = !self.player_view;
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
        let mut s = [0.4; 4];
        s[stem_of(part)] = 1.15;
        Mix { stems: s, track: 1.0, guide: 0.0 }
    } else {
        Mix { stems: [1.0; 4], track: 1.0, guide: 0.55 }
    }
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("dejavu".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/DejaVuSans.ttf"))));
    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.entry(fam).or_default().push("dejavu".into());
    }
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        s.visuals.selection.bg_fill = ACCENT;
        s.visuals.hyperlink_color = ACCENT;
    });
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
        egui::Panel::top("top").show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("transport").show(ui, |ui| self.transport(ui));
        if self.track.is_some() {
            egui::Panel::left("steps").default_size(250.0).resizable(true).show(ui, |ui| self.step_list(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                if self.track.is_none() {
                    self.welcome(ui);
                } else {
                    self.lesson(ui);
                }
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
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.heading(RichText::new("Woodshed").strong());
            ui.separator();
            if ui.button("Open track…").on_hover_text("Open an audio file (Ctrl/Cmd+O), or drop one on the window").clicked() {
                self.pick_file();
            }
            if self.loading {
                ui.spinner();
                ui.label("Opening…");
            }
            if let Some(t) = &self.track {
                ui.label(RichText::new(&t.title).strong());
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
                        .add(egui::Button::new(format!("Update to {}", u.version)).fill(ACCENT))
                        .on_hover_text("A new version of Woodshed is out")
                        .clicked()
                {
                    self.show_update = true;
                }
                self.stem_button(ui);
            });
        });
        if self.track.is_some() {
            ui.horizontal(|ui| {
                for p in PARTS {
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
                    let k = idx(p) + 1;
                    let text = RichText::new(format!("{}  ·  {state}", part_label(p))).size(15.0);
                    if ui
                        .selectable_label(self.part == p, text)
                        .on_hover_text(format!("Study the {} (key {k})", part_label(p).to_lowercase()))
                        .clicked()
                    {
                        self.set_part(p);
                    }
                }
            });
        }
        ui.add_space(2.0);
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
                ui.label(RichText::new("Stems ready").color(GOOD));
            }
            _ => {
                if ui
                    .button("Separate stems")
                    .on_hover_text("Split the track into drums, bass, guitars and keys, and vocals, on this computer (HTDemucs). Then each part is analysed from its own stem, and you can solo, mute or bring forward any of them.")
                    .clicked()
                {
                    match session::missing_downloads() {
                        Ok(v) if v.is_empty() => {
                            self.sep = Sep::Running(0, 1);
                            session::separate(t, self.tx.clone(), self.wake.clone());
                        }
                        Ok(v) => self.sep = Sep::Asking(v),
                        Err(e) => self.sep = Sep::Failed(format!("{e:#}")),
                    }
                }
            }
        }
    }

    fn welcome(&mut self, ui: &mut Ui) {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(620.0);
            ui.heading(RichText::new("Learn a part from a recording").size(28.0));
            ui.add_space(8.0);
            ui.label("Open a song. Woodshed works out what the solo, the rhythm guitar and the bass play, then teaches it phrase by phrase: the notes, where they sit on the neck, why they work, and how to remember them. Loop it slower, hear your part brought forward, then play along and get a score.");
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new("Open a track…").size(17.0)).fill(ACCENT)).clicked() {
                    self.pick_file();
                }
                if ui.button(RichText::new("Try the example").size(17.0)).on_hover_text("Original music written for Woodshed").clicked() {
                    self.try_example(Part::Lead);
                }
            });
            ui.add_space(16.0);
            ui.label(RichText::new("WAV, FLAC, MP3, AAC/M4A, ALAC and Ogg. Everything stays on this computer: nothing is uploaded.").weak());
            if let Some(e) = &self.out_err {
                ui.add_space(12.0);
                ui.colored_label(WARN, format!("No sound output: {e}. Choose one in Settings."));
            }
            if self.check_updates.is_none() {
                ui.add_space(24.0);
                ui.group(|ui| {
                    ui.label(RichText::new("Tell you when a new version is out?").strong());
                    ui.label(RichText::new("When Woodshed starts, it asks GitHub for the latest version number. Nothing about you or your music is sent. You can change this in Settings.").weak());
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new("Yes, check for updates").fill(ACCENT)).clicked() {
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
        match &self.parts[i] {
            PartState::Ready(s) => match s.as_ref() {
                Study::Line { lesson, .. } => {
                    ui.label(RichText::new("Phrases").strong());
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (k, ph) in lesson.phrases.iter().enumerate() {
                            let dots = "●".repeat(ph.difficulty as usize) + &"○".repeat(5usize.saturating_sub(ph.difficulty as usize));
                            let text = format!("{}  {}\n{}  ·  {}", k + 1, ph.nickname, fmt_time(ph.t0), dots);
                            if ui.selectable_label(!self.whole && self.sel[i] == k, text).clicked() {
                                pick = Some(k);
                            }
                        }
                    });
                }
                Study::Chords { lesson, .. } => {
                    ui.label(RichText::new("Chart").strong());
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (k, line) in lesson.lines.iter().enumerate() {
                            let chords: Vec<String> = line
                                .bars
                                .iter()
                                .filter_map(|&b| lesson.bars.get(b))
                                .map(|b| b.slots.iter().map(|s| s.chord.as_str()).collect::<Vec<_>>().join(" "))
                                .collect();
                            let text = format!("{}  {}", line.label, chords.join(" | "));
                            if ui.selectable_label(!self.whole && self.sel[i] == k, text).clicked() {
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
        let (player_view, labels) = (self.player_view, self.labels);
        let PartState::Ready(study) = &self.parts[i] else {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.spinner();
                ui.label(format!("Working out the {}…", part_label(self.part).to_lowercase()));
            });
            return;
        };
        match study.as_ref() {
            Study::Line { tr, lesson } => {
                let key = woodshed_core::theory::tonic_name(lesson.key.tonic, lesson.key.quality);
                ui.label(
                    RichText::new(format!(
                        "{key} {} · home scale {} · {:.0} BPM · {} · difficulty {}/5",
                        lesson.key.quality.as_str(),
                        lesson.key.home.name,
                        lesson.grid.bpm,
                        lesson.tuning.name,
                        lesson.difficulty
                    ))
                    .weak(),
                );
                let Some(ph) = lesson.phrases.get(sel) else {
                    ui.label("No phrases were found in this part.");
                    return;
                };
                ui.add_space(4.0);
                ui.label(RichText::new(format!("Phrase {} of {}", sel + 1, lesson.phrases.len())).color(ACCENT).strong());
                ui.label(RichText::new(&ph.nickname).size(30.0).strong());
                ui.label(format!(
                    "{} · {}{} · frets {}–{}",
                    ph.name,
                    ph.scale.name,
                    ph.position.box_name.as_ref().map_or(String::new(), |b| format!(" · {b}")),
                    ph.position.lo,
                    ph.position.hi
                ));
                ui.add_space(8.0);
                draw::tab(ui, &tr.notes, &ph.note_idx, &lesson.tuning, ph.t0 - 0.1, ph.t1 + 0.2, pos, &verdicts);
                ui.horizontal(|ui| {
                    ui.label("Neck:");
                    if ui.selectable_label(!player_view, "Diagram").clicked() {
                        set_view = Some(false);
                    }
                    if ui
                        .selectable_label(player_view, "Player's eye")
                        .on_hover_text("The neck as you see it looking down at your guitar (V)")
                        .clicked()
                    {
                        set_view = Some(true);
                    }
                    ui.separator();
                    ui.label("Labels:");
                    if ui.selectable_label(labels == Labels::Degrees, "Degrees").clicked() {
                        set_labels = Some(Labels::Degrees);
                    }
                    if ui.selectable_label(labels == Labels::Names, "Note names").clicked() {
                        set_labels = Some(Labels::Names);
                    }
                });
                let dots = neck_dots(tr, lesson, sel, labels, pos);
                let (lo, hi) = (ph.position.lo.max(1) - 1, ph.position.hi + 1);
                draw::neck(ui, &lesson.tuning, &dots, lo.max(1), hi.max(lo + 4), player_view);
                ui.add_space(6.0);
                ui.label(format!("Notes:    {}", ph.names.join("  ")));
                ui.label(format!("Degrees:  {}", ph.degrees.join("  ")));
                section(ui, "What is going on", &ph.insight);
                if !ph.mnemonics.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new("To remember it").strong());
                    for m in &ph.mnemonics {
                        ui.label(format!("✎ {}: {}", m.label, m.text));
                    }
                }
                section(ui, "Drills", &ph.drills);
                if sel == 0 {
                    section(ui, "The whole part", &lesson.overview);
                    if let Some(g) = &lesson.groove {
                        ui.add_space(8.0);
                        ui.label(RichText::new(format!("Groove: {}", g.name)).strong());
                        ui.label(&g.about);
                    }
                }
            }
            Study::Chords { tr, lesson } => {
                ui.label(
                    RichText::new(format!(
                        "Key {} (relative {}) · {:.0} BPM · form {} · {}",
                        lesson.key.name, lesson.relative.name, lesson.grid.bpm, lesson.form, lesson.tuning.name
                    ))
                    .weak(),
                );
                ui.add_space(6.0);
                // the chord sounding now, big, and the next one
                let chords = tr.chords.as_deref().unwrap_or(&[]);
                let t = pos.unwrap_or_else(|| self.region().0 + 0.01);
                let now = chords.iter().position(|c| c.t <= t && t < c.t + c.d && c.q != woodshed_core::types::ChordQuality::N);
                let name =
                    |c: &woodshed_core::types::Chord| woodshed_core::chordlesson::chord_label(c, lesson.key.tonic, lesson.key.quality);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(now.map_or("–".into(), |k| name(&chords[k]))).size(44.0).strong());
                    if let Some(n) = now.and_then(|k| chords[k + 1..].iter().find(|c| c.q != woodshed_core::types::ChordQuality::N)) {
                        ui.label(RichText::new(format!("next  {}", name(n))).size(20.0).weak());
                    }
                });
                ui.add_space(6.0);
                egui::Grid::new("chart").striped(true).spacing([14.0, 6.0]).show(ui, |ui| {
                    for (k, line) in lesson.lines.iter().enumerate() {
                        let here = !self.whole && k == sel;
                        ui.label(RichText::new(&line.label).strong().color(if here { ACCENT } else { ui.visuals().text_color() }));
                        for &b in &line.bars {
                            if let Some(bar) = lesson.bars.get(b) {
                                let txt = bar.slots.iter().map(|s| s.chord.as_str()).collect::<Vec<_>>().join(" ");
                                let on = pos.is_some_and(|p| p >= bar.t0 && p < bar.t1);
                                ui.label(if on {
                                    RichText::new(txt).color(Color32::WHITE).background_color(ACCENT)
                                } else {
                                    RichText::new(txt)
                                });
                            }
                        }
                        ui.end_row();
                    }
                });
                if let Some(s) = lesson.strum.first() {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Strum").strong());
                    ui.label(
                        RichText::new(s.slots.iter().map(|x| if x.is_empty() { "·" } else { x.as_str() }).collect::<Vec<_>>().join("  "))
                            .monospace()
                            .size(18.0),
                    );
                    ui.label(RichText::new(s.count.join("  ")).monospace().weak());
                }
                ui.add_space(8.0);
                ui.label(RichText::new("The chords").strong());
                for c in &lesson.vocab {
                    ui.label(format!("{}  {}  ·  {}  ·  {:.0}% of the time", c.name, c.numeral, c.role, c.share * 100.0));
                }
                section(ui, "What is going on", &lesson.overview);
                if !lesson.mnemonics.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new("To remember it").strong());
                    for m in &lesson.mnemonics {
                        ui.label(format!("✎ {}: {}", m.label, m.text));
                    }
                }
                section(ui, "Drills", &lesson.drills);
            }
        }
        if let Some(v) = set_view {
            self.player_view = v;
        }
        if let Some(l) = set_labels {
            self.labels = l;
        }
    }

    fn transport(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        let playing = self.playing();
        let (from, to, label) = self.region();
        let pos = self.pos();
        if let Some(p) = pos {
            draw::progress(ui, ((p - from) / (to - from).max(0.01)) as f32);
        } else {
            draw::progress(ui, 0.0);
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let play = if playing { "■ Stop" } else { "▶ Play" };
            if ui
                .add_enabled(
                    self.track.is_some(),
                    egui::Button::new(RichText::new(play).size(17.0).strong()).fill(ACCENT).min_size(egui::vec2(96.0, 34.0)),
                )
                .on_hover_text("Space")
                .clicked()
            {
                self.toggle_play();
            }
            ui.vertical(|ui| {
                ui.label(RichText::new(&label).strong());
                ui.label(
                    RichText::new(match pos {
                        Some(p) if p < from => "count-in…".to_string(),
                        Some(p) => format!("{} / {}", fmt_time(p - from), fmt_time(to - from)),
                        None => fmt_time(to - from),
                    })
                    .weak(),
                );
            });
            ui.separator();
            if ui.button("◀ Prev").on_hover_text("Previous phrase (← or Page Up)").clicked() {
                self.step(-1);
            }
            if ui.button("Next ▶").on_hover_text("Next phrase (→ or Page Down)").clicked() {
                self.step(1);
            }
            ui.toggle_value(&mut self.looped, "Loop").on_hover_text("L");
            let mut whole = self.whole;
            if ui.toggle_value(&mut whole, "Whole track").on_hover_text("Play along from start to end (W)").changed() {
                self.whole = whole;
                if playing {
                    self.play_region(false);
                }
            }
            ui.separator();
            if ui.button("−").on_hover_text("Slower (−)").clicked() {
                self.bump_speed(-0.05);
            }
            ui.label(RichText::new(format!("{:.0}%", self.speed * 100.0)).strong().size(16.0));
            if ui.button("+").on_hover_text("Faster (+)").clicked() {
                self.bump_speed(0.05);
            }
            ui.separator();
            ui.toggle_value(&mut self.count_in, "Count-in").on_hover_text("One bar of clicks first (C)");
            if ui.toggle_value(&mut self.metronome, "Click").on_hover_text("Metronome (M)").changed() {
                self.cmd(Cmd::Metronome(self.metronome));
            }
            ui.separator();
            ui.menu_button("Mix", |ui| self.mixer(ui));
            ui.separator();
            let rec = if self.take.is_some() { "■ Stop take" } else { "● Play along and score" };
            if ui
                .add_enabled(self.study().is_some(), egui::Button::new(RichText::new(rec).strong()))
                .on_hover_text("Plays the section once with a count-in while recording you, then scores every note (R)")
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
        self.live_row(ui);
        ui.add_space(4.0);
    }

    fn mixer(&mut self, ui: &mut Ui) {
        ui.set_min_width(320.0);
        let mut changed = false;
        let stems = self.stems.is_some();
        ui.horizontal(|ui| {
            if ui.button("Original").clicked() {
                self.mix = Mix::ORIGINAL;
                changed = true;
            }
            if ui
                .button("Focus")
                .on_hover_text(if stems { "Your part forward, the band behind it" } else { "The synth doubles your part over the track" })
                .clicked()
            {
                self.mix = focus_mix(self.part, stems);
                changed = true;
            }
            if ui
                .add_enabled(stems, egui::Button::new("Play along"))
                .on_hover_text("Your part muted: the band without you")
                .on_disabled_hover_text("Separate the stems first")
                .clicked()
            {
                let mut s = [1.0; 4];
                s[stem_of(self.part)] = 0.0;
                self.mix = Mix { stems: s, track: 1.0, guide: 0.0 };
                changed = true;
            }
        });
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
        if let Sep::Asking(items) = &self.sep {
            let items = items.clone();
            let mut answer = None;
            egui::Modal::new(egui::Id::unique("consent")).show(ctx, |ui| {
                ui.set_max_width(560.0);
                ui.heading("Download the separator?");
                ui.label("Stem separation runs on this computer. It needs these files once:");
                for (file, bytes, url, what) in &items {
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("{file} · {:.0} MB", *bytes as f64 / 1e6)).strong());
                    ui.label(what);
                    ui.label(RichText::new(url).weak().small());
                }
                ui.add_space(8.0);
                ui.label("Each file is checked against a pinned SHA-256 before use. Nothing about you or your music is sent.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new("Download and separate").fill(ACCENT)).clicked() {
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
                    session::install(self.tx.clone(), self.wake.clone());
                }
                Some(false) => self.sep = Sep::Idle,
                None => {}
            }
        }
        if let Sep::Failed(e) = &self.sep {
            let e = e.clone();
            let mut close = false;
            egui::Modal::new(egui::Id::unique("sepfail")).show(ctx, |ui| {
                ui.heading("Separation did not work");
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
        egui::Window::new("Settings").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| self.settings(ui));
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
                    ("V", "Neck: diagram or player's eye"),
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
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Sound").strong());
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
        ui.label(RichText::new("Privacy").strong());
        ui.label(
            "Tracks, takes and analyses never leave this computer. Woodshed goes online only to download the separation model after you agree, and to check for updates if you allow it.",
        );
        ui.add_space(10.0);
        ui.label(RichText::new("Updates").strong());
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
        ui.label(RichText::new("Your data").strong());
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
        ui.label(RichText::new("Licence").strong());
        ui.label("Free to use and share for any noncommercial purpose (PolyForm Noncommercial 1.0.0). Not for sale.");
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

fn section(ui: &mut Ui, title: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    ui.add_space(8.0);
    ui.label(RichText::new(title).strong());
    for s in items {
        ui.label(format!("•  {s}"));
    }
}

fn neck_dots(tr: &Transcription, lesson: &woodshed_core::lesson::Lesson, sel: usize, labels: Labels, pos: Option<f64>) -> Vec<Dot> {
    let Some(ph) = lesson.phrases.get(sel) else { return vec![] };
    let t = &lesson.tuning;
    let tonic = lesson.key.tonic as i32;
    let lyd = lesson.key.home.id == "lydian";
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
                Labels::Names => spell(p as f64, lesson.key.tonic, lesson.key.quality, false, lyd),
            };
            seen.insert((s, f), Dot { s, f, label, kind: if q == tonic { DotKind::GhostRoot } else { DotKind::Ghost }, active: false });
        }
    }
    seen.into_values().collect()
}
