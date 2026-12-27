# ZenVerso

**One reading app for jailbroken Kindles.** It has [ZenOS](https://github.com/xZenLabs/zen-os)'s
Home, tabs and pull-down menu, opens books in [Verso](https://github.com/ShaderCompilation/Verso)'s
fast reader, and runs your [KOReader](https://github.com/koreader/koreader) plugins, all
without switching apps. The app is written in Rust; KOReader is only started when you open
a plugin or one of its lists.

<table>
  <tr>
    <td><img src="docs/images/zen-home.png" alt="Home: clock, current book, reading stats and a quote" /></td>
    <td><img src="docs/images/zen-controls.png" alt="Pull-down menu, Controls tab" /></td>
    <td><img src="docs/images/zen-tools.png" alt="Pull-down menu, Tools tab with plugins" /></td>
  </tr>
  <tr><td align="center">Home</td><td align="center">Controls</td><td align="center">Tools: your plugins</td></tr>
</table>

**Contents:** [Install](#install) · [First start](#first-start-bring-your-setup-over) ·
[Where everything is](#where-everything-is) · [Key features](#key-features) ·
[Plugins](#plugins) · [Updating](#updating) · [Formats](#book-formats) ·
[Backup and removal](#backup-restore-and-removal) · [Limits](#limits) · [Building](#for-developers)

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
- To run it again later: pull down the menu → **ring tab** → *Import, backup and restore*.
- For positions and highlights made in KOReader, tap *Import KOReader progress and
  highlights* on the same page.

## Where everything is

**Swipe down from the top edge** to open the menu, on Home, in the Library or in a book.
Swipe up or tap the arrow to close it.

| Tab | What is there |
| --- | --- |
| **1. Controls** (switches) | Wi-Fi, Exit, Sleep, Restart; brightness, and warmth on the thermometer side |
| **2. Launcher** (dots) | Get books, Highlights, Stats, Wi-Fi transfer, pinned plugins |
| **3. Files** (cabinet) | Library view (folders, all books, authors, series, genres), rescan, library folders, covers, send books over Wi-Fi, browse files |
| **4. Settings** (gear) | Frontlight, Night mode, Network, Screen, Taps and gestures, Navigation, Document, Language, Device |
| **5. Tools** (crossed tools) | **Your plugins**, and *Browse and install plugins* |
| **6. Search** (magnifier) | Search in this book, file search, find books online, dictionary, vocabulary builder, Wikipedia, calibre search, OPDS catalogs |
| **7. Main menu** (three lines) | History, Open last document, Favorites, Collections, Bookmark browser, **Update**, Help, Exit |
| **8. ZenVerso settings** (ring) | Home and tab layout, library, reader, interface and general settings, **Import, backup and restore**, KOReader, About |
| **9. Home** (house) | Back to Home from anywhere, closing the open book |

**While reading:** tap the middle of the page for the reader's own menu (text size, contents,
bookmarks, search). Hold a word to look it up, or drag to highlight.

**Changing Home:** ring tab → *Home*. Tap a widget to change its size, use the arrows to move
it, and tap its circle to turn it off. The bottom tabs are further down the same page.

**Changing the Controls buttons:** ring tab → *Interface* → *Top Drawer*.

## Key features

- **Finds books by itself.** The whole Kindle is searched; there are no folders to choose.
- **Books always open in Verso's reader,** also from Favorites, Collections and KOReader's
  file list.
- **Home widgets you can resize:** clock, current book, reading stats, goal, book strip,
  quote, random unread book.
- **Shelves** by author, series and genre, and a view of book **spines** (Library → sort
  button).
- **All highlights in one place:** main menu → *Bookmark browser*.
- **Find books online:** Project Gutenberg, the Internet Archive's free books and your own
  OPDS catalogues.
- **One-tap backup** of settings, positions, highlights and plugin data.
- **Updates on the Kindle,** with an automatic way back if a new version does not start.

## Plugins

- **Open:** menu → **Tools** → tap the plugin. With a book open, the plugin works on that
  book, and the reader follows if the plugin moves the page.
- **Install:** Tools → *Browse and install plugins* → *Browse*. The list is every GitHub
  project tagged `koreader-plugin`.
- **Pin to the launcher, update or remove:** hold a plugin in that screen. Only plugins
  installed from ZenVerso can be removed there.
- **Logins** are copied from KOReader when you import. A login changed in one app afterwards
  is not carried to the other; import again to copy it over.

Plugins run in KOReader's own engine, shown inside ZenVerso. Those that only change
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
| KOReader, inside ZenVerso | CBR, CB7, DJVU, XPS |
| Not supported | AZW3, KFX, and any copy-protected (DRM) book |

## Backup, restore and removal

- **Back up:** ring tab → *Import, backup and restore* → *Back up everything now*. The file
  goes to `zenverso-backups` on the Kindle. **It contains your plugin logins,** so do not
  share it.
- **Restore:** tap the backup in the same list.
- **Remove ZenVerso:** delete `zenverso`, `extensions/zenverso`, `documents/ZenVerso.sh` and
  `documents/ZenVerso.sh.sdr`. Nothing else was installed.

| On the Kindle | What it is |
| --- | --- |
| `zenverso/` | The app |
| `zenverso/data/` | Settings, positions, highlights |
| `zenverso/data/koreader/` | Plugins' settings and logins, and plugins installed here |
| `zenverso-backups/` | Backups |
| `Books/` | Books downloaded from *Find books online* |

## Limits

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

| Part | Where |
| --- | --- |
| Home, tab bar | `crates/verso/src/screens/books/zen_home.rs`, `zen/mod.rs` |
| Pull-down menu | `screens/top_drawer/zen.rs` |
| Plugins, and KOReader in a panel | `zen/plugins.rs`, `zen/host.rs`, `screens/zen/panel.rs`, `dist/kindle/host/host.lua` |
| Import and backup | `zen/import.rs`, `zen/backup.rs` |
| Highlights, Get books, layout | `screens/zen/` |
| Updates | `crates/verso-update`, `crates/verso/src/update`, `.github/workflows/release.yml` |

Verso's [architecture notes](docs/architecture.md) and [user guide](docs/user-guide.md)
describe the reader in detail.

## Licence and credits

[AGPL-3.0-or-later](LICENSE), as Verso. ZenOS's designs, icons and quote list are GPL-3.0;
the Hyperreadable font is under the SIL Open Font License. ZenVerso is a personal fork, not
made or supported by the Verso, ZenOS or KOReader projects; ideas also come from the
Bookshelf and SimpleUI plugins. Third-party notices are in [NOTICE.md](NOTICE.md).
