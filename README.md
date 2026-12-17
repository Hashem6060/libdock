<p align="center">
  <img src="assets/banner.png" alt="libdock: search parts, dock them into KiCad" width="100%">
</p>

<p align="center">
  <a href="https://github.com/Hashem6060/libdock/actions/workflows/ci.yml"><img src="https://github.com/Hashem6060/libdock/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/Hashem6060/libdock/releases/latest"><img src="https://img.shields.io/github/v/release/Hashem6060/libdock?color=F59E0B" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-F59E0B" alt="License: GPL-3.0-or-later"></a>
  <a href="https://github.com/Hashem6060/libdock/wiki"><img src="https://img.shields.io/badge/docs-wiki-F59E0B" alt="Documentation wiki"></a>
</p>

# libdock

Search the [Component Search Engine](https://componentsearchengine.com)
catalogue and import symbols, footprints and 3D models straight into a
**KiCad** library. One window, or one command, from part number to a part you
can place.

libdock is free software under the GPL-3.0-or-later. It is an independent,
community project: it is **not affiliated with or endorsed by** KiCad, SamacSys,
Supplyframe or Siemens. Names are used only to describe what the tool works with.

> **Status: early (0.x).** It works, but it depends on an unofficial web
> interface that can change without notice. See [Limitations](#limitations).

<p align="center">
  <img src="assets/screenshot.png" alt="libdock search results" width="100%">
</p>

<table>
  <tr>
    <td width="50%"><img src="assets/screenshot-detail.png" alt="Part details: footprint and 3D model"></td>
    <td width="50%"><img src="assets/screenshot-library.png" alt="Your library with a footprint preview"></td>
  </tr>
  <tr>
    <td colspan="2"><img src="assets/screenshot-light-grid.png" alt="Light theme with the grid view"></td>
  </tr>
</table>

## Features

- **Search** with a manufacturer filter, 25 results per page, and the site's
  model-availability badges (symbol / footprint / 3D). Results as a list or a
  grid, with loading skeletons and animated paging.
- **Preview** before downloading: the real footprint drawn from the part's own
  `.kicad_mod` (pads, silkscreen, fab, courtyard; pan and zoom) and the site's
  3D render.
- **One-click import** into a global library shared by all projects, or into a
  library inside one KiCad project (3D paths use `${KIPRJMOD}`, so the project
  stays portable). A notification confirms every import.
- **Your library**: a tab listing what you have imported, with a footprint
  preview of each part; search results mark parts you already have.
- **Safe KiCad registration**: adds or updates only the single `Libdock_Parts`
  entry in `sym-lib-table` / `fp-lib-table`, after making a one-time
  `*.libdock.bak` backup. Existing parts are skipped unless you ask to
  overwrite them.
- **Made for the keyboard**: `Ctrl+K` search, `Ctrl+1/2/3` tabs, `Alt+←/→`
  paging, `Esc` back, `Ctrl+Enter` download, `F1` for the full list.
- **Dark and light themes** that remember your choice.
- **Three ways to use it**: GUI (egui), command line with JSON output, and a
  folder watcher that imports `LIB_*.zip` files you download in a browser.
- Website access runs through an embedded browser: needs Microsoft Edge, Google
  Chrome or Chromium installed (Windows 10/11 include Edge).
  Developed and tested on Windows; Linux and macOS are built and unit-tested in
  CI, but the GUI has not been run there yet. Bug reports welcome.

## Install

**Windows:** download `libdock-vX.Y.Z-setup.exe` from the
[latest release](https://github.com/Hashem6060/libdock/releases/latest) and run
it. It installs for your user only (no administrator rights), adds a Start menu
entry and an uninstaller. A portable `.zip` with just `libdock.exe` is on the
same page, as are builds for Linux and macOS.

**From source** (Rust 1.95 or newer):

```sh
cargo install --path .
# or
cargo build --release   # binary: target/release/libdock
```

## Updates

libdock looks for a newer release on GitHub each time the GUI starts (switch it
off in **Settings → Updates**) and shows a notice at the top of the window. On
Windows, **Update now** downloads the release, replaces `libdock.exe` and offers
a restart. On other systems the notice links to the release page. From the
command line: `libdock --check-update`, and `libdock --update` to install.

## Quick start

GUI: run `libdock` with no arguments on Windows, or `libdock --gui` on any system.
Open **Settings**, choose *Global library* or *Project library*, press
**Save settings**, then search and press **Download**.

Command line:

```sh
libdock --search STM32 --json
libdock --search STM32 --manufacturer STMicroelectronics --page 2
libdock --part "/part-view/NE555DR/Texas%20Instruments" --json
libdock --download NE555DR                       # import into the global library
libdock --download NE555DR --project "C:\Projects\My Board" --register
libdock LIB_NE555DR.zip                          # import an archive you downloaded
libdock --downloads-dir ~/Downloads --watch      # import archives as they appear
```

A `REF` is a `/part-view/` URL, `PART_NUMBER|MANUFACTURER`, a bare part number
or a numeric part ID. Restart KiCad (or reopen the project) after the first
registration so it re-reads its library tables.

### Options

| Option | Meaning |
| --- | --- |
| `--search <TERM>` | Search the catalogue. |
| `--page <N>`, `--limit <N>` | Result page (25 per page) / max results. |
| `--manufacturer <NAME>` | Restrict a search to one manufacturer. |
| `--part <REF>` | Show part metadata. |
| `--download <REF>` | Download the ZIP and import it (unless `--no-import`). |
| `--json` | Machine-readable output for website commands. |
| `--library-dir <DIR>` | Global library folder. |
| `--project <DIR>` | Save into `<DIR>/libs/libdock` of a KiCad project. |
| `--register` | List the library in KiCad's library tables. |
| `--overwrite` | Replace parts that already exist in the library. |
| `--downloads-dir <DIR>` | Folder for ZIPs / folder to watch. |
| `--watch`, `--interval <S>` | Headless folder watcher and its poll interval. |
| `--config-dir <DIR>` | Where `libraries.xml` and `settings.xml` live. |
| `--save-config` | Write the effective settings and exit. |
| `--gui` | Open the GUI. |
| `--version` | Print the version. |

Environment: `LIBDOCK_BASE_URL`, `LIBDOCK_MAX_DOWNLOAD_MB` (overrides),
`LIBDOCK_EMAIL` / `LIBDOCK_PASSWORD` (optional sign-in; downloads work without
an account).

## What gets written

```
<library-dir>/
├── Libdock_Parts.kicad_sym      # KiCad 6+ symbols
├── Libdock_Parts.lib            # legacy symbols
├── Libdock_Parts.dcm            # legacy symbol descriptions
├── Libdock_Parts.pretty/        # footprints (*.kicad_mod)
└── Libdock_Parts.3dshapes/      # 3D models (*.stp)
```

The global folder defaults to `Documents/KiCad/libdock`; the project folder to
`libs/libdock`. Footprint `(model ...)` paths are rewritten to point at the
library's `3dshapes` folder (absolute for the global library, `${KIPRJMOD}`
for a project library).

## Limitations

- **Unofficial interface.** There is no public API. libdock reads the site's
  HTML and a download endpoint, so a markup or access-policy change can break
  search or download until the code is updated.
- **Your responsibility.** Use the catalogue and the downloaded models in line
  with the provider's terms and each model's license. libdock does not store
  or share anything.
- The site returns at most 40 pages (1,000 results) per query; narrow the
  search or filter by manufacturer.
- Parts that only have a "model request" page have nothing to download.
- That KiCad's own application lists the library after a restart has not been
  checked automatically; entries follow the format KiCad writes itself.

## Documentation

Guides, a command reference and troubleshooting are in the
[wiki](https://github.com/Hashem6060/libdock/wiki).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Release notes are in
[CHANGELOG.md](CHANGELOG.md).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE). The logo and icons in `assets/` are
original to this project and covered by the same license.

### Third-party

- [Inter](https://github.com/rsms/inter) typeface, SIL Open Font License 1.1.
- [Phosphor Icons](https://github.com/phosphor-icons/web), MIT License.

Both are embedded as subsets; see `assets/fonts/README.md` and the license
files next to the fonts.
