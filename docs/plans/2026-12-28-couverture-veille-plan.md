# Écran de veille : couverture étirée et image bien orientée — plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** the sleep screen shows its image in the image's own orientation, and `cover-fill:` stretches the cover over the whole screen.

**Architecture:** the image is turned before being drawn; the display rotation never changes. The turning code of `ImageViewer` moves to a shared module. Stretching resamples the fitted pixmap in Rust, so MuPDF and its wrapper are untouched.

**Tech Stack:** Rust, MuPDF through `plato_core::document`.

**Spec:** `docs/plans/2026-12-28-couverture-veille-design.md`

## Global Constraints

- One branch, `couverture-veille`, one PR on `Crocmagnon/reader-kobo` (draft while in progress), never upstream: `gh pr create --repo Crocmagnon/reader-kobo --draft`.
- Do not touch the files PR #128 changes: `crates/core/src/sleep.rs`, `crates/core/src/reader_hub/ui.rs`, `crates/core/src/view/mod.rs` beyond one `pub mod` line, `crates/emulator/**`, `crates/plato/src/app.rs`, `tools/e2e/**`. `Intermission::new(rect, kind, context)` keeps its signature.
- Stretch limit: `1.25` inclusive. Square image: portrait. Setting value: `cover-fill:` exactly. Defaults unchanged.
- No new dependency. Comments say only what the code cannot. Commit messages in French, ending with `Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>`.
- Another session builds in a sibling clone: before each cargo run, wait until no other `cargo` or `rustc` runs, then use `nice cargo … -j 4`.

## Review Focus

- Text read in landscape, portrait cover: drawn upright in portrait over the whole height, not small and sideways (task 1).
- Screen upside down (portrait, 180°): the image follows the way the screen is held (task 1).
- Night mode: a turned or stretched image keeps its true colours over its whole area (tasks 1 and 2, through the rendered pixmap's rect).
- Colour screen (3 samples): stretching keeps the channels apart (task 2).
- Rounding: `cover-fill:` leaves no one-pixel line at an edge (task 2, exact size).

---

### Task 1: Images in their own orientation

**Files:**
- Create: `crates/core/src/view/turn.rs`
- Modify: `crates/core/src/view/mod.rs` (one `pub mod turn;` line), `crates/core/src/view/image_viewer.rs`, `crates/core/src/view/intermission.rs`, `crates/core/src/document/mod.rs`, `crates/core/src/document/epub/mod.rs`, `README.md`
- Test: in each module's `#[cfg(test)]`

**Interfaces:**
- Consumes: `Device::{orientation, startup_rotation, from_canonical}`, `context.display.rotation`, `Document::preview_pixmap(width, height, samples)`.
- Produces: in `view/turn.rs`, moved as they are from `image_viewer.rs` with their tests: `pub struct Turn`, `Turn::between(device: &Device, to: i8, from: i8) -> Turn`, `Turn::swaps(&self) -> bool`, `pub fn turned(pixmap: &Pixmap, turn: Turn) -> Pixmap`. In `Document`: `fn preview_dims(&mut self) -> Option<(f32, f32)>`, the unscaled size of what `preview_pixmap` draws. In `intermission.rs`: `Message::Image(PathBuf)` for covers, files and folders (`Message::Cover` goes away), `fn image_rotation(device: &Device, current: i8, dims: (f32, f32)) -> i8`, `fn image_pixmap(path: &Path, rect: Rectangle, rotation: i8, samples: usize) -> Option<Pixmap>` returning the pixmap already turned for a display at `rotation`; `Intermission` gets a `rotation: i8` field set from `context.display.rotation`.

- [ ] **Step 1: Move `Turn` and `turned` to `view/turn.rs`**, with `turns_between_rotations_are_rotations_never_mirrors` and `turning_a_pixmap_moves_its_pixels`. Run `nice cargo test -p plato-core --locked -j 4 turn`: both pass. Commit.

- [ ] **Step 2: Write the failing tests**

  `epub/mod.rs`, `preview_dims_are_those_of_the_cover`: an EPUB made with the module's existing `ZipWriter` helpers, holding a 30×20 PNG declared as `<meta name="cover">`, gives `preview_dims() == Some((30.0, 20.0))` (compare the ratio 1.5 if MuPDF scales by the image's dpi); without the cover, `preview_dims() == dims(0)`.

  `intermission.rs`:

  ```rust
  #[test]
  fn an_image_picks_its_own_orientation() {
      for product in ["monza", "storm", "frost"] {
          let device = Device::new(product, "");
          let portrait = device.startup_rotation();
          let landscape = device.from_canonical(1);
          for current in 0..4 {
              let is_portrait = device.orientation(current) == Orientation::Portrait;
              let tall = image_rotation(&device, current, (2.0, 3.0));
              let wide = image_rotation(&device, current, (3.0, 2.0));
              assert_eq!(tall, if is_portrait { current } else { portrait });
              assert_eq!(wide, if is_portrait { landscape } else { current });
              assert_eq!(image_rotation(&device, current, (2.0, 2.0)), tall);
          }
      }
  }
  ```

  `a_tall_image_fills_the_height_of_a_portrait_screen_even_in_landscape`: for a 20×30 PNG with four differently grey quadrants, `image_pixmap` on a landscape rect (`rect![0, 0, 400, 300]`, `rotation` = `CURRENT_DEVICE.from_canonical(1)`) is 400 wide and about 267 high, and its quadrants are those of the upright image turned by `Turn::between(&CURRENT_DEVICE, startup_rotation, rotation)`; on the portrait rect `rect![0, 0, 300, 400]` at `startup_rotation` it is 267×400 (±1) and not turned.

- [ ] **Step 3: Run them**: `nice cargo test -p plato-core --locked -j 4 intermission preview_dims` fails to compile on the missing names (cargo takes one filter: run twice).

- [ ] **Step 4: Implement.** `preview_dims`: by default `self.dims(0)`; for EPUB, the cover image's dimensions, else `self.dims(0)`, sharing with `preview_pixmap` one private helper that opens the cover image (its header is cheap to read; the picture is decoded only for the pixmap). `image_pixmap`: open, `preview_dims`, `image_rotation`, the rect's sides swapped when `Turn::swaps`, `preview_pixmap`, `turned` (skipped when the rotation is the current one). `render` draws it centred as today, night mode inverted back over the drawn area; the two near-identical branches become one. When no pixmap comes out, log the path with `eprintln!`; the screen stays blank as today.

- [ ] **Step 5: Run** `nice cargo test --workspace --locked -j 4`: all pass, no new warning.

- [ ] **Step 6: README**, in the list of what the fork adds: sleep, USB share and power-off images are shown in their own orientation, whatever the text's. Commit, push, open the draft PR (French title and body, ending with `🤖 Generated with [Claude Code](https://claude.com/claude-code)`).

### Task 2: `cover-fill:`

**Files:**
- Modify: `crates/core/src/framebuffer/image.rs`, `crates/core/src/settings/mod.rs`, `crates/core/src/view/intermission.rs`, `contrib/Settings-sample.toml`, `README.md`, `docs/plans/2026-12-03-sleep-screen-study.md`

**Interfaces:**
- Consumes: `image_pixmap`, `Message::Image`, `image_rotation` of task 1.
- Produces: `Pixmap::stretched(&self, width: u32, height: u32) -> Pixmap` (linear interpolation, any number of samples); `pub const COVER_FILL_SPECIAL_PATH: &str = "cover-fill:"`; `Message::Image { path: PathBuf, fill: bool }`; `image_pixmap(path, rect, rotation, fill: bool, samples)`; `const MAX_STRETCH: f32 = 1.25`.

- [ ] **Step 1: Write the failing tests**

  `image.rs`: `stretching_keeps_edges_and_channels`: a 2×1, 3-sample pixmap `[0, 100, 200, 90, 10, 110]` stretched to 4×2 is 4×2, each row starts with `0, 100, 200` and ends with `90, 10, 110`, each channel goes from one end to the other without leaving its range; stretched to its own size, the data is unchanged; a uniform pixmap stays uniform.

  `intermission.rs`: `a_filled_cover_has_the_exact_size_of_the_screen`: on `rect![0, 0, 300, 400]` (ratio 0.75), PNGs of 185×300 (0.617, stretch 1.22), 240×300 (0.8) and 225×300 give exactly 300×400 with `fill`; so does the 185×300 one on `rect![0, 0, 400, 300]` in landscape, as 400×300. `a_cover_too_far_from_the_screen_stays_whole`: with `fill`, 300×300 (1.33) and 100×300 keep their proportions and one side of the screen. `without_fill_nothing_is_distorted`: 185×300 without `fill` keeps its ratio within one pixel.

- [ ] **Step 2: Run them**: they fail on the missing names.

- [ ] **Step 3: Implement.** In `image_pixmap`, with `fill`, after `preview_pixmap` and before `turned`: stretch factor from `preview_dims` and the (swapped) rect; at most `MAX_STRETCH`, `stretched` to the exact rect. Log the choice in one line (image size, turned or not, stretch factor, whole or filled). `Intermission::new` maps `COVER_FILL_SPECIAL_PATH` to the book `cover:` picks, sharing its query.

- [ ] **Step 4: Run** `nice cargo test --workspace --locked -j 4`: all pass, no new warning.

- [ ] **Step 5: Look at it.** With a throwaway test, not committed, save as PNG what `Intermission::render` draws on a 1264×1680 and a 1680×1264 `Pixmap` for real EPUBs of `~/pCloudSync/Lecture/calibre-library` (read only): Little Brother, La Huitième Couleur, Bikepunk. Put the PNGs in the workspace directory given in the dispatch and look at them: full screen, upright, no line at the edges.

- [ ] **Step 6: Document** the value in `contrib/Settings-sample.toml` (possible values of `[intermissions]`), the README line of task 1, and a dated note at the top of the study saying `cover-fill:` and the orientation exist. Commit, push.

### After the tasks (main session)

- [ ] Whole-branch review (skill `relecture`), fixes, verdict on the head.
- [ ] Trial on the Libra Colour and the H₂O with Gabriel: text in portrait then landscape, night mode, a landscape image, the side chosen for landscape; how long the sleep screen takes to show. Then merge.
