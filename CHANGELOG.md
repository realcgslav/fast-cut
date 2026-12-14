# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- Releases carry `THIRD-PARTY-LICENSES.txt`: the embedded FFmpeg build with its exact version and source
  link, and the SIL OFL license of every bundled typeface (each family's own copyright notice).
- Contributing guide, security policy and issue templates.

### Fixed
- Captions panel: with a selection, the footer buttons wrap to a second row and the list now makes room for
  it instead of cutting off the hint below.

## [0.4.0] - 2026-12-14

### Added
- VA-API hardware encoding on Linux (Intel, AMD): H.264, HEVC and AV1 export presets, shown when the
  encoder works on the machine. Quality levels matched to the CPU export by SSIM.
- About (ⓘ in the title bar, next to Settings, on every screen): version, JLD Group Łukasz Dudzic,
  jldgroup.pl, lukaszdudzic.pl, licences. "BETA" label next to the app name.

### Changed
- Speech recognition uses ElevenLabs Scribe v3 (`scribe_v3`). Key terms are cleaned up to the API limits
  (at most 50 characters and 5 words each, no `<>{}[]\`) instead of failing the request.
- Captions list: clicking a caption selects it and opens it for typing without moving the list; selecting a
  caption on the timeline brings it to the middle of the list.
- Captions list: the review and emphasis markers stay visible and explain themselves on hover (the review
  tooltip names the unsure words); the trash icon has its own place next to them. The `+` for a new caption
  sits in the middle of the row edge.
- The Box caption template and rounded overlays have all corners rounded, the same in the preview and the
  export (no more single rounded corner from the old branding).

### Fixed
- The trash icon on recent project cards did not react.
- Captions list rows drifted while scrolling, which could push the selected caption out of view.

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
- Captions you add by hand. The captions panel is where text is written: `+` under any row adds a caption after
  it, `+` in the panel header (or `T`) adds one at the playhead, the trash icon deletes one (the video stays).
  The timeline is where time is set: drag a caption to move it, drag its edge handles to retime it,
  double-click empty caption track space to add one there. Works without transcription too.
- Text-based editing: delete captions to cut the video, shorten pauses.
- Branding: corner logo and an end-card video of your own.
- Export presets for social platforms, Discord size limits, masters and drafts; NVENC, Quick Sync and AMF hardware encoding.
- English and Polish interface, following the system language (switchable in Settings); warm grey look with a
  pastel red accent.
- Windows and Linux (Wayland and X11) builds with FFmpeg embedded; Linux desktop entry and installer.

[Unreleased]: https://github.com/realcgslav/fast-cut/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/realcgslav/fast-cut/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/realcgslav/fast-cut/releases/tag/v0.3.0
