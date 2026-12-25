# Woodshed fingering audit

At **4.900 s in the built-in lead example**, [v0.1.7](https://github.com/isaacmateosv/woodshed/releases/tag/v0.1.7)
still shows fret 7 on the G string sounding. Its ring finger has already lifted and moved
past fret 5. The revised hand keeps the ring finger down at fret 7, with the index based
at fret 5. The shift starts later, in the last part of the note.

Choose **Show → Fretting fingers** above the desktop neck and slow playback to 50%.
The labels run from 1 (index) to 4 (little finger). A 0 is an open string and T is a
picking-hand tap. The web diagram offers **Fingers** and the command-line tab has an F row.

## Same input, same clock

The baseline is the source at tag v0.1.7, commit `1589e16`. Both builds ran the built-in
analysis on the same mono samples from [example-lead.wav](../testdata/example-lead.wav)
in standard tuning, without separation or optional models. The independent reference is
the [written example](../testdata/golden/lead.example.transcription.json). The first 41
notes match in order on pitch and onset within 50 ms in both runs. All extra detections
occur after the last lead note.

| Lead WAV | v0.1.7 | Revised |
|---|---:|---:|
| Reference notes found | 41/41 | 41/41 |
| Extra attacks | 7 | 0 |
| Written string and fret matched | 34/41 | 40/41 |
| Attack type matched | 40/41 | 40/41 |
| Largest absolute onset error | 37.7 ms | 11.9 ms |
| Changes of index position between fretted notes | 3 | 2 |
| Notes where the hand plan disagreed with the solver's position | 1 | 0 |

Separately, the built-in demo uses the written placements directly. Sampling every fretted
note at its onset, quarter point and midpoint found two missed contacts on the same note
in v0.1.7, at 4.846 and 4.892 s. The revision missed none. Each check requires the assigned
tip to press the sounding string fully, within 0.001 fret of the string model.

## Against the strings real players used

The example above is synthetic and was used during development. These recordings were not made
for Woodshed, and each comes with the string of every note. The table shows how often a note
heard at the right pitch sits on the string that was really played. Both versions get the same
notes: either the data set's own ("as played") or the ones Woodshed 0.1.8 hears in the audio.

| Recordings | Pieces | v0.1.7 | 0.1.8 |
|---|---:|---:|---:|
| Acoustic solos ([GuitarSet](https://zenodo.org/records/3371780), 6 players), as played | 180 | 54.4% | 65.3% |
| The same, heard clean | 180 | 52.8% | 63.1% |
| The same, heard through a simulated amplifier | 180 | 45.8% | 50.8% |
| Electric guitar ([Guitar-TECHS](https://zenodo.org/records/14963133), player 3, mostly chords), as played | 12 | 53.0% | 54.2% |
| The same, heard from the amplifier's microphone | 12 | 46.3% | 53.2% |
| Electric guitar ([EGSet12](https://zenodo.org/records/11406378)), as played | 12 | 68.5% | 68.5% |
| The same, heard from the amplifier's microphone | 12 | 46.2% | 51.5% |
| Bass lines ([IDMT-SMT-Bass-Single-Track](https://zenodo.org/records/7544099)), as played | 17 | 85.6% | 91.2% |
| The same, heard | 17 | 78.9% | 87.0% |

Fingerings the independent check calls impossible fell from 14.1 to 0.2 per 100 notes on the
simulated amplifier, from 7.5 and 5.1 to 0 on the real ones, and from 4.4 to 0.7 on bass. The
hand changes position less often in every row, for example 6.6 → 5.6 and 7.4 → 5.3 times per
100 notes through the real amplifiers. That is not a goal in itself: with the players' own
strings filled in, the same count is higher than either version's in every row (7.3 against
3.4 in the first).

**How far to trust this.** The costs were first fitted on five GuitarSet players and judged on
the sixth, each in turn. On players it had not seen, the fit reached 63.0%, 61.6% and 52.0% in
the first three rows. The final round numbers were then chosen with all the recordings in view,
so the table itself is not a blind test. Player by player on the written notes, five of the six
improve and one goes from 71.7% to 64.3%. That player stays closest to the nut, with 43% of
the notes at or below fret 4 against 10 to 26% for the others. Bass rests on one player. Of
all 588 guitar results, 367 are better than before, 23 the same and 198 worse. The sound alone
cannot settle it, which is why a fingering here is a suggestion.

The data sets were used for measuring only. Nothing from them is part of Woodshed. The first
three are CC BY 4.0, the bass lines CC BY-NC-ND 4.0.

## What changed under the fingers

| Moment in the WAV | v0.1.7 | Revised |
|---|---|---|
| 4.605 s, string choice | Little finger reaches from G7 to G9 beside the ring finger. | The index takes B5 while the ring finger waits on G7 for the return. Both positions give the same pitch. |
| 6.450 s, slide | The ring finger has reached 7.16 on the way to G9. The animation overrides the planned index position. | The measured glide has reached 8.66. The ring finger carries the hand two frets, from fifth to seventh position. |
| 10.100 s, pre-bend | Middle finger on B3 with the index behind it. | Ring finger on G7 with the middle finger at G6, matching the written string and keeping the hand near the next notes. |
| 12.645 s, lead has stopped | The hand frets a false attack on the A string. | No fretting instruction. The weak fragment lacks support in the upper harmonics. |

The solver now chooses a string, fret, index position and finger together across the line.
It accounts for the time available to move, stretch, finger order and connected gestures.
The lesson and animation use that decision. A repeated note can stay down, a pull-off
prepares the receiving finger, and fingers clear the string before an open note.
The hand and moving string share the recorded slide curve when available.

## Chord shapes

Across 12 roots, nine qualities and seven guitar tunings, 40 of 756 release shapes
asked one finger to hold two different frets. Twelve shapes left a fretted string without
a finger. Both counts fell to zero. In drop tunings the revision mutes the low string
where needed, keeps a root in the voicing and preserves one-finger power chords.
These checks cover finger assignments and root presence. They cannot measure individual comfort.

## What the evidence supports

The example is synthetic and was used during development. The separate video checks
below use manual observation. They do not measure individual reach. At 5.201 s the revised solution
uses D7 for the A written at G2, keeping the same pitch and avoiding a shift. At 2.200 s
both versions infer a pull-off where the part specifies a pick. Quiet, short notes with
few upper partials remain a risk in a mix. The small sample below is useful for finding errors. It cannot estimate accuracy across players.

The installed Beat This! model counted this example at 199.9 BPM. Built-in tracking gave
100.3 BPM against the written 100 BPM. Both CLI runs produced identical note data.
The beat grid affects drills and counting. The hand follows song seconds. Use the tempo
menu's half-time option if the click is twice as fast. If the optional model cannot load,
the CLI now reports the error and continues with built-in tracking.

## Real performance checks

These observations were made before the costs above were set, and have not been repeated since.

All comparisons use the same audio for both versions. The baseline is the release
source at `1589e16`. The candidate is 0.1.8. For lead, we ran transcription, lesson
construction and the desktop finger plan. For rhythm, we inspected the chord spans
and the shapes used by the neck. No video recognition runs inside Woodshed.

### Electric guitar

In [Ginda Bestari's bending exercise](https://commons.wikimedia.org/wiki/File:Ginda_Bestari_-_bending_on_electric_guitar.ogv)
(Ginda Bestari Music Channel, CC BY-SA 3.0), the ring finger stays near fret 4
as the pitch rises and drops. The lower fingers help push the string. The neck
markers and pitch suggest E♭ tuning. That tuning is a working assumption, and
the exact string can be hard to distinguish at this camera angle.

| Observed moment | v0.1.7 | 0.1.8 |
|---|---|---|
| 7.36 and 9.80 s, supported bend | Fourth string, fret 9, little finger | Third string, fret 4, ring finger with index and middle support |
| 10.33 s, hand stays in place | A 35 ms excursion to fret 8 | No extra note between attacks |
| 10.85 s, index appears to be near fret 4 | Reaches fret 9 | Uses an open string. This remains uncertain. |
| 11.53 s, next bend | Ring finger near fret 7 | Same fret and finger, with both helpers available |

String numbers here count from the thinnest string. In standard E, the candidate
places the first bend at fret 3. Check the recording's tuning before judging the
placement. An audio-only pitch match cannot establish the original string.

Using the E♭ hypothesis in both versions, **6/9 → 8/9** sampled frames match the
estimated string and fret. **5/8 → 7/8** also match the observed finger. We used the
two bend frames above plus 10.17, 10.45, 10.70, 10.85, 11.08, 11.25 and 11.53 s.
The 10.70 s finger was too ambiguous to label. These are development checks on one
passage, with two observations of the same held bend. The uncertain 10.85 s contact
counts as a miss. Silent supports were reviewed separately.

### Acoustic guitar

The [five Fret Lab audience exercises](https://github.com/Will-Sanz/guitar-chord-tab-creator/blob/f5096ea984b81799579d25a2a2e2393b30530729/web/demo-media/manifest.json)
are single-chord recordings by CIS 5810 Group 26. We inspected the fretting hand,
decoded the original audio to mono 22,050 Hz PCM and compared the grip shown at
1.00 s with the published shape. The reference counts open and muted strings.

| Take | Reference | v0.1.7 | 0.1.8 |
|---|---|---|---|
| 01 | G | G | G |
| 02 | C | Cmaj7, missing the index contact | C |
| 03 | D | D5, missing the high string | D |
| 04 | Em | Em | Em |
| 05 | Am | Am | Am |

Exact grips rose from **3/5 to 5/5**. Across the complete clips the recognizer
returned 11 sounding chord spans in the release and 5 in the candidate. Short
edge fragments now need stable evidence of a change. For uncertain sustained
open shapes, five windows of the recording check individual string frequencies
before the listener adds a third or resolves a weak major seventh. These rules
can miss a real quiet change near a cut. The browser engine gave the same five
grips. The videos establish held shapes, not every separate pick or strum.

A separate [E-major teaching close-up by Andy Guitar](https://www.youtube.com/watch?v=R_qmvyUDvEc&t=88s)
(1:28–1:30, CC BY, cropped by Fret Lab) shows the little finger hovering.
Woodshed's E shape matches that grip when given E. **Both audio runs failed**
on the teaching audio, returning F5 at 1.00 s. Counting this sixth clip gives
3/6 and 5/6. Speech over the demonstration remains a problem.

In [the preparatory strumming exercise](https://commons.wikimedia.org/wiki/File:Chitarra_esercizio_preparatorio_strumming_1.webm)
only the picking hand is visible. One stroke around 2.15 s rings out. The release
reported 41 attacks. The candidate keeps one at 2.154 s. The extra gate applies
only to sparse attacks with a large energy range. It checks the rise in the
high-frequency signal and leaves ordinary rhythmic patterns alone.

## Model comparison

| Stage | Local comparison | Choice for 0.1.8 |
|---|---|---|
| Lead | On 38 midpoints from the written lead excluding slides and bends, exact string and fret matched 32 times in 0.1.7, 37 in the candidate, 10 in vanilla TabCNN and 15 in GuitarProFX TabCNN. | Keep the built-in pitch tracker and sequence fingering. |
| Beat | Beat This! and built-in tracking produced the same notes. The model counted double time on the example. | Keep optional beat tracking and the half-time control. |
| Separation | On the controlled mixture below, MDX-Net preserved more of the guitar overall. Both models damaged the held bend. | Retain six independent mixer sources and verify weak lead stems before using them. |
| Validation | Pitch alone gives full credit for the right note five frets away. | Measure observed contacts separately and run the independent reach and timing checks. |

The two [TabCNN exports](https://huggingface.co/cstr/tabcnn-onnx) use GuitarSet
(Xi et al.), TabCNN (Wiggins et al.) and the GuitarProFX variant by Pedroza et al.
We ran ONNX Runtime on CPU with a 192-bin librosa CQT, 24 bins per octave,
22,050 Hz, hop 512 and nine-frame context. Vanilla uses magnitude and GuitarProFX
uses decibels scaled to 0–1. We checked the strongest class on the reference string
at the nearest frame. Extra predicted strings incurred no penalty. The synthetic
lead is familiar to the built-in system. This comparison cannot rank models for
general polyphonic guitar. [Beat This!](https://github.com/CPJKU/beat_this) is a
beat and downbeat model. It supplies no finger labels.

For source separation we combined the 16-second bend exercise with the start of
the project's example bass. The bass was low-passed at 130 Hz with an eighth-order
Butterworth filter applied forwards and backwards, then scaled to the guitar's RMS.
We multiplied both inputs by 0.4. The guitar target is the scaled original.
We averaged output channels and resampled to 22,050 Hz. SDR here is
`10 log10(sum(target²) / sum((estimate − target)²))`, with no gain fitting.

| Input | Whole clip SDR | 6.5–9.8 s SDR | 10.1–11.6 s SDR |
|---|---:|---:|---:|
| Original mixture | 0.00 dB | 0.90 dB | 2.02 dB |
| [HTDemucs 6s](https://github.com/facebookresearch/demucs#available-models) guitar | 0.26 dB | 0.28 dB | 0.61 dB |
| MDX-Net other | 3.63 dB | 0.54 dB | 26.71 dB |

The six-source output was 21.26 dB below the guitar reference in RMS. The raw
guitar stem yielded 16 fragments during the sustained bend. MDX lost the tail.
The release candidate's automatic analysis recovered one 3.36 s bend starting
at 6.502 s. It still detects two more notes across the mixture than on the clean
exercise. MDX's other stem includes keyboards. This test has no keys or vocals.

The desktop and CLI auto mode check the original section if a lead stem is over
20 dB below the mix. Switching requires at least 0.5 s more confident material,
at least 1.5 times the confident duration, and either substantial fragmentation
or loss of over half that duration. This is a whole-clip safeguard. It can miss
local dropouts and can prefer a different prominent instrument. Explicit CLI
engine choices and exported stems stay unchanged. No new weights are shipped.

### Bass cross-check

We also rendered the 20.2-second band from
[`separates_the_example_bass`](../crates/woodshed-stems/tests/models.rs).
Both separators received the same 44.1 kHz mix. Each bass output was downmixed,
resampled to 22,050 Hz and transcribed in bass stem mode. The pitch and onset
test uses the 48 written attacks and a 50 ms tolerance.

| Input | Bass SDR | Matches | Extra attacks | Note F1 |
|---|---:|---:|---:|---:|
| Full mix | 1.35 dB | 48 | 14 | 0.873 |
| HTDemucs 6s bass | 5.26 dB | 48 | 9 | 0.914 |
| MDX-Net bass | 9.29 dB | 48 | 0 | 1.000 |

MDX was stronger on this synthetic bass part. The earlier dense-mix benchmark
in [the architecture notes](ARCHITECTURE.md#stem-separation) favoured Demucs.
For a bass-only comparison use `woodshed analyse recording.wav --part bass --separate --engine mdx`.
The desktop keeps the six-source mixer. The bass result alone cannot establish a
winner for guitar, keyboards or vocals.

## Checking your own footage

Put `exercise.frames.json` beside `exercise.wav`. Use seconds from the start of
the audio and zero-based string indexes from the **lowest pitched** string. A
finger may be omitted if obscured. Only mark sounding notes away from transitions.
The benchmark scores the planned contact during the note, not pixel coordinates
or the pressure of a supporting finger. A minimal one-frame example follows.

```json
{"tuning":"eb","frames":[{"t":7.36,"str":3,"fret":4,"finger":3}]}
```

```sh
woodshed bench ./observations --part lead --save baseline.json
woodshed bench ./observations --part lead --against baseline.json
```

Keep annotations fixed between runs. Frame times, strings and fingers are used
only for scoring. The tuning is an input to analysis. The same directory can
contain JAMS or corrected songs for pitch, beat and bar scores. Recordings,
frames and third-party weights used in this audit remain outside the repository.

## Verification

The desktop test separately decodes the WAV, resamples through the playback path, runs
analysis and checks the resulting tab, fingers and moving strings. Other tests exercise
1,800 random phrases across six tunings, 60 lines sampled every 2 ms for continuity,
the chord sweep, repeated visits to a fret and saved-song compatibility.

```sh
cargo test --locked -p woodshed-app the_recording_the_tab_and_the_moving_fingers_agree
cargo test --locked -p woodshed-core --test playable
cargo test --locked -p woodshed-core a_finger_never_frets_two_different_places_in_a_shape
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cd web && npm run typecheck && npm test && npm run build
```
