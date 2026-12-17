# Contributing to libdock

Thanks for helping. libdock is small and the scope is deliberate: get parts
from an online catalogue into a KiCad library safely and repeatably.

## Ground rules

- **Clean-room only.** Do not submit code, disassembly, decompiler output or
  strings copied from proprietary software. Describe observable behaviour
  (file formats, HTTP responses you saw as an ordinary user) instead.
- **Be a good citizen toward providers.** No bypassing authentication or rate
  limits, no bulk crawling. Search and download one part at a time, on the
  user's request.
- **KiCad files are the product.** Changes to what gets written into a user's
  library or `sym-lib-table` / `fp-lib-table` need a test, and must never
  destroy existing user data (back up first, add or update only our own entry).

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Tests must not touch the network or the real KiCad configuration. Use the
scratch-directory helpers already used in `src/config.rs` and `src/kicad.rs`.

## Releasing

1. Move the *Unreleased* entries in `CHANGELOG.md` under the new version.
2. Set `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, and
   commit both.
3. Tag the commit `vX.Y.Z` and push the tag. The *Release* workflow builds the
   Windows installer and the `.zip` / `.tar.gz` archives and publishes them. It
   fails if the tag and `Cargo.toml` disagree.

Running copies of libdock find the new release by itself: the update check reads
the *latest* GitHub release, and the Windows self-update downloads the asset
ending in `x86_64-pc-windows-msvc.zip`, so keep that archive name.

## Pull requests

- One topic per PR; explain the user-visible effect.
- Add a line to `CHANGELOG.md` under *Unreleased* for user-visible changes.
- Website parsing breaks when the site changes. Include a saved, trimmed HTML
  or JSON fixture in the test, not a live request.

By contributing you agree that your work is licensed under GPL-3.0-or-later.
