# Issue #76 — fichiers du dépôt à l'image de reader-kobo, plus de Plato

Branche `docs/reader-kobo-identity` (clone principal), PR pas encore ouverte.

- [x] 2026-12-19 Description et topics du dépôt GitHub mis à jour (`gh repo edit`)
- [ ] README réécrit en reader-kobo (partie Plato retirée, « Inherited from Plato » court)
- [ ] `doc/` trié : notes internes d'amont supprimées, docs utilisateur adaptées
- [ ] `renovate.json` (Cargo, GitHub Actions)
- [ ] Relecture indépendante, PR, fusion (docs seules : pas de test sur liseuse)

**Next step** : attendre le sous-agent Sonnet (README, doc/, renovate), relire son diff, lancer la relecture indépendante (Opus, skill `relecture`), ouvrir la PR « Closes #76 ».

**Decisions** (Gabriel, 2026-12-19) : README réécrit ; doc/ trié ; GitHub : description, topics, Renovate (pas de squash seul, pas de modèles PR/issue) ; pas de renommage de Plato dans le code, les scripts ou l'interface.

**Blocked** : rien.

## En cours

- Sous-agent Sonnet d'implémentation (README, doc/, renovate) sur la branche, commits locaux sans push. Résultat : relire le diff, puis relecture. S'il a disparu sans rapport : relancer avec le même périmètre (voir Decisions).

## Pour l'utilisateur, non lu

- Description GitHub mise : « Kobo e-reader client for reader-hub: Readeck articles, Miniflux entries and BookOrbit books synced offline. A fork of Plato. » ; topics kobo, e-reader, ereader, plato, reader-hub, readeck, miniflux, rust.
- À vérifier : l'app Renovate doit avoir accès à reader-kobo pour que `renovate.json` serve.
