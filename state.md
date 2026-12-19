# Renovate : épingler les actions GitHub par hash

- [x] Preset `helpers:pinGitHubActionDigestsToSemver` ajouté à `renovate.json` (2026-12-19)
- [x] PR #86, relecture indépendante Opus fusionnable sur 94f5bb1 (2026-12-19)
- [ ] Fusion
- [ ] Renovate ouvre la PR d'épinglage (`uses: …@<sha> # vX.Y.Z`)

**Next step** : fusionner la PR #86 sur l'accord de Gabriel (pas d'essai liseuse possible : config Renovate seule).

**Decisions** :
- `pinGitHubActionDigestsToSemver` plutôt que `pinGitHubActionDigests` : le commentaire garde la version complète (`# v6.0.1`) et non la majeure seule.

**Blocked** : —

Branche : `chore/renovate-pin-actions`, worktree `../reader-kobo-renovate-pin`. PR : https://github.com/Crocmagnon/reader-kobo/pull/86

## En cours

Rien.

## Pour l'utilisateur, non lu

- PR #86 ouverte (preset `helpers:pinGitHubActionDigestsToSemver`), relecture Opus : fusionnable, aucun défaut. Question : fusionner sans essai liseuse (le changement ne touche pas le binaire) ? Validation via le validateur Renovate (npx) refusée par le mode auto : seule la syntaxe JSON est vérifiée.
