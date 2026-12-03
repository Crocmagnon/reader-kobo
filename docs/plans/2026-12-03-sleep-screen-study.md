# Sleep screen: what Plato shows and what can change

Status: study, waiting for Gabriel's choice. Date: 2026-12-03.

Question: can reader-kobo's sleep screen be changed?

## Verdict

Yes, and most of it without code: Plato already has four sleep screen modes, chosen by one line of
`Settings.toml`. There is no menu for it, which is why it looks fixed. Anything beyond those modes
(text over the cover, a different choice of book, a menu entry) is a small change confined to
`crates/core/src/view/intermission.rs`, plus `settings/mod.rs` for a new mode.

## What Plato does today

When the device goes to sleep (power button, sleep cover, or `auto-suspend` after 30 minutes idle),
`crates/plato/src/app.rs` pushes an `Intermission` view over the screen, does a full e-ink refresh,
then suspends. E-ink keeps the image while the device sleeps. The same view serves two other
moments, each with its own setting: power off and USB share.

What the view draws is set in `Settings.toml`, section `[intermissions]`
(`crates/core/src/settings/mod.rs`):

```toml
[intermissions]
suspend = "cover:"   # default
power-off = "logo:"  # default
share = "logo:"      # default
```

Each value is one of (`crates/core/src/view/intermission.rs`, `Intermission::new`):

| Value | Shows |
|---|---|
| `"cover:"` (default for sleep) | The cover of the most recently opened book whose status is *reading* (opened, not finished), in the **current library**. EPUB: the cover image declared in the book, or the first page if it has none. PDF/CBZ: the first page. Scaled to fit, centred, white bars. If no book is in progress: the text below. |
| `"logo:"` | The word "Sleeping" ("Powered off", "Shared") and Plato's dodecahedron, on white (on black for power off). |
| a path to a PNG or JPEG file | That image, scaled to fit, centred. |
| a path to a folder | A random PNG/JPEG from the folder and its subfolders (hidden files skipped), a new one each time, shuffled so none repeats before all have shown. Empty folder: the text. |

A relative path is relative to Plato's folder (`.adds/plato/`, where `contrib/plato.sh` starts it),
so `suspend = "sleep"` reads `.adds/plato/sleep/`. A wrong path silently falls back to the text.
Images keep their colours on the Libra Colour (the view asks for the device's colour samples) and are
greyscale on the H₂O.

So, on Gabriel's devices now, unless `Settings.toml` was edited: the cover of the book in progress
in the library on screen, or "Sleeping" when that library has nothing in progress.

### Limits of `cover:` worth knowing

- **Current library only.** Switching to another library (e.g. a reader-hub one) changes which book
  is picked; a library with nothing in progress shows "Sleeping".
- **Finished books are skipped.** Finishing a book and putting the device to sleep shows the
  previous book in progress, or "Sleeping".
- **Articles without a cover** (likely for reader-hub articles: Readeck EPUBs, not checked) show
  their first page, small and centred.
- No title, progress, battery or clock on the screen.

## Options

### A. Configure what exists (no code)

Edit `.adds/plato/Settings.toml` with Plato closed (it rewrites the file on exit), set `suspend` to
an image or a folder, copy the images. Works on both devices independently, each has its own
`Settings.toml`. Cost: none; the risk is only a typo, which falls back to "Sleeping".

Tip for images: portrait, at the screen's size (both devices are 1264×1680), PNG; colour is shown
only on the Libra Colour.

### B. Small changes to the existing modes (code, each a few dozen lines)

1. **Cover picked across all libraries**, or the last book opened whatever its status (finished
   included), instead of the current library's last book in progress.
2. **Fallback**: with no book in progress, show an image or folder instead of "Sleeping"
   (e.g. `cover:` then the folder).
3. **Menu entry** to choose the mode from Plato's settings menu instead of editing `Settings.toml`.
   Plato has no settings screen for this; the most a small change can do is a fixed list
   (cover / logo / folder `sleep/`).

### C. An information screen (code, larger)

Cover with a band showing title, author, progress (%, or page/total), and possibly battery level
and time of sleep; or a text-only screen with the same. Doable in the same view (the fonts and
drawing helpers are there), but needs a layout decision and device trials on both screens. Note
that the time shown would be the time the device went to sleep, frozen.

## What is not checked

- Nothing was run on a device; the devices were not mounted. Everything above is read from the code.
- The current `[intermissions]` section in each device's `Settings.toml` is unknown (default
  assumed).
- Whether reader-hub's articles carry a cover image.
