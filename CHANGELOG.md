# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- Redesigned interface: Inter typeface and an icon set, animated buttons, tabs
  and chips, result cards that lift on hover, loading skeletons and progress
  rings, and screens that fade into place.
- **Library** tab listing the parts already imported, with a footprint preview.
  Search results show an "In library" marker for parts you have.
- Grid view for search results next to the list view.
- Notifications ("toasts") for imports, errors and settings, with actions such
  as opening the library folder.
- Welcome screen on first launch, a start screen with example searches, and
  designed empty and error states with a Try again button.
- Keyboard shortcuts (`Ctrl+K`, `Ctrl+1/2/3`, `Ctrl+,`, `Alt+←/→`, `Esc`,
  `Ctrl+Enter`, `F1`) and a shortcut list.
- The theme and the list/grid choice are saved with the settings.
- Logo and application icon (window, taskbar and Windows executable).
- Documentation wiki.

- Windows installer (`libdock-vX.Y.Z-setup.exe`, per-user, no administrator
  rights) published with each release.
- Update notice: libdock checks GitHub for a newer release when the GUI starts
  (switchable in Settings → Updates) and shows a banner. On Windows **Update
  now** installs it and **Restart now** starts the new version. Also
  `--check-update` and `--update` on the command line.

### Changed

- GUI accent color is now amber, replacing the blue of the original design.
- The light theme is now complete; before, only parts of the window followed it.
- On macOS, "Open folder" uses `open` instead of `xdg-open`.
- Website access now runs through an embedded browser (Microsoft Edge, Google
  Chrome or Chromium, or the one named in `LIBDOCK_BROWSER`) instead of `curl`.
  The site's Cloudflare check rejected every `curl` request with HTTP 403. The
  browser passes the check; if it needs a person, its window opens until the
  check is done.
- Model downloads need a signed-in account, as the site now requires. The
  email and password from Settings (or `LIBDOCK_EMAIL` / `LIBDOCK_PASSWORD`)
  are also used for the detail-view preview.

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
