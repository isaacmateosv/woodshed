# Security

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub: open the repository's **Security** tab and choose **Report a vulnerability**. Do not open a public issue. Only the `master` branch receives fixes while the project is before 1.0.

## Threat model

Woodshed is a local desktop app. It exists to protect three things:

- the user's machine;
- the user's recordings and practice history;
- the user's trust that nothing leaves the machine.

| Boundary | Risk | Mitigation |
|---|---|---|
| Audio files from anywhere | A malformed file makes the decoder crash, hang or exhaust memory | <ul><li>Decoding runs in a pure-Rust decoder (symphonia).</li><li>File size and duration are capped before anything is buffered.</li><li>Errors are returned as values, never as panics across the UI.</li></ul> |
| Imported songs and lessons (JSON) | Injection, oversized input, nonsense values | <ul><li>Imports go through typed deserialisation, with size caps and range checks.</li><li>The UI draws text as text, so there is no HTML or script surface.</li><li>Unknown fields are ignored.</li></ul> |
| Model download | A swapped or tampered model, a downgrade or a man in the middle | <ul><li>Models are downloaded only after the user agrees: on the command line with `woodshed models install`, in the desktop app through a dialog that names each file, its size, its source and its licence.</li><li>Only HTTPS is used, and the URLs are compiled into the app.</li><li>Each file must match a SHA-256 hash pinned in the source, and has a size cap.</li><li>The file is written to a temporary name and renamed only once verified.</li></ul> |
| Model execution | A malicious graph | <ul><li>Models are data: graphs of standard operators. Woodshed registers no custom operators and loads no plugins.</li><li>The pinned hashes prevent substitution, and the bytes that were hashed are the bytes that get parsed.</li></ul> |
| Native inference library (onnxruntime, for HTDemucs) | A swapped library runs arbitrary code in-process | <ul><li>Optional: MDX-Net runs in pure Rust without it.</li><li>Microsoft's official release archive is pinned by SHA-256. The library unpacked from it is pinned too, and re-hashed right before it is loaded.</li><li>The pins were taken from Microsoft's GitHub release over TLS (trust on first use). Updating them is a reviewed code change.</li><li>Between the check and the load, the library sits in the user's own data folder. Anyone who can write there can already run code as the user.</li></ul> |
| Our model build | A tampered export | <ul><li>The `models` workflow builds `htdemucs.onnx` from Meta's checkpoint, verified by SHA-256, with pinned tools and actions.</li><li>It attests the build's provenance, which you can check with `gh attestation verify`.</li><li>The export is reproducible: running the script locally gives the same hash.</li></ul> |
| Microphone and line-in | Covert capture | <ul><li>The input device is opened only when the user starts a take, and closed when the take ends.</li><li>Takes stay in memory and are dropped after scoring. Nothing is written to disk unless a developer sets `WOODSHED_TAKE_DIR`.</li><li>On macOS, the system asks for microphone permission on the first take.</li></ul> |
| Network | Silent data exfiltration | <ul><li>There is no telemetry, no account and no analytics.</li><li>Woodshed makes two kinds of request, both only with the user's consent: the model download, and, if the user turns it on, an update check.</li><li>The update check is one anonymous GET to GitHub's public API for the latest release. Its user agent is `Woodshed/VERSION` and nothing else is sent. It is off until the user answers the first-start question.</li><li>The app never trusts a link from that answer: it opens only URLs under this repository's releases, and installs nothing itself. The user downloads and runs the installer.</li></ul> |
| Installers | A tampered build tool or installer | <ul><li>Installers are built by the `release` workflow from a clean checkout, with no build cache, and each file's provenance is attested.</li><li>The AppImage tools are pinned to fixed releases and checked by SHA-256 before they run; cargo-packager checks its NSIS download the same way.</li><li>The Windows installer is per-user, so it never asks for administrator rights.</li><li>Signing certificates, when added, live only in the repository's secrets.</li></ul> |
| Supply chain | A compromised or vulnerable dependency or CI action | <ul><li>`Cargo.lock` and `package-lock.json` are committed.</li><li>`cargo-deny` checks advisories, licences and sources.</li><li>Dependabot proposes updates.</li><li>CI runs with a read-only token and uses third-party actions pinned to commit hashes.</li></ul> |
| Our own code | Memory-safety bugs | <ul><li>`unsafe_code = "forbid"` applies to the whole workspace.</li><li>Fuzz-style tests are planned for the decoders' boundaries.</li></ul> |

The following are out of scope:

- a compromised operating system;
- other software on the same machine with the same privileges;
- the legal status of audio the user chooses to analyse.

## Dependencies that use `unsafe`

Our crates contain no `unsafe` code. Some dependencies do use it internally:

- **FFT and inference kernels** (realfft, tract), for SIMD;
- **loading onnxruntime** (ort, libloading): a foreign library behind a C API, verified first, as described above;
- **audio device access** (cpal);
- **GPU and windowing** (eframe and its stack).

All of these are widely used and audited projects. `cargo-deny` tracks advisories against them.
