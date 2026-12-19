# Notes de bas de page en fenêtre

Issue : https://github.com/Crocmagnon/reader-kobo/issues/84
Design (approuvé le 2026-12-19) : `docs/plans/2026-12-19-footnote-popup-design.md` — artifact https://claude.ai/artifact/XS6Z7vQNcFPhhHkxUhDP2G (pas republié depuis l'ajout de deux lignes « Plus tard »)
Plan (cases pas encore cochées) : `docs/plans/2026-12-19-footnote-popup-plan.md` — artifact https://claude.ai/artifact/HA3vCzrYgRE3wfRYFh8TLG

Exemple : *Fiers de hache* (John Lang), chapitre « II - Le Jour de Crôm » : appels `epub:type="noteref"` dans `chap2.xhtml`, notes `aside epub:type="footnote"` dans `chap2-2.xhtml`. Sur la liseuse : `.reader-hub/2ef4364b546e40a235ecd60d2ea7f67c-8018f0ca8c06.epub` (Libra Colour montée en `/run/media/gaugendre/KOBOeReader` ; lire `.kobo/version` avant d'écrire).

Exécution : subagent-driven (choix de Gabriel, 2026-12-19). Implémenteurs Sonnet, relecteurs Opus (re-relectures ciblées Sonnet). Espace SDD git-ignoré : `.superpowers/sdd/2026-12-19-footnote-popup-plan/` (briefs `task-N-brief.md` via `scripts/task-brief`, rapports `task-N-report.md`, paquets `review-A..B.diff` via `scripts/review-package` ; scripts et gabarits dans `~/.claude/plugins/cache/claude-plugins-official/superpowers/7.0.2/skills/subagent-driven-development/`).

## Étapes

- [x] Tâche 1 — extraire le HTML d'une note depuis l'EPUB : eb32db3..cba0c37, revue Opus approuvée (2026-12-19)
- [x] Tâche 2 — masquer les notes de bas de page (`css/epub.css`) : cba0c37..70d1560 ; 1 constat important corrigé au tour 1/5 (70d1560), re-relecture approuvée (2026-12-19) ; mineur : affirmation « dernier `!important` gagne, `style.rs` » dans le « Plus tard » non vérifiée, à passer à la revue finale
- [ ] Tâche 3 — vue `FootnotePopup` : BASE 04a7243, implémenteur Sonnet lancé (voir En cours)
- [ ] Tâche 4 — ouvrir la fenêtre au toucher d'un appel
- [ ] Revue finale de toute la branche (Opus, skill `relecture`, simplicité/DRY ; lui passer la liste des mineurs)
- [ ] Tâche 5 — essai sur la Libra Colour, PR #85 sortie de brouillon, étiquette `à tester`, merge selon CLAUDE.md

**Next step** : attendre le rapport de l'implémenteur de la tâche 3, puis `review-package` 04a7243..HEAD et relecteur de tâche (Opus, gabarit `task-reviewer-prompt.md`).

**Decisions** :
- Note en fenêtre en bas de l'écran, défilement par pages ; note en bas de la page même abandonnée (Gabriel, 2026-12-19).
- Boutons physiques agissent sur la fenêtre quand elle est ouverte (Gabriel) ; « suivant » sur la dernière page ferme (ma proposition, dans le design approuvé).
- Masquage limité aux notes de bas de page ; notes de fin et encadrés `note` affichés ; note jamais appelée qui disparaît : Plus tard (design approuvé).
- Rulings d'exécution : une seule PR brouillon (#85) pour toute la branche ; `note_html` rend `None` sans log pour les liens externes ; la fenêtre affiche l'ancêtre-note entier quand l'id est sur un enfant ; tâche 3 expose `pages()` pour le log de la tâche 4 ; le test « note sans texte » de la tâche 3 porte sur la fonction qui compte les mots de la première page ; le constat sur le test de la tâche 2 (imposé par le plan) est corrigé car le Review Focus du spec prime.
- Mineurs reportés à la revue finale : helper de test `notes_document` dupliqué avec `source_document` (epub/mod.rs) ; tests de la tâche 1 dans le module `chapter_turn_tests` ; ordre des attributs non déterministe dans `to_xml` (FxHashMap) ; `is_note` sans test direct ; `display: block !important` côté livre bat la règle (ajouté au « Plus tard » du design) ; feuilles utilisateur peuvent réafficher les notes (voulu).

**Blocked** : —

Branche : `feat/footnote-popup` (clone principal, poussée). PR brouillon : https://github.com/Crocmagnon/reader-kobo/pull/85

## En cours

- Implémenteur Sonnet de la tâche 3 (agent a9104a8b9d5752ad2, lancé dans la session 1f981b9c…), BASE 04a7243, rapport attendu dans `.superpowers/sdd/2026-12-19-footnote-popup-plan/task-3-report.md`. Au retour : DONE → relecture de tâche ; autre statut → `references/handling-reports.md`. Disparu sans rapport (absent de `ListAgents`, pas de commit après 04a7243) → relancer avec `task-3-brief.md` et les rulings ci-dessus.

## Pour l'utilisateur, non lu

- Fin du travail : proposer la suppression des artifacts du design et du plan après le merge.
