# Rotation : le livre recule en passant du paysage au portrait

Issue : https://github.com/Crocmagnon/reader-kobo/issues/118 (« alternating between landscape and portrait goes back in the book instead of staying on the same page »). Pas encore commencée.

## Étapes

- [ ] Branche depuis `main` à jour (`git fetch`, puis `git switch -c fix/rotation-position` avec `git branch --show-current` dans le même appel).
- [ ] Diagnostic par un sous-agent Opus (skill `superpowers:systematic-debugging`) : où la position de lecture est recalculée à la rotation (`might_rotate`, relayout du document, `Location` gardée), et pourquoi elle recule à chaque aller-retour.
- [ ] Test reproducteur qui échoue pour la bonne raison, puis correctif (implémenteur Sonnet), puis relecture Opus indépendante (skill `relecture`).
- [ ] Build, copie sur la Libra Colour (lire `.kobo/version` du point de montage avant d'écrire), essai par Gabriel : plusieurs allers-retours paysage-portrait, la page doit rester la même.
- [ ] Merge selon `CLAUDE.md`.

**Next step** : créer la branche, puis lancer le diagnostic.

**Decisions** : —

**Blocked** : —

## En cours

Rien.

## Pour l'utilisateur, non lu

- Notes de bas de page en fenêtre (#84) : PR #85 fusionnée le 2026-12-19 (dc2e503), après relecture Opus et essais sur la Libra Colour. Issue `à tester` #122 pour l'alignement des marges sur le H₂O.
- Ménage fait le 2026-12-19 : artifacts du design et du plan supprimés, branche `feat/footnote-popup` supprimée (la distante l'était déjà). Reste, accordé par Gabriel avant tout /clear (le redemander en une ligne après) : sur la Libra Colour, débranchée au moment du ménage, retirer la bibliothèque « Local » du `Settings.toml` (sauvegarde : `.adds/reader-kobo/Settings.toml.avant-test-notes` ; `selected-library` était passé à 1, à remettre à 0) et le livre `books/test-notes-84.epub`. Lire `.kobo/version` avant d'écrire.
- Plus tard, notés pendant les notes en fenêtre (dans le design et le plan) : saut d'environ 10 px du texte entre la page 0 et les suivantes d'une note longue ; marge de 8 mm choisie explicitement dans le menu (décalage sur le H₂O) ; fond non blanc en CSS dans une note ; plusieurs images ou `<svg>` dans une note.
