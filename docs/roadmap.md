# reader-kobo roadmap

Work considered for later, not scheduled.

## A more idiomatic Rust rewrite of the Plato base

reader-kobo no longer merges Plato's nor thataboy's changes (`docs/decisions/2026-12-30-hard-fork.md`),
so the code can be reworked freely, towards more idiomatic Rust.

Seen while building the Wi-Fi manager (December 2026):

- Views address their children by index (`TopBar` uses `child_mut(4)`, `children[2]`, …): inserting a
  widget shifts every index, and the compiler can't catch a wrong one.
- Settings and state are shared through one large mutable `Context`, and the event loop
  (`crates/plato/src/app.rs`) still decides inline when to suspend, switch the Wi-Fi or dim the
  frontlight; the hardware access itself is behind `Platform` since issue 146.
