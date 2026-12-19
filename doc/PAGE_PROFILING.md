# Page profiling

The `page-profiling` feature of the `plato` package (it enables
`plato-core/page-profiling`) prints tap-to-display timings. The normal release
build leaves it out: no timestamps, trace lines or diagnostic display waits.

A trace starts at finger release (`ProfileTap`, built in `crates/core/src/gesture.rs`).
For that tap, `tap_profile` prints points (`gesture dispatched`, `page turn`,
`event handled`, `panel submit`) and per-stage durations (EPUB spine layout,
anchor lookup, page rasterization, framebuffer copy), each with the
`elapsed_ms` since the release. Work done on other threads, such as
prefetch, is reported as `background` lines without an elapsed time.

Build for the Kobo with the command of `build.sh`, adding the feature:
`cargo build --release --target=arm-unknown-linux-gnueabihf -p plato --bin plato --features page-profiling`.
Back up the device's `.adds/reader-kobo/plato` before installing the result.
The lines, labelled `Kobo profile tap <n> …`, are appended to
`.adds/reader-kobo/info.log` (the launcher sends the binary's stderr there).
On Kobo an ordinary page turn ends at submission to the panel; full refreshes
report completion.

The Kindle Voyage build takes the same feature through
`tools/kindle-build/build.sh --features page-profiling` (see
`tools/kindle-build/README.md`). Its lines are labelled `Voyage` and go to
`plato-diagnostics/reader-*.txt`. The profiling build also waits for the
panel to finish each page and prints `page display complete`; let each page
settle before the next tap when comparing traces.
