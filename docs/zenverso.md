# How ZenVerso is built

ZenVerso is a fork of [Verso](https://github.com/ShaderCompilation/Verso) (Rust). It adds
ZenOS's Home, tabs, menu and settings in Rust, and runs KOReader plugins in a panel. This file
covers only what the fork adds. Verso's own parts (engine, threads, storage, refresh) are in
[architecture.md](architecture.md); Kindle facts are in [kindle-notes.md](kindle-notes.md).

Paths below start at `crates/verso/src/` unless they begin with `dist/`, `scripts/` or `.github/`.

## The idea

- One process, `zenverso/bin/verso`, owns the screen, touch and light. `app.rs` holds a stack of
  screens (`screens::Screen`); the `Books` screen at the bottom is both Home and Library, and
  holds the open book's `Reader`.
- KOReader is never the app. `zen/host.rs` starts KOReader's own LuaJIT only while a plugin or a
  KOReader list is open, with a made-up device whose screen is shared memory and whose touches
  come over a socket.
- Nothing in the `koreader`, ZenOS or Verso folders is changed. KOReader runs with
  `KO_HOME=zenverso/data/koreader`.
- Verso's own tests keep Verso's look: `cfg!(test)` turns ZenVerso's Home, tab bar, menu and
  fonts off. ZenVerso's texts are English in the code, not in `locales/`.

## Where each part is

### State and logic: `zen/`

| File | What it does |
| --- | --- |
| `mod.rs` | `Config` = `zen.json`, and its types: `Tab`, `Widget`, `Do` (what a button does), `Launch` (Launcher item or folder), `Custom`/`Target` (shortcuts), `Preset`, `Schedule`, `Lockdown`, `Source` (where a Home strip's books come from), `Goals`, `Theme` and `Tone` (reader themes). `LIVE` is a copy that code without a `Store` reads: `is_hidden(path)`, `incognito()`, `lockdown()`, `tone(dark)` |
| `host.rs` | Starts KOReader for a `Request` (a plugin, a menu entry, a book, or only its menu layout), moves pixels, touches and the book's place |
| `menu.rs` | `menu.tsv`: which tab KOReader puts each plugin in. `learn` asks KOReader for it in the background when plugins or `filemanager_menu_order.lua` changed |
| `plugins.rs` | Installed plugins, the GitHub catalogue, install, update, remove |
| `import.rs` | Bringing over Verso, ZenOS and KOReader |
| `backup.rs` | Backups, and swapping a restored or imported setup in at the next start |
| `collections.rs` | Collections: `Shelves` = `zen-collections.json`; reads KOReader's `collection.lua` |
| `details.rs` | Corrected book details = `zen-details.json`, laid over what `library::read_metadata` reads; Open Library and Google Books lookup |
| `look.rs` | `Look`: grids, tab bar, status line, page counter, wallpaper; loading pictures |
| `battery.rs` | `battery.jsonl` and the drain worked out from it |
| `formats.rs` | Which formats count as one kind for *Formats to show* |
| `network.rs` | Wi-Fi networks through `dist/kindle/host/network.lua` |
| `sources.rs` | Get books: Project Gutenberg and the Internet Archive |

### Screens: `screens/zen/`

`settings.rs` (the settings window: every place is a `Place`, `rows()` builds its list),
`networks.rs`, `details.rs`, `battery.rs`, `launcher.rs`, `online.rs`, `highlights.rs`, `plugins.rs`,
`setup.rs` (import and backups), `panel.rs` (KOReader inside the app). `mod.rs` has the shared
`Page` (title, list, pager) and `Job` (one task on its own thread, taken in `on_background`).

### Added to Verso's screens

| File | What was added |
| --- | --- |
| `screens/top_drawer/zen.rs` | The nine-tab menu. `list()` builds each tab, `entries()` puts plugins from `menu.tsv` in it, `launcher()` the Launcher. `Go` is where an entry leads |
| `app/drawer.rs` | `drawer_go` and `run(Do)` open what an entry or button stands for; `zen_schedule` sets light and night mode by the clock |
| `screens/books/zen_home.rs` | Home's widgets, the tab bar, `open_tab`, cover marks, a view per tab |
| `screens/books/browse.rs`, `library/groups.rs` | The views Languages, Collections and History; series folders (`fold_series`) |
| `screens/books/actions.rs` | Edit details and collections in a held book's menu |
| `screens/reader/pages.rs` | The page browser |
| `screens/reader/draw.rs` | Reader themes (`tones`) |
| `gfx/icons.rs` | The reader's own icons over the bundled ones |
| `library/collections.rs`, `library/search.rs` | Hidden formats left out |
| `store.rs`, `store/position.rs` | Incognito: no last-opened time, no statistics |

## The plugin host

`dist/kindle/host/host.lua` runs KOReader's `reader.lua` unchanged, after replacing three modules:
the framebuffer (a shared file), the input (a Unix datagram socket) and the device.

| Direction | Message | Meaning |
| --- | --- | --- |
| to the app | `U x y w h mode` | repaint a rectangle |
| | `R` / `X` | ready / finished |
| | `G xpointer`, `N page` | the book's place |
| | `B path` | a book was picked: Verso's reader opens it |
| | `W` | a plugin needs Wi-Fi: the app turns it on |
| from the app | `D x y`, `M x y`, `E x y` | touch down, move, end |
| | `Q` | save and leave |

- What to open comes in `ZEN_PLUGIN`, `ZEN_MENU` (an entry's id), `ZEN_BOOK` and `ZEN_PLACE`.
  `ZEN_ACTION` runs one of KOReader's actions. `ZEN_LAYOUT=1` only writes `menu.tsv` and
  `actions.tsv` (what buttons can do) and leaves.
- `menu.tsv` has a line per entry: tab, menu inside it, id, title, plugin folder.
- Plugins are told they are online only when a name resolves; `turnOnWifi` sends `W`.
- ZenOS itself is turned off inside the host, or it would take the panel over.
- Logs: `zenverso/data/koreader/host.log` and `menu.log`.

## Files on the Kindle

| Path in `/mnt/us` | What it is |
| --- | --- |
| `zenverso/verso.sh`, `zenverso/bin/`, `zenverso/host/` | Launcher, program, plugin host |
| `zenverso/data/settings.json` | Verso's settings |
| `zenverso/data/zen.json` | Everything `Config` holds |
| `zenverso/data/zen-collections.json`, `zen-details.json` | Collections, corrected details |
| `zenverso/data/library.json`, `books/<id>.json` | Library index, a book's position and state |
| `zenverso/data/wallpaper.jpg`, `folder-covers/<folder name>.jpg` | Wallpaper and folder pictures |
| `zenverso/data/battery.jsonl` | Battery history |
| `zenverso/data/icons/*.svg` | The reader's own icons, named as in `assets/icons` |
| `zenverso/data/koreader/` | `KO_HOME`: plugin settings and logins, plugins installed here, `menu.tsv`, logs |
| `zenverso-backups/` | Backups |
| `documents/ZenVerso.sh`, `extensions/zenverso/` | Library shortcut, KUAL entry |

## Adding things

- **A setting:** a field in `Config` and its default; a row in `screens/zen/settings.rs::rows`.
  Code without a `Store` reads it through `Live`. Unknown entries in lists are dropped on
  loading, so older versions can read newer files.
- **A button or tab:** a variant of `Do` or `Tab` with label and icon, then `App::run`.
- **A Home widget:** a variant of `Widget`, its height, and drawing in `zen_home.rs::draw_widgets`.
- **A Library view:** a variant of `Browse`; grouped views build their `Group`s in
  `browse.rs::view_groups`.

## Build, test, release

```sh
git submodule update --init --depth=1
cargo run -p verso -- --device pw5            # simulator; --screenshot out.png --tap x,y renders without a window
cargo test -p verso                           # run as a normal user: a few tests need files root could still read
ZEN_KOREADER=/path/to/koreader cargo test -p verso zen::menu -- --include-ignored
cargo clippy -p verso --all-targets -- -D warnings
scripts/package.sh                            # Kindle release in target/package/<version>/
```

`ZEN_KOREADER` and `VERSO_STORAGE` point the simulator at a KOReader folder and at a folder that
stands for `/mnt/us`.

**Release:** change `version` in `Cargo.toml`, write `dist/release-notes/<version>.txt`, push to
`master`. `.github/workflows/release.yml` builds and publishes it. Kindles read
`releases/latest/download/latest.json`, download the changed parts, check each file's SHA-256 and
swap them in; the launcher goes back to the previous version if the new one does not start.
Releases are not signed: trust rests on HTTPS and this repository.

## Known limits

- Widgets that other plugins draw into ZenOS's Home cannot run here: they are KOReader widgets.
- ZenOS's pinned pages are Verso's bookmarks; the page browser can show only those.
- Not ported: accent colours (colour screens only), writing details into the EPUB, and replacing a
  book's cover.
- KFX, AZW3 and copy-protected books are not read.
- Highlights made in KOReader and here are separate files; import copies KOReader's over.
