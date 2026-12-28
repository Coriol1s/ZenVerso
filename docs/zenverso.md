# How ZenVerso is built

ZenVerso is a fork of [Verso](https://github.com/ShaderCompilation/Verso) (Rust). It adds
ZenOS's Home, tabs, menu and settings in Rust, and runs KOReader plugins in a panel. This file
covers only what the fork adds. Verso's own parts (engine, threads, storage, refresh) are in
[architecture.md](architecture.md); Kindle facts are in [kindle-notes.md](kindle-notes.md).

Paths below start at `crates/verso/src/` unless they begin with `dist/`, `scripts/` or `.github/`.

## The idea

- One process, `zenverso/verso`, owns the screen, touch and light. `app.rs` holds a stack of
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
| `mod.rs` | `Config` = `zen.json`, and its types: `Tab`, `Widget`, `Do` (what a button does), `Launch` (Launcher item or folder), `Custom`/`Target` (shortcuts), `Preset`, `Schedule`, `Lockdown`, `Source` (where a Home strip's books come from), `Goals`, `Theme` and `Tone` (reader themes), `BookendsConfig`, `SleepScreenConfig`. `LIVE` is a copy that code without a `Store` reads: `is_hidden(path)`, `incognito()`, `lockdown()`, `tone(dark)`, `bookends()`, `clock_24h()` |
| `host.rs` | Starts KOReader for a `Request` (a plugin, a menu entry, a book, or only its menu layout), moves pixels, touches and the book's place |
| `menu.rs` | `menu.tsv`: which tab KOReader puts each plugin in. `learn` asks KOReader for it in the background when plugins or `filemanager_menu_order.lua` changed |
| `plugins.rs` | Installed plugins, the GitHub catalogue, install, update, remove, plus `NativePort` / `native_route` / `is_native_port` deduplication hiding Lua copies of natively ported plugins |
| `import.rs` | Bringing over Verso, ZenOS and KOReader |
| `backup.rs` | Backups, and swapping a restored or imported setup in at the next start |
| `collections.rs` | Collections: `Shelves` = `zen-collections.json`; reads KOReader's `collection.lua` |
| `details.rs` | Corrected book details = `zen-details.json`, laid over what `library::read_metadata` reads; Open Library and Google Books lookup |
| `look.rs` | `Look`: grids, tab bar, status line, page counter, wallpaper; loading pictures |
| `battery.rs` | `battery.jsonl` and the drain worked out from it |
| `formats.rs` | Which formats count as one kind for *Formats to show* |
| `network.rs` | Wi-Fi networks through `dist/kindle/host/network.lua` |
| `sources.rs` | Get books: Project Gutenberg and the Internet Archive, plus shared download arrival signaling (`mark_arrived`, `safe_file_name`) |
| `zlibrary.rs` | Native Z-Library `/eapi/` client (`zen-zlibrary.json`), domain auto-discovery, email/password or `remix_userid`/`remix_userkey` auth, read-only credential auto-import from `zenverso/data/koreader/`, search/popular/recommended/my books, multi-source store-metadata enrichment (Z-Library EAPI + HTML + Google Books + Open Library), atomic downloads into `Books/` |
| `annas.rs` | Native Anna's Archive scraper (`zen-annas.json`), mirror rotation/fallback, language/format/sort filters, `/md5/` resolver, optional supporter API key, atomic downloads into `Books/` |
| `bookbasket.rs` | Native Rust port of `bookbasket-koreader` (`zen-bookbasket.json` + `bookbasket/`): IRCHighway `#ebooks` TLS client (strict CA or SPKI pin + TLS-only server key inspection), public-IPv4-checked DCC SEND receiver, `parseLineV2` catalogue parser, provider filtering, reading basket, EPUB unwrap/validation, filename cleanup & verified moves into `Books/` |
| `kindle_lib.rs` | Pure-Rust read-only SQLite 3 + WAL reader for `/var/local/cc.db`, plus background on-device `kindle-helper` / Java / `kfxdedrm` conversion cache in `zenverso/data/kindle-cache/` |
| `bookends.rs` | Configurable header/footer token engine (`BookendsConfig`), inline `[icon=name]` tokens, and per-line progress bars drawn inside the reader render pass |
| `sleep_screen.rs` | Customisable sleep screen layout and overlay renderer (`SleepScreenConfig`) hooked into `App::draw_sleep_screen` |
| `xray.rs` | `xray_cache.json` (`schema_version: "1.0"`, compatible with `ultimatejimmy/xray.koplugin`) reader/writer and live reading-position spoiler filter |
| `filesync.rs` | Embedded Rust HTTP/1.1 wireless file manager (`FileSyncServer`) for `/mnt/us` with sleep inhibition, firewall management, and hard-coded `PROTECTED_PREFIXES` path guardrails |
| `rakuyomi.rs` | Native manga catalog client (`zen-rakuyomi.json`, MangaDex API v5 + optional Suwayomi) and CBZ chapter packer (`ComicInfo.xml` RTL metadata) opening straight in Verso's comic reader |
| `floatdict.rs` | Native Floating Dictionary config (`FloatDictConfig`: 4 popup styles, Near-word/Screen-edge anchor, height/font/border, preview buttons & custom icons/labels, 5-button Small Selection Menu, Smart Highlight, Word Review settings) and persistent `LookupHistory` (`zen-floatdict-history.json`) |
| `word_review.rs` | Per-book and global vocabulary store (`word-review.json`), `1 + ln(count)` weighted pick excluding mastered words, and one-way importer for KOReader `<book>.sdr/wordreview_history.lua` |

### Screens: `screens/zen/`

`settings.rs` (the settings window: every place is a `Place`, `rows()` builds its list, including `Bookends`, `SleepScreen`, `KindleLib`, `ButtonIcons`, and `FloatDict*`),
`networks.rs`, `details.rs`, `battery.rs`, `launcher.rs` (with optional ZenOS recent-book cover strip via `launcher_book_covers`), `online.rs` (`All | Z-Library | Anna's | IRC | Catalogs` tabs plus standalone Z-Library Kindle Store-style detail card / Anna's entry points), `bookbasket.rs` (`BookBasketScreen` full IRCHighway `#ebooks` hub, search, multi-select, basket, providers, downloads, rename plan, history, diagnostics & TLS key approval), `highlights.rs`, `plugins.rs`,
`xray.rs` (`XRayPopup` + `XRayScreen`), `filesync.rs` (`FileSyncScreen` with IP + QR code + live log), `rakuyomi.rs` (`RakuyomiScreen` with auto-open on download),
`floatdict.rs` (`FloatDictCard`, `FloatActionMenu`, `WordReviewPopup`), `word_review.rs` (`WordReviewScreen` 3-column grid + Flashcards with live StarDict flip and cascade lookup),
`setup.rs` (import and backups), `panel.rs` (KOReader inside the app). `mod.rs` has the shared
`Page` (title, list, pager) and `Job` (one task on its own thread, taken in `on_background`).

### Added to Verso's screens

| File | What was added |
| --- | --- |
| `screens/top_drawer/zen.rs` | The nine-tab menu. `list()` builds each tab (filtering out natively ported Lua plugins so no plugin appears twice), `entries()` puts remaining plugins from `menu.tsv` in it, `launcher()` the Launcher. `Go` is where an entry leads |
| `app/drawer.rs` | `drawer_go` and `run(Do)` open native ports and redirect legacy `Target::Plugin`/`Menu`/`Action` shortcuts matching ported plugins; `zen_schedule` sets light and night mode by the clock |
| `app.rs` | `draw_sleep_screen` hooks `zen::sleep_screen::draw` (disabled under `cfg!(test)`) |
| `screens/books/zen_home.rs` | Home's widgets, the tab bar, `open_tab`, cover marks, a view per tab |
| `screens/books/browse.rs`, `refreshing.rs`, `opening.rs`, `library/groups.rs` | The views Languages, Collections, History and `Browse::Kindle` (async `/var/local/cc.db` scan + background KFX/DRM cache job); series folders (`fold_series`) |
| `screens/books/actions.rs` | Edit details and collections in a held book's menu |
| `screens/reader/pages.rs` | The page browser |
| `screens/reader/draw.rs` | Reader themes (`tones`) and Bookends overlay (`zen::bookends::draw`, disabled under `cfg!(test)`) |
| `screens/reader/lookup.rs`, `reader.rs`, `screen.rs`, `gesture.rs`, `lifecycle.rs` | In-reader `Overlay::XRay` lookup popup and live position tracking for spoiler-free X-Ray |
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
| `zenverso/verso.sh`, `zenverso/verso`, `zenverso/host/` | Launcher, program, plugin host |
| `zenverso/data/settings.json` | Verso's settings |
| `zenverso/data/zen.json` | Everything `Config` holds (including Bookends and Sleep Screen configs) |
| `zenverso/data/zen-collections.json`, `zen-details.json` | Collections, corrected details |
| `zenverso/data/zen-zlibrary.json`, `zen-annas.json`, `zen-rakuyomi.json`, `zen-bookbasket.json` | Native Z-Library, Anna's Archive, Rakuyomi and BookBasket state |
| `zenverso/data/bookbasket/`, `zenverso/data/kindle-cache/`, `zenverso/data/xray/` | BookBasket basket/cache/history/providers, cached Kindle Library conversions, and X-Ray caches |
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
- Native Kindle KFX/DRM books require the on-device `kindle-helper` / `kfxdedrm` pipeline on first open to cache a readable EPUB in `zenverso/data/kindle-cache/`.
- Highlights made in KOReader and here are separate files; import copies KOReader's over.
