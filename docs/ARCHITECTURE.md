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

Two separators, chosen with `--engine` (default `auto`):

| | HTDemucs (default) | MDX-Net (fallback) |
|---|---|---|
| Model | Hybrid Transformer Demucs, Meta AI, MIT licence | KUIELab MDX-Net "A", one model per stem |
| Stems | drums, bass, other (guitars and keys), vocals, in one pass | bass, or other |
| Size | 174 MB model + onnxruntime library (25–45 MB) | 29.7 MB per stem |
| Runtime | onnxruntime 1.31.1, Microsoft's release build, loaded at run time | tract, pure Rust |
| Speed (4 cores) | about half the track's length | about the track's length |
| Platforms | Linux x64/arm64, macOS arm64, Windows x64/arm64 | everywhere |

**Why two.** The user asked for separation that holds up in heavy mixes. On a dense test mix with known stems (distorted guitar, keys, drums and bass at once), signal-to-distortion ratio in dB:

| | bass | other (guitars, keys) |
|---|---|---|
| the mix itself | −3.7 | 2.1 |
| MDX-Net A | 8.6 | 3.2 |
| HTDemucs | **11.9** | **14.9** |

MDX-Net hardly separates guitars from keys and drums in a dense mix; HTDemucs does. MDX-Net stays as the fallback where onnxruntime has no build (Intel Macs) and for people who want no native library at all.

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
