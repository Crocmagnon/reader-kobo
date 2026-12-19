# Notes de bas de page affichées en bas de la page

Issue : https://github.com/Crocmagnon/reader-kobo/issues/84 (créée le 2026-12-19, décrit la version en fenêtre ; Gabriel préfère la note en bas de page).

Exemple : *Fiers de hache* (John Lang), chapitre « II - Le Jour de Crôm » : appels `epub:type="noteref"` dans `chap2.xhtml`, notes `aside epub:type="footnote"` dans `chap2-2.xhtml` (autre fichier du spine).

## Étapes

- [x] Choix de l'approche : fenêtre en bas de l'écran, défilement par pages (2026-12-19)
- [ ] Design `docs/plans/2026-12-19-footnote-popup-design.md` : écrit, relecture « constructeur » en cours, puis approbation de Gabriel
- [ ] Plan, implémentation, revue, test sur la liseuse

**Next step** : intégrer le retour de la relecture « constructeur » au design, poser à Gabriel les questions qui lui reviennent, publier le design en artifact (md2page) pour approbation.

**Decisions** : note en fenêtre (popup), défilable pour les longues notes ; la note en bas de la page même est abandonnée (Gabriel, 2026-12-19). Fenêtre en bas de l'écran, défilement par pages (Gabriel, 2026-12-19). Boutons physiques : agissent sur la fenêtre quand elle est affichée (Gabriel) ; « suivant » sur la dernière page ferme la fenêtre (ma proposition, dans le design).

**Blocked** : —

Branche : `feat/footnote-popup` (clone principal, rien de commité).

## En cours

- Subagent de relecture « constructeur » du design (Opus) : trier ses questions (déjà répondues / mineures à trancher / pour Gabriel). S'il n'est plus listé par ListAgents et n'a rien rendu, le relancer avec le prompt `builder-check-prompt.md` du skill brainstorming.

## Pour l'utilisateur, non lu

- Design en cours d'écriture ; il sera publié en artifact pour approbation.
