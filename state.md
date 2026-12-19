# Renovate : épingler les actions GitHub par hash

- [x] Preset `helpers:pinGitHubActionDigestsToSemver` ajouté à `renovate.json` (2026-12-19)
- [x] PR #86, relecture indépendante Opus fusionnable sur 94f5bb1 (2026-12-19)
- [x] Fusion (accord de Gabriel, CI contournée, 2026-12-19)
- [ ] Renovate ouvre la PR d'épinglage (`uses: …@<sha> # vX.Y.Z`)

**Next step** : attendre la PR « Pin Dependencies » de Renovate (prochain créneau mensuel, ou case du Dependency Dashboard).

**Decisions** :
- `pinGitHubActionDigestsToSemver` plutôt que `pinGitHubActionDigests` : le commentaire garde la version complète (`# v6.0.1`) et non la majeure seule.

**Blocked** : —

Branche : `chore/renovate-pin-actions`, worktree `../reader-kobo-renovate-pin`. PR : https://github.com/Crocmagnon/reader-kobo/pull/86

## En cours

Rien.

## Pour l'utilisateur, non lu

- Rien. Validation via le validateur Renovate (npx) refusée par le mode auto : seule la syntaxe JSON est vérifiée.
