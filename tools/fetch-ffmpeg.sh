#!/usr/bin/env bash
# Downloads an FFmpeg build for the given OS and packs it into vendor/ (see tools/pack-ffmpeg.sh).
# Source: FFmpeg-Builds (formerly BtbN/FFmpeg-Builds), release "latest", newest release branch (not master),
# GPL static build:
#   windows: ffmpeg-nX.Y-latest-win64-gpl-X.Y.zip
#   linux:   ffmpeg-nX.Y-latest-linux64-gpl-X.Y.tar.xz
# Usage: tools/fetch-ffmpeg.sh windows|linux
set -euo pipefail
os=${1:?usage: fetch-ffmpeg.sh windows|linux}
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

case "$os" in
  windows) pattern='ffmpeg-n[0-9.]+-latest-win64-gpl-[0-9.]+\.zip'; exe=ffmpeg.exe ;;
  linux) pattern='ffmpeg-n[0-9.]+-latest-linux64-gpl-[0-9.]+\.tar\.xz'; exe=ffmpeg ;;
  *) echo "unknown OS: $os (expected windows or linux)" >&2; exit 1 ;;
esac

repo=FFmpeg-Builds/FFmpeg-Builds
get() { curl -fsSL --retry 5 --retry-all-errors --retry-delay 15 "$@"; }
auth=()
[ -n "${GITHUB_TOKEN:-}" ] && auth=(-H "Authorization: Bearer $GITHUB_TOKEN")
name=$(get "${auth[@]}" "https://api.github.com/repos/$repo/releases/tags/latest" | grep -oE "$pattern" | sort -uV | tail -1)
[ -n "$name" ] || { echo "no matching FFmpeg build found" >&2; exit 1; }
echo "downloading $name"
get -o "$work/$name" "https://github.com/$repo/releases/download/latest/$name"
case "$name" in
  *.zip) unzip -q "$work/$name" -d "$work" ;;
  *) tar -xJf "$work/$name" -C "$work" ;;
esac
dir=$(dirname "$(find "$work" -path "*/bin/$exe" -type f | head -1)")

"$root/tools/pack-ffmpeg.sh" "$dir" "$dir/../LICENSE.txt"

# Which FFmpeg this is, for the GPL source offer in THIRD-PARTY-LICENSES.txt (tools/third-party-licenses.sh)
ver=$(strings "$dir/$exe" | grep -m1 -oE 'n[0-9]+\.[0-9]+(\.[0-9]+)?-[0-9]+-g[0-9a-f]{7,}(-[0-9]{8})?' || true)
commit=$(printf '%s' "$ver" | sed -nE 's/.*-g([0-9a-f]+).*/\1/p')
{
  echo "Build: $name from https://github.com/$repo (scripts that build FFmpeg and the libraries it links)"
  echo "Version: ${ver:-unknown}"
  [ -n "$commit" ] && echo "FFmpeg source: https://github.com/FFmpeg/FFmpeg/tree/$commit"
} > "$root/vendor/ffmpeg-source.txt"
cat "$root/vendor/ffmpeg-source.txt"
