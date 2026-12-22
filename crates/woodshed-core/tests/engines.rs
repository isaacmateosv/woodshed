//! The seam between Woodshed and the engines it can use: with none, nothing changes; with a good
//! one, its plan is followed; with a broken one, the analysis still comes out.

mod common;

use common::{read_wav, testdata};
use woodshed_core::bench;
use woodshed_core::engines::{Activity, BeatEngine, EngineId, Engines, Heard, NoteEngine};
use woodshed_core::plan::NotePlan;
use woodshed_core::transcribe::{Report, TranscribeInput, transcribe, transcribe_with};
use woodshed_core::types::{Part, Settings, Transcription};

struct Fake {
    part: Part,
    answer: Result<Vec<Heard>, String>,
    asked: usize,
}

impl NoteEngine for Fake {
    fn id(&self) -> EngineId {
        "fake"
    }
    fn plays(&self, part: Part) -> bool {
        part == self.part
    }
    fn notes(&mut self, _: &[f32], _: f64) -> Result<Vec<Heard>, String> {
        self.asked += 1;
        self.answer.clone()
    }
}

fn input(x: &[f32], part: Part) -> TranscribeInput<'_> {
    TranscribeInput { samples: x, settings: Settings::for_part(part), title: "t".into(), id: "t".into(), created: 0.0 }
}

fn example(name: &str) -> Vec<f32> {
    read_wav(&testdata().join(format!("example-{name}.wav"))).0
}

fn with(x: &[f32], part: Part, f: &mut Fake) -> (Transcription, Report) {
    transcribe_with(&input(x, part), &mut Engines { notes: vec![f], beats: None }, &mut |_, _| {})
}

fn heard(tr: &Transcription) -> Vec<Heard> {
    tr.notes.iter().map(|n| Heard { t: n.t, d: n.d, p: n.p }).collect()
}

#[test]
fn without_engines_nothing_changes() {
    for (name, part) in [("lead", Part::Lead), ("rhythm", Part::Rhythm), ("bass", Part::Bass)] {
        let x = example(name);
        let (tr, report) = transcribe_with(&input(&x, part), &mut Engines::default(), &mut |_, _| {});
        assert_eq!(tr, transcribe(&input(&x, part), &mut |_, _| {}));
        assert_eq!((report.plan.notes, report.fell_back), (NotePlan::Builtin, vec![]));
    }
}

#[test]
fn a_note_only_one_engine_hears_does_not_count_in_a_band() {
    let x = example("lead");
    let own = transcribe(&input(&x, Part::Lead), &mut |_, _| {});
    let mut h = heard(&own);
    h.remove(5);
    h.push(Heard { t: 1.234, d: 0.1, p: 90 });
    let mut fake = Fake { part: Part::Lead, answer: Ok(h), asked: 0 };
    let (tr, report) = with(&x, Part::Lead, &mut fake);
    assert_eq!((report.plan.notes, report.fell_back), (NotePlan::Agree("fake"), vec![]));
    let mut want = own.notes.clone();
    want.remove(5);
    assert_eq!(tr.notes, want);
    // the beat and the chords do not depend on who heard the notes
    assert_eq!((tr.grid, tr.chords), (own.grid, own.chords));
}

#[test]
fn a_broken_engine_costs_nothing_but_its_opinion() {
    let x = example("lead");
    let own = transcribe(&input(&x, Part::Lead), &mut |_, _| {});
    let one = |t, d, p| Ok(vec![Heard { t, d, p }]);
    let answers = [
        Err("out of memory".to_string()),
        Ok(vec![]),
        one(f64::NAN, 0.1, 60),
        one(1.0, f64::INFINITY, 60),
        one(1.0, -1.0, 60),
        one(1.0, 0.1, 900),
        Ok((0..100_000).map(|k| Heard { t: k as f64 * 1e-4, d: 0.1, p: 60 }).collect()),
    ];
    for answer in answers {
        let (tr, report) = with(&x, Part::Lead, &mut Fake { part: Part::Lead, answer, asked: 0 });
        assert_eq!(tr, own);
        assert_eq!(report.plan.notes, NotePlan::Builtin);
        assert!(report.fell_back[0].starts_with("fake: "));
    }
}

#[test]
fn an_engine_is_asked_only_about_its_own_part() {
    let mut fake = Fake { part: Part::Bass, answer: Ok(vec![]), asked: 0 };
    let (_, report) = with(&example("lead"), Part::Lead, &mut fake);
    assert_eq!((fake.asked, report.plan.notes), (0, NotePlan::Builtin));
    fake.part = Part::Rhythm;
    with(&example("rhythm"), Part::Rhythm, &mut fake);
    assert_eq!(fake.asked, 0, "chords are not a note engine's business");
}

/// The floor under the built-in listener: the examples, whose notes are known.
#[test]
fn the_examples_are_heard_at_least_this_well() {
    for (name, part) in [("lead", Part::Lead), ("bass", Part::Bass)] {
        let text = std::fs::read_to_string(testdata().join(format!("golden/{name}.example.transcription.json"))).unwrap();
        let truth: Transcription = serde_json::from_str(&text).unwrap();
        let got = transcribe(&input(&example(name), part), &mut |_, _| {});
        let tp = |tr: &Transcription| tr.notes.iter().map(|n| (n.t, n.p)).collect::<Vec<_>>();
        let m = bench::notes(&tp(&truth), &tp(&got));
        let b = bench::beats(&truth.grid.beats, &got.pulse.as_ref().unwrap_or(&Box::new(got.grid.clone())).beats);
        eprintln!("{name}: notes {m:?} beats {b:?}");
        assert!(m.f1 > 0.85, "{name}: {m:?}");
        assert!(b.f1 > 0.9, "{name}: {b:?}");
    }
}

struct Drummer(Result<Activity, String>);

impl BeatEngine for Drummer {
    fn id(&self) -> EngineId {
        "drummer"
    }
    fn listen(&mut self, _: &[f32], _: f64) -> Result<Activity, String> {
        self.0.clone()
    }
}

#[test]
fn a_beat_engine_sets_the_grid_and_the_click_and_a_broken_one_changes_nothing() {
    let x = example("lead");
    let own = transcribe(&input(&x, Part::Lead), &mut |_, _| {});
    let run = |a| {
        let mut d = Drummer(a);
        transcribe_with(&input(&x, Part::Lead), &mut Engines { notes: vec![], beats: Some(&mut d) }, &mut |_, _| {})
    };
    let n = x.len() / 441 + 1;
    // 100 BPM, the third beat a downbeat
    let mut a = Activity { hop: 0.02, beat: vec![-6.0; n], down: vec![-6.0; n] };
    for (k, f) in (10..n).step_by(30).enumerate() {
        a.beat[f] = 4.0;
        a.down[f] = if k % 4 == 2 { 4.0 } else { -4.0 };
    }
    let (tr, report) = run(Ok(a));
    assert_eq!((report.plan.beats, report.fell_back), (Some("drummer"), vec![]));
    let click = tr.pulse.unwrap();
    assert!((click.bpm - 100.0).abs() < 0.5, "{}", click.bpm);
    assert!((click.beats[click.downbeat] - 1.4).abs() < 0.03);
    for broken in [Err("no".to_string()), Ok(Activity { hop: 0.02, beat: vec![-8.0; n], down: vec![-8.0; n] })] {
        let (tr, report) = run(broken);
        assert_eq!(tr, own);
        assert_eq!((report.plan.beats, report.fell_back.len()), (None, 1));
    }
}
