#!/usr/bin/env bash
# Writes THIRD-PARTY-LICENSES.txt for a release: the embedded FFmpeg (GPL, with where its source is) and the
# embedded typefaces (SIL OFL, each with its copyright notice).
# Usage: tools/third-party-licenses.sh <output file> [vendor dir with ffmpeg-source.txt]
set -euo pipefail
out=${1:?usage: third-party-licenses.sh <output file> [vendor dir]}
vendor=${2:-vendor}
root=$(cd "$(dirname "$0")/.." && pwd)
rule() { printf '\n%s\n%s\n\n' "$1" "$(printf '=%.0s' $(seq 1 78))"; }
{
  echo "Fast Cut includes third-party software. Fast Cut itself is MIT-licensed (see LICENSE)."
  rule "FFmpeg (GNU General Public License v3)"
  echo "The executable embeds static GPL builds of ffmpeg and ffprobe. They run as separate programs and are"
  echo "unpacked on first start together with the full GPL text (LICENSE.txt next to them)."
  if [ -f "$vendor/ffmpeg-source.txt" ]; then cat "$vendor/ffmpeg-source.txt"; else echo "Version: see 'ffmpeg -version'"; fi
  echo "Project: https://ffmpeg.org"
  for f in "$root"/assets/fonts/OFL-*.txt; do
    fam=$(basename "$f" .txt); fam=${fam#OFL-}
    rule "Typeface: $fam (SIL Open Font License 1.1)"
    cat "$f"
  done
} > "$out"
echo "wrote $out"
