# Notes de bas de page en fenêtre

Issue : https://github.com/Crocmagnon/reader-kobo/issues/84
Design (approuvé le 2026-12-19) : `docs/plans/2026-12-19-footnote-popup-design.md` — artifact https://claude.ai/artifact/XS6Z7vQNcFPhhHkxUhDP2G (pas republié depuis l'ajout de deux lignes « Plus tard »)
Plan (cases pas encore cochées) : `docs/plans/2026-12-19-footnote-popup-plan.md` — artifact https://claude.ai/artifact/HA3vCzrYgRE3wfRYFh8TLG

Exemple : *Fiers de hache* (John Lang), chapitre « II - Le Jour de Crôm » : appels `epub:type="noteref"` dans `chap2.xhtml`, notes `aside epub:type="footnote"` dans `chap2-2.xhtml`. Sur la liseuse : `.reader-hub/2ef4364b546e40a235ecd60d2ea7f67c-8018f0ca8c06.epub` (Libra Colour montée en `/run/media/gaugendre/KOBOeReader` ; lire `.kobo/version` avant d'écrire).

Exécution : subagent-driven (choix de Gabriel, 2026-12-19). Implémenteurs Sonnet, relecteurs Opus (re-relectures ciblées Sonnet). Espace SDD git-ignoré : `.superpowers/sdd/2026-12-19-footnote-popup-plan/` (briefs `task-N-brief.md` via `scripts/task-brief`, rapports `task-N-report.md`, paquets `review-A..B.diff` via `scripts/review-package` ; scripts et gabarits dans `~/.claude/plugins/cache/claude-plugins-official/superpowers/7.0.2/skills/subagent-driven-development/`).

## Étapes

- [x] Tâche 1 — extraire le HTML d'une note depuis l'EPUB : eb32db3..cba0c37, revue Opus approuvée (2026-12-19)
- [ ] Tâche 2 — masquer les notes de bas de page (`css/epub.css`) : cba0c37..7885448 ; 1 constat important corrigé au tour 1/5 (70d1560) ; re-relecture ciblée terminée, verdict à lire (voir En cours)
- [ ] Tâche 3 — vue `FootnotePopup`
- [ ] Tâche 4 — ouvrir la fenêtre au toucher d'un appel
- [ ] Revue finale de toute la branche (Opus, skill `relecture`, simplicité/DRY ; lui passer la liste des mineurs)
- [ ] Tâche 5 — essai sur la Libra Colour, PR #85 sortie de brouillon, étiquette `à tester`, merge selon CLAUDE.md

**Next step** : lire le verdict de la re-relecture de la tâche 2 ; approuvé → tâche 3 (`task-brief` 3, BASE = HEAD d'alors, implémenteur Sonnet avec les rulings ci-dessous) ; sinon tour 2 en reprenant l'implémenteur de la tâche 2.

**Decisions** :
- Note en fenêtre en bas de l'écran, défilement par pages ; note en bas de la page même abandonnée (Gabriel, 2026-12-19).
- Boutons physiques agissent sur la fenêtre quand elle est ouverte (Gabriel) ; « suivant » sur la dernière page ferme (ma proposition, dans le design approuvé).
- Masquage limité aux notes de bas de page ; notes de fin et encadrés `note` affichés ; note jamais appelée qui disparaît : Plus tard (design approuvé).
- Rulings d'exécution : une seule PR brouillon (#85) pour toute la branche ; `note_html` rend `None` sans log pour les liens externes ; la fenêtre affiche l'ancêtre-note entier quand l'id est sur un enfant ; tâche 3 expose `pages()` pour le log de la tâche 4 ; le test « note sans texte » de la tâche 3 porte sur la fonction qui compte les mots de la première page ; le constat sur le test de la tâche 2 (imposé par le plan) est corrigé car le Review Focus du spec prime.
- Mineurs reportés à la revue finale : helper de test `notes_document` dupliqué avec `source_document` (epub/mod.rs) ; tests de la tâche 1 dans le module `chapter_turn_tests` ; ordre des attributs non déterministe dans `to_xml` (FxHashMap) ; `is_note` sans test direct ; `display: block !important` côté livre bat la règle (ajouté au « Plus tard » du design) ; feuilles utilisateur peuvent réafficher les notes (voulu).

**Blocked** : —

Branche : `feat/footnote-popup` (clone principal, poussée). PR brouillon : https://github.com/Crocmagnon/reader-kobo/pull/85

## En cours

- Re-relecteur Sonnet de la tâche 2 (7885448..70d1560) : terminé juste avant le `/clear`, verdict pas encore lu. Le récupérer avec `ListAgents` puis `SendMessage` (« donne ton verdict »), ou dans sa transcription `~/.claude/projects/-home-gaugendre-Projects-github-com-Crocmagnon-reader-kobo/1f981b9c-ca3b-4dad-8a67-04b37c2f227a/subagents/agent-a8994ea4986a3c99e.jsonl`. Approuvé → tâche 3 ; sinon tour 2 avec l'implémenteur de la tâche 2 (agent aafaf20beff4c5416, commits séparés). Introuvable → relancer la re-relecture avec `re-review-prompt.md` et le paquet `review-7885448..70d1560.diff`.

## Pour l'utilisateur, non lu

- Tâches 1 et 2 faites (extraction de la note, masquage dans le texte) ; le test de la tâche 2 a été corrigé (il échoue bien sans `!important`), sa re-relecture vient de finir ; ensuite la tâche 3 (la fenêtre).
- Ajouté au « Plus tard » du design : un livre qui force l'affichage avec `!important` ferait réapparaître la note.
- Fin du travail : proposer la suppression des artifacts du design et du plan après le merge.
