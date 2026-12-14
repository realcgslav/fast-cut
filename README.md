<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.png">
    <img src="docs/images/logo-light.png" alt="Fast Cut" width="380">
  </picture>
</h1>

[![CI](https://github.com/realcgslav/fast-cut/actions/workflows/ci.yml/badge.svg)](https://github.com/realcgslav/fast-cut/actions/workflows/ci.yml)
[![Release](https://github.com/realcgslav/fast-cut/actions/workflows/release.yml/badge.svg)](https://github.com/realcgslav/fast-cut/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A native desktop editor for short vertical videos with word-by-word captions — Reels, TikTok, Shorts and Facebook clips.
Written in Rust, runs on Windows and Linux, ships as a single executable with FFmpeg built in.

> **Beta.** Fast Cut is in active development; expect rough edges and report bugs in the issue tracker.

The interface is available in English and Polish. It follows the system language and can be switched in **Settings**.

![The editor: captions list, vertical preview with word-by-word captions, style inspector and the timeline](docs/images/screenshot-editor.png)

<table>
  <tr>
    <td width="50%"><img src="docs/images/screenshot-caption.png" alt="A highlighted caption selected, with its own style and an image overlay on V2"></td>
    <td width="50%"><img src="docs/images/screenshot-home.png" alt="Start screen: new video and recent projects"></td>
  </tr>
  <tr>
    <td align="center">Captions are objects: select one to restyle, move or cut it from the video</td>
    <td align="center">Start a project from one or more videos</td>
  </tr>
</table>

## Features

**Editing**
- Main track (V1) with multiple source videos: reorder, cut (`C` or the razor tool), trim with `Q`/`W` or by dragging edges
  that snap to word boundaries, ripple delete.
- Per-clip framing: scale, offset, rotation, fill/fit. Automatic punch-in zooms (after cuts, every few seconds, or random).
- Overlay track (V2) for images, screenshots and video: card, split-screen, corner and full-frame layouts, drop shadow,
  in/out animations, slow push-in.
- Text-based editing: delete selected captions to cut the video, shorten pauses automatically.

**Captions**
- Speech recognition with [ElevenLabs Scribe v3](https://elevenlabs.io/speech-to-text) (word-level timestamps, many languages).
  Only the parts of each recording that the edit uses are sent.
- Captions by hand: write them in the captions panel, move them and set their timing on the timeline (no transcription needed).
- Edit the text while keeping the timing; `|` splits a caption; find & replace; spelled-out numbers → digits (Polish).
- Highlights and custom styles, 6 animations (Box, Pop, Word by word, Karaoke, Bounce, Clean) and 13 bundled typefaces.

**Branding**
- Your own corner logo (position, size, opacity) and an end-card video appended to every export.

**Export**
- Presets for Facebook, Reels/TikTok/Shorts (H.264 and HEVC), Discord size limits (20/50/500 MB), visually lossless and
  lossless masters, quick drafts.
- Hardware encoding with NVIDIA NVENC, Intel Quick Sync and AMD AMF, detected by a short test encode at startup.

## Performance

- Preview runs from an MJPEG proxy with a frame index; frames are decoded in-process (zune-jpeg) on a thread pool
  and kept in an LRU cache.
- Audio is memory-mapped PCM and the audio output (cpal) is the master clock, so cuts play back seamlessly.
- The UI is GPU-rendered (egui + wgpu). Captions are drawn with tiny-skia using the same code in preview and export;
  export frames are rendered in parallel (rayon).

## Download

Prebuilt binaries are on the [Releases](https://github.com/realcgslav/fast-cut/releases) page.

| Platform | File | How to run |
| --- | --- | --- |
| Windows 10/11 x64 | `fast-cut-vX.Y.Z-windows-x64.exe` | Run it. No installer, no runtime needed. |
| Linux x64 | `fast-cut-vX.Y.Z-linux-x64.tar.gz` | Extract, then run `./fast-cut`, or `./install.sh` to add it to `~/.local/bin` and the app menu (`./install.sh --uninstall` removes it). |

On first launch the bundled FFmpeg (~200 MB) is unpacked to the local data directory:

- Windows: `%LOCALAPPDATA%\FastCut\data`
- Linux: `~/.local/share/fastcut`

Projects and settings are stored in the same place.

### Linux requirements

glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36, current Arch) and the libraries every desktop install already has:
GTK 3, ALSA (PipeWire and PulseAudio provide it), a Vulkan or OpenGL ES driver, OpenSSL 3. Works on Wayland and X11.

## Getting started

1. Open **Settings** and paste an ElevenLabs API key (needed only for speech recognition).
2. Create a project and drop video files onto the window: videos go to V1 (hold `Shift` for V2), images to V2, audio to A2.
3. Generate captions, correct the text, pick a caption style.
4. Cut, trim and add overlays, then export with `Ctrl+E`.

### Keyboard shortcuts

| Key | Action |
| --- | --- |
| `Space` | Play / pause |
| `←` `→` / `Shift` + `←` `→` | Previous / next frame, ± 1 second |
| `↑` `↓` | Previous / next caption |
| `Enter` | Edit the caption under the playhead |
| `S` | Highlight the selection or the caption under the playhead |
| `V` / `B` | Selection tool / razor tool |
| `C` | Cut at the playhead |
| `T` | New text caption at the playhead (or double-click the caption track) |
| `Q` / `W` | Trim clip start / end to the playhead |
| `Delete` | Delete selection (clips ripple; captions are removed as text only) |
| `N` | Toggle snapping (hold `Alt` while dragging to bypass it) |
| `F` | Fullscreen preview |
| `L` | Loop the selected clip or overlay |
| `R` | Rulers and guides |
| `Ctrl+F` | Find and replace |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo |
| `Shift+Z` | Fit the timeline to the window |
| `Ctrl+S` / `Ctrl+E` | Save / export |

The full list is available in the app.

## Building from source

Requires a recent stable Rust toolchain (edition 2024).

### Linux

```sh
# Debian / Ubuntu
sudo apt install pkg-config libasound2-dev libgtk-3-dev libxkbcommon-dev libwayland-dev libssl-dev
# Arch
sudo pacman -S --needed alsa-lib gtk3 libxkbcommon wayland openssl

cargo build --release            # uses the system FFmpeg
```

### Windows

With MSVC (Visual Studio Build Tools) a plain `cargo build --release` works.
The GNU toolchain is supported too: `powershell -File build.ps1 release` sets up MinGW (WinLibs from winget)
and builds into `%USERPROFILE%\fast-cut-target`.

### Embedding FFmpeg

The `bundled-ffmpeg` feature embeds a compressed FFmpeg into the executable. The archive lives in `vendor/` (not tracked by git):

```sh
tools/fetch-ffmpeg.sh linux      # or: windows — downloads and packs an FFmpeg release
cargo build --release --features bundled-ffmpeg
```

To pack your own FFmpeg build instead, use `tools/pack-ffmpeg.sh <dir with ffmpeg and ffprobe> [LICENSE file]`.

Without an embedded FFmpeg the app looks for `ffmpeg`/`ffprobe` next to the executable, in the folder set in Settings,
in `PATH` and in the usual install locations (winget, scoop, Chocolatey on Windows; `/usr/bin` and friends on Linux).

### Headless test

```sh
fast-cut --selftest video.mp4 image.png out.mp4 [preset]
```

Builds a project with cuts, zooms, an overlay, speech and hand-added captions, renders it and prints the timing.

## Releases

[`.github/workflows/release.yml`](.github/workflows/release.yml) builds Windows and Linux in parallel, both with FFmpeg embedded.

1. Bump `version` in `Cargo.toml`, add a `CHANGELOG.md` entry and commit.
2. Tag and push:
   ```sh
   git tag v0.5.0
   git push origin master v0.5.0
   ```
3. The workflow publishes a GitHub release with both binaries. The tag must match the version in `Cargo.toml`.

Running the workflow manually (Actions → Release → Run workflow) produces downloadable artifacts without a release.

## Project layout

```
src/
  core/       project model, captions, clips, styles, number normalisation
  gfx/        caption and overlay rendering (tiny-skia + rustybuzz)
  media/      FFmpeg discovery and embedding, proxy and audio cache
  ui/         egui application: editor, timeline, preview, inspector
  export.rs   render pipeline (filter graph + encoder presets)
  playback.rs audio output and transport clock
assets/       caption and UI typefaces
tools/        FFmpeg download and packaging scripts
packaging/    Linux desktop entry and installer
```

## Author

Fast Cut is made by **JLD Group Łukasz Dudzic** ([jldgroup.pl](https://jldgroup.pl)) ·
[lukaszdudzic.pl](https://lukaszdudzic.pl).

## License

Fast Cut is released under the [MIT License](LICENSE).

Release binaries embed **FFmpeg** (static GPL builds from [FFmpeg-Builds](https://github.com/FFmpeg-Builds/FFmpeg-Builds)),
licensed under the GPL v3. FFmpeg runs as a separate process, and its license text is unpacked next to it.
Each release carries `THIRD-PARTY-LICENSES.txt` with the exact FFmpeg version and a link to its source.

The typefaces in `assets/` are licensed under the SIL Open Font License 1.1 ([details and license files](assets/fonts/README.md)):
Jost, TikTok Sans, Montserrat, Poppins, Inter, Rubik, Archivo Black, Anton, Bebas Neue and Bangers.
