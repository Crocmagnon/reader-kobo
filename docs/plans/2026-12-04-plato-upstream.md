# Plato upstream: what to bring in, and whether to keep following it

Status: study, waiting for Gabriel's decisions. Date: 2026-12-04. Our `main` at the time: `39beb54`.

## Verdict

- We forked **thataboy/plato**, at its commit `864293d` (2026-11-23). thataboy/plato is itself a fork
  of baskerville/plato and contains all of it: baskerville's last commit (`7da89f2`, 2026-03-30) is
  already in our `main`. **There is nothing to take from baskerville/plato**: it has not moved since
  March.
- thataboy has added **12 commits** since our fork point (2026-11-24 to 2026-12-03): faster EPUB
  page turns and book opening (several caches), an exact "pages left in the chapter" count, faster
  covers in the library, a "Use default" entry in the reader's font and layout menus, and a
  collapsible table of contents.
- **Bring them in, all twelve, as one merge.** A trial merge on a throwaway branch had only 5 small
  conflicts, all trivial (both sides added a line at the same place); the merged code compiles and
  all 304 core tests pass. Two small adaptations are needed (below). Picking commits one by one
  is not practical: they build on each other, and 10 of the 12 conflict when taken alone.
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
published `plato-0.9.45.zip` (checked by its SHA-256) for the prebuilt native libraries
(`.github/workflows/reader-kobo-release.yml`). That holds whatever we decide below.

How far we diverged, outside our own reader-hub module (`crates/core/src/reader_hub/`): 46 Plato
files touched, about 3,300 lines added and 200 removed. Most of it is new files (Wi-Fi manager,
image viewer, brightness gestures, emulator control); the existing Plato files we change most are
`crates/plato/src/app.rs` (the main event loop), the home view and the settings.

## The twelve upstream commits

Reading guide: *conflict* is what the trial merge of all twelve together showed against our
`main`; *risk* is what could break in our features even without a textual conflict.

### 1. Exact "pages left in the chapter" (3 commits)

`9450ed0` Count exact EPUB chapter turns with bounded layout and loading feedback ·
`29cd957` Compute EPUB chapter turns after page display ·
`af4ff65` Cancel stale chapter lookahead and align layout cache keys

- **Brings**: in EPUBs, the bottom bar's chapter counter shows the exact number of page turns left
  until the end of the chapter (blank while unknown) instead of an estimate. When that needs laying
  out chapters ahead, it is done on a background worker after the page is shown, and cancelled if
  you turn the page meanwhile. New setting `chapter-endpoint-lookahead-files` under `[reader]`
  (default 3; 0 turns the extra work off). A small round "timer" dial now shows over the page
  before an EPUB load or jump that is predicted to take more than about 150 ms.
- **Conflict**: one trivial hunk in the reader view, where our brightness edge swipe and the
  timer's reset sit at the same place.
- **Risk**: medium. The reader view (`crates/core/src/view/reader/mod.rs`) is where our image
  viewer, brightness gestures and reader-hub position tracking live too; tests pass, but only a
  device trial shows the whole. The background worker costs CPU and memory, to be watched on the
  Libra H₂O (the older, slower device).
- **Effort**: part of the single merge.
- **Recommendation**: take.

### 2. Faster text rendering (3 commits)

`5172ff7` Cache repeated short text shaping plans per font ·
`ff3c971` Cache hyphenation breaks and reuse unbroken word plans ·
`45cac68` Cache rasterized glyphs for EPUB pages

- **Brings**: faster page layout and drawing by remembering work already done (word shapes,
  hyphenation points, drawn letters).
- **Conflict**: none in the full merge.
- **Risk**: low; a bit more memory use.
- **Recommendation**: take.

### 3. Profiling tools and deferred prefetch (3 commits)

`6625262` Add feature-gated EPUB layout profiling ·
`f612f88` Profile EPUB layout in Kobo reader binary ·
`e284967` Defer reader prefetch until visible page submission

- **Brings**: measurement tools, compiled in only when asked for (a build "feature"); they change
  nothing in our normal builds. `e284967` also changes behaviour: the next page is prepared only
  once the current one is on screen, so a page turn shows sooner.
- **Conflict**: one trivial hunk (a dependency line in `crates/core/Cargo.toml`).
- **Risk**: low. These commits are needed anyway: the later ones build on them.
- **Recommendation**: take.

### 4. Layout cache on disk (1 commit, adjusted by `af4ff65`)

`6a8fd5c` Cache EPUB spine layouts across opens

- **Brings**: a book's laid-out pages are saved to disk, so reopening it (or going back to a font
  setting already used) skips the layout. Stored in a hidden `.layout-cache` folder of each
  library, capped at 256 MiB, removed for a book that Plato deletes, moves or renames.
- **Conflict**: one trivial hunk (an import line).
- **Risks**, both to handle in the merge:
  - The cache is tagged with Plato's version number, which our releases never change (it stays
    `0.9.45`; reader-kobo's own version comes from `READER_KOBO_VERSION`). After an OTA update
    that changes how pages are laid out, books would reopen with the old layout. **Adaptation:**
    tag the cache with reader-kobo's version instead (one line in
    `crates/core/src/document/epub/cache.rs`).
  - Our sync replaces and deletes books itself, not through Plato. Stale cache entries are never
    used (the cache checks each book's size and date), but they stay on disk until the 256 MiB
    cap prunes them. Acceptable; on a device, check that the reader-hub library
    (`/mnt/onboard/.reader-hub`) ignores the hidden folder.
- **Recommendation**: take, with the version adaptation.

### 5. Faster covers and "Use default" in reader menus (1 commit)

`cd647e4` Speed up cover rendering and add reader defaults

- **Brings**: covers in the library draw faster (kept in memory, 12 MiB by default,
  `cover-image-cache-size` to change it, 0 to turn it off). In the reader's font, size,
  alignment, weight, line height and margin menus, a new "Use default (…)" entry goes back to the
  value from `Settings.toml` for this book. Those menu labels are in English, like the rest of
  Plato's menus.
- **Conflict**: one trivial hunk (tests at the end of the settings file).
- **Risk**: low to medium. It changes how the screen draws images. Colour covers stay in colour
  (the cache keeps the device's colour depth), and the fast drawing paths apply only to grey
  screens, but the Libra Colour must be checked on a device: covers, dark mode, sleep screen.
- **Recommendation**: take.

### 6. Collapsible table of contents (1 commit)

`8f07c6c` Add collapsible table of contents

- **Brings**: the table of contents becomes its own view where sections fold and unfold, opened
  on the current chapter, instead of a generated HTML page.
- **Conflict**: none in the full merge.
- **Risk**: low. While it is open, our brightness edge swipes are off, as with any other overlay.
- **Recommendation**: take.

### How to bring them in

One pull request that merges `upstream/master` (a merge commit, not cherry-picks: the history
then shows where we are relative to thataboy, and the next merge starts from there), with:

1. the 5 conflicts resolved by keeping both sides (done once in the trial, about 15 minutes);
2. the cache version adaptation (section 4);
3. in the reader view, the timer's reset placed before our brightness swipe, so a swipe doesn't
   skip it;
4. `cargo test`, then a trial on both devices: open a long EPUB twice (the second opening should
   be faster), turn pages, watch the chapter counter, open the table of contents, use the "Use
   default" entry, the image viewer and the brightness swipes, run a sync, look at covers on the
   Libra Colour (also in dark mode).

Effort: a few hours of agent work, plus about half an hour of device trial for Gabriel.

## Keep following upstream, or hard fork?

### Options

**A. Keep merging thataboy** (today's policy, `docs/superpowers/specs/2026-11-29-reader-kobo-design.md`).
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

**B. Hard fork now**: stop merging, take an upstream change by hand only when wanted.

- Cost now: none.
- Cost over time: we own every bug of the engine; picking a change by hand gets harder as we
  drift (the trial already shows it: taken alone, 10 of these 12 commits conflict, against 5
  trivial hunks merged together).
- Gain: free to restructure Plato's code (the roadmap rewrite), no merge work.

**C. Follow baskerville/plato instead.** Pointless today: it has had no commit since 2026-03-30
and everything it has is already in thataboy's fork.

### Recommendation

**A, with an exit rule.** Merge thataboy now (the twelve commits above), then whenever thataboy
lands something useful, or about once a month, so each merge stays small. Switch to **B** when
one of these happens:

- a merge costs more than a day of work;
- thataboy stops being active (no commit for three months);
- Gabriel schedules the Plato-base rewrite from the roadmap.

Switching later costs nothing more than switching now: a hard fork is just "stop merging".

## Decisions for Gabriel

1. **Keep following thataboy (A, recommended) or hard fork (B)?**
2. **If A: merge the twelve upstream commits now** in one PR, with the two adaptations above?
   Recommended: yes. That PR then waits on your device trial on the Libra H₂O and the Libra
   Colour (the checklist is in "How to bring them in").
