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
| Fingering | `fretboard.rs` | Viterbi over string and fret candidates with hand-movement costs |

## Parity with the prototype

The TypeScript engine was built and checked first against the reference material. The Rust port is checked against its output:

- `tests/golden.rs` transcribes the three example tracks. Notes, chords and strums must match the prototype within small timing tolerances; pitches and techniques must match exactly. Today every value is identical.
- `tests/lessons.rs` builds all six golden lessons and requires zero differences, text included.
- `tests/examples.rs` renders the example tracks with the ported synths. After 16-bit quantisation the result must equal the prototype's WAVs. Today every sample is identical.

Exact parity rests on a few JavaScript rules, implemented in `js.rs`:

- `Math.round` rounds halves up.
- `toFixed` rounds the exact binary value: `1.005` gives `"1"`, but `0.125` gives `"0.13"`.
- Object keys enumerate with array indices first, then in insertion order.
- `Float32Array` stores values as `f32`, while the arithmetic runs in `f64`.

Sorts are stable. Map iteration follows insertion order. Where the prototype compared objects by identity, the port compares indices.

## Stem separation

- **Models.** Woodshed uses KUIELab's MDX-Net "A" models as ONNX files, one per target:
  - `bass`;
  - `other`, which holds guitars and keys.

  Each model is a 29.7 MB file. It takes a `[1, 4, 2048, 512]` spectrogram chunk (left and right channels, real and imaginary parts) and returns the same shape.
- **Inference** runs in [tract](https://github.com/sonos/tract), a pure-Rust inference engine, so there is no native runtime to ship or trust.
- **Signal path:**
  1. Short-time Fourier transform (STFT) in torch style, with a periodic Hann window and centre reflection padding. `n_fft` is 16384 for bass and 8192 for other, with a hop of 1024.
  2. Keep the first 2048 frequency bins and run the model on each chunk.
  3. Zero-pad the bins back, apply the inverse STFT, and overlap-trim the chunks.
- **Uses of the stems:**
  - the separated stem goes to the analyser;
  - the mix minus that stem becomes the backing track for play-along.
- **Download policy.** Models are fetched only after the user agrees. Each fetch:
  - uses HTTPS to a URL compiled into the app;
  - is checked against a pinned SHA-256 and a size cap;
  - is written to a temporary file and renamed into the cache directory.

  `woodshed models install --from FILE` installs a copy you already have, under the same checks.

Chunks run on up to four worker threads. `tests/models.rs` (run it with the model files present) checks two things:
- tract's output against onnxruntime's on the same input: 117 dB SNR;
- separation of a synthetic mix where the true stems are known: bass SDR goes from 1.4 dB to 9.3 dB.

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

A short latency calibration, a click and a play-back loop, removes the delay of the audio interface before any timing is graded.
