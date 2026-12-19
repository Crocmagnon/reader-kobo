# Page profiling

The `page-profiling` feature of the `plato` package (it enables
`plato-core/page-profiling`) prints tap-to-display timings. The normal release
build leaves it out: no timestamps, trace lines or diagnostic display waits.

A trace starts at finger release (`ProfileTap`, built in `crates/core/src/gesture.rs`).
For that tap, `tap_profile` prints points (`gesture dispatched`, `page turn`,
`event handled`, then the panel points of each device, below) and per-stage
durations (EPUB spine layout, EPUB chapter anchor lookup, EPUB page
rasterization), each with the `elapsed_ms` since the release. Stages timed
outside a tap (other threads such as prefetch, or main-thread work not
triggered by a tap) are reported as `background` lines without an elapsed time.

Build for the Kobo with the command of `build.sh`, adding the feature:
`cargo build --release --target=arm-unknown-linux-gnueabihf -p plato --bin plato --features page-profiling`.
Back up the device's `.adds/reader-kobo/plato` before installing the result.
The lines, labelled `Kobo profile tap <n> …`, are appended to
`.adds/reader-kobo/info.log` (the launcher sends the binary's stderr there).
On Kobo a trace ends when the update is submitted to the panel
(`partial|full|GUI panel submit start`, then `… panel submitted`); only
protected full refreshes (inverted display with the frontlight on and
`suppress_screen_flash`) wait for the panel and print `full display complete`.

The Kindle Voyage build takes the same feature through
`tools/kindle-build/build.sh --features page-profiling` (see
`tools/kindle-build/README.md`). Its lines are labelled `Voyage` and go to
`plato-diagnostics/reader-*.txt`. Its panel points are `panel submit` and the
`framebuffer fence and copy` stage. The profiling build also waits for the
panel to finish each page and prints `page display complete`; let each page
settle before the next tap when comparing traces.
