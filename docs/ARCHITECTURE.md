# Architecture

Woodshed is a Cargo workspace. One pure engine sits at the centre; thin crates around it deal with the outside world:

- the file system,
- sound devices,
- the network, used only for the one-time model download,
- the screen.

```
crates/
  woodshed-core    analysis, teaching layer, scoring. No I/O; `unsafe` forbidden
  woodshed-audio   decode any common format, resample, time-stretch, capture and playback
  woodshed-stems   stem separation: model registry, consented download, STFT, inference
  woodshed-cli     command-line front end: analyse, separate, score
  woodshed-app     desktop app (egui): library, lesson, play-along, history
web/               the TypeScript prototype; the golden reference for the port
testdata/          example tracks and golden outputs rendered by the prototype
```

## The two stages

1. **Transcribe, once per song.** This stage is expensive.
   - Input: `transcribe(samples at 22.05 kHz, settings)`.
   - Output: a `Transcription`, which holds:
     - the beat grid;
     - notes, each with its techniques, string and fret;
     - for the rhythm part, chords and strums.
2. **Teach, again after every edit.** This stage is cheap and pure.
   - `build_lesson` takes a `Transcription` and returns a `Lesson`. It covers the lead and bass parts:
     - phrases, the key and the scale box;
     - insights, mnemonics, drills and variations.
   - `build_chord_lesson` takes a `Transcription` and returns a `ChordLesson`. It covers the rhythm part:
     - the chart, the form and the shapes;
     - Roman numerals, strums and change drills.

The data model (`types.rs`) is JSON-compatible with the web prototype, so a song exported from one opens in the other.

### Analysis pipeline (`transcribe.rs`)

| Stage | Module | Method |
|---|---|---|
| Line pitch | `pitch.rs` | Melodia-style salience over 20-cent bins, then Viterbi with an L1 jump cost (distance transform), voicing filter and harmonic refinement |
| Notes | `notes.rs` | Cuts the contour at jumps and gaps. Inside each piece it classifies bends, releases, vibrato, slides, dives and tremolo, plus hammer-ons, pull-offs and taps |
| Tempo and beats | `tempo.rs` | Autocorrelation tempo with a log-normal prior, then dynamic-programming beat tracking (Ellis 2007) and a downbeat from kick accents |
| Chords | `chords.rs` | Treble and bass chroma per beat, harmonic templates and Viterbi over beats with a change penalty |
| Strums | `strums.rs` | Mid-band spectral flux, gated by tonal evidence so drums do not count as strums |
| Fingering | `fretboard.rs` | Viterbi over string, fret, index position and finger, with costs for reach, shift speed and broken connections |

## Choosing who listens (`scout.rs`, `plan.rs`, `engines.rs`, `referee.rs`)

No single engine is best on every recording, so the choice is made per recording, in four steps
that each do one thing:

1. **The scout** reports facts: is the tone clean or driven (median crest factor of one-second
   windows), and does a band play under it (energy below 65 Hz).
2. **The planner** is one small table from those facts, and the engines at hand, to a plan. In
   doubt it asks for agreement: trusting one engine wrongly costs far more than asking needlessly.
3. **Engines** sit behind a trait (`NoteEngine`). Woodshed's own listener is always there and
   needs no download. An engine's answer is checked before use (finite, possible, not noise).
4. **The referee** combines answers. An engine that fails, or shares under a quarter of its notes
   with the built-in listener, is left out, and the report says so. The built-in answer stands.

Without the beat model every plan is the built-in listener, and results are exactly those of
`transcribe`. Notes and beats have this seam; chords get theirs with their first second engine.

### The beat engine (`beats.rs` in the core and in `woodshed-stems`)

Beat This! (small, MIT licence) marks how likely a beat and a downbeat is in every 20 ms frame.
The core turns that into a grid: the one regular pulse, in bars of three or four, that explains
the marks best, so a quiet bar leaves no gap. When the marks are weak it says so and the built-in
tracker takes over. It runs in onnxruntime, about 1 s for 30 s of audio on four cores (tract took
a minute). `tools/models/export_beats.py` builds the file from the authors' checkpoint, in the
`models` workflow. The app offers it from the tempo button and with stem separation, and
`woodshed models install beats` gets it for the command line. It listens once to the whole song,
drums and all, and every part shares the answer, also when a part is analysed from its stem.
`woodshed bench --beat-model FILE` judges it.

F1 on real recordings the model was not trained on (GTZAN; 75 clips, 25 of each; the decoder was
chosen on 75 others). Beats within 70 ms, as the click plays them, and bar lines:

| | beats, built-in | beats, model | bars, built-in | bars, model |
|---|---|---|---|---|
| rock | 0.702 | 0.873 | 0.482 | 0.690 |
| metal | 0.756 | 0.791 | 0.345 | 0.682 |
| blues | 0.644 | 0.702 | 0.210 | 0.392 |

Known weakness: it can count at double time (the solo example, 100 BPM, comes out at 200). The
built-in tracker is no better judge of that: where the model says twice the tempo, each was right
8 times of 18, so there is no rule for it:
the player picks half or double time next to the tempo (`paced`), and the lessons are rebuilt on it. GuitarSet cannot judge this model; it was trained on it.

### `woodshed bench`

Scores a folder of recordings against `NAME.jams`, a corrected song in `NAME.truth.json`,
or [manual video observations](fingering-audit.md#checking-your-own-footage) in
`NAME.frames.json`. Annotations are scored after fingering. The position score requires
the correct string and fret while a note sounds. The finger score additionally requires
the labelled finger. Results for `NAME.GROUP.wav` are averaged by group. `--save` and
`--against` catch declining scores. `--recorded` evaluates a model from answers
computed elsewhere.

Earlier pitch and onset tests used twelve GuitarSet solos, as recorded, through a
simulated amplifier, and with a band 15 dB below; note F1 (pitch, and start within 50 ms):

| | clean | driven | driven + band |
|---|---|---|---|
| built-in | 0.818 | 0.670 | 0.665 |
| planned, with Riley's FL guitar model | 0.911 | 0.800 | 0.800 |
| planned, with Riley's GAPS guitar model | 0.896 | 0.793 | 0.798 |

The distortion is simulated and the set is small, and the thresholds were set looking at these
same files: real driven recordings have to confirm it. Beats on these unaccompanied solos score
only about 0.5, the weakest number here.

## From pitch to fretting fingers

For lead guitar, `clean_lead` checks short fragments under 100 ms with confidence below 0.3.
It compares the upper partials of the tracked pitch with its harmonic energy. Bends, slides
and locked notes bypass the check. A short octave with its own clear attack can survive
octave correction. Repeated peaks or a repeating pattern help distinguish taps from string
skips. A slide starts at the estimated beginning of the glide between pitch plateaus.

`assign_fingering` searches a whole line. Each state records the string, fret, index position
and finger. Open strings and taps leave the fretting hand free to move. The costs favour
staying in position while a note rings, repeating a note with the same finger, avoiding a
wide gap between ring and little fingers, and leaving support behind bends.

- **Reach** varies with fret spacing and instrument. The bass favours fingers 1, 2 and 4
  low on the neck. Frets past 22 on guitar or 21 on bass cost extra, with a limit of 24.
- **Shifts** have a nominal cost of 50 ms plus 12 ms per fret of travel. The search
  considers both onset spacing and the silence available to move.
- **Legato** requires a connected change on one string. Two fretted notes in a hammer-on
  or pull-off need ordered fingers in one position. A slide uses one finger and moves the
  hand by the same distance as the pitch. A broken connection reverts to a picked note
  unless the user locked the note.
- **Chords** use separate voicings. In drop tunings a partial shape can leave the low
  string silent where a full barre would require one finger at two frets. The low strings
  still work together for one-finger drop power chords.

**Where the costs come from.** A pitch alone does not say which string was played, so the costs
that decide it were set on recordings where the string is known: GuitarSet, Guitar-TECHS and
EGSet12 for guitar, IDMT-SMT-Bass-Single-Track for bass. Three things came out of it:

- Leaving a position costs 0.7 plus 0.1 per fret, more than a string crossing or a doubtful tie.
- A hammer-on or pull-off that cannot be played as one costs 0.6. Through an amplifier picked
  notes often sound tied, so this is weak evidence. At 8.0 the hand leapt across the neck to
  save ties nobody had played. A measured glide, or the pull-off after a tap, costs 2.0.
- Guitar solos live above the first frets and rarely use open strings. Bass lines live in the
  first four frets. Each instrument pays 0.04 per fret for leaving its home.

The [audit](fingering-audit.md#against-the-strings-real-players-used) has the results. After a
change here, run `node tools/golden.ts ../testdata lessons` in `web/`: the web engine rebuilds
the golden lessons and the Rust engine has to agree with them.

The estimates describe a typical reach. If every path conflicts with a constraint the search
can still return the least costly path. `fingering_problems` checks the result independently.
`tests/playable.rs` exercises the example lessons, specific transitions and 1,800 random
phrases in six tunings. See the [fingering audit](fingering-audit.md) for measurements.

### Turning the neck

`neck.rs` draws in board coordinates (along the string from the nut, across from the low
string) and maps them to the screen through four corners. *Across* and *Upright* differ only in
where the corners are; *Player's eye* looks through a pinhole camera (`camera.rs`) at a neck of
true dimensions; left-handed mirrors them. Labels, the strum arrow and the pull-off flick take
their directions from the mapping, so every view and both hands come out right without special
cases.

## One key per song, told in plain words (`song.rs`)

Each part alone can be fooled: a solo drags the chord detector toward its own notes, a bass line
cannot tell C major from A minor, a clip cut mid-phrase ends on a fragment. `song_key` pools the
chords and every analysed line into one pitch-class histogram, then weighs the keys that fit it
nearly as well on what tells them apart: what the harmony treats as home (`home_evidence`; the
last chord counts by how much of a bar it holds) and how much the bass rests on the tonic. The app
rebuilds every lesson in that key whenever a part finishes (the built-in examples are three
different songs and keep their own). On a real song where the chords alone said B♭ minor, the
song now reads E♭ minor in all three parts.

`song_story` tells the progression for one part: the key and what it sounds like, the chords in
order (power chords folded into the full chord on the same root), the chords' roles as a little
story, a known name for the loop, the part's job over it, and the theory behind a disclosure. When
the chords came through unclearly it says so.

## Twin guitars (`harmony.rs`)

Two guitars playing one melody in parallel thirds or sixths (Iron Maiden, Thin Lizzy, the
Allman Brothers) defeat a one-line tracker: it follows whichever is louder, and with two of equal
weight it hops between them. After the lead is transcribed, `find_harmony` looks under each note
for a steady second voice a third or a sixth above or below (salience at that pitch, at least 35%
of the lead's and a clear peak over the semitones beside it). A phrase counts as harmonised when
at least 60% of its notes have one and the intervals are consistently thirds or consistently
sixths: ringing chord tones mix the two and are turned away. In a harmonised phrase the two lines
are rebuilt as upper (Guitar 1, the lead's `notes`) and lower (Guitar 2, `harmony`), which also
undoes the tracker's hops; a note whose partner was not heard (a bend, a very short note) gets the
parallel diatonic interval from the nearest one that was.

Fourths and fifths are not searched: a single note's own overtones put salience there.

Tests (`tests/twin_guitars.rs`), on rendered guitars: equal-loudness thirds give both lines 83%
note for note, sixths and a quieter second guitar 100%; one guitar alone, and one guitar letting
arpeggiated chord tones ring over each other, give no harmony. The real single-guitar solo used
in the other tests gives none either. In the app the solo then shows *Guitar 1 · upper line* and
*Guitar 2 · lower line*: lesson, tab, scoring and synth guide follow the choice.

Not yet: telling apart guitars that *trade* a solo (one plays, then the other). That needs the
stereo position of each phrase, as twin guitars are usually panned apart; the `--channel left`,
`right` and `side` options of `woodshed analyse` can isolate a hard-panned guitar meanwhile.

## Progressive music: key changes, tempo changes, odd meters

`tests/progressive.rs` stresses the analysis with what a progressive-metal song throws at it,
written for the tests (no recordings): 16ths at 180 BPM, sextuplets at 140, five-string sweeps,
chromatic runs, harmonised 16ths, guitar and keys in octave unison, 3/4, 5/4, 7/4 and 7/8, a
tempo change from 120 to 168, a modulation from E minor to G minor, a seven-string riff on low B
and a six-string bass line from low B to the high C string. Each checks the notes found, that
nothing is made up, that every fingering is playable, and that no second guitar is invented.

- **Key changes** (`song::key_sections`). A Viterbi pass over the chords, with the twelve key
  signatures as states: each chord costs the share of its notes outside the signature (the
  minor key's raised seventh costs less), and changing signature costs as much as three seconds
  of chords that do not fit. A borrowed chord stays a colour; a few bars from another key make a
  new section. Sections shorter than 8 s fold into their neighbours; each section then picks
  its major key or its relative minor on what it treats as home. The chord card for a song with
  two or more sections is told key by key (`song_story_in`), with how far to move a shape.
- **Tempo changes** (`tempo::tempo_sections`). The tempo is measured in 6 s windows, each held
  to 0.6–1.7x the song's tempo so it cannot jump to half or double time. Runs that agree on a
  tempo at least 7% away from their neighbours for 15 s become sections, each beat-tracked on
  its own. The sectioned grid replaces the single one only if its beats land on clearly more
  onsets, or on as many with a much steadier pulse. Songs in one tempo come out exactly as
  before.
- **Odd meters** (`chords::meter_from_chords`). Chords change on the bar line, so in the right
  meter nearly all the chord-change weight falls on one beat of the bar. 3, 5 or 7 replaces 4
  only when it gathers at least 75% of the weight, 25 points more than 4 does.
- **Uneven odd meters** (`chords::eighth_meter`). A 7/8 grouped 2+2+3 has no steady quarter-note
  beat: the tracker lands on a beat that does not divide the bar, and no meter of whole beats
  gathers the chord changes. Then the beat is split into its eighths (by 2, 3 or 4), the eighth
  grid placed on the onsets (`tempo::pulse_grid`), the chords heard again on it, and the bar
  length is the odd number of eighths (5 to 15) where the changes gather (at least 75%). The
  grouping into 2s and 3s is the one whose group starts carry the strongest accents. The grid
  then counts eighths: `beat_unit` 8, `groups` [2, 2, 3]. Music in a steady beat never gets
  here: it is left alone whenever a meter of 3 to 7 whole beats gathers 60% of the changes.
- **Solos across a key change** (`lesson::build_lesson` with `Overrides::sections`). Each phrase
  is taught in the key of the section it sits in: its own key analysis (from that section's
  notes, in the key the song chose), scale fit, degrees, note names, box, insights and
  variations. `Phrase::key` carries it when it differs from the lesson's.

## Indie rock: pumping bass and guitars panned apart

Bands like The Strokes write simple chords but layer them in a way that defeats a mono
transcriber: a bass pumping the same root in eighths, and two guitars playing different parts,
one hard left and one hard right. Both are tested in `tests/indie.rs` with music written for
the tests.

- **Repeated bass notes** (`transcribe::split_repeats`). Eight eighths on one pitch are one long
  pitch contour, so the segmenter saw one note. Each bass note's envelope is read through a
  lowpass just above its fundamental (100, 160 or 250 Hz, so the guitars do not fill the gaps);
  a dip at least 6 dB below the level on both sides within 60 ms is a new pluck, and the note is
  cut where the level rises again. Parts shorter than 80 ms, bends, slides and tremolo are left
  alone. The example bass went from 96% to 100% of its notes found.
- **Guitars panned apart** (`stereo.rs`). A stereo file whose side signal (L−R, 150 Hz–5 kHz)
  carries more than 12% of the mid's energy is also transcribed channel by channel. If each side
  holds at least eight notes and they share less than half of them (same pitch, onsets within
  50 ms), the two sides are different parts. The app then offers **Both sides**, **Left guitar**
  and **Right guitar**, each with its own lesson. A double-tracked part (the same riff on both
  sides, a few ms apart) shares its notes and stays one part. In the test mix the riff went from
  59% found (36% invented) in the mono mix to 94% (none invented) from its own side.

## Parity with the prototype

The TypeScript engine was built and checked first against the reference material. The Rust port is checked against its output:

- `tests/golden.rs` transcribes the three example tracks. Notes, chords and strums must match the prototype within small timing tolerances; pitches and techniques must match exactly. Today every value is identical.
- `tests/lessons.rs` builds all six golden lessons and requires zero differences, text included.
- The one deliberate departure: the bass goldens include the notes found by `split_repeats`,
  which the prototype merged.
- `tests/examples.rs` renders the example tracks with the ported synths. After 16-bit quantisation the result must equal the prototype's WAVs. Today every sample is identical.

Exact parity rests on a few JavaScript rules, implemented in `js.rs`:

- `Math.round` rounds halves up.
- `toFixed` rounds the exact binary value: `1.005` gives `"1"`, but `0.125` gives `"0.13"`.
- Object keys enumerate with array indices first, then in insertion order.
- `Float32Array` stores values as `f32`, while the arithmetic runs in `f64`.

Sorts are stable. Map iteration follows insertion order. Where the prototype compared objects by identity, the port compares indices.

## Stem separation

**Six stems since 0.1.2.** The default model is HTDemucs's six-stem version (`htdemucs_6s`): drums,
bass, guitar, piano, vocals and the rest. The four-stem model kept guitars and keys together in
"other", so a guitar lesson from a band with a keyboard player was half keyboard. On a test mix of
a real guitar, bass and drums with an electric-piano part at the guitar's level, the guitar comes
out at **11.0 dB** SDR from `htdemucs_6s`'s guitar stem against **0.0 dB** from the four-stem
"other" (the keys stay in it whole). (The guitar reference was itself a `htdemucs_6s` stem, which
flatters it somewhat; not by 11 dB.) The six-stem model is smaller, 115 MB against 174 MB. The
Rust pipeline matches PyTorch's normalised `apply_model` at 74–94 dB on all six stems. The app
mixes the six as Drums, Bass, Guitars, Keys, Vocals and Everything else; guitar parts are analysed
from the Guitars stem by default.

For lead analysis, the desktop and CLI auto mode pass the original mono section to
`transcribe_checked`. At a guitar-to-mix energy ratio below 0.01 the listener compares
both transcriptions. Only a substantial improvement in confident note duration together
with fragmentation or lost sustain switches the lesson to the mix. The returned
`settings.stem` records the selected input. A fallback skips the unreliable stereo stem
views. The mixer and exported stems remain untouched. See the [measurement and limits](fingering-audit.md#model-comparison).

An imported track keeps separate guitar and bass tunings. Reanalysis increments a
generation number. Replies for a previous generation cannot change the guide, lesson,
progress indicator or stereo voices. The examples retain their written positions.

**What was considered and not adopted.** The band-split RoFormer family is clearly stronger: on
MVSep's guitar test set BS-RoFormer SW reaches about 9.1 dB guitar SDR where Demucs 6-stem gets
about 5.2. Its weights, however, were published with no licence (the original host is gone; the
mirrors state none), and they are 699 MB. Woodshed does not download weights it has no right to
pass on. If a clearly licensed RoFormer guitar model appears, the separator interface (a core that
maps a segment to stems) is the place for it.

Two separators, chosen with `--engine` (default `auto`):

| | HTDemucs (default) | MDX-Net (fallback) |
|---|---|---|
| Model | Hybrid Transformer Demucs, Meta AI, MIT licence | KUIELab MDX-Net "A", one model per stem, CC BY 4.0 (the files are byte for byte those of the authors' Zenodo record) |
| Stems | drums, bass, other, vocals, guitar and piano in one pass | bass, or other (guitars and keys) |
| Size | 115 MB model + onnxruntime library (25–45 MB) | 29.7 MB per stem |
| Runtime | onnxruntime 1.31.1, Microsoft's release build, loaded at run time | tract, pure Rust |
| Speed (4 cores) | about half the track's length | about the track's length |
| Platforms | Linux x64/arm64, macOS arm64, Windows x64/arm64 | everywhere |

**Historical comparison.** An earlier dense test measured the combined guitar and keyboard stem alongside bass. The table gives signal-to-distortion ratios in dB. The separate guitar output in the six-source model needs its own evaluation.

| | bass | other (guitars, keys) |
|---|---|---|
| the mix itself | −3.7 | 2.1 |
| MDX-Net A | 8.6 | 3.2 |
| HTDemucs | **11.9** | **14.9** |

MDX-Net remains available on platforms without an onnxruntime build and for users who prefer a pure Rust runtime.

**HTDemucs signal path** (`src/demucs.rs`, a port of `demucs.htdemucs` and `demucs.apply`):

1. Normalise the track by the mean and standard deviation of its mono mix.
2. Cut it into 7.8 s segments every 5.85 s (overlap 0.25). A short last segment is centred and filled with real neighbouring audio where there is some.
3. Per segment: reflect padding, then a normalised torch-style STFT (n_fft 4096, hop 1024, periodic Hann), without the Nyquist bin and two edge frames, as `[L re, L im, R re, R im] × 2048 × 336`.
4. The network core (ONNX, in onnxruntime) returns each source's complex spectrogram and waveform; the spectrogram goes through the inverse STFT and the two are summed.
5. Blend the segments with triangular weights and undo the normalisation.

The ONNX file is the network core only: both U-Nets and the cross-domain transformer. It is exported from Meta's official checkpoint by `tools/models/export_htdemucs.py`, run by the `models` workflow, which attests the build's provenance and attaches the file to a release. The export is reproducible: a local run gives a file with the same SHA-256 as the release.

**Checks:**
- `tests/models.rs` (run with the files present): the Rust pipeline against PyTorch's own `apply_model` on the same mix, 78–85 dB SNR on every stem; tract against onnxruntime for MDX-Net, 117 dB.
- The export script checks its core against the full PyTorch model (identical) and onnxruntime against PyTorch (75–97 dB).

**Download policy.** Nothing is fetched until the user agrees, and the prompt names each file, its size, its source and its licence. Each fetch:
- uses HTTPS to a URL compiled into the app;
- is capped at its pinned size and checked against its pinned SHA-256;
- is written to a temporary file and renamed into the models folder.

onnxruntime comes as Microsoft's release archive. The archive is pinned; only the library is unpacked from it, and the library is pinned too. Its hash is checked again right before it is loaded. `woodshed models install htdemucs --from FILE --runtime-from ARCHIVE` installs copies you already have, under the same checks.

**Uses of the stems:**
- the separated stem goes to the analyser;
- the mix minus that stem becomes the backing track for play-along.

## Playback: voices and the mix

The plucked-string synths (`synth.ts`, `strumsynth.ts` and their Rust ports) are part of the test signal: the golden transcriptions and the example WAVs depend on them sample for sample. They are therefore never changed in place. What you hear when you press play goes through a separate layer, `web/src/engine/voice.ts`:

1. **Raw strings.** The synths render with `tone: false`, which skips their built-in drive and speaker filter. Their new options (pick position, pick noise, detune, seed) default to the old behaviour, so the tests are unaffected.
2. **Doubling.** For lead, a second take 4 cents sharp, with a different pick position and noise, is mixed in at −5 dB. This gives the slow shimmer of a real string vibrating in two planes. Rhythm is double-tracked: a second performance 5 cents flat, 11 ms late, with a different strum seed, the way rhythm guitars are recorded.
3. **Amp.** High-pass at 90 Hz, a mid push at 800 Hz, then an asymmetric tanh clipper (biased, so it adds even harmonics like a valve stage) at 2× oversampling, with DC removal.
4. **Cabinet.** Peaks at 110 Hz (thump) and 2.4 kHz (presence), a dip at 420 Hz, then a steep roll-off above 4.8 kHz. The bass has its own chain: fingerstyle pluck, light compression, body at 80 Hz, growl at 900 Hz, low-pass at 3.5 kHz.
5. **Room.** A small Schroeder reverb (four damped combs, two all-passes) mixed at 12% for guitar and 4% for bass.

Playback renders at 32 kHz: the cabinet removes everything above about 6 kHz, so a higher rate would only cost time. A 90-second line renders in under 3 seconds in the worker.

**The mix.** The browser cannot separate stems, so the web lab brings a part forward in two ways:

- **Focus.** The `<audio>` element is routed through WebAudio: low shelf, peak and high shelf, set per part. Lead lifts 2.2 kHz and cuts below 250 Hz. Rhythm lifts 1.1 kHz. Bass lifts below 140 Hz and cuts the mids and highs. Gain is reduced by half the boost, so more focus does not just mean louder.
- **Guide.** The synth renders the part for the selected region with no count-in and no clicks, and plays it in sync with the recording. Every half second the element's clock and the audio clock are compared, and the guide is re-aligned when they drift more than about 40 ms.

Both feed a limiter in front of the speakers. Levels are stored on the device (`woodshed.mix.v1`). With real stems, `woodshed separate` writes `NAME.focus-STEM.wav` with `focus_mix`: the stem raised by the chosen number of dB, then the whole file scaled so it peaks no higher than the original.

## Scoring

Scoring compares a take with the lesson's notes:

1. **Detect.** Woodshed detects pitch and onsets in the take. A guitar DI or a microphone through headphones keeps the backing out of the take.
2. **Segment.** The take is cut into played notes.
3. **Align.** Dynamic programming matches the played notes to the expected ones. Pitch distance, onset distance, skips and extra notes each cost something, so a single slip does not shift every later note.

For each phrase this gives:

- hit rate;
- pitch error in cents;
- timing offset (mean and spread);
- coverage.

Those combine into a 0–100 score and a grade. Woodshed picks the single most useful tip, such as "you rush the triplets in bar 3". The phrase's spaced-repetition interval is then updated.

The rhythm part is scored differently: chroma matching per chord, plus strum timing against the grid.

The delay of the audio setup (output plus input) is measured once in the desktop app (*Settings > Measure*, see below), or given with `--latency` on the command line, and is removed before any timing is graded.

## The desktop app (`woodshed-app`)

The app is an egui window around the same core. Decoding, analysis, separation and scoring run on worker threads and report back over a channel, so the window never blocks. All three parts are analysed as soon as a track opens; switching parts is instant.

### Playback engine (`engine.rs`)

- **One clock.** The audio callback owns playback. It renders at 44.1 kHz, and the UI only sends commands (play, stop, gains, click) over a lock-free channel and reads the position from atomics. A linear resampler adapts to the device's own rate.
- **Sources, not a premixed buffer.** The mix (or the six stems) and the synth guide are cut at the same positions and summed in the callback. A gain change, such as *Focus* or a stem slider, is heard within one buffer, with no re-render. Old buffers are passed back to the UI thread to be freed, so the callback never deallocates.
- **Count-in and click.** Clicks are scheduled in song time from the beat grid, with an accent on the downbeat, and stretched along with the music.
- **One playhead.** Play goes from the playhead to the end of the song; *Repeat* gives the engine a stretch to go round in instead. Pausing leaves the playhead where the sound stopped. Whatever stops, jumps or goes round fades into what comes next, so nothing clicks.
- **Runs.** Each press of play has its own number, and the engine reports its position and its end together with that number. The UI can then tell "this has ended" from "the engine has not got to it yet", which look the same in the atomics for a moment.

### Slower without lower (`stretch.rs`)

Slowing down uses WSOLA (waveform-similarity overlap-add): 2048-sample Hann windows with a 1024 hop. Each window is taken from where its waveform best continues the last one, within ±512 samples. The search runs first on a 4× decimated signal, then refines at full rate, so it fits the real-time budget. Pitch is unchanged. The tests check 82 Hz, 220 Hz and 659 Hz tones at half speed, and that the level stays steady.

### Play along and score

1. **Arm.** *Play along* (this phrase, or from the playhead to the end) opens the input device and waits for its first block. Only then does playback start. Inputs can take a second or more to wake, and starting the music first would lose the opening notes.
2. **Count in.** The take's time zero is the first count-in click, in song time. That is what `TakeSetup::take_start` records, together with the region, the speed and the latency.
3. **Listen.** While you play, each input block goes through YIN pitch detection (38–1400 Hz). The live row shows the note you should play, its string and fret, and the note you are playing: ✓, octave or ✗.
4. **Score.** When the region ends, the take goes to `woodshed-core`'s `transcribe_take` and `score_take`: the same code as `woodshed score`, so the app and the command line always agree. A take that is too short or silent is rejected with a reason rather than given a grade.

If no audio arrives within 3 seconds, the app says whether the input or the output is at fault instead of waiting.

### Latency calibration (`calib.rs`)

Every audio setup delays what you play relative to what you hear: output buffer, converter, input buffer. *Settings > Measure* finds that delay so the scorer can remove it.

1. **Same path as a take.** The input arms first, then the engine plays 10 clicks 0.6 s apart (`Cmd::Clicks`, which needs no track). So the number measured is exactly the offset a take will show.
2. **Find each click.** The input is first-differenced (removing hum and DC, sharpening attacks) and cut into 0.5 ms energy blocks. In each click's window, from 0.2 s before it to 0.4 s after, the strongest transient must stand 11 dB above the recording's quiet floor. Its onset is where the energy first rises out of the floor before that peak.
3. **Summarise.** Woodshed needs at least 6 of 10 clicks. It drops outliers beyond 3 MADs and reports the median, with the spread (1.4826 × MAD). If the spread is over 35 ms the hits were too uneven, and the user is asked to try again.

It works two ways, and tells the user which one it saw. With a microphone, the clicks come back through the air: the hits are steady to about a millisecond, and the value is exact. With an instrument through an interface (headphones on, so the clicks never reach the input), the player strums muted strings on each click. That value includes the player's own feel, and the dialog says so. A hit up to 0.2 s early is still matched to its own click, so a player who rushes is not mistaken for a very slow sound card.

On the test rig (PulseAudio loopback) it measured 50 ms. A take scored with that setting then read +1 ms, against +46 to +59 ms before.

### Moving strings (`motion.rs`, drawn in `neck.rs`)

The neck can show what the hands do while the music plays. It is meant to teach, not to decorate: every movement stands for something the player must do, and it can be switched off (S).

- **Driven by song time, not wall time.** `motion::for_notes(notes, t)` and `motion::for_strum(frets, strums, grid, t)` are pure functions of the playback position. At 50% speed the hands move at half speed, and the same instant always looks the same. They are unit-tested without a window.
- **Ringing.** A struck string vibrates between the fret that stops it and the bridge: a node at the fret and a blur band toward the bridge. The band decays while the note sounds, then damps quickly. A pick or strum first pulls the string aside for 40 ms.
- **Techniques.** A bend pushes the string toward its neighbour, along the note's own pitch contour when the analysis has one; a full bend moves it most of the way. Release and prebend follow from the note, and finger vibrato rocks it. A slide moves the finger along the neck. A hammer-on lands hard (the dot swells), a tap sends out a ring, and a pull-off flicks off sideways. Each gets a short label while it happens.
- **Strums.** A hit's direction comes from the beat grid: on the eighth-note beats it is down, between them up. A down-stroke reaches the low strings first and plays every string of the chord shape. An up-stroke is lighter and catches the top four. Strings are 18 ms apart, so the sweep is visible, and muted strings (×) stay still.
- **The fretting hand** (`hand.rs`). Each line caches a press plan when its lesson is built. The search supplies `Note::hand` and `Note::finger`, both derived and omitted from saved songs. The hand, finger labels and lesson use those choices. A repeated note can stay down, a pull-off prepares the lower finger, and an open string clears the fingers above it. The string and fingertip call the same `motion::fret_at` for a slide. A recorded pitch curve already includes vibrato. When no curve is available the renderer estimates the gesture. The palm follows nearby strings while the fingertips move independently. `glove.rs` solves the joints from each fingertip back to the knuckle and paints a translucent hand. The F key toggles it. On the chord page `hand::chord` lays a barre flat.
- **Player's eye** (`camera.rs`). The eye sits over the end of the neck, about half a metre away, on the bass side. That place is a judgement, not a measurement of any player. Framing a stretch of neck only zooms and crops, so the perspective stays the eye's own.
- **The pulse** (`tempo::steady_pulse`). `grid` follows the playing, which suits the lesson; a click must keep time. The pulse takes its tempo from how periodic the kick and bass are and its phase from a tight beat tracker, and is one for all parts of the song. None when the tempo changes or a bar is counted in eighths: the click then follows `grid`.
- **The click** (`engine.rs`) ducks the music by about 10 dB for some 30 ms. A louder click alone would not do: a modern master is already at full scale.
- **Following the song.** The phrase on show, its neck and hand, and the list (scrolled into view) go with the playhead, wherever it is put and while it plays. Pressing play brings the neck into view.
- **Cost.** About one quad strip per moving string per frame. The hand is painted again only when it moves, in rows shared by up to four threads: about 15 ms a picture on the machine it was measured on. The window repaints only while playing.

### The practice screen (`app/practice.rs`)

- **What you play from stays in view:** the tab (or the bars) and the neck, whatever the size of the window. Everything that explains the music comes below them, and a glimpse of it shows that the page goes on.
- **Controls do not move.** The timeline and the buttons stand at the bottom. What comes and goes (the input's level, a result) appears above them, so that no button slides under the pointer.
- **Half a screen is a normal size.** With the song on one side and a video on the other there are about 960 points. As the window narrows the words on the buttons get shorter, then the switches for the click move into the *Sound* menu, then the phrase list gives way to the timeline, which does the same work. In a low window the tab shows one line at a time and turns with the playhead.
- **One name for one thing.** Chords and notes are spelled in the song's key everywhere: the chart, the tab's notes, the live row and the tip after a take.

### Look and feel (`theme.rs`)

One module holds the design tokens and the few building blocks every screen is made of, so the look stays consistent and is changed in one place.

- **Colour has a job.** Red is for the one main action on screen (Play, Open a track) and for "playing now" (the current bar, the played part of the timeline). A chosen option is a tinted chip, never a solid red button. "Play along and score" is outlined in red, important but second.
- **Three surfaces, three text levels.** Background, panels (bars and sidebar) and cards. Text to read, supporting facts, labels. A unit test checks every text level against every surface for WCAG AA contrast (7:1 for body text), so a colour tweak cannot quietly make text unreadable.
- **Type.** Inter (Regular and SemiBold) for real weights. egui's `strong()` only changes colour, which is why headings used to look thin. DejaVu Sans is the fallback for ♭, ♯, ✓ and arrows.
- **Building blocks.** Cards; chip groups (segmented controls); tags for facts like "100 BPM"; sidebar rows with a number, title, subtitle and difficulty meter; the round play button; and the timeline. The timeline shows every phrase of the track as a block, lights the one being studied and how far it has played, and puts the playhead where it is pressed. Boxes, rings and sliders have an outline or a rail with a contrast of at least 3:1, on or off, and a test that says so.
- **Layout.** The content column is capped at 1120 px for a readable line length. Text cards sit in two columns when there is room. The transport bar appears only once a track is open.

### Text and fonts

egui's built-in fonts have no ♭, ♯ or ✓. The app adds DejaVu Sans as a fallback font, so note names render correctly on every system.

