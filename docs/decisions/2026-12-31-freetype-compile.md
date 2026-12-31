Date: 2026-12-31 · Status: accepted

# FreeType compiled from its sources

## Context

Issue #259: ship fewer C libraries. The FreeType of Plato's release is linked to zlib, bzip2 and libpng.

## Decision

- `build.sh` compiles FreeType without the three; its sources are a `http:` tool of the `build` task, pinned by SHA-256 (archive signed by Werner Lemberg).
- libbz2 and libpng are no longer shipped. libz still is: `bin/utils/dictzip` and `dictfmt` need it.
- HarfBuzz still comes from Plato's release.

## Rejected options

- Relying on the e-reader's zlib for the dictionary tools: nothing shows yet what each firmware has.
- Downloading the sources with `thirdparty/download.sh`: no checksum, and downloaded again in each worktree.

## Consequences

- WOFF fonts still load, with FreeType's own copy of zlib.
- A font made only of PNG bitmaps (colour emoji such as `NotoColorEmoji`) is no longer decoded. Plato, which does not ask for colour bitmaps, drew nothing for it at reading sizes.
