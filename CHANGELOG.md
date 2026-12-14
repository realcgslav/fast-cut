# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- Captions list: a `+` under the hovered row inserts a new caption right after it.
- Caption track: a ghost of the new caption follows the pointer over empty space, a click adds it;
  double-click a caption to type its text in place.

### Changed
- New look: warm grey surfaces with a pastel red accent (no purple), new app mark colours, a consistent
  type scale and section labels, better text contrast. Default caption colours follow the new palette
  (saved projects keep theirs).

### Fixed
- Moving a caption on the timeline no longer merges it with or splits it from its neighbours: a caption
  moved or retimed by hand keeps its words together. Edge handles are thin strips inside each end
  (visible on hover), so the rest of the block always moves the caption.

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
- Caption track editing: add text captions (double-click the track, `T`, or `+` in the track header), drag captions
  to move them and their edges to retime, delete captions without cutting the video.
- Text-based editing: delete captions to cut the video, shorten pauses.
- Branding: corner logo and an end-card video of your own.
- Export presets for social platforms, Discord size limits, masters and drafts; NVENC, Quick Sync and AMF hardware encoding.
- English and Polish interface, following the system language (switchable in Settings).
- Windows and Linux (Wayland and X11) builds with FFmpeg embedded; Linux desktop entry and installer.

[Unreleased]: https://github.com/realcgslav/fast-cut/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/realcgslav/fast-cut/releases/tag/v0.3.0
