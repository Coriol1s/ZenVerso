# ZenVerso

**One reading app for jailbroken Kindles.** It combines [ZenOS](https://github.com/xZenLabs/zen-os)'s
Home, tabs and pull-down menu with [Verso](https://github.com/ShaderCompilation/Verso)'s
fast Rust reader, native Rust ports of ten essential plugins (**Z-Library**, **Anna's Archive**,
**BookBasket (IRCHighway)**, **Kindle Virtual Library**, **Bookends**, **Customisable Sleep Screen**,
**X-Ray**, **FileSync**, **Rakuyomi** manga, and **FloatDict**), and on-demand support for your remaining
[KOReader](https://github.com/koreader/koreader) plugins — all without switching apps. KOReader is
only started when you open a non-ported plugin or one of its own lists.

<table>
  <tr>
    <td><img src="docs/images/zen-home.png" alt="Home: clock, current book, reading stats and a quote" /></td>
    <td><img src="docs/images/zen-controls.png" alt="Pull-down menu, Controls tab" /></td>
    <td><img src="docs/images/zen-tools.png" alt="Pull-down menu, Tools tab with plugins" /></td>
  </tr>
  <tr><td align="center">Home</td><td align="center">Controls</td><td align="center">Tools: your plugins</td></tr>
  <tr>
    <td><img src="docs/images/zen-settings.png" alt="The settings window" /></td>
    <td><img src="docs/images/zen-library.png" alt="Library with folders and covers" /></td>
    <td><img src="docs/images/zen-pages.png" alt="Nine pages of a book as small pictures" /></td>
  </tr>
  <tr><td align="center">Settings</td><td align="center">Library</td><td align="center">Page browser</td></tr>
</table>

**Contents:** [Install](#install) · [First start](#first-start-bring-your-setup-over) ·
[Where everything is](#where-everything-is) · [Key features](#key-features) ·
[Built-in native modules](#built-in-native-modules) · [Plugins](#plugins) · [Updating](#updating) ·
[Formats](#book-formats) · [Backup and removal](#backup-restore-and-removal) · [Limits](#limits) ·
[Building](#for-developers)

> [!NOTE]
> ZenVerso is new. It has been tested in a simulator set to the Paperwhite 5 (11th
> generation), not yet on every Kindle. It installs beside your other apps and never
> changes them, so KOReader, ZenOS and Verso stay there to fall back on.

## Install

**You need:** a jailbroken Kindle with **KUAL** or a launcher that shows scripts in the
library. For plugins you also need **KOReader** in the `koreader` folder.

Download **[zenverso.zip](https://github.com/Coriol1s/ZenVerso/releases/latest/download/zenverso.zip)**
(always the newest version), then choose one way.

### With files (USB)

> [!CAUTION]
> **Never choose "Replace" for the `documents` or `extensions` folder.** On an iPad, iPhone
> or Mac, *Replace* deletes everything already in that folder, including your books. Copy the
> three items below one at a time instead, and back up `documents` first.

1. Close KOReader or Verso, so that the Kindle shows its own home screen.
2. Connect the Kindle by USB. It appears as a drive. Copy its `documents` folder to your
   computer or iPad as a backup.
3. Unpack `zenverso.zip` on your computer or iPad, **not** on the Kindle.
4. Copy these three items, opening the Kindle's own folder first each time:

   | From the unpacked zip | Into, on the Kindle |
   | --- | --- |
   | the folder `zenverso` | the top of the drive |
   | the file `ZenVerso.sh` (inside `documents`) | the existing `documents` folder |
   | the folder `zenverso` (inside `extensions`) | the existing `extensions` folder |

5. Eject the Kindle and unplug it.
6. Tap **ZenVerso** in your Kindle library (or KUAL → ZenVerso → Start ZenVerso).

### Over SSH

With the Kindle on Wi-Fi and KOReader's SSH server running, run this on your computer, in
the folder with the zip. Replace `KINDLE_IP` with the address KOReader shows. It is one line:

```sh
scp -O -P 2222 zenverso.zip root@KINDLE_IP:/mnt/us/ && ssh -p 2222 root@KINDLE_IP "cd /mnt/us && unzip -oq zenverso.zip && rm zenverso.zip"
```

Then exit KOReader and tap **ZenVerso** in the library. Only one of these apps can hold the
screen at a time.

## First start: bring your setup over

The first time it starts, ZenVerso looks for ZenOS, Verso and KOReader and offers
**Import my current setup**. Tap it once; the app restarts looking like your ZenOS.

| From | What comes over |
| --- | --- |
| **ZenOS** | Tabs, Home widgets and their order, stats, quotes, Controls buttons, 12/24-hour clock |
| **Verso** | Settings, reading positions, highlights, statistics, catalogues |
| **KOReader** | Every plugin with its settings, **logins and saved files**; favourites, collections, statistics |

- Plugins you already have need no reinstalling: ZenVerso runs them from KOReader's folder.
- Everything is **copied**. Your ZenOS, Verso and KOReader are not changed.
- To run it again later: **ring tab** → *Extras* → *Import, backup and restore*.
- For positions and highlights made in KOReader, tap *Import KOReader progress and
  highlights* on the same page.

## Where everything is

**Swipe down from the top edge** to open the menu, on Home, in the Library or in a book.
Swipe up or tap the arrow to close it.

| Tab | What is there |
| --- | --- |
| **1. Controls** (switches) | Wi-Fi, Exit, Sleep, Restart; brightness, and warmth on the thermometer side |
| **2. Launcher** (dots) | The buttons and folders you choose, pinned plugins, the last books read |
| **3. Files** (cabinet) | Library view (folders, all books, authors, series, genres, status, languages, collections, history, **Kindle Library**), **Formats to show**, rescan, library folders, covers, **FileSync (wireless file manager)**, send books over Wi-Fi, browse files |
| **4. Settings** (gear) | Frontlight, Night mode, **Wi-Fi networks**, Network, Screen, Taps and gestures, Navigation, Document, Language, Device |
| **5. Tools** (crossed tools) | **BookBasket (IRCHighway)**, **X-Ray**, **Bookends**, **Custom sleep screen**, *Browse and install plugins*, your other plugins, More tools |
| **6. Search** (magnifier) | Search in this book, file search, find books online, **Z-Library**, **Anna's Archive**, **IRCHighway (BookBasket)**, **Manga (Rakuyomi)**, My catalogs, dictionary, vocabulary builder, Wikipedia, calibre search, OPDS catalogs |
| **7. Main menu** (three lines) | History, Open last document, Favorites, Collections, Bookmark browser, **Update**, Help, Exit |
| **8. Settings** (ring) | Opens the settings window: Home, Library, Reader, Interface, General, Extras, KOReader, About, with search |
| **9. Home** (house) | Back to Home from anywhere, closing the open book |

**While reading:** tap the middle of the page for the reader's own menu (text size, contents,
**Pages**, bookmarks, search). *Pages* shows nine pages at a time as pictures; tap one to go there,
**+** for larger pictures, or the bookmark for bookmarked pages only. Hold a word to look it up
(including spoiler-free **X-Ray** entries when cached for the book), or drag to highlight.

### The settings window

Tap the **ring tab**. Everything below is in it, and the magnifier at the top searches it.

| To do this | Go to |
| --- | --- |
| Change Home's widgets, order and sizes, or save presets | *Home* |
| Choose the featured book, several book strips, longer goals, the status line | *Home* |
| Change the grid, the list, covers and the page counter | *Library* → *Layout* |
| Show only one reading status, or everything inside a folder | *Library* |
| Double tap to open books | *Library* → *Double tap to open* |
| Give each folder and tab its own look and sort | *Library* → *A view for each place* |
| Hide books by format | *Library* → *Formats to show* |
| Make or delete collections | *Library* → *Collections* |
| Manage cached native Kindle books (`kindle-cache`) | *Library* → *Kindle Library cache* |
| Show New and Favorites marks, or series as folders | *Library* |
| Set the page and text tones for day and night | *Reader* → *Reader themes* |
| Configure reader header/footer tokens, icons and progress bars | *Reader* → *Bookends* |
| Configure cover, stats, clock and battery overlays on sleep | *Interface* → *Custom sleep screen* |
| Choose what swiping up opens in a book | *Reader* |
| Choose the bottom tabs, their style and the start tab | *Interface* → *Tab bar* |
| Choose the round buttons | *Interface* → *Controls* |
| Choose the Launcher's buttons and folders | *Interface* → *Launcher* |
| Make a shortcut to a plugin, KOReader action, folder, genre or collection | *Interface* → *Your shortcuts* |
| Use your own icons | Put `.svg` files in `zenverso/data/icons` |
| Set a wallpaper | Put `wallpaper.jpg` in `zenverso/data`, then *Interface* → *Wallpaper strength* |
| Give a folder a picture | Put `cover.jpg` in the folder |
| See the battery's history | *General* → *Battery* |
| Pick a Wi-Fi network | *General* → *Wi-Fi networks* |
| Set light, warmth and night mode by the clock | *General* |
| Read without a trace (Incognito), or lock the app (Lockdown) | *Extras* |
| Import, back up or restore | *Extras* → *Import, backup and restore* |

In a list, tap a row's **circle** to turn it on or off and the **arrows** to move it.

**Hold a book** to mark it finished, pin it to Home, add it to Favorites or a collection, or
**edit its details**. Details can be looked up at Open Library, Google Books and, with your token from ZenOS, Hardcover. The book's file
is never changed.

**Lockdown** leaves only Controls in the menu. To unlock, *hold* the Lockdown button there.

## Key features

- **Finds books by itself.** The whole Kindle is searched; there are no folders to choose.
- **Kindle Virtual Library:** browse your native Kindle catalog (`/var/local/cc.db`) directly
  from *Library view* → *Kindle Library*, caching converted copies on first open into
  `zenverso/data/kindle-cache/`.
- **Books always open in Verso's reader,** also from Favorites, Collections, Kindle Library,
  Manga (Rakuyomi) and KOReader's file list.
- **Home widgets you can resize:** clock, current book, reading stats, goal, book strip,
  quote, random unread book.
- **Shelves** by author, series, genre, status, language and collection, reading history, and a
  view of book **spines** (Library → sort button).
- **Bookends & Customisable Sleep Screen:** native Rust reader header/footer tokens, icons,
  and per-line progress bars, plus custom cover/stats/clock/battery sleep overlays rendered
  directly on suspend.
- **Native X-Ray:** spoiler-free character, location, term, historical and timeline lookups
  from `xray_cache.json` via both in-reader word lookup and a full browse screen.
- **Wireless FileSync:** embedded HTTP file manager (*Files* → *FileSync*) with on-screen IP
  and QR code for browsing and uploading from an iPad or computer browser while protecting
  system, jailbreak and KOReader folders.
- **A page browser** with small pictures of the pages.
- **All highlights in one place:** main menu → *Bookmark browser*.
- **Find books online:** native **Z-Library**, **Anna's Archive**, **BookBasket (IRCHighway)**,
  **Rakuyomi (Manga)**, Project Gutenberg, the Internet Archive's free books and your own OPDS catalogues.
- **Built-in native modules** (ten KOReader plugins ported natively to Rust) including **BookBasket (IRCHighway)** (`#ebooks` TLS + DCC search, provider filtering, reading basket, and batch EPUB downloads) and **FloatDict** (four popup styles, cascade breadcrumbs, multi-dictionary navigation, configurable action buttons, Small Selection Menu, Smart Highlight, and Word Review & Flashcards).
- **Launcher book covers:** optionally display cover thumbnails for **Books read last** in both the top-drawer Launcher and the full-screen Launcher tab (*Settings* → *Interface* → *Launcher* → *Book covers*).
- **One-tap backup** of settings, positions, highlights and plugin data.
- **Updates on the Kindle,** with an automatic way back if a new version does not start.

## Built-in native modules

Ten commonly used KOReader plugins are built natively in Rust inside ZenVerso so they run
directly inside the app's UI, reader, and sleep lifecycle without starting KOReader. Duplicate
KOReader Lua entries for all ten are hidden automatically from the Top Drawer, installed plugin
list, GitHub plugin browser, and shortcut pickers, and any saved ZenOS shortcuts redirect straight
to the native screen.

| Module | Where to open | Highlights |
| --- | --- | --- |
| **Z-Library** | *Search* → **Z-Library**, or *Find books online* → **Z-Library** tab | Native `/eapi/` client with configurable and auto-discovered base URL, email/password or `remix_userid`/`remix_userkey` login (auto-importing existing credentials read-only from `zenverso/data/koreader/`), Search with language & format filters, Most Popular, Recommended, My Books (Favorites & Booklists), full **Kindle Store-style book detail page** (cover, subtitle, series, star rating & count, full synopsis, genres, publisher, ISBN-13/10, ASIN, pages, Z-Library scores — automatically enriched from Z-Library, Google Books, and Open Library), and background downloads into `Books/`. |
| **Anna's Archive** | *Search* → **Anna's Archive**, or *Find books online* → **Anna's** tab | Mirror-rotating scraper with configurable mirrors and automatic fallback, language/format/sort filters, `/md5/` download resolver, optional supporter API key for fast downloads, and background downloads into `Books/`. |
| **BookBasket (IRCHighway)** | *Search* → **IRCHighway (BookBasket)**, *Tools* → **BookBasket (IRCHighway)**, *Find books online* → **IRC** tab, or the *IRCHighway* tab | Full native Rust port of `bookbasket-koreader`: connects to `irc.irchighway.net:6697` `#ebooks` over strict CA or SPKI-pinned TLS (with first-time TLS-only server key inspection), public-IPv4-checked DCC SEND receiver, `parseLineV2` ZIP/TXT catalogue parser, provider filtering (`All` / `Selected` + `#ebooks` refresh), last-search cache, reading basket with single/multi-select (up to 30) and sequential batch downloads, EPUB unwrapping & structural validation, clean `Title - Author.epub` rename plans, verified moves to `Books/`, and download history. |
| **Kindle Virtual Library** | *Files* → *Library view* → **Kindle Library** (or the *Kindle Library* tab) | Pure-Rust read-only SQLite 3 + WAL reader for `/var/local/cc.db` showing native Kindle titles, authors, covers, and reading progress. Tap any book to *Move to Books* (converting KFX/DRM into verified EPUBs or copying DRM-free books straight into your main `Books/` library) or open directly in Verso's reader. Manage cache in *Settings* → *Library* → *Kindle Library cache*. |
| **Bookends** | *Tools* → **Bookends**, or *Settings* → *Reader* → **Bookends** | Configurable top and bottom reader status lines supporting tokens, inline `[icon=name]` icons, odd/even page filters, and per-line progress bars drawn directly in Verso's reader render pass. |
| **Customisable Sleep Screen** | *Tools* → **Custom sleep screen**, or *Settings* → *Interface* → **Custom sleep screen** | Renders full-screen **Pokédex (All 1,025 Pokémon, Gen I–IX)** 16-level greyscale PW5 plates (~37 MB zip downloaded directly over Wi-Fi, with region filter and Random / In order cycling), **custom image folders** discovered from `/mnt/us`, or configurable book cover/stats/progress/clock/battery overlays directly when ZenVerso suspends. |
| **X-Ray** | *Tools* → **X-Ray**, or hold a word while reading | Reads and writes `xray_cache.json` (`schema_version: "1.0"`, compatible with `ultimatejimmy/xray.koplugin`) and tracks live reading progress for spoiler-free character, location, term, historical figure, and timeline lookups in both an in-reader popup and a full browse screen. |
| **FileSync** | *Files* → **FileSync (wireless file manager)** | Embedded Rust HTTP/1.1 wireless file manager for browsing, creating folders, renaming, deleting, and uploading files from an iPad or computer browser. Shows the Kindle's IP URL and QR code on screen, opens/closes the Kindle firewall port automatically, inhibits idle sleep while active, and strictly blocks any modification of `kmc/`, `libkh/`, `privesc_marker`, `JAILBROKEN`, `koreader/`, `ZenReader.sh`, `KOReader.sh`, and `documents/Downloads/`. |
| **Rakuyomi** | *Search* → **Manga (Rakuyomi)**, or the *Manga* tab | Native manga catalog browser and CBZ chapter downloader (MangaDex v5 + optional Suwayomi server) with language and data-saver options, right-to-left `ComicInfo.xml` packing, and automatic opening of downloaded chapters directly in Verso's comic reader. |
| **Floating Dictionary (FloatDict) & Word Review** | Hold a word while reading; *Tools* → **Floating dictionary** / *Settings* → *Reader* → **Floating dictionary**; **Word review** tab or *Search* → **Word review** | Full native Rust port of `FloatDict.koplugin`: Classic, Kobo, Kobo Compact, and Kindle popup styles; Near-word or Screen-edge anchoring; adjustable card height (20%–100%), font size, and border; clickable cascade lookup breadcrumbs; multi-dictionary tap/hold/picker and hardware page-turn boundary flow; nearby StarDict headwords; configurable action bar & 5-button Small Selection Menu with custom labels and icons; Smart Highlight; lookup history; on-book-open Word Review popup (with KOReader `wordreview_history.lua` import); and full 3-column Word Review & Flashcards screen. |

## Plugins

- **Built-in native ports:** Z-Library, Anna's Archive, BookBasket (IRCHighway), Kindle Virtual Library, Bookends,
  Customisable Sleep Screen, X-Ray, FileSync, Rakuyomi and FloatDict run natively in Rust without
  launching KOReader. Their old KOReader Lua entries are hidden automatically so you never
  see two copies of the same plugin, and any saved ZenOS shortcuts redirect straight to the
  native screen.
- **Open other plugins:** each remaining KOReader plugin is under the same tab as in KOReader
  and ZenOS. Most are in **Tools**, some in **Search** or *More tools*. ZenVerso reads this
  from KOReader itself, including your own `filemanager_menu_order.lua`, about 20 seconds
  after it starts. With a book open, the plugin works on that book, and the reader follows if
  the plugin moves the page.
- **Install:** Tools → *Browse and install plugins* → *Browse*. The list is every GitHub
  project tagged `koreader-plugin` (excluding plugins already built into ZenVerso).
- **Pin to the launcher, update or remove:** hold a plugin in that screen. Only plugins
  installed from ZenVerso can be removed there.
- **Internet:** a plugin that needs the internet turns Wi-Fi on and waits until it works.
- **Logins** are copied from KOReader when you import (and Z-Library also auto-imports
  existing credentials from `zenverso/data/koreader/`). A login changed in one app afterwards
  is not carried to the other; import again to copy it over.

Other plugins run in KOReader's own engine, shown inside ZenVerso. Those that only change
KOReader's own screens (its Home, its status bar) have no effect on ZenVerso's.

## Updating

**On the Kindle:** menu → main menu (three lines) → **Update** → *Check for updates* →
download and install. It also checks by itself once a day when Wi-Fi is on; you can turn
that off on the same page.

- Only the changed parts are downloaded, from this repository's
  [releases](https://github.com/Coriol1s/ZenVerso/releases), and each file is checked against
  its SHA-256 before anything is replaced.
- If a new version does not start, the previous one comes back by itself. *Go back* on the
  Update page does the same by hand.
- Releases are not separately signed: they are trusted because they come from this
  repository over HTTPS. Protect the GitHub account with two-factor sign-in.

**By hand:** use the [SSH command](#over-ssh) again; it merges and keeps your settings. With
files, never replace the `zenverso` folder: it holds your settings in `zenverso/data`.

**To publish an update** (repository owner): change `version` in `Cargo.toml`, write
`dist/release-notes/<version>.txt`, and push to `master`. GitHub Actions builds the version
and publishes it; Kindles then offer it.

## Book formats

| Opens in | Formats |
| --- | --- |
| Verso's reader | EPUB, FB2, PDF, CBZ, CBT, TXT, Markdown, MOBI, AZW, PRC, DOCX, DOC, RTF, ODT, CHM, HTML, FB3 |
| Kindle Library (cached on first open) | Native Kindle library items via on-device `kindle-helper` / `kfxdedrm` pipeline |
| KOReader, inside ZenVerso | CBR, CB7, DJVU, XPS |
| Not supported directly | Uncached DRM books without the on-device helper |

## Backup, restore and removal

- **Back up:** ring tab → *Extras* → *Import, backup and restore* → *Back up everything now*. The file
  goes to `zenverso-backups` on the Kindle. **It contains your plugin logins,** so do not
  share it.
- **Restore:** tap the backup in the same list.
- **Remove ZenVerso:** delete `zenverso`, `extensions/zenverso`, `documents/ZenVerso.sh` and
  `documents/ZenVerso.sh.sdr`. Nothing else was installed.

| On the Kindle | What it is |
| --- | --- |
| `zenverso/` | The app |
| `zenverso/data/` | Settings, positions, highlights |
| `zenverso/data/zen.json` | Tabs, Home, Controls, Launcher, Bookends, Sleep screen and the rest of the settings window |
| `zenverso/data/zen-collections.json`, `zen-details.json` | Collections, and book details you corrected |
| `zenverso/data/zen-zlibrary.json`, `zen-annas.json`, `zen-rakuyomi.json` | Saved Z-Library, Anna's Archive and Rakuyomi settings and manga library |
| `zenverso/data/kindle-cache/`, `zenverso/data/xray/` | Cached Kindle Library conversions and X-Ray caches |
| `zenverso/data/koreader/` | Plugins' settings and logins, and plugins installed here |
| `zenverso-backups/` | Backups |
| `Books/` | Books and manga chapters downloaded from *Find books online*, Z-Library, Anna's Archive and Rakuyomi |

## Limits

- Home widgets that other KOReader plugins draw into ZenOS's Home cannot be shown here.
- ZenOS's pinned pages are bookmarked pages here: *Pages* → the bookmark.
- Not in this version: accent colours (they only show on colour screens), writing details into
  the EPUB file itself, and choosing a new cover for a book.
- Choosing a Wi-Fi network needs KOReader in the `koreader` folder.
- Only one app can use the screen: exit KOReader or Verso before starting ZenVerso.
- KOReader keeps its own highlights. Highlights made in ZenVerso are not in KOReader's
  files, so its *Export highlights* plugin does not see them; ZenVerso's reader has its own
  export.
- Books that KOReader opened as Word or MOBI files start at ZenVerso's own saved place.

**Something wrong?** Main menu → *Help* → *Save a problem report* writes a file you can
attach to an [issue](https://github.com/Coriol1s/ZenVerso/issues).

## For developers

```sh
git submodule update --init --depth=1
cargo run -p verso -- --device pw5      # simulator
scripts/package.sh                      # Kindle release in target/package/<version>/
```

**[docs/zenverso.md](docs/zenverso.md)** explains how everything ZenVerso adds is built and
which file it is in.

Verso's [architecture notes](docs/architecture.md) and [user guide](docs/user-guide.md)
describe the reader in detail.

## Licence and credits

[AGPL-3.0-or-later](LICENSE), as Verso. ZenOS's designs, icons and quote list are GPL-3.0;
the Hyperreadable font is under the SIL Open Font License. ZenVerso is a personal fork, not
made or supported by the Verso, ZenOS or KOReader projects; ideas also come from the
Bookshelf and SimpleUI plugins. Third-party notices are in [NOTICE.md](NOTICE.md).
