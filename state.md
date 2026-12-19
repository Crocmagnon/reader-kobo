# Notes de bas de page affichées en bas de la page

Issue : https://github.com/Crocmagnon/reader-kobo/issues/84 (créée le 2026-12-19, décrit la version en fenêtre ; Gabriel préfère la note en bas de page).

Exemple : *Fiers de hache* (John Lang), chapitre « II - Le Jour de Crôm » : appels `epub:type="noteref"` dans `chap2.xhtml`, notes `aside epub:type="footnote"` dans `chap2-2.xhtml` (autre fichier du spine).

## Étapes

- [x] Choix de l'approche : fenêtre en bas de l'écran, défilement par pages (2026-12-19)
- [ ] Design `docs/plans/2026-12-19-footnote-popup-design.md` : écrit, relu « constructeur » (70f4be2), en attente d'approbation de Gabriel
- [ ] Plan, implémentation, revue, test sur la liseuse

**Next step** : approbation du design par Gabriel, puis plan (`superpowers:writing-plans`) dans `docs/plans/2026-12-19-footnote-popup-plan.md`.

**Decisions** : note en fenêtre (popup), défilable pour les longues notes ; la note en bas de la page même est abandonnée (Gabriel, 2026-12-19). Fenêtre en bas de l'écran, défilement par pages (Gabriel, 2026-12-19). Boutons physiques : agissent sur la fenêtre quand elle est affichée (Gabriel) ; « suivant » sur la dernière page ferme la fenêtre (ma proposition, dans le design).

**Blocked** : —

Branche : `feat/footnote-popup` (clone principal, poussée). Artifact du design : https://claude.ai/artifact/XS6Z7vQNcFPhhHkxUhDP2G

## En cours

Rien.

## Pour l'utilisateur, non lu

- Design à approuver : https://claude.ai/artifact/XS6Z7vQNcFPhhHkxUhDP2G
- Choix faits sans lui, dans le design : seules les notes de bas de page sont masquées dans le flux (notes de fin et encadrés `note` restent) ; un fichier fait seulement de notes donnerait une page blanche (Plus tard) ; surlignages/signets posés dans une note de bas de page deviennent invisibles, rien n'est effacé (accepté, à confirmer) ; « suivant » sur la dernière page ferme la fenêtre.
