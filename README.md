# LogViewer

Desktop log viewer written in Rust with [egui](https://github.com/emilk/egui).
It splits each line into columns with a regex, follows files live and filters
large logs without blocking the UI. Runs on Windows and Linux.

## Features

- **Profiles**: a regex with named groups (`?P<name>`) turns each line into
  columns. Built-in profiles for common formats (log4j, Spring Boot, Python,
  Serilog, Apache/Nginx, syslog, JSON Pino, logfmt, Kubernetes CRI…), custom
  profiles and a detector that proposes a regex from the open log.
- **Multiline records**: stack traces and other continuation lines are joined
  to their record.
- **Live tail**: follows appends, detects truncation and rotation, alerts with
  a sound and a flashing taskbar icon when a line matches a pattern.
- **Filters**: level, text or regex search (filter or highlight only), per
  column and date range. Large files are filtered on a background thread.
- **Navigation**: go to line, next/previous match (F3), next/previous problem
  level (F4), colored bookmarks (F2), time histogram.
- **Columns**: show or hide them from the Columns menu or the grid header; the
  visible ones are refitted to their content.
- **Minimap**: an overview of the messages of the whole log next to the grid,
  word by word and colored by level, with the selected line, bookmarks, search
  matches and a frame with the rows on screen. Click to jump to a line, drag
  its edge to change its width, or hide it with its button.
- **Tabs and frequent logs**: session restore, a tree of favorite logs with
  folders and drag & drop.
- **Compressed and rotated logs**: `.gz` files are decompressed on the fly, and
  a log can be opened together with its rotated series (`app.log1`,
  `app.log2.gz`…).
- **Export and copy**: visible rows to a file, selected lines as text,
  Markdown or CSV.
- **External editor**: open the log at a row's line in Notepad++, gedit,
  Kate, VS Code… (configurable arguments with `{line}` and `{file}`).
- **Single instance** (optional): logs opened from the file manager go to the
  window already open.
- **Themes**: light, dark, corporate or the one of the system.
- UI in English, Spanish, French, Portuguese and Basque.

## Building

Requires a recent stable Rust toolchain (edition 2024).

```sh
cargo build --release
```

On Linux the GUI and the GTK3 file dialogs need the usual system libraries:

```sh
sudo apt-get install build-essential pkg-config libgtk-3-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev libgl1-mesa-dev
```

### Linux build from Windows (WSL)

With an Ubuntu WSL distribution that has the packages above and Rust
installed, run from the project folder:

```sh
wsl -d Ubuntu -- sh packaging/linux/build.sh
```

The binary ends up in `target/linux-release/logviewer`; the build cache lives
in `~/logviewer-target` inside WSL.

Run the tests with `cargo test`. Debug builds also include `rust-testing`, which
listens on a local port to drive the UI; release builds leave it out.

## Installing

- **Windows**: build the NSIS installer with
  [cargo-packager](https://github.com/crabnebula-dev/cargo-packager)
  (`cargo packager --release --formats nsis`). It associates `.log` files with
  LogViewer.
- **Linux**: `packaging/linux/install.sh` installs the binary, the menu entry
  and the icons for the current user (`PREFIX=/usr/local` for every user).

### Linux notes

- Alert sounds use `canberra-gtk-play` (libcanberra) or `paplay` with the
  freedesktop sound theme; without either, alerts are only shown.
- "Make default app for .log files" uses `xdg-mime` and needs the menu entry
  installed by `install.sh`.
- "Always on top" isn't available on Wayland, so it is hidden there.
- Under WSL, `libEGL`/`MESA` warnings on startup are harmless (software
  rendering).

## Usage

```sh
logviewer [FILE]...
```

Configuration (profiles, favorites, settings) is stored in a `config` folder
next to the executable, or in the user's config folder if that one isn't
writable.

## Project layout

| Path | Contents |
|---|---|
| `src/app/` | UI: panels, modals, grid, preferences |
| `src/tab/` | A tab: loading, filtering, navigation, export |
| `src/log/` | Profiles, parsing, row store, filters, detector, `.gz` |
| `src/config/` | Settings, favorites, window state, config paths |
| `src/platform/` | Single instance, file association, drag & drop, alerts |
| `lang/` | UI texts per language |
| `vendor/` | Copies of the libraries `rust-ui` (themes, icons, widgets) and `rust-testing` (UI tests, debug builds only) |

## License

Apache License 2.0, see [LICENSE](LICENSE). Bundled third-party material is listed in
[NOTICE](NOTICE).
