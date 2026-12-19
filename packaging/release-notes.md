**Woodshed** learns a part from a recording with you: it works out what the solo, the rhythm guitar and the bass play, teaches it phrase by phrase, loops it slower, then listens to you play along and gives you a score. Everything runs on your computer. No account, nothing uploaded.

## Which file do I download?

| Your computer | Download | Then |
|---|---|---|
| **Windows** 10 or 11 | [`Woodshed-windows-x64-setup.exe`](https://github.com/{{REPO}}/releases/download/{{TAG}}/Woodshed-windows-x64-setup.exe) | Open it and follow the steps. No administrator password needed. Woodshed appears in the Start menu. |
| **Mac** (Apple silicon or Intel), macOS 11 or later | [`Woodshed-macos.dmg`](https://github.com/{{REPO}}/releases/download/{{TAG}}/Woodshed-macos.dmg) | Open it and drag **Woodshed** onto **Applications**. |
| **Ubuntu, Debian, Mint, Pop!_OS** | [`woodshed-linux-amd64.deb`](https://github.com/{{REPO}}/releases/download/{{TAG}}/woodshed-linux-amd64.deb) | Double-click it to install with your software centre. |
| **Other Linux** | [`Woodshed-linux-x86_64.AppImage`](https://github.com/{{REPO}}/releases/download/{{TAG}}/Woodshed-linux-x86_64.AppImage) | Make it executable (right-click, Properties, Permissions), then double-click it. |

### The first time you open it

Woodshed is free and not signed with paid publisher certificates, so your system asks whether you trust it the first time you open each new version:

- **Windows:** if a blue "Windows protected your PC" box appears, choose **More info**, then **Run anyway**.
- **Mac:** if macOS says it cannot check the app for malicious software, open **System Settings > Privacy & Security**, scroll down and choose **Open Anyway** next to Woodshed. You only do this once.
- **Mac:** on your first play-along, macOS asks for microphone access. Allow it so Woodshed can hear your instrument.

### Before your first play-along

Open **Settings** and press **Measure** next to Latency. Woodshed plays ten clicks and measures the delay of your sound card, so it never marks you late for your equipment. With an audio interface and headphones, strum muted strings on each click; with a microphone, just let it listen.

### Updates

Woodshed can tell you when a new version is out (it asks on first start; change it in Settings > Updates). Its **Download** button fetches the right file for your system. Install it over the old one: your settings and downloaded models are kept.

### Removing it

- **Windows:** Settings > Apps, find Woodshed, Uninstall. Tick "Delete the application data" to remove the downloaded models too.
- **Mac:** drag Woodshed from Applications to the Bin.
- **Linux:** remove it in your software centre (or `sudo apt remove woodshed`), or delete the AppImage.

To remove the downloaded separation model and your settings on any system, use **Settings > Your data > Remove my data** in Woodshed before uninstalling.

## For the technically curious

- `woodshed-cli-*` archives hold the command-line tool (`woodshed analyse`, `separate`, `score`).
- Built from {{SHA}} by this repository's release workflow. Check that a file came from here: `gh attestation verify FILE --repo {{REPO}}`. Checksums are in `SHA256SUMS`.
- Stem separation downloads its model (174 MB) only when you ask for it, after you agree.

Woodshed is free for non-commercial use under the PolyForm Noncommercial License 1.0.0. It may not be sold. If it helps you, you can support it through GitHub Sponsors.
