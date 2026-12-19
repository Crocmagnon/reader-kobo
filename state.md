# Rotation : le livre recule en passant du paysage au portrait — fusionné, release en cours

Issue #118 (fermée), PR https://github.com/Crocmagnon/reader-kobo/pull/123 (squash `d00e374` dans `main`, 2026-12-19). ADR : `docs/decisions/2026-12-19-ancre-de-position-a-la-rotation.md`.

## Étapes

- [x] Diagnostic, test reproducteur `ac322d5`, correctif `9fb8366`, retouche après relecture `5383b14` + `2357053` (2026-12-19).
- [x] Relecture Opus (un défaut corrigé) et re-relecture sur `2357053` : fusionnable.
- [x] Essai sur la Libra Colour par Gabriel : OK (2026-12-19).
- [x] Merge de la PR #123 (`d00e374`), label `à tester` retiré.
- [ ] Release `kobo-2026.12.6` (tag annoté sur `d00e374`, demandée par Gabriel) : workflow `reader-kobo release` run 50502547793 en cours.

**Next step** : vérifier que la release `kobo-2026.12.6` est publiée (non brouillon, Latest, zip + SHA256SUMS).

**Decisions** : voir l'ADR.

**Blocked** : —

## En cours

- Workflow de release run 50502547793 (`gh run watch 50502547793 --repo Crocmagnon/reader-kobo --exit-status`). À la fin : vérifier la release ; en cas d'échec, lire les logs (`gh run view --log-failed`) ; une release ratée est remplacée par la version suivante, jamais éditée.

## Pour l'utilisateur, non lu

- Plus tard (hors périmètre, noté dans l'ADR) : les changements de police, marges, alignement, etc. reculent aussi d'une fraction de page à chaque bascule, même motif que la rotation.
