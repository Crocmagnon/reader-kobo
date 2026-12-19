# Notes de bas de page en fenêtre

Issue : https://github.com/Crocmagnon/reader-kobo/issues/84
Design (approuvé le 2026-12-19) : `docs/plans/2026-12-19-footnote-popup-design.md` — artifact https://claude.ai/artifact/XS6Z7vQNcFPhhHkxUhDP2G
Plan (les cases y sont) : `docs/plans/2026-12-19-footnote-popup-plan.md` — artifact https://claude.ai/artifact/HA3vCzrYgRE3wfRYFh8TLG

Exemple : *Fiers de hache* (John Lang), chapitre « II - Le Jour de Crôm » : appels `epub:type="noteref"` dans `chap2.xhtml`, notes `aside epub:type="footnote"` dans `chap2-2.xhtml`.

**Next step** : exécution par subagents (choix de Gabriel, 2026-12-19). Tâche 1 faite et approuvée (eb32db3..cba0c37, 4 constats mineurs gardés pour la revue finale : helper de test `notes_document` dupliqué, tests dans `chapter_turn_tests`, ordre des attributs non déterministe dans `to_xml`, `is_note` sans test direct). Tâche 2 (masquage CSS) implémentée (7885448), revue : 1 constat important (le test du plan ne prouve pas `.ntb { display: block }`, note dans une section déjà masquée ; ruling : corriger, le Review Focus du spec prime), tour de correction 1/5 fait (70d1560), re-relecture ciblée en cours ; mineurs : `!important` côté livre bat la règle (ajouté au « Plus tard » du design), feuilles utilisateur peuvent réafficher (voulu) ; puis tâches 3, 4, revue finale, essai sur la liseuse.

**Decisions** :
- Note en fenêtre en bas de l'écran, défilement par pages ; note en bas de la page même abandonnée (Gabriel, 2026-12-19).
- Boutons physiques agissent sur la fenêtre quand elle est ouverte (Gabriel) ; « suivant » sur la dernière page ferme (ma proposition, dans le design approuvé).
- Masquage limité aux notes de bas de page ; notes de fin et encadrés `note` affichés ; note jamais appelée qui disparaît : Plus tard (design approuvé).

- Rulings d'exécution : une seule PR brouillon pour toute la branche, ouverte par l'implémenteur de la tâche 1 ; `note_html` rend `None` sans log pour les liens externes ; la fenêtre affiche l'ancêtre-note entier quand l'id est sur un enfant ; tâche 3 expose `pages()` pour le log de la tâche 4 ; le test « note sans texte » de la tâche 3 porte sur la fonction qui compte les mots de la première page.

**Blocked** : —

Branche : `feat/footnote-popup` (clone principal, poussée). PR brouillon : https://github.com/Crocmagnon/reader-kobo/pull/85

## En cours

- Re-relecteur Sonnet de la tâche 2 (7885448..70d1560) : approuvé → tâche 3, BASE 70d1560 ; sinon tour 2 avec l'implémenteur de la tâche 2. S'il n'est plus listé et n'a rien rendu, relancer la re-relecture (`re-review-prompt.md`).

## Pour l'utilisateur, non lu

- Rien de nouveau : implémentation lancée.
