# Renovate : épingler les actions GitHub par hash

- [x] Preset `helpers:pinGitHubActionDigestsToSemver` ajouté à `renovate.json` (2026-12-19)
- [ ] PR, relecture indépendante, fusion
- [ ] Renovate ouvre la PR d'épinglage (`uses: …@<sha> # vX.Y.Z`)

**Next step** : relecture indépendante de la PR, puis fusion.

**Decisions** :
- `pinGitHubActionDigestsToSemver` plutôt que `pinGitHubActionDigests` : le commentaire garde la version complète (`# v6.0.1`) et non la majeure seule.

**Blocked** : —

Branche : `chore/renovate-pin-actions`, worktree `../reader-kobo-renovate-pin`.

## En cours

Rien.

## Pour l'utilisateur, non lu

- Rien.
