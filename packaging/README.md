# Packaging

How Woodshed becomes something a musician can install. The `release` workflow does all of this; this page is for changing it.

| System | What users get | Made by |
|---|---|---|
| Windows | `Woodshed-…-windows-x64-setup.exe`: per-user install (no administrator rights), Start menu entry, uninstaller in Settings > Apps that can also remove app data | `cargo packager -f nsis` |
| macOS | `Woodshed-…-macos.dmg`: one universal app (Apple silicon and Intel), dragged to Applications | `cargo packager -f app`, `lipo`, `hdiutil` |
| Linux | `.deb` (software centres on Ubuntu, Debian, Mint) and `.AppImage` (everything else) | `cargo packager -f deb,appimage` |

The configuration is in `crates/woodshed-app/Cargo.toml` under `[package.metadata.packager]`. The icon is drawn by `tools/icon/make_icon.py`; `crates/woodshed-app/build.rs` puts it inside the Windows .exe.

## Releasing a new version

0. If dependencies changed, run `packaging/third-party.sh` and commit `THIRD-PARTY-LICENSES.txt`: the libraries' licences ask that their notices travel with the program, and the workflow refuses to build with an old list.
1. Raise `version` in the root `Cargo.toml` (for example to `0.2.0`), then run `cargo check` so `Cargo.lock` follows, and push.
2. Actions > **release** > Run workflow, with the tag `v0.2.0`. The workflow refuses a tag that does not match the version, because the app compares the two to decide whether to offer an update.
3. A plain `vX.Y.Z` becomes the **Latest** release; `vX.Y.Z-beta.1` and the like become pre-releases, which the app never offers.

File names carry no version, so the README's download buttons (`releases/latest/download/NAME`) and the app's **Update** button always fetch the newest one. Keep the names in the workflow and in `crates/woodshed-app/src/update.rs` in step.

## Things that must stay true

- **macOS microphone text.** `macos/Info.plist` adds `NSMicrophoneUsageDescription`. Without it, macOS refuses audio input without asking. The workflow fails if it is missing from the bundle.
- **Pinned build tools.** `linux/fetch-appimage-tools.sh` downloads the AppImage tools from fixed releases and checks each SHA-256 before cargo-packager can run them. cargo-packager checks the NSIS download for Windows against its own pinned hash.
- **No user data in packages.** Settings and models live in the user's folders (`directories::ProjectDirs`), never next to the program, so updates and uninstalls never touch them unless the user asks.

## Signing (optional, recommended before a wide release)

Unsigned builds work, but Windows SmartScreen and macOS Gatekeeper warn on first open, and the release notes explain how to get past that. To remove the warnings:

- **macOS:** an Apple Developer ID (Apple Developer Program, yearly fee). Add these repository secrets and the workflow signs and notarizes the app: `APPLE_CERTIFICATE` (the .p12, base64), `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY` (e.g. `Developer ID Application: Name (TEAMID)`), `APPLE_ID`, `APPLE_PASSWORD` (an app-specific password) and `APPLE_TEAM_ID`. Without them the app is signed ad hoc.
- **Windows:** a code-signing certificate, or Azure Trusted Signing. cargo-packager can call it through `windows.sign-command`. Not wired up yet.

## Trying it locally (Linux)

```sh
cargo install cargo-packager --version 0.11.8 --locked
packaging/linux/fetch-appimage-tools.sh
cargo build --release -p woodshed-app
cargo packager -p woodshed-app --release -f deb,appimage
```
