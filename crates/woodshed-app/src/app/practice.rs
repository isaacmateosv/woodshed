//! The practice screen. In the middle, always in view: the tab (or the bars, for chords) and the
//! neck. On the left the song's phrases, at the bottom the timeline and the controls. Everything
//! that explains the music comes below the neck.
//!
//! One playhead rules it: playing goes from there to the end of the song and the page follows,
//! phrase by phrase. *Repeat* holds it to the phrase on show.

use super::*;
use std::collections::BTreeMap;
use woodshed_core::chordlesson::{BarCell, BarSlot, ChordLesson, StrumPattern};
use woodshed_core::lesson::{Lesson, Phrase};
use woodshed_core::song::clock_tenths;
use woodshed_core::theory::{self, Quality};
use woodshed_core::types::{BeatGrid, Chord, ChordQuality};

/// The height the neck should have at least, if the window is not too low for it.
const NECK_MIN: f32 = 290.0;
/// Left showing under the neck, so it is plain that the page goes on.
const PEEK: f32 = 34.0;

/// What was pressed on the page, acted on once it is drawn.
#[derive(Default)]
struct Asked {
    seek: Option<f64>,
    showing: Option<Showing>,
    beat: Option<BeatAsk>,
    voice: Option<usize>,
    separate: bool,
    tuning: Option<String>,
}

impl App {
    pub(super) fn step_list(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        let mut pick = None;
        let scroll = std::mem::take(&mut self.scroll_to_sel);
        let sel = self.sel;
        let list = |ui: &mut Ui, title: String, rows: &mut dyn FnMut(&mut Ui)| {
            ui.label(theme::eyebrow(title));
            ui.add_space(4.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                rows(ui);
            });
        };
        let mut row = |ui: &mut Ui, k: usize, num: &str, title: &str, sub: &str, level: Option<u8>| {
            let r = theme::list_row(ui, sel == k, num, title, sub, level);
            if scroll && sel == k {
                r.scroll_to_me(Some(Align::Center));
            }
            if r.clicked() {
                pick = Some(k);
            }
            r
        };
        match self.study() {
            Some(Study::Line { lesson, .. }) => list(ui, format!("Phrases · {}", lesson.phrases.len()), &mut |ui| {
                for (k, ph) in lesson.phrases.iter().enumerate() {
                    let sub = format!("{}  ·  {}", clock_tenths(ph.t0), notes(ph.note_idx.len()));
                    row(ui, k, &(k + 1).to_string(), &ph.nickname, &sub, Some(ph.difficulty))
                        .on_hover_text(format!("Difficulty {} of 5. Press to go there.", ph.difficulty));
                }
            }),
            Some(Study::Chords { lesson, .. }) => list(ui, "Chart".into(), &mut |ui| {
                for (k, line) in lesson.lines.iter().enumerate() {
                    let chords: Vec<String> = line
                        .bars
                        .iter()
                        .filter_map(|&b| lesson.bars.get(b))
                        .map(|b| b.slots.iter().map(|s| s.chord.as_str()).collect::<Vec<_>>().join(" "))
                        .collect();
                    let t0 = line.bars.first().and_then(|&b| lesson.bars.get(b)).map_or(0.0, |b| b.t0);
                    let bars = if line.bars.len() == 1 { "1 bar".into() } else { format!("{} bars", line.bars.len()) };
                    row(ui, k, &line.label, &chords.join("  |  "), &format!("{}  ·  {bars}", clock_tenths(t0)), None);
                }
            }),
            None => match &self.parts[idx(self.part)] {
                PartState::Running(stage, f) => {
                    ui.label(theme::meta(format!("Working out the {}…", part_label(self.part).to_lowercase())));
                    ui.add(egui::ProgressBar::new(*f as f32).text(stage.clone()));
                }
                PartState::Failed(e) => {
                    ui.colored_label(theme::ACCENT_INK, e);
                }
                _ => {
                    ui.label(theme::meta("This example has only one part. Press 1, 2 or 3 for the other parts' examples."));
                }
            },
        }
        if let Some(k) = pick {
            self.pick(k);
            // the list stays as it is under the pointer
            self.scroll_to_sel = false;
        }
    }

    /// The page of the part on show.
    pub(super) fn lesson(&mut self, ui: &mut Ui) {
        let i = idx(self.part);
        let mut asked = Asked::default();
        let show_neck = std::mem::take(&mut self.show_neck);
        let page = Page { top: ui.cursor().top(), height: ui.clip_rect().height() };
        match self.study() {
            None => {
                ui.add_space(60.0);
                ui.vertical_centered(|ui| match &self.parts[i] {
                    PartState::Failed(e) => {
                        ui.colored_label(theme::ACCENT_INK, e);
                    }
                    PartState::Waiting => {
                        ui.label(theme::meta("Nothing to show for this part."));
                    }
                    _ => {
                        ui.spinner();
                        ui.label(theme::meta(format!("Working out the {}…", part_label(self.part).to_lowercase())));
                    }
                });
            }
            Some(Study::Line { tr, lesson, plan }) => self.line_page(ui, tr, lesson, plan, &page, show_neck, &mut asked),
            Some(Study::Chords { tr, lesson }) => self.chords_page(ui, tr, lesson, &page, show_neck, &mut asked),
        }
        self.act(asked);
    }

    fn act(&mut self, asked: Asked) {
        if let Some(tuning) = asked.tuning {
            self.stop();
            if self.part == Part::Bass {
                self.bass_tuning = tuning;
            } else {
                self.guitar_tuning = tuning;
            }
            self.score = None;
            self.analyse_all();
            return;
        }
        if asked.separate {
            self.start_separation();
        }
        match asked.beat {
            Some(BeatAsk::Count(p)) => self.set_pace(p),
            Some(BeatAsk::Model) => self.want_beat(),
            None => {}
        }
        if let Some(v) = asked.voice {
            self.set_voice(v);
        }
        if let Some(t) = asked.seek {
            self.seek(t);
        }
        if let Some(new) = asked.showing {
            // a slider moves many times a second: that is saved when the app closes
            let slid = Showing { solid: self.showing.solid, ..new } == self.showing;
            self.showing = new;
            if !slid {
                self.save_prefs();
            }
        }
    }

    // ---------------------------------------------------------------- a single line: solo or bass

    fn line_page(
        &self,
        ui: &mut Ui,
        tr: &Transcription,
        lesson: &Lesson,
        plan: &[hand::Press],
        page: &Page,
        show_neck: bool,
        asked: &mut Asked,
    ) {
        let sel = self.sel;
        let Some(ph) = lesson.phrases.get(sel) else {
            ui.label("No phrases were found in this part.");
            return;
        };
        // in a song that changes key, each phrase is taught in its own key
        let pkey = ph.key.as_ref().unwrap_or(&lesson.key);
        let key = format!("{} {}", woodshed_core::theory::tonic_name(pkey.tonic, pkey.quality), pkey.quality.as_str());
        let before = sel.checked_sub(1).and_then(|k| lesson.phrases.get(k)).map(|p| p.key.as_ref().unwrap_or(&lesson.key));
        let moved = before.is_some_and(|b| (b.tonic, b.quality) != (pkey.tonic, pkey.quality));
        let frets = if ph.position.lo == ph.position.hi {
            format!("fret {}", ph.position.lo)
        } else {
            format!("frets {}–{}", ph.position.lo, ph.position.hi)
        };
        self.header(
            ui,
            theme::h1(&ph.nickname).size(24.0),
            None,
            &format!("Phrase {} of {}  ·  {}  ·  {}  ·  {frets}", sel + 1, lesson.phrases.len(), ph.name, ph.scale.name),
            (&key, moved),
            (&lesson.grid, &lesson.tuning.name),
            page.low(),
            asked,
        );
        self.notices(ui, tr, asked);

        let (here, pos) = (self.here(), self.pos());
        let verdicts: HashMap<usize, Verdict> = match &self.score {
            Some((p, s)) if *p == self.part => s.notes.iter().map(|n| (n.idx, n.verdict)).collect(),
            _ => HashMap::new(),
        };
        let next = lesson.phrases.get(sel + 1).filter(|_| !self.repeat);
        strip().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let tab = draw::Tab {
                notes: &tr.notes,
                idx: &ph.note_idx,
                tuning: &lesson.tuning,
                span: (ph.t0 - 0.1, ph.t1 + 0.2),
                at: here,
                live: pos.is_some(),
                verdicts: &verdicts,
                grid: self.song_pulse().unwrap_or(&lesson.grid),
                next: next.map(|n| (n.note_idx.as_slice(), n.nickname.as_str())),
                rows: if page.low() { 1 } else { 4 },
            };
            if let Some(t) = draw::tab(ui, &tab) {
                asked.seek = Some(t);
            }
        });
        ui.add_space(10.0);

        let neck = stage().show(ui, |ui| {
            let (mut lo, mut hi) = (ph.position.lo.max(1) - 1, ph.position.hi + 1);
            for p in ph.note_idx.iter().filter_map(|&i| tr.notes[i].hand) {
                (lo, hi) = (lo.min(p), hi.max(p + 3));
            }
            // until the music plays, the hand holds the note that comes first from here
            let at = pos.unwrap_or_else(|| {
                let first = ph.note_idx.iter().map(|&k| &tr.notes[k]).find(|n| n.fret.is_some() && n.end() > here);
                first.map_or(here, |n| n.t.max(here))
            });
            let hand_at = |t: f64| hand::at(&tr.notes, plan, lesson.tuning.strings.len(), t);
            let on = &self.showing;
            let extra = neck::Extra {
                // strings move in song time, so in slow motion when it is slowed down
                motion: pos.filter(|_| on.strings).map_or_else(Vec::new, |t| motion::for_notes(&tr.notes, t)),
                muted: vec![],
                hand: on.hand.then(|| hand_at(at)).flatten(),
                solid: on.solid,
                numbers: on.labels != Labels::Fingers,
            };
            let dots = neck_dots(tr, lesson, sel, on, if on.labels == Labels::Fingers { Some(at) } else { pos });
            // in a phrase that goes all over the neck, the picture leaves for the next place just before
            // the hand does
            let there = hand_at(at + 0.2).map_or(lo, |h| h.index.round() as i32);
            let look =
                neck::Look { lo, hi: hi.max(lo + 4), now: (there, there + 3), view: on.view, lefty: self.lefty, height: page.left(ui) };
            let r = neck::show(ui, &lesson.tuning, &dots, &look, &extra);
            self.neck_bar(ui, r, true, asked);
        });
        if show_neck {
            neck.response.scroll_to_me(None);
        }

        ui.add_space(22.0);
        learn_heading(ui, "Learn this phrase");
        note_row(ui, ph);
        ui.add_space(12.0);
        let mnem: Vec<String> = ph.mnemonics.iter().map(|m| format!("{}: {}", m.label, m.text)).collect();
        two_columns(ui, &[("What is going on", &ph.insight)], &[("To remember it", &mnem), ("Drills", &ph.drills)]);
        let groove: Vec<String> = lesson.groove.iter().map(|g| format!("{}: {}", g.name, g.about)).collect();
        self.song_part(ui, &lesson.overview, &groove);
    }

    // ---------------------------------------------------------------- chords

    fn chords_page(&self, ui: &mut Ui, tr: &Transcription, lesson: &ChordLesson, page: &Page, show_neck: bool, asked: &mut Asked) {
        let chords = tr.chords.as_deref().unwrap_or(&[]);
        let (here, pos) = (self.here(), self.pos());
        let real = |c: &Chord| c.q != ChordQuality::N;
        let sounding = chords.iter().position(|c| c.t <= here + 0.01 && here + 0.01 < c.t + c.d && real(c));
        // between chords (a rest) it shows the one coming up, else the last one: the neck must not
        // vanish and make the page jump
        let now_k = sounding.or_else(|| chords.iter().position(|c| c.t >= here && real(c))).or_else(|| chords.iter().rposition(real));
        let name = |c: &Chord| woodshed_core::chordlesson::chord_label(c, lesson.key.tonic, lesson.key.quality);
        let now = now_k.map(|k| &chords[k]);
        let shape = now
            .and_then(|c| woodshed_core::chordshapes::chord_shape(c.root, c.q, &lesson.tuning))
            .filter(|sh| sh.frets.len() == lesson.tuning.strings.len());
        let title = theme::bold(now.map_or("–".into(), name), 30.0);
        let then = now_k.and_then(|k| chords[k + 1..].iter().find(|c| real(c))).map(|n| format!("then  {}", name(n)));
        let form = shape.as_ref().map_or(String::new(), |s| format!("  ·  {} shape", s.form));
        self.header(
            ui,
            if sounding.is_none() && pos.is_some() { title.color(theme::TEXT3) } else { title },
            then,
            &format!("{}{form}", self.phrase_name(self.sel)),
            (&lesson.key.name, false),
            (&lesson.grid, &lesson.tuning.name),
            page.low(),
            asked,
        );
        self.notices(ui, tr, asked);

        // the line of the chart being played, bar by bar, with the strum under it
        if let Some(line) = lesson.lines.get(self.sel) {
            strip().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let bars: Vec<_> = line.bars.iter().filter_map(|&b| lesson.bars.get(b)).collect();
                if let Some(t) = bar_strip(ui, &bars, lesson.strum.first(), &lesson.grid, here, pos.is_some()) {
                    asked.seek = Some(t);
                }
            });
            ui.add_space(10.0);
        }
        if let (Some(sh), Some(c)) = (&shape, now) {
            let neck = stage().show(ui, |ui| {
                let fretted: Vec<i32> = sh.frets.iter().flatten().copied().filter(|&f| f > 0).collect();
                let lo = fretted.iter().copied().min().unwrap_or(1).max(1);
                let hi = fretted.iter().copied().max().unwrap_or(3);
                let lo = if lo <= 2 { 1 } else { lo - 1 };
                let strums = tr.strums.as_deref().unwrap_or(&[]);
                let on = &self.showing;
                // while the song plays, the hand leaves for the next chord in time to be there
                let hold = |c: &Chord| {
                    let sh = woodshed_core::chordshapes::chord_shape(c.root, c.q, &lesson.tuning)?;
                    hand::chord(&sh.frets, &sh.fingers)
                };
                let next = now_k.and_then(|k| chords.get(k + 1)).filter(|n| real(n));
                let hand = hold(c).filter(|_| on.hand).map(|h| match (pos, next, next.and_then(hold)) {
                    (Some(t), Some(n), Some(to)) => hand::change(h, &to, c.t, n.t, t),
                    _ => h,
                });
                let dots: Vec<Dot> = sh
                    .frets
                    .iter()
                    .enumerate()
                    .filter_map(|(s, f)| {
                        let f = (*f)?;
                        let pc = (lesson.tuning.strings[s] + f).rem_euclid(12);
                        // which finger: the hand shape is what a chord is learned by
                        let finger = sh.fingers.get(s).copied().flatten().filter(|&k| k > 0);
                        // with the hand on show, each note is under its own fingertip
                        let tip = finger.and_then(|k| hold(c).filter(|_| on.hand)?.fingers.get(k as usize - 1).cloned());
                        Some(Dot {
                            s,
                            f,
                            aside: tip.map_or(0.0, |t| t.fret - f as f64),
                            label: finger.map_or(String::new(), |k| k.to_string()),
                            kind: if pc == c.root.rem_euclid(12) { DotKind::Root } else { DotKind::Play },
                            active: false,
                        })
                    })
                    .collect();
                let extra = neck::Extra {
                    motion: pos.filter(|_| on.strings).map_or_else(Vec::new, |t| motion::for_strum(&sh.frets, strums, &lesson.grid, t)),
                    muted: (0..sh.frets.len()).filter(|&s| sh.frets[s].is_none()).collect(),
                    hand,
                    solid: on.solid,
                    // the notes say it
                    numbers: false,
                };
                let look = neck::Look {
                    lo,
                    hi: hi.max(lo + 3),
                    now: (lo, hi.max(lo + 3)),
                    view: on.view,
                    lefty: self.lefty,
                    height: page.left(ui),
                };
                let r = neck::show(ui, &lesson.tuning, &dots, &look, &extra);
                self.neck_bar(ui, r, false, asked);
            });
            if show_neck {
                neck.response.scroll_to_me(None);
            }
        }

        ui.add_space(22.0);
        learn_heading(ui, "The whole chart");
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new("chart").spacing([6.0, 6.0]).show(ui, |ui| {
                for (k, line) in lesson.lines.iter().enumerate() {
                    let here_line = k == self.sel;
                    ui.label(theme::bold(&line.label, 14.0).color(if here_line { theme::ACCENT_INK } else { theme::TEXT3 }));
                    for bar in line.bars.iter().filter_map(|&b| lesson.bars.get(b)) {
                        let txt = bar.slots.iter().map(|s| s.chord.as_str()).collect::<Vec<_>>().join("  ");
                        let (fill, ink) = if pos.is_some_and(|p| p >= bar.t0 && p < bar.t1) {
                            (ACCENT, Color32::WHITE)
                        } else if here_line {
                            (theme::ACCENT_TINT, theme::TEXT)
                        } else {
                            (theme::RAISED, theme::TEXT2)
                        };
                        let b = egui::Button::new(theme::bold(txt, 15.0).color(ink)).fill(fill).min_size(egui::vec2(78.0, 32.0));
                        if ui.add(b).on_hover_text(format!("Go to bar {}", bar.index + 1)).clicked() {
                            asked.seek = Some(bar.t0);
                        }
                    }
                    ui.end_row();
                }
            });
        });
        ui.add_space(12.0);
        let vocab: Vec<String> = lesson
            .vocab
            .iter()
            .map(|c| format!("{}  {}  ·  {}  ·  {:.0}% of the time", c.name, c.numeral, c.role, c.share * 100.0))
            .collect();
        let mnem: Vec<String> = lesson.mnemonics.iter().map(|m| format!("{}: {}", m.label, m.text)).collect();
        two_columns(ui, &[("The chords", &vocab), ("Drills", &lesson.drills)], &[("To remember it", &mnem)]);
        self.song_part(ui, &lesson.overview, &vec![]);
    }

    // ---------------------------------------------------------------- what both pages share

    /// What is on show, in two lines: its name and where it is; the key and the tempo at the side.
    #[allow(clippy::too_many_arguments)]
    fn header(
        &self,
        ui: &mut Ui,
        title: RichText,
        then: Option<String>,
        sub: &str,
        (key, moved): (&str, bool),
        (grid, tuning): (&BeatGrid, &str),
        low: bool,
        asked: &mut Asked,
    ) {
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            ui.label(title);
            if let Some(t) = then {
                ui.add_space(8.0);
                ui.label(RichText::new(t).size(17.0).color(theme::TEXT3));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                asked.beat = theme::tag_menu(
                    ui,
                    tempo_tag(self.song_pulse().unwrap_or(grid)),
                    "The song's tempo. Press it if the click feels too fast or too slow.",
                    |ui| self.beat_menu(ui),
                );
                if moved {
                    ui.label(RichText::new(format!("Key change → {key}")).family(theme::semibold()).color(theme::ACCENT_INK));
                } else {
                    theme::tag(ui, key);
                }
                if self.track.as_ref().is_some_and(|t| t.example.is_none()) {
                    let picked = ui.add_enabled_ui(!self.busy(), |ui| {
                        let help = "How the instrument on this recording is tuned. Press it if the tab looks awkward to play.";
                        theme::tag_menu(ui, tuning, help, |ui| self.tuning_menu(ui))
                    });
                    asked.tuning = picked.inner;
                } else if !matches!(tuning, "Standard E" | "Bass, standard E") {
                    // an example never changes its tuning, and the usual one goes without saying
                    theme::tag(ui, tuning);
                }
                if low {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add_space(10.0);
                        ui.add(egui::Label::new(theme::meta(sub)).truncate());
                    });
                }
            });
        });
        if !low {
            ui.add(egui::Label::new(theme::meta(sub)).truncate());
        }
        ui.add_space(8.0);
    }

    /// Something is being worked out that a change of tuning would pull the ground from under.
    fn busy(&self) -> bool {
        self.loading
            || self.input.is_some()
            || self.scoring
            || self.calib.is_some()
            || matches!(self.sep, Sep::Running(..) | Sep::Installing(..))
            || self.parts.iter().any(|p| matches!(p, PartState::Running(..)))
    }

    /// The tunings of the instrument on show; gives the one picked.
    fn tuning_menu(&self, ui: &mut Ui) -> Option<String> {
        use woodshed_core::fretboard::{is_bass, tunings};
        let bass = self.part == Part::Bass;
        let now = if bass { &self.bass_tuning } else { &self.guitar_tuning };
        ui.set_min_width(200.0);
        ui.label(theme::meta(if bass { "Bass on this track" } else { "Lead and rhythm on this track" }));
        let mut picked = None;
        for t in tunings().into_iter().filter(|t| is_bass(t) == bass) {
            if ui.selectable_label(t.id == *now, t.name).clicked() {
                picked = (t.id != *now).then_some(t.id);
                ui.close();
            }
        }
        picked
    }

    /// One line each: two guitars to choose from, and a part read from the full mix.
    fn notices(&self, ui: &mut Ui, tr: &Transcription, asked: &mut Asked) {
        if self.part == Part::Lead
            && !self.voices.is_empty()
            && let PartState::Ready(g1) = &self.parts[idx(Part::Lead)]
        {
            asked.voice = voice_switch(ui, g1.tr(), &self.voices, self.voice, !self.sides.is_empty());
            ui.add_space(8.0);
        }
        if self.part == Part::Lead && self.stems.is_some() && !tr.settings.stem && self.track.as_ref().is_some_and(|t| t.example.is_none())
        {
            ui.label(RichText::new("Read from the full mix: the separated guitar was too quiet to follow.").color(WARN));
            ui.add_space(8.0);
        }
        if self.part == Part::Bass && !tr.settings.stem && self.track.as_ref().is_some_and(|t| t.example.is_none()) {
            let busy = matches!(self.sep, Sep::Running(..) | Sep::Installing(..));
            ui.horizontal(|ui| {
                ui.label(RichText::new("Read from the full mix, so other instruments may slip in.").color(WARN))
                    .on_hover_text("Where the bass is quiet or stops, a low guitar or a voice can be taken for it. From the bass alone it is far more accurate.");
                if busy {
                    ui.spinner();
                } else if ui.link(RichText::new("Separate the stems for a cleaner bass line").color(theme::ACCENT_INK)).clicked() {
                    asked.separate = true;
                }
            });
            ui.add_space(8.0);
        }
    }

    /// How the neck is shown: buttons over the top of its picture `r`.
    fn neck_bar(&self, ui: &mut Ui, r: egui::Rect, line: bool, asked: &mut Asked) {
        use neck::View::*;
        let bar = egui::Rect::from_min_size(r.min, egui::vec2(r.width(), neck::BAR)).shrink2(egui::vec2(STRIP, 6.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
        let mut new = self.showing;
        theme::group(&mut ui, |ui| {
            for (v, label, help) in [
                (Across, "Across", "Flat, nut on the left, like the tab (V)"),
                (Upright, "Upright", "Nut at the top: the guitar held up in front of you, as in chord charts (V)"),
                (Player, "Player's eye", "The neck as you see it looking down at your guitar (V)"),
            ] {
                if theme::chip(ui, new.view == v, label).on_hover_text(help).clicked() {
                    new.view = v;
                }
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.menu_button("Show ▾", |ui| {
                ui.set_min_width(230.0);
                theme::check(ui, &mut new.hand, "The hand").on_hover_text("Where it sits, and which finger plays each note (F)");
                ui.add_enabled_ui(new.hand, |ui| {
                    theme::setting(ui, 40.0, "Solid", |ui| ui.add(level(&mut new.solid, 0.2..=1.0)))
                        .on_hover_text("Lower: you see more of the neck through the hand")
                });
                theme::check(ui, &mut new.strings, "Moving strings")
                    .on_hover_text("The strings ring, bend, slide, get tapped and strummed the way the part is played (S)");
                if line {
                    theme::check(ui, &mut new.scale, "The rest of the scale")
                        .on_hover_text("The scale's other notes around the phrase, for making up your own lines");
                    ui.add_space(4.0);
                    ui.label(theme::eyebrow("On the dots"));
                    theme::choice(ui, &mut new.labels, Labels::Degrees, "Degrees of the scale");
                    theme::choice(ui, &mut new.labels, Labels::Names, "Note names");
                    theme::choice(ui, &mut new.labels, Labels::Fingers, "Fretting fingers")
                        .on_hover_text("1 index · 2 middle · 3 ring · 4 little · 0 open · T tap");
                }
            });
        });
        if new != self.showing {
            asked.showing = Some(new);
        }
    }

    /// The whole part and the song's chords: the last things on every page.
    fn song_part(&self, ui: &mut Ui, overview: &Vec<String>, groove: &Vec<String>) {
        ui.add_space(22.0);
        learn_heading(ui, "The song");
        if let Some(st) = &self.stories[idx(self.part)] {
            song_card(ui, st);
            ui.add_space(12.0);
        }
        two_columns(ui, &[("The whole part", overview)], &[("Groove", groove)]);
    }

    // ---------------------------------------------------------------- the timeline and the controls

    pub(super) fn transport(&mut self, ui: &mut Ui) {
        let playing = self.playing();
        let taking = self.take.is_some();
        let secs = self.secs();
        let phrases = self.regions();
        let repeat = phrases.get(self.sel).copied().filter(|_| self.repeat);
        // above the buttons, which stay where they are
        self.take_line(ui);
        let line = draw::Timeline { secs, phrases: &phrases, sel: self.sel, repeat, at: self.here() };
        let held = draw::timeline(ui, &line, |t| format!("{}  ·  {}", clock_tenths(t), self.phrase_name(self.phrase_at(t))));
        match held {
            _ if taking => {}
            Some((t, true)) => {
                self.scrub = None;
                self.seek(t);
            }
            held => self.scrub = held.map(|h| h.0),
        }
        ui.add_space(8.0);
        // in a narrower window first the words get shorter, then the switches for the click move to
        // the sound menu, then the speed is only a menu
        let room = ui.available_width();
        let (brief, folded, least) = (room < 1015.0, room < 913.0, room < 770.0);
        ui.horizontal(|ui| {
            use theme::Glyph;
            ui.spacing_mut().item_spacing.x = 6.0;
            if theme::round_button(ui, Glyph::Back, 34.0, false, !taking)
                .on_hover_text("Back to the start of this phrase; again for the one before (←)")
                .clicked()
            {
                self.step(-1);
            }
            let (glyph, help) = match (taking, playing) {
                (true, _) => (Glyph::Stop, "Stop, and score what you played (Space)"),
                (_, true) => (Glyph::Pause, "Pause (Space)"),
                _ => (Glyph::Play, "Play from here to the end of the song (Space)"),
            };
            if theme::round_button(ui, glyph, 46.0, true, true).on_hover_text(help).clicked() {
                self.toggle_play();
            }
            if theme::round_button(ui, Glyph::Next, 34.0, false, !taking).on_hover_text("Next phrase (→)").clicked() {
                self.step(1);
            }
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.set_width(if brief { 130.0 } else { 168.0 });
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.add_space(4.0);
                let at = if self.counting() {
                    "Count-in…".to_string()
                } else {
                    format!("{} / {}", clock_tenths(self.here()), clock_tenths(secs))
                };
                ui.label(theme::bold(at, 14.5));
                ui.add(egui::Label::new(RichText::new(self.phrase_name(self.sel)).size(12.5).color(theme::TEXT3)).truncate());
            });
            ui.spacing_mut().item_spacing.x = 10.0;
            let what = match self.part {
                _ if brief => "Repeat",
                Part::Rhythm => "Repeat line",
                _ => "Repeat phrase",
            };
            theme::group(ui, |ui| {
                if theme::chip(ui, self.repeat, &format!("⟳  {what}"))
                    .on_hover_text("Off: it plays on to the end of the song. On: this one again and again, until you switch it off (L)")
                    .clicked()
                {
                    self.set_repeat(!self.repeat);
                }
            });
            theme::group(ui, |ui| {
                if !least && theme::chip(ui, false, "−").on_hover_text("Slower (−)").clicked() {
                    self.bump_speed(-0.05);
                }
                ui.menu_button(theme::bold(format!("{:.0}%{}", self.speed * 100.0, if least { " ▾" } else { "" }), 14.5), |ui| {
                    for pct in [40, 50, 60, 70, 75, 80, 90, 100] {
                        if ui.selectable_label((self.speed * 100.0).round() as i32 == pct, format!("{pct}%")).clicked() {
                            self.bump_speed(pct as f32 / 100.0 - self.speed);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("Speed. The pitch stays the same.");
                if !least && theme::chip(ui, false, "+").on_hover_text("Faster (+)").clicked() {
                    self.bump_speed(0.05);
                }
            });
            if !folded {
                theme::group(ui, |ui| {
                    if theme::chip(ui, self.metronome, "Click").on_hover_text("A click on every beat (M)").clicked() {
                        self.set_click(!self.metronome);
                    }
                    if theme::chip(ui, self.count_in, "Count-in").on_hover_text("One bar of clicks before it starts (C)").clicked() {
                        self.count_in = !self.count_in;
                    }
                });
            }
            let sound = match self.mix_mode() {
                Some(MixMode::Original) => "Sound ▾".to_string(),
                _ if brief => "Sound ▾".to_string(),
                m => format!("Sound: {} ▾", m.map_or("Custom", |m| m.short())),
            };
            ui.menu_button(sound, |ui| {
                if folded {
                    let mut click = self.metronome;
                    if theme::check(ui, &mut click, "A click on every beat (M)").clicked() {
                        self.set_click(click);
                    }
                    theme::check(ui, &mut self.count_in, "One bar of clicks before it starts (C)");
                    ui.separator();
                }
                self.mixer(ui);
            })
            .response
            .on_hover_text("What you hear: the original recording, your part brought forward, or the band without you");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.take_button(ui, brief));
        });
    }

    /// Starts a take, asking how much of the song to play, or ends the one under way.
    fn take_button(&mut self, ui: &mut Ui, brief: bool) {
        if self.take.is_some() {
            if ui.add(theme::secondary(if brief { "■  Score it" } else { "■  Stop and score" }).min_size(egui::vec2(0.0, 36.0))).clicked()
            {
                self.end_take();
            }
            return;
        }
        let ready = self.study().is_some();
        let mut go = None;
        ui.add_enabled_ui(ready, |ui| {
            let button = theme::secondary("●  Play along ▾").min_size(egui::vec2(0.0, 36.0));
            let (r, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
                ui.set_min_width(300.0);
                ui.label(theme::bold("Play it with the song and get a score", 14.0));
                ui.label(theme::meta("One bar of clicks, then you play. Woodshed listens and marks every note."));
                ui.add_space(4.0);
                let secs = self.secs();
                let this = if self.part == Part::Rhythm { "This line" } else { "This phrase" };
                for (whole, name, (a, b), key) in [
                    (false, this, self.phrase_region(self.sel).unwrap_or((0.0, secs)), "R"),
                    (true, "From here to the end", (self.cursor, secs), "Shift+R"),
                ] {
                    let text = format!("{name}  ·  {}", clock_tenths((b - a) / self.speed as f64));
                    let button = egui::Button::new(theme::bold(text, 14.0)).shortcut_text(key).min_size(egui::vec2(300.0, 32.0));
                    if ui.add(button).clicked() {
                        go = Some(whole);
                        ui.close();
                    }
                }
            });
            r.on_hover_text("Woodshed listens to you play and scores every note");
        });
        if let Some(whole) = go {
            self.start_take(whole);
        }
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
            theme::remark(ui, m.help(stems), theme::TEXT3);
            if r.clicked()
                && let Some(x) = preset
            {
                self.mix = x;
                changed = true;
            }
            ui.add_space(2.0);
        }
        if self.track.as_ref().is_some_and(|t| t.example.is_some()) {
            let s = "The example's recording is itself synthesised, so Original and Focus sound alike. Open a real song to hear the difference.";
            theme::remark(ui, s, WARN);
        }
        ui.add_space(4.0);
        ui.label(theme::eyebrow("Levels"));
        ui.separator();
        const NAME: f32 = 130.0;
        if stems {
            for (k, name) in STEMS.iter().enumerate() {
                let mine = k == stem_of(self.part);
                let name = if mine { format!("{name} (your part)") } else { name.to_string() };
                changed |= theme::setting(ui, NAME, &name, |ui| ui.add(level(&mut self.mix.stems[k], 0.0..=1.5))).changed();
            }
        } else {
            changed |= theme::setting(ui, NAME, "Track", |ui| ui.add(level(&mut self.mix.track, 0.0..=1.2))).changed();
        }
        let guide = ui.add_enabled_ui(self.guides[idx(self.part)].is_some(), |ui| {
            theme::setting(ui, NAME, "Synth guide", |ui| ui.add(level(&mut self.mix.guide, 0.0..=1.2)))
                .on_hover_text("The decoded part, played by a synth in time with the track")
        });
        changed |= guide.inner.changed();
        if !stems {
            theme::remark(ui, "Separate the stems to mix each instrument on its own.", theme::TEXT3);
        }
        if changed {
            self.push_gains();
        }
    }

    fn take_line(&mut self, ui: &mut Ui) {
        let score = self.score.as_ref().filter(|s| s.0 == self.part).map(|s| &s.1);
        if self.calib.is_some() || (self.input.is_none() && score.is_none() && !self.scoring) {
            return;
        }
        let result = score.filter(|_| self.input.is_none() && !self.scoring);
        let (tonic, quality) = self.study().map_or((0, Quality::Major), |s| s.key());
        let name = |midi: i32| theory::spell(midi as f64, tonic, quality, true, false);
        let mut close = false;
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if result.is_some() {
                close = ui.button("✕").on_hover_text("Put the result away").clicked();
            }
            let line = Layout::left_to_right(Align::Center).with_main_wrap(true);
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 30.0), line, |ui| {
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
                        ui.label(RichText::new(format!("Play {}{where_}", name(p))).size(16.0).strong());
                        if let Some(h) = heard {
                            let r = h.round() as i32;
                            let (txt, col) = if r == p {
                                ("✓", GOOD)
                            } else if (r - p) % 12 == 0 {
                                ("octave", WARN)
                            } else {
                                ("✗", ACCENT)
                            };
                            ui.label(RichText::new(format!("You: {} {txt}", name(r))).size(16.0).color(col));
                        }
                    } else if let Some(h) = heard {
                        ui.label(RichText::new(format!("You: {}", name(h.round() as i32))).size(16.0));
                    } else {
                        ui.label(RichText::new("Listening…").weak());
                    }
                }
                if self.scoring {
                    ui.spinner();
                    ui.label("Scoring your take…");
                }
                if let Some(s) = result {
                    ui.label(RichText::new(format!("{} · {}", s.grade, s.score)).size(20.0).strong().color(if s.score >= 80 {
                        GOOD
                    } else if s.score >= 50 {
                        WARN
                    } else {
                        ACCENT
                    }));
                    ui.label(theme::bold(tally(s), 14.5));
                    ui.label(RichText::new(&s.tip).color(theme::TEXT2));
                }
            });
        });
        ui.add_space(6.0);
        if close {
            self.score = None;
        }
    }
}

/// The window on the page: what is left for the neck.
struct Page {
    top: f32,
    height: f32,
}

impl Page {
    /// The room from here to the bottom of the window, less a glimpse of what comes next if there
    /// is enough.
    fn left(&self, ui: &Ui) -> f32 {
        let room = self.height - (ui.cursor().top() - self.top) - STRIP;
        if room - PEEK >= NECK_MIN { room - PEEK } else { room.clamp(neck::LOWEST, NECK_MIN) }
    }
    /// A low window: what stands above the neck makes itself small, so that the neck is in view.
    fn low(&self) -> bool {
        self.height < 560.0
    }
}

/// The margin inside a [`strip`], and around the page's top.
const STRIP: f32 = 12.0;

/// A tight card, for what is played from.
fn strip() -> egui::Frame {
    theme::card().inner_margin(egui::Margin::same(STRIP as i8))
}

/// A card without margins: the neck runs off its edges.
fn stage() -> egui::Frame {
    theme::card().inner_margin(egui::Margin::ZERO)
}

fn learn_heading(ui: &mut Ui, s: &str) {
    ui.label(theme::h2(s).size(18.0));
    ui.add_space(8.0);
}

fn notes(n: usize) -> String {
    if n == 1 { "1 note".into() } else { format!("{n} notes") }
}

/// The phrase as note names with their degrees under them.
fn note_row(ui: &mut Ui, ph: &Phrase) {
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(theme::eyebrow("The notes, and their places in the scale"));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 8.0);
            for (n, d) in ph.names.iter().zip(&ph.degrees) {
                ui.allocate_ui_with_layout(egui::vec2(34.0, 40.0), Layout::top_down(Align::Center), |ui| {
                    ui.set_width(34.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(theme::bold(n, 15.0));
                    ui.label(RichText::new(d).size(13.0).color(theme::ACCENT_INK));
                });
            }
        });
    });
}

/// A bar's chord names and where they go: each where its chord starts, as large as they fit there
/// side by side.
fn chord_names(p: &egui::Painter, bar: &BarCell, inner: egui::Rect, beats: f32, ink: Color32) -> Vec<(f32, Arc<egui::Galley>)> {
    const GAP: f32 = 6.0;
    const SIZES: [f32; 6] = [19.0, 17.0, 15.0, 13.0, 11.5, 10.0];
    // the last one may use the bar's margin
    let end = inner.right() + 6.0;
    let mut names = Vec::new();
    for size in SIZES {
        let name = |s: &BarSlot| p.layout_no_wrap(s.chord.clone(), egui::FontId::new(size, theme::semibold()), ink);
        names = bar.slots.iter().map(|s| (inner.left() + inner.width() * s.beat as f32 / beats, name(s))).collect();
        let next = names.iter().skip(1).map(|n| n.0 - GAP).chain([end]);
        if names.iter().zip(next).all(|(n, to)| n.0 + n.1.size().x <= to) {
            return names;
        }
    }
    // too many for their places: they move over for each other
    let mut to = end;
    for (x, name) in names.iter_mut().rev() {
        *x = x.min(to - name.size().x);
        to = *x - GAP;
    }
    let mut from = inner.left();
    for (x, name) in &mut names {
        *x = x.max(from);
        from = *x + name.size().x + GAP;
    }
    names
}

/// The bars of a chart line side by side, the strum under each: the bar and the stroke being
/// played are lit. Returns the song time of the bar that was pressed.
fn bar_strip(ui: &mut Ui, bars: &[&BarCell], strum: Option<&StrumPattern>, grid: &BeatGrid, here: f64, live: bool) -> Option<f64> {
    let mut go = None;
    let gap = 8.0;
    // short lines keep the same bar width as full ones
    let n = bars.len().max(4) as f32;
    let w = (ui.available_width() - gap * (n - 1.0)) / n;
    let h = if strum.is_some() { 88.0 } else { 50.0 };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for bar in bars {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
            let on = here >= bar.t0 && here < bar.t1;
            let fill = if on && live {
                ACCENT
            } else if on {
                theme::ACCENT_TINT
            } else if resp.hovered() {
                theme::HOVER
            } else {
                theme::RAISED
            };
            let p = ui.painter_at(r);
            p.rect_filled(r, 8.0, fill);
            let (ink, soft) = if on && live { (Color32::WHITE, Color32::from_white_alpha(170)) } else { (theme::TEXT, theme::TEXT3) };
            let inner = r.shrink2(egui::vec2(10.0, 0.0));
            for (x, name) in chord_names(&p, bar, inner, grid.beats_per_bar.max(1) as f32, ink) {
                p.galley(egui::pos2(x, r.top() + 24.0 - name.size().y / 2.0), name, ink);
            }
            if let Some(st) = strum {
                let cell = inner.width() / st.slots.len().max(1) as f32;
                let u = ((here - bar.t0) / (bar.t1 - bar.t0).max(1e-6) * st.slots.len() as f64) as usize;
                for (k, stroke) in st.slots.iter().enumerate() {
                    let c = egui::pos2(inner.left() + cell * (k as f32 + 0.5), r.top() + 54.0);
                    let lit = on && live && k == u;
                    let mark = match stroke.as_str() {
                        "D" => "↓",
                        "U" => "↑",
                        _ => "·",
                    };
                    if lit {
                        p.rect_filled(
                            egui::Rect::from_center_size(c + egui::vec2(0.0, 8.0), egui::vec2(cell.min(22.0), 36.0)),
                            5.0,
                            Color32::from_white_alpha(60),
                        );
                    }
                    p.text(
                        c,
                        egui::Align2::CENTER_CENTER,
                        mark,
                        egui::FontId::new(15.0, theme::semibold()),
                        if stroke.is_empty() { soft } else { ink },
                    );
                    // in a narrow bar only the beats are counted
                    if let Some(n) = st.count.get(k).filter(|n| cell > 9.5 || n.starts_with(|c: char| c.is_ascii_digit())) {
                        p.text(c + egui::vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, n, egui::FontId::proportional(11.5), soft);
                    }
                }
            }
            if resp.on_hover_text(format!("Go to bar {}", bar.index + 1)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                go = Some(bar.t0);
            }
        }
    });
    go
}

/// Cards in two columns when there is room, one under the other when not.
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

/// The solo's other lines: Guitar 2 of a twin-guitar harmony, and the left and right guitars when
/// two guitars panned apart play different parts. Returns the reader's pick (0 = the solo as heard).
fn voice_switch(ui: &mut Ui, g1: &Transcription, voices: &[(String, Box<Study>)], current: usize, sides: bool) -> Option<usize> {
    let mut pick = None;
    let twin = voices.iter().position(|v| v.0.starts_with("Guitar 2"));
    let mut about = Vec::new();
    if let Some(t) = twin {
        let g2 = voices[t].1.tr();
        // how far apart they play, by the commonest interval between the lines
        let mut gaps: Vec<i32> =
            g2.notes.iter().filter_map(|n| g1.notes.iter().find(|m| (m.t - n.t).abs() < 0.01).map(|m| m.p - n.p)).collect();
        gaps.sort_unstable();
        let apart = match gaps.get(gaps.len() / 2).copied().unwrap_or(4) {
            3 | 4 => "a third",
            8 | 9 => "a sixth",
            _ => "an interval",
        };
        about.push(format!(
            "A second guitar plays in harmony, {apart} below, in {} notes of this solo: the twin-lead sound. Learn either line; with a friend, play both.",
            g2.notes.len()
        ));
    }
    if sides {
        about.push("Two guitars play different parts, one in each speaker. Heard together they blur, so each side is also worked out on its own: pick the left or the right guitar to learn its part exactly.".into());
    }
    theme::row(ui, |ui| {
        ui.label(theme::meta("Two guitars:"));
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
        ui.label(theme::meta("What is this?").underline()).on_hover_text(about.join("\n\n"));
    });
    pick
}

/// The song's chords: key and progression, the plain-English story, what this part does over it,
/// and the theory for the curious.
fn song_card(ui: &mut Ui, st: &woodshed_core::song::SongStory) {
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
        });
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
}

fn neck_dots(tr: &Transcription, lesson: &woodshed_core::lesson::Lesson, sel: usize, on: &Showing, pos: Option<f64>) -> Vec<Dot> {
    let Some(ph) = lesson.phrases.get(sel) else { return vec![] };
    let t = &lesson.tuning;
    let key = ph.key.as_ref().unwrap_or(&lesson.key);
    let tonic = key.tonic as i32;
    let lyd = key.home.id == "lydian";
    // in a fixed order, so that where two of them touch the same one is always on top
    let mut seen: BTreeMap<(usize, i32), Dot> = BTreeMap::new();
    for (k, &i) in ph.note_idx.iter().enumerate() {
        let n = &tr.notes[i];
        let (Some(s), Some(f)) = (n.string, n.fret) else { continue };
        let active = pos.is_some_and(|p| p >= n.t && p < n.end());
        let finger = || match n.finger {
            Some(k) => k.to_string(),
            None if n.art == woodshed_core::types::Articulation::Tap => "T".to_string(),
            None => "0".to_string(),
        };
        if let Some(d) = seen.get_mut(&(s, f)) {
            if active && on.labels == Labels::Fingers {
                d.label = finger();
            }
            d.active |= active;
            continue;
        }
        let label = match on.labels {
            Labels::Fingers => finger(),
            Labels::Degrees => ph.degrees.get(k).cloned().unwrap_or_default(),
            Labels::Names => ph.names.get(k).cloned().unwrap_or_default(),
        };
        let root = n.p.rem_euclid(12) == tonic;
        seen.insert((s, f), Dot { s, f, aside: 0.0, label, kind: if root { DotKind::Root } else { DotKind::Play }, active });
    }
    if !on.scale {
        return seen.into_values().collect();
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
            let label = match on.labels {
                Labels::Fingers => String::new(),
                Labels::Degrees => DEG[(q - tonic).rem_euclid(12) as usize].replace("♭5", if lyd { "♯4" } else { "♭5" }),
                Labels::Names => spell(p as f64, key.tonic, key.quality, false, lyd),
            };
            seen.insert(
                (s, f),
                Dot { s, f, aside: 0.0, label, kind: if q == tonic { DotKind::GhostRoot } else { DotKind::Ghost }, active: false },
            );
        }
    }
    seen.into_values().collect()
}

/// What a take came to, in words. What there is none of is not mentioned.
fn tally(s: &Score) -> String {
    // for chords it is the strums that are counted, and the changes that can be wrong
    let chords = s.chords_right.is_some();
    let mut all = vec![format!("{} of {} {}", s.hits, s.expected, if chords { "strums on time" } else { "right" })];
    let wrong = match (chords, s.wrong) {
        (false, _) => "wrong",
        (true, 1) => "chord wrong",
        (true, _) => "chords wrong",
    };
    let others = [(s.off_time, "off time"), (s.wrong, wrong), (s.missed, "missed")];
    all.extend(others.iter().filter(|o| o.0 > 0).map(|(n, what)| format!("{n} {what}")));
    if s.hits + s.off_time > 0 {
        let by = s.timing_mean_ms.abs().round();
        all.push(match by {
            0.0..10.0 => "on the beat".into(),
            _ => format!("{by:.0} ms {} on average", if s.timing_mean_ms > 0.0 { "late" } else { "early" }),
        });
    }
    all.join("  ·  ")
}

/// A slider for a share of something, in percent.
fn level(v: &mut f32, range: std::ops::RangeInclusive<f32>) -> egui::Slider<'_> {
    egui::Slider::new(v, range)
        .step_by(0.01)
        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
        .custom_parser(|s| s.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finger_labels_follow_the_current_visit_to_a_fret() {
        let example = woodshed_core::demo::example_transcription(Part::Lead);
        let Study::Line { tr, lesson, .. } = Study::line(example, &Default::default()) else { unreachable!() };
        let on = Showing { labels: Labels::Fingers, scale: true, ..Showing::default() };
        for (sel, phrase) in lesson.phrases.iter().enumerate() {
            for &i in &phrase.note_idx {
                let n = &tr.notes[i];
                let dots = neck_dots(&tr, &lesson, sel, &on, Some(n.t + 0.5 * n.d));
                let d = dots.iter().find(|d| d.active && Some(d.s) == n.string && Some(d.f) == n.fret).unwrap();
                let expected =
                    if n.art == woodshed_core::types::Articulation::Tap { "T".into() } else { n.finger.unwrap_or(0).to_string() };
                assert_eq!(d.label, expected, "at {}", n.t);
            }
        }
    }

    #[test]
    fn a_take_is_summed_up_in_words_without_the_zeros() {
        let none = Score {
            score: 90,
            grade: "A".into(),
            expected: 8,
            hits: 8,
            off_time: 0,
            wrong: 0,
            missed: 0,
            extra: 0,
            timing_mean_ms: -4.0,
            timing_spread_ms: 9.0,
            notes: vec![],
            extras: vec![],
            tip: String::new(),
            chords_right: None,
            strums_on_time: None,
        };
        assert_eq!(tally(&none), "8 of 8 right  ·  on the beat");
        let some = Score { hits: 5, wrong: 2, missed: 1, timing_mean_ms: 24.4, ..none.clone() };
        assert_eq!(tally(&some), "5 of 8 right  ·  2 wrong  ·  1 missed  ·  24 ms late on average");
        let silent = Score { hits: 0, missed: 8, timing_mean_ms: 0.0, ..none.clone() };
        assert_eq!(tally(&silent), "0 of 8 right  ·  8 missed");
        let chords = Score { hits: 6, off_time: 2, wrong: 1, chords_right: Some(0.8), timing_mean_ms: -31.0, ..none };
        assert_eq!(tally(&chords), "6 of 8 strums on time  ·  2 off time  ·  1 chord wrong  ·  31 ms early on average");
    }

    #[test]
    fn chord_names_keep_clear_of_each_other_and_inside_their_bar() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let bar = |names: &[(i64, &str)]| BarCell {
            index: 0,
            t0: 0.0,
            t1: 2.0,
            slots: names.iter().map(|&(beat, c)| BarSlot { beat, chord: c.into(), numeral: String::new(), key: String::new() }).collect(),
        };
        let bars = [
            bar(&[(0, "B5")]),
            bar(&[(0, "D♭5"), (2, "Cmaj7"), (3, "B♭m")]),
            bar(&[(0, "E♭5"), (1, "E♭sus2"), (2, "G♭dim"), (3, "G♭sus2")]),
        ];
        // the fonts arrive with the second pass
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                for width in [190.0, 240.0, 320.0] {
                    let inner = egui::Rect::from_min_size(egui::pos2(10.0, 0.0), egui::vec2(width, 80.0));
                    for b in &bars {
                        let names = chord_names(ui.painter(), b, inner, 4.0, Color32::WHITE);
                        assert_eq!(names.len(), b.slots.len());
                        assert!(names[0].0 >= inner.left() && names[0].1.size().y > 8.0);
                        for w in names.windows(2) {
                            assert!(w[0].0 + w[0].1.size().x < w[1].0, "{width}: {} runs into {}", w[0].1.text(), w[1].1.text());
                        }
                        let (x, last) = names.last().unwrap();
                        assert!(x + last.size().x <= inner.right() + 6.1, "{width}: {} leaves the bar", last.text());
                    }
                }
            });
            out.textures_delta.clear();
        }
    }
}
