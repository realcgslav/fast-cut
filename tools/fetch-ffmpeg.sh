#!/usr/bin/env bash
# Downloads an FFmpeg release for the given OS and packs it into vendor/ (see tools/pack-ffmpeg.sh).
#   windows: gyan.dev "release essentials" build (GPLv3)
#   linux:   BtbN/FFmpeg-Builds, newest release branch, static linux64-gpl (GPLv3)
# Usage: tools/fetch-ffmpeg.sh windows|linux
set -euo pipefail
os=${1:?usage: fetch-ffmpeg.sh windows|linux}
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

case "$os" in
  windows)
    curl -fsSL --retry 5 --retry-all-errors --retry-delay 15 -o "$work/ff.zip" https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip
    unzip -q "$work/ff.zip" -d "$work"
    dir=$(dirname "$(find "$work" -path '*/bin/ffmpeg.exe' | head -1)")
    lic="$dir/../LICENSE"
    ;;
  linux)
    # highest release version (ffmpeg-nX.Y-latest-linux64-gpl-X.Y.tar.xz), not master
    auth=()
    [ -n "${GITHUB_TOKEN:-}" ] && auth=(-H "Authorization: Bearer $GITHUB_TOKEN")
    name=$(curl -fsSL --retry 5 --retry-all-errors --retry-delay 15 "${auth[@]}" https://api.github.com/repos/BtbN/FFmpeg-Builds/releases/latest \
      | grep -oE 'ffmpeg-n[0-9.]+-latest-linux64-gpl-[0-9.]+\.tar\.xz' | sort -uV | tail -1)
    [ -n "$name" ] || { echo "no matching BtbN build found" >&2; exit 1; }
    echo "downloading $name"
    curl -fsSL --retry 5 --retry-all-errors --retry-delay 15 -o "$work/ff.tar.xz" "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/$name"
    tar -xJf "$work/ff.tar.xz" -C "$work"
    dir=$(dirname "$(find "$work" -path '*/bin/ffmpeg' -type f | head -1)")
    lic="$dir/../LICENSE.txt"
    ;;
  *) echo "unknown OS: $os (expected windows or linux)" >&2; exit 1 ;;
esac

"$root/tools/pack-ffmpeg.sh" "$dir" "$lic"
