# Issue #76 — fichiers du dépôt à l'image de reader-kobo, plus de Plato

Branche `docs/reader-kobo-identity` (clone principal), PR #78 (brouillon) https://github.com/Crocmagnon/reader-kobo/pull/78.

- [x] 2026-12-19 Description et topics du dépôt GitHub mis à jour (`gh repo edit`)
- [x] 2026-12-19 (04b0497) README réécrit en reader-kobo (partie Plato retirée, « Inherited from Plato » court)
- [x] 2026-12-19 (04b0497) `doc/` trié : notes internes d'amont supprimées, docs utilisateur adaptées
- [x] 2026-12-19 (04b0497) `renovate.json` (Cargo, GitHub Actions)
- [ ] Relecture indépendante, PR, fusion (docs seules : pas de test sur liseuse)

**Next step** : attendre la relecture Opus de la PR #78 sur 04b0497, corriger, puis `gh pr ready` et fusionner (docs seules).

**Decisions** (Gabriel, 2026-12-19) : README réécrit ; doc/ trié ; GitHub : description, topics, Renovate (pas de squash seul, pas de modèles PR/issue) ; pas de renommage de Plato dans le code, les scripts ou l'interface.

**Blocked** : rien.

## En cours

- Relecteur Opus indépendant sur PR #78, head 04b0497. Résultat : corriger ce qui est dans le périmètre, re-relire si besoin, fusionner. S'il a disparu sans rapport : relancer (skill `relecture`, brief : objectif de l'issue #76 et périmètre des Decisions).

## Pour l'utilisateur, non lu

- Description GitHub mise : « Kobo e-reader client for reader-hub: Readeck articles, Miniflux entries and BookOrbit books synced offline. A fork of Plato. » ; topics kobo, e-reader, ereader, plato, reader-hub, readeck, miniflux, rust.
- À vérifier : l'app Renovate doit avoir accès à reader-kobo pour que `renovate.json` serve.
