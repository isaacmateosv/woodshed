#!/usr/bin/env bash
# Puts the AppImage build tools where cargo-packager looks for them, so it never downloads them
# itself. Each comes from a fixed release and must match its pinned SHA-256: the tools run during
# the build, so a swapped file must stop the build, not end up inside the AppImage.
set -euo pipefail
dest="${XDG_CACHE_HOME:-$HOME/.cache}/.cargo-packager/AppImage"
mkdir -p "$dest"
fetch() { # name url sha256
  local f="$dest/$1"
  if [ ! -f "$f" ] || ! echo "$3  $f" | sha256sum -c --status; then
    curl -fsSL --proto '=https' --retry 3 -o "$f.part" "$2"
    echo "$3  $f.part" | sha256sum -c --quiet
    mv "$f.part" "$f"
  fi
  chmod 0755 "$f"
}
fetch AppRun-x86_64 \
  https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64 \
  f30140a43a0a59e46db21bdefdf749b9e9f2c6946e92afabbacf98b8ae73fb4f
fetch linuxdeploy-x86_64.AppImage \
  https://github.com/tauri-apps/binary-releases/releases/download/linuxdeploy/linuxdeploy-x86_64.AppImage \
  e762bea85c8eb0d4b3508d46e5c1f037f717d0f9303ae3b4aafc8b04991fa1ef
fetch linuxdeploy-plugin-appimage.AppImage \
  https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-appimage-x86_64.AppImage \
  992d502a248e14ab185448ddf6f6e7d25558cb84d4623c354c3af350c25fccb3
echo "AppImage tools ready in $dest"
