# Rotation : le livre recule en passant du paysage au portrait — terminé

Issue #118, PR https://github.com/Crocmagnon/reader-kobo/pull/123 (squash dans `main`, 2026-12-19). ADR : `docs/decisions/2026-12-19-ancre-de-position-a-la-rotation.md`.

## Étapes

- [x] Diagnostic, test reproducteur `ac322d5`, correctif `9fb8366`, retouche après relecture `5383b14` + `2357053` (2026-12-19).
- [x] Relecture Opus (un défaut corrigé) et re-relecture sur `2357053` : fusionnable.
- [x] Essai sur la Libra Colour par Gabriel : OK (2026-12-19).
- [x] Merge de la PR #123.

**Next step** : aucun sur ce sujet.

**Decisions** : voir l'ADR.

**Blocked** : —

## En cours

Rien.

## Pour l'utilisateur, non lu

- Plus tard (hors périmètre, noté dans l'ADR) : les changements de police, marges, alignement, etc. reculent aussi d'une fraction de page à chaque bascule, même motif que la rotation.
