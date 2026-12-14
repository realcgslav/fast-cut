# Contributing

Bug reports and ideas are welcome in [issues](https://github.com/realcgslav/fast-cut/issues). For a larger change,
open an issue first so we can agree on the approach.

## Pull requests

- Build and test on your platform: `cargo build` and `cargo test` (see [Building from source](README.md#building-from-source)).
- Format with `cargo fmt --all` (settings in `rustfmt.toml`); CI checks formatting and builds on Windows and Linux.
- Every user-visible text goes through `t!("Polish", "English")` or `tf!(…)` in both languages.
- Code comments are in English.
- Add a line to `CHANGELOG.md` under *Unreleased*.

By contributing you agree that your contribution is released under the [MIT License](LICENSE).
