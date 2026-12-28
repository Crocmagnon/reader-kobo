# Scénarios de bout en bout répartis sur plusieurs émulateurs — plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `tools/e2e/run.py` runs the full suite in 3 min 30 at most, by spreading the scenarios over 5 emulators.

**Architecture:** reader-hub's dev stack learns to live in any directory (`STACK_RUN`). `run.py` becomes a parent that hands scenarios, one at a time, to child processes; each child owns a stack, an emulator, a library and a `Settings.toml` under `target/e2e/<n>/`. The scenarios and the emulator's code do not change.

**Tech Stack:** Python 3 standard library, bash, POSIX sh, Docker.

**Spec:** `docs/plans/2026-12-28-scenarios-paralleles-design.md`

## Global Constraints

- Two PRs: task 1 in `Crocmagnon/reader-hub` (branch `feat/stack-run-dir`), merged first; task 2 in `Crocmagnon/reader-kobo` (branch `feat/parallel-scenarios`, `gh pr create --repo Crocmagnon/reader-kobo --draft`, never upstream).
- Same scenarios, same assertions, real sleep delays (3 s, 15 s, 20 s). No change under `crates/`.
- 5 workers (4 at first, see step 11), or as many as scenarios if fewer. No option for it.
- With nothing set in the environment, `up.sh`, `down.sh`, `stack.py`, `emu-start.sh` and `emu` behave as today.
- No new dependency. Comments say only what the code cannot.
- Other sessions run their own stacks and emulators: never stop a process or a container you did not start, never touch `dev/stack/run` of the main reader-hub clone.
- Tokens are never printed.
- Commits end with `Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>`; French messages in reader-kobo, English in reader-hub.

## Review Focus

- `STACK_RUN` pointing at a directory that is not a stack: `down.sh` ends with `rm -rf`, and must refuse it (task 1).
- Stopping one stack while another from the same clone runs: the other one keeps its processes and containers (task 1).
- `timeout 590 tools/e2e/run.py`, which sends SIGTERM: cleaned up like a Ctrl-C (task 2).
- A second run in the same worktree while one is going: refused at once, the first one unharmed (task 2).
- A previous run killed with `kill -9`: the next one clears what it left and starts (task 2).

Accepted: a port picked free by one stack can be taken by another before it is used. Rare; `up.sh` then fails and the run says so.

---

### Task 1: reader-hub, a stack in any directory

**Files:** modify `dev/stack/up.sh`, `dev/stack/down.sh`, `dev/stack/stack.py`, `dev/stack/README.md`.

**Interfaces:**
- Produces: environment variable `STACK_RUN`, the stack's directory, by default `dev/stack/run`; a relative path is taken from the current directory. Read by the three scripts, by `stack.py` at import. `up.sh` creates it and still refuses to start if it exists. Everything of one stack is in it, except the shared `dev/stack/.cache/`.

- [x] **Step 1: Show the problem.** `STACK_RUN=<scratch>/a dev/stack/up.sh` writes to `dev/stack/run` instead.
- [x] **Step 2: `STACK_RUN` in `up.sh` and `stack.py`** (both `ENV_FILE` and the `hub-state` database path).
- [x] **Step 3: Containers.** Their label becomes `stack=<the stack's directory>/`, and `down.sh` filters on it. Its `ours` check accepts a command line naming `dev/stack/` or the stack's directory.
- [x] **Step 4: Safe removal.** `up.sh` creates an empty `env` right after the directory; `down.sh` exits non-zero without removing anything if the directory exists without an `env` file.
- [x] **Step 5: Simultaneous first downloads.** Each `up.sh` downloads Readeck and Miniflux to a `.part` name of its own, then `mv`.
- [x] **Step 6: Check for real.** Start `a` and `b` at the same time, with an empty `.cache`. Both come up, `STACK_RUN=…/a stack.py hub count` and the same for `b` print the expected count. Stop `a`: no process or container of `a` is left, `b` still answers, and `hub count` works. Stop `b`. Then once without `STACK_RUN`, in this worktree. Then `STACK_RUN` on a directory holding one file: `down.sh` refuses, the file is still there.
- [x] **Step 7: README**, commit, draft PR with what was checked.

### Task 2: reader-kobo, scenarios spread over 5 workers

**Files:** modify `tools/e2e/run.py`, `tools/emu-start.sh`, `tools/emu`, `tools/e2e/README.md`, `doc/BUILD.md` if what it says changes.

**Interfaces:**
- Consumes: `STACK_RUN` (task 1), through `READER_HUB_DIR` pointing at task 1's worktree until it is merged.
- Produces: environment variable `EMU_DIR` for `emu-start.sh` and `emu`: the emulator's working directory, which holds its `Settings.toml`, `emu.pid` and `emu.log`. Unset: the repository root, with `target/emu.pid` and `target/emu.log`, as today. `PLATO_CONTROL_SOCKET` keeps its meaning.

- [x] **Step 1: `EMU_DIR`** in `emu-start.sh` and `emu` (`stop` reads the PID there).
- [x] **Step 2: A worker's directory.** `target/e2e/<n>/`, emptied at start: `Settings.toml` (a real file), `library/`, `stack/` (its `STACK_RUN`), `new-version/`, `emu.pid`, `emu.log`, and a link to each entry of the repository root except hidden ones, `Settings.toml` and `target`. Its socket is in a short temporary directory, removed at the end: a socket path is limited to 107 bytes. Screenshots stay in `target/e2e/shots/<scenario>/`. The root's `Settings.toml` is no longer touched: the code that swaps and restores it goes away.
- [x] **Step 3: Parent and workers.** The parent takes an exclusive `flock` on `target/e2e/lock`, builds the emulator once, then starts the workers as child processes with their `STACK_RUN`, `EMU_DIR` and `PLATO_CONTROL_SOCKET`. A worker clears what a killed run left in its directory (`down.sh`, emulator), starts its stack and emulator, waits for the first sync, then runs the scenarios it receives on its standard input, until end of file, and cleans up. It therefore also cleans up if the parent dies.
- [x] **Step 4: Order.** With several workers, scenarios are handed out from the end of `SCENARIOS`, where the long sleep ones are. With one worker, in the order given.
- [x] **Step 5: Output and failures.** One line per finished scenario, printed whole: `<name> ... ok (12.3 s)` with its `[…]` notes, or `<name> ... FAILED`. After the first failure, nothing more is handed out and the running ones finish; then each failure's traceback, and a non-zero exit. A worker that cannot start counts as a failure. On success, the last line is `all <n> scenario(s) passed in <s> s; shots in <dir>`, as today.
- [x] **Step 6: Interruptions.** SIGINT and SIGTERM to the parent: every worker stops its emulator and stack, including while the stack is starting; non-zero exit.
- [x] **Step 7: `--keep`.** One worker, left running; prints the variables to drive it with `tools/emu` and the command to stop it. The next run clears it.
- [x] **Step 8: Check for real.** One scenario alone; the full suite; a scenario made to fail temporarily; Ctrl-C during startup and during a scenario; `timeout 60`; a second run in the same worktree; `kill -9` of the parent, then of a worker, then a new run; `--keep` then a normal run. After each, no process or container of this worktree is left. A `Settings.toml` at the root is unchanged throughout.
- [x] **Step 9: Fix any scenario that depended on another one's leftovers**, in a commit of its own that says which.
- [x] **Step 10: README**, commit, draft PR with the durations measured.
- [x] **Step 11: Five full suites in a row** without a failure, each in 3 min 30 at most, then one while another run goes on in another worktree. Report every duration. If the time is missed, try 3 and 5 workers and keep the best. Done: 4 workers missed it once the suite had grown to 32 scenarios (210, 215, 205 s); 5 workers: 177, 177, 176, 177, 178 s.
