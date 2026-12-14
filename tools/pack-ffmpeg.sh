#!/usr/bin/env bash
# Packs ffmpeg and ffprobe (Windows: .exe, Linux: no extension) into vendor/ffmpeg.tar.xz,
# which the `bundled-ffmpeg` feature embeds in the executable.
# Usage: tools/pack-ffmpeg.sh <dir with ffmpeg[.exe] and ffprobe[.exe]> [LICENSE file]
set -euo pipefail
src=${1:?usage: pack-ffmpeg.sh <ffmpeg bin dir> [LICENSE file]}
lic=${2:-$src/../LICENSE}
root=$(cd "$(dirname "$0")/.." && pwd)
if [ -f "$src/ffmpeg.exe" ]; then ext=.exe; else ext=; fi
for f in "$src/ffmpeg$ext" "$src/ffprobe$ext" "$lic"; do [ -f "$f" ] || { echo "missing file: $f" >&2; exit 1; }; done
chmod 755 "$src/ffmpeg$ext" "$src/ffprobe$ext"
mkdir -p "$root/vendor"
# flat archive with fixed names, reproducible metadata
tar -cf - --owner=0 --group=0 --mtime=@0 -C "$src" "ffmpeg$ext" "ffprobe$ext" -C "$(cd "$(dirname "$lic")" && pwd)" "$(basename "$lic")" \
  | xz -T1 --check=crc64 --x86 --lzma2="preset=${XZ_PRESET:-9},dict=${XZ_DICT:-128MiB}" > "$root/vendor/ffmpeg.tar.xz.part"
mv "$root/vendor/ffmpeg.tar.xz.part" "$root/vendor/ffmpeg.tar.xz"
# the id names the unpack directory, so a new archive never reuses an old one
sha256sum "$root/vendor/ffmpeg.tar.xz" | cut -c1-16 | tr -d '\n' > "$root/vendor/ffmpeg.id"
ls -l "$root/vendor"
