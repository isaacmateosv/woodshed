# Woodshed

> **woodshed** (verb, musicians' slang): to go somewhere private and practise until the hard part is easy.

Pick a track and choose the part you want to learn: the **lead line**, the **rhythm guitar** or the **bass**. Woodshed works out what that player does. Then it turns it into something you can learn from:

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
| **Separate** (optional) | On-device stem separation pulls the bass, the guitars and keys, the drums or the vocals out of the mix before analysis, even from a dense mix. It also gives you a backing track *without* your part to play over. |
| **Analyse** | <ul><li>Lead and bass: notes with string and fret, plus bends, slides, hammer-ons, pull-offs, taps and vibrato.</li><li>Rhythm: chords, chord changes and the strum pattern.</li><li>All parts: tempo and the beat grid.</li></ul> |
| **Learn** | <ul><li>Which key it is in, and why.</li><li>The scale and fretboard box each phrase sits in, and the chord tones it aims for.</li><li>Interval songs and phrase shapes.</li><li>Notes on each technique, and mnemonics.</li></ul> |
| **Practise** | Loop any phrase at any speed. Spaced repetition brings back the phrases you find hard. |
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
| On-device stem separation (`woodshed-stems`) | **Done**: Hybrid Transformer Demucs gives drums, bass, guitars and keys, and vocals in one pass, plus a backing track without your part. On a dense test mix it scores 11.9 dB (bass) and 14.9 dB (guitars and keys), against 8.6 and 3.2 for the MDX-Net fallback. Matches PyTorch's own output to about 80 dB, in about half the track's length on 4 cores. |
| Hearing your part (web lab) | **Done.** *Focus* brings the studied part forward in the recording, with an EQ shaped for solo, rhythm or bass. A synced *synth guide* can double the part over the recording, and a Mix panel (key X) sets all three levels. The synth voices have a doubled string, an amp, a speaker cabinet and a small room. The recording stays the default sound. |
| Player's-eye fretboard (web lab) | **Done.** The neck as you see it looking down at your own guitar: real fret spacing in true perspective, the low string nearest you. Switch with V or the *Diagram / Player's eye* control; Stage view follows the same choice. |
| Focus mix with real stems (`woodshed separate`) | **Done.** Writes the track with the chosen stem 9 dB forward (`--focus` sets the amount), next to the stem and the backing. |
| Desktop app (`woodshed-app`) | **Done.** Open a track (or drop it on the window) and all three parts are decoded. Lesson, tab and fretboard (diagram or player's eye) for each part. Loop a phrase or the whole track at 40–100% speed with the pitch kept, with a count-in and a click. Separate the stems on the device, then mix them, or bring your part forward with one click. *Play along and score* counts you in, listens through your input, shows the note you are playing next to the note you should play, and grades the take. *Measure* in Settings finds your sound card's delay from 10 clicks, so timing is judged against the song. Installers for Windows, macOS and Linux. |
| Piano and keys | Not yet. HTDemucs puts keys in the same stem as guitars, and a keyboard part needs polyphonic transcription and a different teaching layer (voicings, hands), not guitar strings and frets. It is the next big piece. |

## Try it

You need [Rust](https://rustup.rs) 1.92 or newer. On Linux, also the ALSA and keyboard headers: `sudo apt install libasound2-dev libxkbcommon-dev`.

To build from source instead, start with the desktop app:

```sh
git clone https://github.com/isaacmateosv/woodshed && cd woodshed
cargo run -p woodshed-app --release                  # or: … --release -- song.mp3
```

Start with a built-in example, or open your own track (Ctrl+O, or drop it on the window). Pick Lead, Rhythm or Bass (keys 1, 2, 3). Space plays the phrase; ← and → move between phrases; − and + change the speed. *Play along and score* (R) counts you in and listens. Plug your guitar in through an audio interface, or use a microphone with headphones on. Press Measure in Settings once to take your sound card's delay out of the timing, then press ? to see all the shortcuts.

**The command-line tool** does the same work in scripts:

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
woodshed models install htdemucs                       # 174 MB model + the onnxruntime library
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

The separation models are third-party and are not part of this repository's source. HTDemucs is Meta AI's work under the MIT licence; this repository's releases carry an ONNX export of it. onnxruntime is Microsoft's, under the MIT licence. The MDX-Net fallback is KUIELab's, as distributed by the Ultimate Vocal Remover project; check its licence before any commercial use.

## Licence

Woodshed is free to use and not for sale. It is licensed under the [PolyForm Noncommercial License 1.0.0](LICENSE):

- **Allowed, at no cost:** personal use, study, practice, teaching, research, and use by schools, charities and other non-profits. You may change the code and share it, with the licence and the [notice](NOTICE) attached.
- **Not allowed:** any commercial use. That includes selling Woodshed or a modified version, putting it in a paid product, or offering it as a paid service.

Woodshed is source-available rather than "open source" in the OSI sense, because it forbids commercial use.

**Third-party parts keep their own licences.** Woodshed downloads, at your request, two components that other people made:

| Component | Author | Licence | Where its notice is |
|---|---|---|---|
| HTDemucs separation model (`htdemucs.onnx`) | Meta AI | MIT | [tools/models/LICENSE-htdemucs](tools/models/LICENSE-htdemucs), shipped with each model release |
| onnxruntime | Microsoft | MIT | inside Microsoft's release archive |

MIT asks only that the authors' notice travels with their files. It does not change Woodshed's terms: Woodshed itself, and any version of it, still may not be sold or used commercially. Those two components are freely available from their authors anyway, under their own terms.

## Support the project

Woodshed is free and has no ads, accounts or tracking. If it helps you practise, you can support its development through the **Sponsor** button on this repository.
