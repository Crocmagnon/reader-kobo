Vision and cross-repository tracking of the reader-hub ecosystem (open threads, standing decisions, deployments, permissions): [reader-hub `docs/plans/ecosystem.md`](https://github.com/Crocmagnon/reader-hub/blob/main/docs/plans/ecosystem.md), the ecosystem's vision document.

## Working in this repository

- This is a fork of `thataboy/plato`. In each clone, run `gh repo set-default Crocmagnon/reader-kobo`, otherwise `gh pr create` targets upstream (a PR thataboy/plato#2 was opened that way by mistake).
- The Libra Colour and the H₂O can be mounted at the same time, as `KOBOeReader` or `KOBOeReader1`: read `.kobo/version` of the mount point before writing, to know which e-reader it is.
- The main session merges the PRs it opened without asking, never a subagent it spawned: after a passing independent review on the PR's head (later commits that only change `state.md` keep it) and, unless the PR only touches docs or plans, a successful test on the e-reader: `gh pr merge <n> --repo Crocmagnon/reader-kobo --squash --match-head-commit <head sha>`, where `<head sha>` is the reviewed SHA or, when commits came after it, the current head once `git diff --no-renames --name-only <reviewed sha> <head sha>` lists only `state.md`.
- Gabriel does not read this repository's code: a PR is validated by the independent review and a test on the e-reader. The report says exactly what was verified and what was not.
