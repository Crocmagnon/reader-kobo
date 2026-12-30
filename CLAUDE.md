Vision and cross-repository tracking of the reader-hub ecosystem (open threads, standing decisions, deployments, permissions): [reader-hub `docs/plans/ecosystem.md`](https://github.com/Crocmagnon/reader-hub/blob/main/docs/plans/ecosystem.md), the ecosystem's vision document.

## Working in this repository

- This is a hard fork of `thataboy/plato`: never merge it, copy a useful commit by hand (`docs/decisions/2026-12-30-hard-fork.md`). In each clone, run `gh repo set-default Crocmagnon/reader-kobo`, otherwise `gh pr create` targets upstream (a PR thataboy/plato#2 was opened that way by mistake).
- The Libra Colour and the H₂O can be mounted at the same time, as `KOBOeReader` or `KOBOeReader1`: read `.kobo/version` of the mount point before writing, to know which e-reader it is.
- The main session merges the PRs it opened without asking, never a subagent it spawned: after a passing independent review on the PR's head, a green CI and, when the PR needs one (next point), a successful test on the e-reader: `gh pr merge <n> --repo Crocmagnon/reader-kobo --squash --match-head-commit <head sha>`, where `<head sha>` is the reviewed SHA.
- What the end-to-end scenarios (`tools/e2e`, run by the CI) can check is not tried on the e-reader; add the missing scenario rather than ask for a trial. A PR needs a test on the e-reader when it changes what is installed there and any of these holds: it touches code the emulator does not run (`crates/plato/src/kobo.rs`, `crates/plato/src/main.rs`, the main loop's cases that neither the emulator nor `crates/plato/tests/main_loop.rs` triggers: plugging and unplugging the cable, what powering off shows and saves, USB sharing, wake-up clock, two-finger gestures, button direction, restoring dithering and inversion; `scripts/`, `contrib/`, the hardware modules of `crates/core`: `framebuffer`, `input`, `frontlight`, `battery`, `device`, `rtc`, `wifi*`); it changes how something looks on the screen, or how fast it feels; no scenario or unit test fails without it and passes with it. The trial covers only those points. Why: `docs/decisions/2026-12-28-essais-delegues-a-l-emulateur.md`.
- A trial on the e-reader is first done by the session with `tools/kobo/drive.py` ([doc/SSH.md](doc/SSH.md), « Driving it »), after asking Gabriel's go; it asks him only for what the tool cannot see.
- Gabriel does not read this repository's code: a PR is validated by the independent review, the CI and, when needed, a test on the e-reader. The report says exactly what was verified and what was not.
- Before adding or changing an end-to-end scenario, read « Adding a scenario » in `tools/e2e/README.md`: the full suite aims to stay under 3 min 30 on the workstation.

## Commands

Tools and tasks are in `mise.toml`; the commit hooks and the CI call its tasks. Details: [doc/BUILD.md](doc/BUILD.md).

- New clone: `mise run setup` (checks the system packages, installs the hooks for every worktree). New worktree: `mise run` trusts it by itself; `mise tasks`, `mise exec` and the shell's activation need `mise trust`.
- Before a commit: the hooks run `lint:shell`, `lint:format` (fix: `cargo fmt --all`), `lint:rust`, `test:rust` and `test:scripts` according to the files committed. By hand: `mise run lint`, `mise run test`; what the CI's `rust tests` runs: `prek run --all-files`.
- While iterating: `mise run lint:shell`, `mise run test:scripts`, `cargo test -p plato-core <filter>`, `python3 -m unittest discover -s contrib/tests -p test_ssh.py`.
- Raw `cargo` and `tools/emu-start.sh` work in a worktree once `mise run host-libs` has built the MuPDF wrapper there (the tasks that need it run it), not before, nor after `cargo clean`.
- A change on screen: `mise run emulator` (a window), or headless `tools/emu-start.sh`, `tools/emu state`, then `tools/emu stop`.
- End-to-end scenarios: `mise run e2e [scenario…]` ([tools/e2e/README.md](tools/e2e/README.md)).
- Kobo build: `mise run build` (not `tools/kobo-build.sh` alone) gives `dist/`; the first one downloads the cross toolchain. Installing it on an e-reader: [doc/SSH.md](doc/SSH.md).
- A hook fails: run the task it names, fix, commit again.
- MuPDF's `make` options changed: `mise install --force http:mupdf`, then `cargo clean -p plato-core`.
- Tool versions: `mise.toml`, the Kobo toolchain under `[tasks.build.tools]`. A new tool the release does not need goes in `MISE_DISABLE_TOOLS` of `reader-kobo-release.yml`. A new check: a task in `mise.toml` and a hook in `.pre-commit-config.yaml` calling it, which the CI then runs.
