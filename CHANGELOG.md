# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- Logo and application icon (window, taskbar and Windows executable).
- Documentation wiki.

### Changed

- GUI accent color is now amber, replacing the blue of the original design.

## 0.1.0 - 2026-12-06

First public release.

### Added

- Search of Component Search Engine with manufacturer filter and paging, part
  metadata, and model ZIP download (no account needed).
- Import of symbols, footprints and 3D models into a global or per-project
  KiCad library, with safe registration in KiCad's library tables.
- egui GUI with footprint and 3D previews, a command line with JSON output, and
  a folder watcher for archives downloaded in a browser.
- `--version` option.

### Notes

- Libraries are named `Libdock_Parts`; settings live in `%APPDATA%\libdock`
  (`~/.config/libdock` elsewhere) as `libraries.xml` and `settings.xml`.
- Environment variables: `LIBDOCK_BASE_URL`, `LIBDOCK_MAX_DOWNLOAD_MB`,
  `LIBDOCK_EMAIL`, `LIBDOCK_PASSWORD`.
- Licensed under GPL-3.0-or-later.
