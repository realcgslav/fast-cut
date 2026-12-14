# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.3.0] - 2026-12-14

First public release.

### Added
- Editing: V1 track with multiple source videos, cut, trim with snapping to words, ripple delete, per-clip framing,
  automatic punch-in zooms, overlay tracks (card, split, corner, full screen) with shadows and animations,
  extra audio tracks.
- Captions: speech recognition with ElevenLabs Scribe v2 (word timings), text editing that keeps the timing,
  6 animations and 13 bundled fonts, highlights and custom styles, find and replace, Polish number words to digits.
- Transcription sends only the parts of each file the edit uses (plus a short margin); parts revealed later
  can be transcribed on their own without replacing corrected captions.
- Caption track editing: captions are objects on the timeline. Click empty track space (a ghost shows where the
  caption goes), press `T`, or use `+` under a row in the captions list to add one; double-click to type in place;
  drag to move, drag the edge handles to retime; delete a caption without cutting the video (trash icon on the
  hovered row, or erase its text). `+` in the captions panel header adds one at the playhead, also when there are
  no captions yet.
- Text-based editing: delete captions to cut the video, shorten pauses.
- Branding: corner logo and an end-card video of your own.
- Export presets for social platforms, Discord size limits, masters and drafts; NVENC, Quick Sync and AMF hardware encoding.
- English and Polish interface, following the system language (switchable in Settings); warm grey look with a
  pastel red accent.
- Windows and Linux (Wayland and X11) builds with FFmpeg embedded; Linux desktop entry and installer.

[Unreleased]: https://github.com/realcgslav/fast-cut/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/realcgslav/fast-cut/releases/tag/v0.3.0
