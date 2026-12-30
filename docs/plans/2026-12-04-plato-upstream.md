# Plato upstream: what to bring in, and whether to keep following it

Status: done. The twelve upstream commits and our cache adaptation were merged by #66
(`541282b`), tried on both devices, and
released as `kobo-2026.12.3` on 2026-12-04. Our `main` at the time of the study: `39beb54`.
Its rule on following upstream is replaced by `docs/decisions/2026-12-30-hard-fork.md`.

A few words used below: *upstream* is the project we forked; a *merge* brings all of its new
commits in at once, where a *cherry-pick* copies one commit at a time; a *conflict* is a place
where both sides changed the same lines and a person has to choose.

## Verdict

- We forked **thataboy/plato**, at its commit `864293d` (2026-11-23). thataboy/plato is itself a fork
  of baskerville/plato and contains all of it: baskerville's last commit (`7da89f2`, 2026-03-30) is
  already in our `main`. **There is nothing to take from baskerville/plato**: it has not moved since
  March.
- thataboy has added **12 commits** since our fork point (2026-11-24 to 2026-12-03): faster EPUB
  page turns and book opening (several caches), an exact "pages left in the chapter" count, faster
  covers in the library, a "Use default" entry in the reader's font and layout menus, and a
  collapsible table of contents.
- **Bring them in, all twelve, as one merge.** A trial merge on a throwaway branch had only 5
  conflicts, all trivial (both sides added or changed the same line); the merged code compiles and
  all 304 core tests pass. Two small adaptations are needed: tag the new layout cache with
  reader-kobo's version (section 4), and keep our brightness swipe from skipping the new loading
  timer's reset (section 1). Taking the commits one by one is not practical: they build on each
  other.
- No conflict falls in our Wi-Fi manager, reader-hub sync, OTA updates, sleep screens or Libra
  Colour (MediaTek) fixes, and these commits don't change them. Two files we share with them are
  merged automatically: the main event loop (where a book that fails to open now redraws the
  library with a full refresh, section 1) and the library (which our sync goes through, section 4). How images are drawn
  changes too (section 5), which the device trial covers.
- **Keep following thataboy for now** rather than a hard fork: today a merge costs a few hours,
  and thataboy is actively making the reader faster, which we get for free. Revisit when the
  Plato-base rewrite (`docs/roadmap.md`) gets scheduled, or as soon as a merge costs more than a
  day.

## Where we come from

| Repository | Role | Last commit | Relation to our `main` |
|---|---|---|---|
| baskerville/plato | the original Plato, by Bastien Dejean | `7da89f2`, 2026-03-30 | fully contained: 0 commits we lack |
| thataboy/plato (`upstream` remote) | fork of baskerville, 165 commits on top of it | `8f07c6c`, 2026-12-03 | we forked it at `864293d` (2026-11-23); it has 12 commits we lack |
| Crocmagnon/reader-kobo (`origin`) | our fork | `39beb54`, 2026-12-04 | 121 commits thataboy lacks |

baskerville/plato still matters in one place: our release build downloads baskerville's
published `plato-0.9.45.zip` (checked by its SHA-256) for the prebuilt native libraries. That
holds whatever we decide below.

How far we diverged, outside our own reader-hub module and its tests: 34 of Plato's existing
files changed, plus 7 new files of ours (Wi-Fi manager, image viewer, brightness gestures,
emulator control, a keyboard layout test): about 2,800 lines added and 200 removed, of which
about 1,500 are in our new files. The Plato file we
change most is the main event loop (`crates/plato/src/app.rs`), then the home view and the
settings.

## The twelve upstream commits

Reading guide: *conflict* is what the trial merge of all twelve together showed against our
`main`; *risk* is what could break in our features even without a conflict.

### 1. Exact "pages left in the chapter" (3 commits)

`9450ed0` Count exact EPUB chapter turns with bounded layout and loading feedback ·
`29cd957` Compute EPUB chapter turns after page display ·
`af4ff65` Cancel stale chapter lookahead and align layout cache keys

- **Brings**: in EPUBs, the bottom bar's chapter counter shows the exact number of page turns left
  until the end of the chapter (blank while unknown) instead of an estimate. When that needs laying
  out chapters ahead, it is done in the background after the page is shown, and cancelled if
  you turn the page meanwhile. New setting `chapter-endpoint-lookahead-files` under `[reader]`
  (default 3; 0 turns the extra work off). A small round "timer" dial now shows over the page
  before an EPUB load or jump that is predicted to take more than about 150 ms. When a book fails to
  open, the library comes back with a full screen refresh (a black flash), where today only a
  failure at start-up does.
- **Conflict**: 4 of the 5, all trivial, from `9450ed0`: an import line where we added the
  image viewer's lookup, a module line where we made the clock public, the tests at the end of the
  settings file (shared with `cd647e4`, section 5), and in the reader view the place where our
  brightness edge swipe sits next to the timer's reset.
- **Adaptation**: our brightness swipe ends the event handling early, so put the timer's reset
  before it; otherwise a swipe skips the reset.
- **Risk**: medium. The reader view is where our image viewer, brightness gestures and reader-hub
  position tracking live too; tests pass, but only a device trial shows the whole. The background
  work costs CPU and memory, to be watched on the Libra H₂O (the older, slower device).
- **Recommendation**: take.

### 2. Faster text rendering (3 commits)

`5172ff7` Cache repeated short text shaping plans per font ·
`ff3c971` Cache hyphenation breaks and reuse unbroken word plans ·
`45cac68` Cache rasterized glyphs for EPUB pages

- **Brings**: faster page layout and drawing by remembering work already done (word shapes,
  hyphenation points, drawn letters).
- **Conflict**: none.
- **Risk**: low; a bit more memory use.
- **Recommendation**: take.

### 3. Profiling tools and deferred prefetch (3 commits)

`6625262` Add feature-gated EPUB layout profiling ·
`f612f88` Profile EPUB layout in Kobo reader binary ·
`e284967` Defer reader prefetch until visible page submission

- **Brings**: measurement tools, compiled in only on request; they change nothing in our normal
  builds. `e284967` also changes behaviour: the next page is prepared only once the current one is
  on screen, so a page turn shows sooner.
- **Conflict**: 1, trivial: the end of the core crate's dependency file, changed on both sides.
- **Risk**: low. These commits are needed anyway: the later ones build on them.
- **Recommendation**: take.

### 4. Layout cache on disk (1 commit, adjusted by `af4ff65`)

`6a8fd5c` Cache EPUB spine layouts across opens

- **Brings**: a book's laid-out pages are saved to disk, so reopening it (or going back to a font
  setting already used) skips the layout. Stored in a hidden `.layout-cache` folder of each
  library, capped at 256 MiB per library, checked against each book's size and date.
- **Conflict**: none.
- **Adaptation**: the cache is tagged with Plato's version number, which our releases never change
  (it stays `0.9.45`; reader-kobo's own version comes from the release build). After an OTA update
  that changes how pages are laid out, books would reopen with the old layout. Tag it with
  reader-kobo's version instead (one line). Consequence, intended: after each OTA update every
  book is laid out again once, at its first opening. Local builds (emulator, and
  `tools/kobo-build.sh` installed by hand) all share the version `dev`, so a stale cache can
  survive a rebuild: before trying a local build that changes the layout engine, delete the
  library's `.layout-cache`. PR builds and releases carry their own version. The previous
  version's entries are not deleted by an update: they stay on disk, unused, until their book is
  removed or the 256 MiB cap is reached, and the cap removes the least recently used entries
  first, so those go before any current one.
- **Our sync**: it removes and adds books through Plato's library, which with this commit also
  deletes the removed book's cache entry; a new version of a book has a new file name, so it never
  reuses the old entry. The library scan already skips hidden folders, so `.layout-cache` won't
  show up as a folder in the reader-hub library.
- **Rolling back** by OTA to a version without the cache stays safe: the old version ignores the
  unknown settings and the folder.
- **Recommendation**: take, with the adaptation.

### 5. Faster covers and "Use default" in reader menus (1 commit)

`cd647e4` Speed up cover rendering and add reader defaults

- **Brings**: covers in the library draw faster (kept in memory, 12 MiB by default,
  `cover-image-cache-size` to change it, 0 to turn it off, 32 at most). In the reader's font,
  size, alignment, weight, line height and margin menus, a new "Use default (…)" entry goes back
  to the value from `Settings.toml` for this book. Those menu labels are in English, like the rest
  of Plato's menus.
- **Conflict**: shares the trivial one at the end of the settings file (its tests).
- **Risk**: low to medium. It changes how the screen draws images. Colour covers stay in colour
  (the cache keeps the device's colour depth), and both our devices use the screen driver whose
  fast path is limited to grey screens, but some of the new faster copying also applies to colour
  images: the Libra Colour must be checked on a device (covers, dark mode, sleep screen).
- **Recommendation**: take.

### 6. Collapsible table of contents (1 commit)

`8f07c6c` Add collapsible table of contents

- **Brings**: the table of contents becomes its own view where sections fold and unfold, opened
  on the current chapter, instead of a generated HTML page.
- **Conflict**: none.
- **Risk**: low. While it is open, our brightness edge swipes are off, as with any other overlay.
- **Recommendation**: take.

### How to bring them in

One pull request that merges thataboy's `master` (a merge, not cherry-picks: the history then
shows where we are relative to thataboy, and the next merge starts from there), with:

1. the 5 conflicts resolved by keeping both sides (done once in the trial, about 15 minutes);
2. the two adaptations: the cache version (section 4) and the timer's reset (section 1);
3. the tests, then a trial on both devices: open a long EPUB twice (the second opening should
   be faster), turn pages, watch the chapter counter, open the table of contents, use the "Use
   default" entry, the image viewer and the brightness swipes, run a sync, look at covers on the
   Libra Colour (also in dark mode).

What the trial merge did not cover: it was built for the computer, not for the Kobo's processor,
and only the core tests ran. The PR's build for the Kobo and the device trial cover the rest.

Effort: a few hours of agent work, plus about half an hour of device trial for Gabriel.

## Keep following upstream, or hard fork?

### Options

**A. Keep merging thataboy** (today's policy, from the reader-kobo design).
We merge thataboy's `master` from time to time, keep our changes to Plato's files small, and
offer generic fixes back (our zero-width block fix is still waiting as thataboy/plato#1).

- Cost now: low. This first merge: 5 trivial conflicts for 12 commits and 10 days of upstream
  work.
- Cost over time: grows with both sides. thataboy is active (12 commits in 10 days) and works
  mainly in the reader view and the EPUB engine; we touch the reader view too (image viewer,
  gestures, position). Merging often keeps each merge small.
- Gain: the reader keeps getting faster and better without us; our design chose thataboy over
  baskerville precisely for faster page turns.
- Constraint: the "more idiomatic Rust" rewrite of the Plato base (`docs/roadmap.md`) stays
  blocked, since rewriting Plato's files would make every merge conflict.

**B. Hard fork**: stop merging, take an upstream change by hand only when wanted.

- Cost now: none.
- Cost over time: we own every bug of the engine and lose thataboy's ongoing speed work. Each
  upstream change wanted later has to be adapted by hand to code that has moved on both sides,
  and the more we restructure, the harder that gets.
- Gain: free to restructure Plato's code (the roadmap rewrite), no merge work.

**C. Follow baskerville/plato instead.** Pointless today: it has had no commit since 2026-03-30
and everything it has is already in thataboy's fork.

### Recommendation

**A, with an exit rule.** Merge thataboy now (the twelve commits above), then whenever thataboy
lands something useful, or about once a month, so each merge stays small. Switch to **B** when
one of these happens:

- a merge costs more than a day of work;
- Gabriel schedules the Plato-base rewrite from the roadmap.

If thataboy goes quiet, nothing changes: a merge with nothing new costs nothing. Switching later
costs nothing more than switching now: a hard fork is just "stop merging".

## Decisions (Gabriel, 2026-12-04)

1. **Option A**: keep following thataboy, with the exit rule above.
2. **Merge the twelve upstream commits now**, in one PR with the two adaptations. That PR waits
   on Gabriel's device trial on the Libra H₂O and the Libra Colour (the checklist is in "How to
   bring them in").
