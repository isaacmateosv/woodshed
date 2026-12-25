# Woodshed

> **woodshed** (verb, musicians' slang): to go somewhere private and practise until the hard part is easy.

Pick a track and choose the part you want to learn: the **lead line**, the **rhythm guitar** or the **bass**. Woodshed analyses the recording and suggests a way to play it.

- tab and fingering;
- the key, and the scale behind each phrase;
- the techniques used;
- mnemonics that make it stick;
- drills that build it back up.

Then it listens to you play it and tells you how close you are.

Everything runs on your own machine. There is no account, no upload and no telemetry. It goes online only to download the separation model when you agree, and to check for updates if you allow it.

## Install

[![Download the latest version](https://img.shields.io/github/v/release/isaacmateosv/woodshed?label=Download&style=for-the-badge&color=e04a3f)](https://github.com/isaacmateosv/woodshed/releases/latest)

| Your computer | Download (always the newest version) |
|---|---|
| Windows 10 or 11 | **[Woodshed for Windows](https://github.com/isaacmateosv/woodshed/releases/latest/download/Woodshed-windows-x64-setup.exe)**: open it and follow the steps (no administrator password) |
| Mac, Apple silicon or Intel | **[Woodshed for Mac](https://github.com/isaacmateosv/woodshed/releases/latest/download/Woodshed-macos.dmg)**: open it and drag Woodshed onto Applications |
| Ubuntu, Debian, Mint | **[Woodshed .deb](https://github.com/isaacmateosv/woodshed/releases/latest/download/woodshed-linux-amd64.deb)**: double-click to install |
| Other Linux | **[Woodshed AppImage](https://github.com/isaacmateosv/woodshed/releases/latest/download/Woodshed-linux-x86_64.AppImage)**: make it executable and double-click |

It works straight away: the analysis, lessons, slow-down and scoring need no download and no account. Woodshed is free and not signed with paid certificates, so the first time you open each version your system asks whether you trust it; the [release notes](https://github.com/isaacmateosv/woodshed/releases/latest) show how. Before your first play-along, open **Settings** and press **Measure** so your sound card's delay is taken out of your timing.

**Updates:** if you allow it, Woodshed checks for a new version when it starts and shows an **Update** button that downloads the right file for your system. Install it over the old one; your settings and models stay.

## What it does

| Step | What you get |
|---|---|
| **Choose a track and a part** | Lead, rhythm or bass, and the section you care about. |
| **Separate** (optional) | On-device stem separation pulls the guitars, the bass, the keys, the drums or the vocals out of the mix before analysis, even from a dense mix. It also gives you a backing track *without* your part to play over. |
| **Analyse** | <ul><li>Lead and bass: notes with string and fret, plus bends, slides, hammer-ons, pull-offs, taps and vibrato.</li><li>Rhythm: chords, chord changes and the strum pattern.</li><li>All parts: tempo and the beat grid.</li></ul> |
| **Learn** | <ul><li>Which key it is in, and why.</li><li>The scale and fretboard box each phrase sits in, and the chord tones it aims for.</li><li>Interval songs and phrase shapes.</li><li>Notes on each technique, and mnemonics.</li></ul> |
| **Practise** | Play from any point to the end of the song, or repeat one phrase, at any speed. Spaced repetition brings back the phrases you find hard. |
| **Score** | Play along and Woodshed listens to each note you play. It grades pitch, timing and how much of the phrase you covered, phrase by phrase, and gives one concrete tip at a time. |

## Status

This repository is the native Rust rewrite of a working web prototype, which lives in `web/`. The Rust engine is ported function by function from the prototype and checked against it.

| Area | State |
|---|---|
| Analysis engine (`woodshed-core`) | **Done.** On the golden tracks, its output matches the prototype value for value. |
| Teaching layer: theory, fretboard fingering, chord shapes, lessons | **Done.** All six golden lessons match the prototype word for word. |
| Built-in example tracks (original material, no song is quoted) | **Done.** The synthesised audio matches the prototype sample for sample. |
| Play-along scoring | **Done**: notes aligned by dynamic programming, verdict per note, timing in ms, latency compensation, one tip. Works on recorded takes (CLI) and live in the desktop app. |
| Command-line tool (`woodshed`) | **Done**: `analyse`, `lesson`, `score`, `example` |
| Audio decoding (WAV, FLAC, MP3, AAC/M4A, ALAC, Ogg) | **Done**, with size and duration caps |
| On-device stem separation (`woodshed-stems`) | HTDemucs estimates drums, bass, guitars, keys, vocals and the remaining instruments. The desktop and automatic CLI lead analysis check very weak guitar stems against the original mix. The CLI also supports MDX-Net for bass and a combined accompaniment. [Listening tests](docs/fingering-audit.md#model-comparison) |
| Hearing your part (web lab) | **Done.** *Focus* brings the studied part forward in the recording, with an EQ shaped for solo, rhythm or bass. A synced *synth guide* can double the part over the recording, and a Mix panel (key X) sets all three levels. The synth voices have a doubled string, an amp, a speaker cabinet and a small room. The recording stays the default sound. |
| Player's-eye fretboard (web lab) | **Done.** The neck as you see it looking down at your own guitar: real fret spacing in true perspective, the low string nearest you. Switch with V or the *Diagram / Player's eye* control; Stage view follows the same choice. |
| Focus mix with real stems (`woodshed separate`) | **Done.** Writes the track with the chosen stem 9 dB forward (`--focus` sets the amount), next to the stem and the backing. |
| Desktop app (`woodshed-app`) | **Done.** Open a track (or drop it on the window) and all three parts are decoded. Lesson, tab and fretboard for each part: across, upright (as in chord charts) or player's eye, mirrored for left-handed players. The fingering search weighs reach, the time between notes and the fingers needed for the next move. Twin-guitar harmonies come out as Guitar 1 and Guitar 2, each with its own lesson, and guitars panned hard left and right as Left guitar and Right guitar. Every part opens with the song's key and chords in plain words, key changes included. Tempo changes, songs in 3, 5 or 7, seven-string guitars and six-string basses are handled. Press anywhere in the song and it plays from there to the end, the page following along, or repeat one phrase, at 40–100% speed with the pitch kept, with a click and a count-in if you like. Separate the stems on the device, then mix them, or bring your part forward with one click. *Play along* counts you in for a phrase, or from any point to the end, listens through your input, shows the note you are playing next to the note you should play, and grades the take. *Measure* in Settings finds your sound card's delay from 10 clicks, so timing is judged against the song. *Moving strings* (key S) shows on the neck what the hands do as it plays: the string rings from the fret to the bridge, a bend pushes it sideways, a slide glides, hammer-ons, pull-offs and taps each look different, and every strum sweeps across the chord shape, down or up. The animated hand follows the same suggested fingering as the lesson and holds the chord shape on rhythm guitar. It follows song time, so at 50% it is slow motion. Installers for Windows, macOS and Linux. |
| Piano and keys | The six-source model estimates a piano stem. Keyboard transcription, voicings and two-hand lessons are still future work. |

## Try it

You need [Rust](https://rustup.rs) 1.92 or newer. On Linux, also the ALSA and keyboard headers: `sudo apt install libasound2-dev libxkbcommon-dev`.

To build from source instead, start with the desktop app:

```sh
git clone https://github.com/isaacmateosv/woodshed && cd woodshed
cargo run -p woodshed-app --release                  # or: … --release -- song.mp3
```

Start with a built-in example, or open your own track (Ctrl+O, or drop it on the window). Pick Lead, Rhythm or Bass (keys 1, 2, 3). Space plays the phrase; ← and → move between phrases; − and + change the speed. *Play along and score* (R) counts you in and listens. Plug your guitar in through an audio interface, or use a microphone with headphones on. Press Measure in Settings once to take your sound card's delay out of the timing, then press ? to see all the shortcuts.

On an imported track, press the tuning next to the key (**Standard E ▾**) to match the recording. Lead and rhythm share the guitar tuning. Bass has its own setting. Changing it runs the analysis again, and opening another track restores the defaults.

For lead or bass, choose **Show → Fretting fingers** above the neck. Numbers 1 through 4 run from index to little finger. A 0 means an open string and T means a tap with the picking hand. Slow a phrase down to see how the fingers prepare for the next note. Several strings can produce the same pitch, so the fingering is a suggestion. See the [comparison with v0.1.7](docs/fingering-audit.md).

For video comparisons, `woodshed bench` accepts [timestamped hand observations](docs/fingering-audit.md#checking-your-own-footage) beside the recording.

**The command-line tool** does the same work in scripts.

```sh
cargo install --path crates/woodshed-cli     # installs the `woodshed` command

# No guitar needed for a first look: each built-in example comes with a "student" take
# that has a few mistakes in it.
woodshed example lead -o demo
woodshed lesson demo/example-lead.woodshed.json
woodshed score  demo/example-lead.woodshed.json demo/example-lead-take.wav --notes

# Your own track: pick the part, and optionally a section in seconds
woodshed analyse song.mp3 --part bass --start 30 --end 60
woodshed score song.woodshed.json my-take.wav --at 30 --latency 12

# Stem separation on this device (downloaded once, after you agree)
woodshed models install htdemucs                       # 115 MB model + the onnxruntime library
woodshed models install beats                          # 12 MB: hears the beat and the bars better
woodshed analyse song.mp3 --part bass --separate       # analyse the bass stem, not the mix
woodshed separate song.mp3 --stem other                # song.other.wav, song.no-other.wav, song.focus-other.wav
woodshed separate song.mp3 --stem bass --engine mdx    # the small pure-Rust fallback
woodshed models                                        # see what is installed
```

`--at` is the song time where your take starts. `--latency` removes your audio interface's delay. `--speed 75` scores a take you played along at 75% speed. Record your take dry, straight from the instrument or with headphones on, so the backing track doesn't leak into it.

## Architecture

```mermaid
flowchart LR
    app["woodshed-app<br/><i>desktop UI (egui) · playback engine<br/>time-stretch · live pitch</i>"]
    cli["woodshed-cli<br/><i>analyse · separate · score</i>"]
    core["woodshed-core<br/><i>analysis · lessons · scoring</i><br/>pure and deterministic"]
    audio["woodshed-audio<br/><i>decode · resample · WAV</i>"]
    stems["woodshed-stems<br/><i>HTDemucs (onnxruntime) · MDX-Net (tract)</i>"]
    app --> core & audio & stems
    cli --> core & audio & stems
```

Design rules:

- **A pure core.** `woodshed-core` does no I/O, reads no clock and starts no threads. Callers pass samples and timestamps in and get plain data back. So one engine serves:
  - the desktop app and the command-line tool;
  - the tests;
  - later, WebAssembly.
- **Exact parity, not "roughly the same".** The port copies the prototype's JavaScript number behaviour where it changes an answer:
  - `Math.round` rounds halves up;
  - `toFixed` rounds the exact binary value;
  - object keys keep JavaScript's order;
  - `Float32Array` storage is reproduced.

  So the golden tests can demand identical output. A regression shows up as a named difference, not as drift.
- **No unsafe code of our own.** `unsafe_code = "forbid"` applies across the whole workspace.
- **Models are data, never code.** Separation models are downloaded only after you agree. Each file is checked against a SHA-256 hash pinned in the source and has a size cap. The HTDemucs model is built from Meta's checkpoint by a public workflow with signed provenance, and the build is reproducible. Its runtime, onnxruntime, is Microsoft's release build, pinned the same way and re-checked before it is loaded.

Details are in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md). The threat model is in [`SECURITY.md`](SECURITY.md).

## Building

You need Rust 1.92 or newer. On Linux you also need the ALSA and windowing headers: `libasound2-dev libxkbcommon-dev libwayland-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev` on Debian or Ubuntu.

```sh
cargo test --workspace          # engine, parity and lesson tests
cargo clippy --workspace --all-targets -- -D warnings
```

To work on the web prototype:

```sh
cd web
npm ci
npm run typecheck
npm test
npm run build                   # writes web/dist/index.html, a single file
```

The golden files in `testdata/` come from the prototype: run `node tools/golden.ts ../testdata` from `web/`. The tests in `crates/woodshed-core/tests` check the Rust port against them.

## Using it responsibly

Woodshed is a study tool for music you have the right to use. Its analysis, stems and backing tracks stay on your machine, and the app never shares them. Do not commit copyrighted recordings to this repository: `.gitignore` already keeps local audio and models out.

Tabs, stems and backing tracks made from someone else's song are for your own practice. Get permission from its owners before you post, share or sell them.

## Licence

**Woodshed is free for personal, noncommercial use.** In short (the app says the same under **Settings > Licences**):

| | |
|---|---|
| ✅ **Go ahead** | Practise, learn, study and research with it. Use it in a school, a charity or another non-profit. Change it and give it to others for free, with its licence and [notice](NOTICE). |
| 🚫 **Not allowed** | Making money with it: selling it, charging people to use it, putting it in a paid product or service, or using it to earn money, such as in paid lessons or a studio. Not sure about your case? [Open an issue](https://github.com/isaacmateosv/woodshed/issues). |

This table is a summary, not legal advice. What counts is the [PolyForm Noncommercial License 1.0.0](LICENSE). Woodshed is source-available rather than "open source" in the OSI sense, because it forbids commercial use.

**Work by other people keeps its own licence.** Woodshed downloads these only when you agree, and shows you this before it does:

| What it does | Made by | Licence | If you only use Woodshed | If you pass the file on |
|---|---|---|---|---|
| Splits a song into stems: [Hybrid Transformer Demucs](https://github.com/facebookresearch/demucs) | Meta AI | [MIT](tools/models/LICENSE-htdemucs) | nothing to do | keep its notice with it |
| Hears the beat: [Beat This!](https://github.com/CPJKU/beat_this) | JKU Linz | [MIT](tools/models/LICENSE-beat-this) | nothing to do | keep its notice with it |
| Runs the models: [onnxruntime](https://github.com/microsoft/onnxruntime) | Microsoft | [MIT](tools/models/LICENSE-onnxruntime) | nothing to do | keep its notice with it |
| Splits a song, command line only: [KUIELab-MDX-Net](https://doi.org/10.5281/zenodo.5717356) | Kim, Choi, Chung, Lee and Jung | [CC BY 4.0](tools/models/LICENSE-mdx-net) | nothing to do | name its authors and licence |

Their makers are not involved in Woodshed and do not endorse it. The libraries compiled into Woodshed are listed with their licences in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), which also comes with the app.

## Support the project

Woodshed is free and has no ads, accounts or tracking. If it helps you practise, you can support its development through the **Sponsor** button on this repository.
