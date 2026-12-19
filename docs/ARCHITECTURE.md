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
- **Sources, not a premixed buffer.** The mix (or the four stems) and the synth guide are cut at the same positions and summed in the callback. A gain change, such as *Focus* or a stem slider, is heard within one buffer, with no re-render. Old buffers are passed back to the UI thread to be freed, so the callback never deallocates.
- **Count-in and click.** Clicks are scheduled in song time from the beat grid, with an accent on the downbeat, and stretched along with the music.

### Slower without lower (`stretch.rs`)

Slowing down uses WSOLA (waveform-similarity overlap-add): 2048-sample Hann windows with a 1024 hop. Each window is taken from where its waveform best continues the last one, within ±512 samples. The search runs first on a 4× decimated signal, then refines at full rate, so it fits the real-time budget. Pitch is unchanged. The tests check 82 Hz, 220 Hz and 659 Hz tones at half speed, and that the level stays steady.

### Play along and score

1. **Arm.** *Play along and score* opens the input device and waits for its first block. Only then does playback start. Inputs can take a second or more to wake, and starting the music first would lose the opening notes.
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

### Text and fonts

egui's built-in fonts have no ♭, ♯ or ✓. The app adds DejaVu Sans as a fallback font, so note names render correctly on every system.

