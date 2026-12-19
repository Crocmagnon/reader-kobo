# Notes de bas de page en fenêtre

Issue : https://github.com/Crocmagnon/reader-kobo/issues/84
Design (approuvé le 2026-12-19) : `docs/plans/2026-12-19-footnote-popup-design.md` — artifact https://claude.ai/artifact/XS6Z7vQNcFPhhHkxUhDP2G (pas republié depuis l'ajout de deux lignes « Plus tard »)
Plan (cases pas encore cochées) : `docs/plans/2026-12-19-footnote-popup-plan.md` — artifact https://claude.ai/artifact/HA3vCzrYgRE3wfRYFh8TLG

Exemple : *Fiers de hache* (John Lang), chapitre « II - Le Jour de Crôm » : appels `epub:type="noteref"` dans `chap2.xhtml`, notes `aside epub:type="footnote"` dans `chap2-2.xhtml`. Sur la liseuse : `.reader-hub/2ef4364b546e40a235ecd60d2ea7f67c-8018f0ca8c06.epub` (Libra Colour montée en `/run/media/gaugendre/KOBOeReader` ; lire `.kobo/version` avant d'écrire).

Exécution : subagent-driven (choix de Gabriel, 2026-12-19). Implémenteurs Sonnet, relecteurs Opus (re-relectures ciblées Sonnet). Espace SDD git-ignoré : `.superpowers/sdd/2026-12-19-footnote-popup-plan/` (briefs `task-N-brief.md` via `scripts/task-brief`, rapports `task-N-report.md`, paquets `review-A..B.diff` via `scripts/review-package` ; scripts et gabarits dans `~/.claude/plugins/cache/claude-plugins-official/superpowers/7.0.2/skills/subagent-driven-development/`).

## Étapes

- [x] Tâche 1 — extraire le HTML d'une note depuis l'EPUB : eb32db3..cba0c37, revue Opus approuvée (2026-12-19)
- [x] Tâche 2 — masquer les notes de bas de page (`css/epub.css`) : cba0c37..70d1560 ; 1 constat important corrigé au tour 1/5 (70d1560), re-relecture approuvée (2026-12-19) ; mineur : affirmation « dernier `!important` gagne, `style.rs` » dans le « Plus tard » non vérifiée, à passer à la revue finale
- [x] Tâche 3 — vue `FootnotePopup` : 04a7243..9572a9a ; 2 importants corrigés au tour 1/5 (hauteur pleine si plusieurs pages, marges du moteur à zéro, bande pour « n/N »), re-relecture approuvée (2026-12-19) ; `new`, rendu et événements non testés hors liseuse
- [ ] Tâche 4 — ouvrir la fenêtre au toucher d'un appel : BASE c5a608d, implémenteur Sonnet lancé
- [ ] Revue finale de toute la branche (Opus, skill `relecture`, simplicité/DRY ; lui passer la liste des mineurs)
- [ ] Tâche 5 — essai sur la Libra Colour, PR #85 sortie de brouillon, étiquette `à tester`, merge selon CLAUDE.md

**Next step** : au retour de l'implémenteur de la tâche 4, `review-package` c5a608d..HEAD et relecteur de tâche Opus (lui faire vérifier la fermeture sur `Event::Close(ViewId::FootnotePopup)` et le routage des boutons) ; approuvé → revue finale de toute la branche.

**Decisions** :
- Bande « n/N » réservée même pour une note d'une page (une note juste à la limite passe à deux pages) : accepté par Gabriel (2026-12-19).
- Note en fenêtre en bas de l'écran, défilement par pages ; note en bas de la page même abandonnée (Gabriel, 2026-12-19).
- Boutons physiques agissent sur la fenêtre quand elle est ouverte (Gabriel) ; « suivant » sur la dernière page ferme (ma proposition, dans le design approuvé).
- Masquage limité aux notes de bas de page ; notes de fin et encadrés `note` affichés ; note jamais appelée qui disparaît : Plus tard (design approuvé).
- Rulings d'exécution : tâche 4 logue « note sans texte » quand `note_html` rend une note mais `FootnotePopup::new` rend `None`, puis saute ; une seule PR brouillon (#85) pour toute la branche ; `note_html` rend `None` sans log pour les liens externes ; la fenêtre affiche l'ancêtre-note entier quand l'id est sur un enfant ; tâche 3 expose `pages()` pour le log de la tâche 4 ; le test « note sans texte » de la tâche 3 porte sur la fonction qui compte les mots de la première page ; le constat sur le test de la tâche 2 (imposé par le plan) est corrigé car le Review Focus du spec prime.
- Mineurs reportés à la revue finale : tâche 3 — appui long sur un bouton tourne la page de la note au relâchement ; graisse de police du lecteur non reprise ; pas de log quand `new` rend `None` (confié à la tâche 4) ; helper de test `notes_document` dupliqué avec `source_document` (epub/mod.rs) ; tests de la tâche 1 dans le module `chapter_turn_tests` ; ordre des attributs non déterministe dans `to_xml` (FxHashMap) ; `is_note` sans test direct ; `display: block !important` côté livre bat la règle (ajouté au « Plus tard » du design) ; feuilles utilisateur peuvent réafficher les notes (voulu).

**Blocked** : —

Branche : `feat/footnote-popup` (clone principal, poussée). PR brouillon : https://github.com/Crocmagnon/reader-kobo/pull/85

## En cours

- Implémenteur Sonnet de la tâche 4 (agent aaa732f534c5f9dc7), BASE c5a608d, rapport `task-4-report.md`. DONE → relecture ; autre statut → `references/handling-reports.md`. Disparu sans rapport ni commit après c5a608d → relancer avec `task-4-brief.md` et les quatre vérifications (fermeture, routage, logs, verrou).

## Pour l'utilisateur, non lu

- Fin du travail : proposer la suppression des artifacts du design et du plan après le merge.
