# Rotation : le livre recule en passant du paysage au portrait

Issue : https://github.com/Crocmagnon/reader-kobo/issues/118 (« alternating between landscape and portrait goes back in the book instead of staying on the same page »). Branche `fix/rotation-position` (depuis `main` 01a632d), pas encore poussée.

## Étapes

- [x] Branche `fix/rotation-position` depuis `main` à jour (2026-12-19, 01a632d).
- [ ] Diagnostic par un sous-agent Opus (skill `superpowers:systematic-debugging`) : où la position de lecture est recalculée à la rotation (`might_rotate`, relayout du document, `Location` gardée), et pourquoi elle recule à chaque aller-retour.
- [ ] Test reproducteur qui échoue pour la bonne raison, puis correctif (implémenteur Sonnet), puis relecture Opus indépendante (skill `relecture`).
- [ ] Build, copie sur la Libra Colour (lire `.kobo/version` du point de montage avant d'écrire), essai par Gabriel : plusieurs allers-retours paysage-portrait, la page doit rester la même.
- [ ] Merge selon `CLAUDE.md`.

**Next step** : attendre le diagnostic Opus, puis écrire le test reproducteur (implémenteur Sonnet).

**Decisions** : —

**Blocked** : —

## En cours

- Diagnostic par un sous-agent Opus en arrière-plan (lecture seule, aucun commit) : chemin de code de la rotation, cause racine du recul cumulatif, proposition de test reproducteur et de correctif, logs utiles. À son retour : rapporter la cause à Gabriel, puis lancer l'implémenteur Sonnet (test qui échoue, puis correctif). S'il n'est plus listé par `ListAgents` sans avoir rendu compte : le relancer avec la même consigne.

## Pour l'utilisateur, non lu

- Rotation (#118) : branche créée, diagnostic lancé le 2026-12-19, résultat pas encore vu.
