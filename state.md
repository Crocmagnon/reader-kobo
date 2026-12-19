# Notes de bas de page en fenêtre

Issue : https://github.com/Crocmagnon/reader-kobo/issues/84
Design (approuvé le 2026-12-19) : `docs/plans/2026-12-19-footnote-popup-design.md` — artifact https://claude.ai/artifact/XS6Z7vQNcFPhhHkxUhDP2G
Plan (les cases y sont) : `docs/plans/2026-12-19-footnote-popup-plan.md` — artifact https://claude.ai/artifact/HA3vCzrYgRE3wfRYFh8TLG

Exemple : *Fiers de hache* (John Lang), chapitre « II - Le Jour de Crôm » : appels `epub:type="noteref"` dans `chap2.xhtml`, notes `aside epub:type="footnote"` dans `chap2-2.xhtml`.

**Next step** : Gabriel relit le plan et choisit l'exécution (subagents ou dans cette session) ; puis tâche 1 (extraction de la note dans l'EPUB).

**Decisions** :
- Note en fenêtre en bas de l'écran, défilement par pages ; note en bas de la page même abandonnée (Gabriel, 2026-12-19).
- Boutons physiques agissent sur la fenêtre quand elle est ouverte (Gabriel) ; « suivant » sur la dernière page ferme (ma proposition, dans le design approuvé).
- Masquage limité aux notes de bas de page ; notes de fin et encadrés `note` affichés ; note jamais appelée qui disparaît : Plus tard (design approuvé).

**Blocked** : —

Branche : `feat/footnote-popup` (clone principal, poussée, pas de PR encore).

## En cours

Rien.

## Pour l'utilisateur, non lu

- Plan à relire, et choix de l'exécution : https://claude.ai/artifact/HA3vCzrYgRE3wfRYFh8TLG
