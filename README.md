# reader-kobo

Kobo client for [reader-hub](https://github.com/Crocmagnon/reader-hub), a self-hosted sync server for e-readers. reader-hub gathers what you read from several sources — articles from [Readeck](https://codeberg.org/readeck/readeck), feed entries from [Miniflux](https://miniflux.app), books from [BookOrbit](https://github.com/bookorbit/bookorbit) — and serves them to your devices as collections defined on the server. reader-kobo downloads them, shows each collection (or group of collections) as a folder, and sends your reading back: progress, finished, unread. It is a fork of [Plato](https://github.com/baskerville/plato) by Bastien Dejean, through [thataboy's fork](https://github.com/thataboy/plato), and stays close to it so upstream changes can be merged in. License: AGPL-3.0.

What reader-kobo adds to thataboy's Plato:

- A « Reader hub » library: collections as folders, groups of collections as folders with a second row of sub-folders (sorted ignoring case and accents), books carrying their series and number.
- Two-way sync from the status line menu (« Synchroniser »): downloads with progress (« Téléchargement N/M »), reading positions and statuses pushed to the sources, offline queue. The sync line of the reader's bars syncs without closing the book; if another device moved it, a question shows both positions (« Rester ici » or « Y aller ») and the page only moves if you say so. Going to sleep, from anywhere, syncs positions and statuses too, without downloads, for 20 s at most (a full sync already running gets those 20 s); so does waking up with a reader-hub book open.
- A three-position Wi-Fi setting (menu of the top bar's Wi-Fi icon: « Toujours allumé », « Autorisé », « Éteint »; `wifi = "always" | "on-demand" | "off"` in `Settings.toml`): one manager switches the radio on for whatever needs it (only explicit gestures when « Éteint »), off after `wifi-idle-off` minutes without use and on sleep, and detects the connection by its default route (`/proc/net/route`). Automatic syncs pause after a failed Wi-Fi wait (« Synchroniser et reprendre » lifts the pause).
- Fixed-length progress bars in the library, the list kept on its page after a sync, a French AZERTY keyboard layout.
- Frontlight gestures: a tap in the bottom-left corner toggles the light in the reader; a vertical swipe on the left or right 12 mm edge adjusts the intensity (left) or the warmth (right, premixed frontlights only) in the reader and on the home book list, in KOReader-style steps, with the level shown in a banner at the top.
- Notifications as a thin banner across the bottom of the screen, shown one after the other (4 s each, 2 s when another is waiting); taps and swipes go through it.
- Image viewer: in EPUB and HTML books, a tap and hold on an image shows it full screen (KOReader-style), turned with the device as the rotation lock allows; a tap, swipe or page button closes it, and the book takes the device's new orientation.
- Sleep, USB share and power-off screens in French (« En veille », « Partage USB », « Éteint »), with the reader-hub logo under the text (`logo:`, and the fallback of `cover:` and image folders), instead of Plato's dodecahedron: in colour on colour screens, grey otherwise, the same size under every text (`icons/reader-hub.svg`, `icons/reader-hub-dark.svg` on black).
- Images of the sleep, USB share and power-off screens (book covers included) shown in their own orientation, whatever the text's: portrait when taller than wide or square, landscape when wider. `cover-fill:` in `[intermissions]` shows the cover of `cover:` stretched over the whole screen, without white bars; a cover that would be distorted by more than 25 % stays whole.
- A banner along the bottom of the sleep screen reads « Synchronisation… » while the sleep sync runs, then how it ended (« Synchronisé à 17 h 05 », « Serveur injoignable », « Synchronisation interrompue » after 20 s…), which stays on the sleeping e-reader.
- A fix for a layout panic on zero-width blocks (proposed upstream).
- Development tools: tasks and tool versions in `mise.toml` ([build guide](doc/BUILD.md#host-development)), an emulator driven through a control socket (`tools/emu`), end-to-end scenarios against a real local stack (`tools/e2e/run.py`, stack in reader-hub's `dev/stack`), and the Kobo build (`mise run build`).

All reader-hub code lives in `crates/core/src/reader_hub/` (domain and adapters); the rest of Plato is touched only through small hooks, listed by `git diff upstream/master -- crates/ ':!crates/core/src/reader_hub'`.

## Devices

One binary for both devices, each with its own reader-hub device token:

- *Libra H₂O* (model 384, firmware 4.38).
- *Libra Colour* (model 390, firmware 4.46; stay on 4.x, NickelMenu does not support 5.x or the 6.0 beta):
  - MediaTek: the device does not go to sleep while plugged in (wall or computer), whether the power button, the cover or the idle timer asks: sleeping while charging can hang the kernel. The sleep screen shows and the light and Wi-Fi go off, but the actual suspend is retried every 15 s while plugged in.
  - MediaTek: the Wi-Fi level comes from the driver's dBm (the quality column of `/proc/net/wireless` is always 0 with `wlan_drv_gen4m`).
  - Kaleido screen: books, images and covers show in colour with the default settings. « Apply Dithering » (per document; `dithered-kinds` sets it for documents never opened) switches to the colour waveforms and the driver's dithering: slightly richer colour on some images, slower page turns.

## Installation

1. Before copying anything, so that Nickel does not index reader-kobo's files (reader-kobo's icons would show up as books): with the e-reader shared over USB, add this line under `[FeatureSettings]` in `.kobo/Kobo/Kobo eReader.conf` (create the section if missing), then eject:

   ```ini
   ExcludeSyncFolders=(\\.(?!kobo|adobe).+|([^.][^/]*/)+\\..+)
   ```

   Nickel then ignores dot folders at the root (`.adds/` included, `.kobo*` and `.adobe*` excepted) and dot files in sub-folders: books kept in a hidden folder no longer show in Nickel.
2. Take the package `reader-kobo-<version>-kobo.zip` of the latest [release](https://github.com/Crocmagnon/reader-kobo/releases) (or build it with `mise run build`, see [doc/BUILD.md](doc/BUILD.md#reproducible-kobo-build-reader-kobo)) and copy its contents (or those of `dist/`) to `/mnt/onboard/.adds/reader-kobo/` on the e-reader. Copy also its `reader-kobo-launch.sh` one level up, to `/mnt/onboard/.adds/reader-kobo-launch.sh`: this launcher repairs an interrupted update before starting reader-kobo, and updates never replace it. When reader-kobo is already installed, share the e-reader from Nickel with reader-kobo quit, not from reader-kobo: during reader-kobo's own USB share its supervisor stays in memory, so the one just copied only runs once reader-kobo is quit.
3. With [NickelMenu](https://pgaskin.net/NickelMenu/), create `/mnt/onboard/.adds/nm/reader-hub` with the line from `contrib/nickelmenu-reader-hub`:

   ```
   menu_item : main : Reader hub : cmd_spawn : quiet : exec /bin/sh /mnt/onboard/.adds/reader-kobo-launch.sh
   ```

   Then restart the e-reader if the entry does not show up.

4. Create `/mnt/onboard/.adds/reader-kobo/Settings.toml` from `Settings-sample.toml` and add:

   ```toml
   keyboard-layout = "Français"  # optional: AZERTY, accents on Alt+Shift; before any [section]

   [reader-hub]
   url = "https://reader-hub.example"
   token = "<device token>"

   [reader]
   ignore-document-css = true  # recommended: Readeck article CSS is replaced by css/epub-user.css
   ```

[SSH access](doc/SSH.md) (optional): install a build and read the logs over Wi-Fi, without a cable.

## Updates

From then on, reader-kobo updates itself through reader-hub: after a sync finds a newer release, the bottom bar starts with « màj · » and the status menu offers « Mettre à jour (<version>) ». Once confirmed, the e-reader downloads the package, checks it, and restarts reader-kobo on the new version.

- An update keeps `Settings.toml`, `info.log`, `archive.log` and every file its package does not ship (`css/*-user.css` except `epub-user.css`, which the package ships, `keyboard-layouts/*-user.json`, `dictionaries/`, `config.sh`…). Everything else is replaced by the package.
- The previous version stays in `reader-kobo.prev/` until the next update. A new version is on trial until it has shown its first screen for 30 s, or until the reader quits, restarts, shares over USB or puts the e-reader to sleep. If it crashes during its trial, it is rolled back at once; if the e-reader restarts or loses power during its trial, it is rolled back the next time reader-kobo is started from NickelMenu. Rolled back, it moves to `reader-kobo.bad/` (its `info.log` tells why it failed), the previous version comes back with its own settings, says « Mise à jour <version> annulée », and that version is no longer offered.
- To go back by hand, with the e-reader shared over USB: rename `reader-kobo` to `reader-kobo.bad` (remove an older `reader-kobo.bad` first), then `reader-kobo.prev` to `reader-kobo`. So that the bad version is not offered again, write its number (e.g. `2026.12.3`) in `reader-kobo/.update-refused`. Without `reader-kobo.prev`, install the older release as above.
- `info.log` tells every check, download, switch, validation and rollback (`update:` lines).

## Configuration

The settings are read from `Settings.toml`: edit it when reader-kobo is not running or the e-reader is shared over USB. `Settings-sample.toml` lists the common ones; the `[reader-hub]` section is described in Installation above.

- `plato.sh` has a few settings that `config.sh` overrides (start from `config-sample.sh`), such as disabling hyphenation or the conversion of *StarDict* dictionaries at startup.
- The style sheets `css/{epub,html,dictionary,toc}.css` can be overridden by `css/{epub,html,dictionary,toc}-user.css`.
- The hyphenation bounds of a language can be overridden by a file `LANGUAGE_CODE.bounds` in `hyphenation-patterns`: the minimum number of letters before the hyphenation point, relative to the beginning and to the end of the word, separated by a space.
- Dictionaries in the *dictd* or *StarDict* format go in `dictionaries`.
- The scripts `scripts/wifi-{pre,post}-{up,down}.sh` can be created to run before or after the Wi-Fi is enabled or disabled.
- [CSS tweaks](doc/CSS_TWEAKS.md) adjust the styles of one EPUB.

## Inherited from Plato

- Formats: PDF, CBZ, FB2, MOBI, XPS and TXT via [MuPDF](https://mupdf.com/index.html); EPUB through a built-in renderer; DJVU via [DjVuLibre](http://djvu.sourceforge.net/index.html).
- Reader: margin cropping, continuous fit-to-width zoom, rotation, contrast, annotations, highlights and bookmarks, dictionaries, one layout for all books, CSS tweaking, page scrubber, cover view in the library.
- Articles from other online sources through [hooks](doc/HOOKS.md) (an example *wallabag* [article fetcher](doc/ARTICLE_FETCHER.md) is provided).

## Documentation

- [User manual](doc/MANUAL.md), [navigation](doc/NAVIGATION.md), [library](doc/LIBRARY.md), [CSS tweaks](doc/CSS_TWEAKS.md), [hooks](doc/HOOKS.md), [article fetcher](doc/ARTICLE_FETCHER.md).
- Development: [build guide](doc/BUILD.md); [installing a build and reading the logs over SSH](doc/SSH.md); profiling of [EPUB layout](notes/EPUB_LAYOUT_PROFILING.md), [prefetch](notes/PREFETCH_PROFILING.md), [glyph rasterization](notes/RASTER_PROFILING.md) and [tap-to-display timing](doc/PAGE_PROFILING.md); the [EPUB layout cache](notes/LAYOUT_CACHE.md); the [Kindle Voyage port](notes/KINDLE_VOYAGE_PORT.md) and [line spacing](notes/SPACING.md) notes.
