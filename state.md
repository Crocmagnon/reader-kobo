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
- [x] Tâche 4 — ouvrir la fenêtre au toucher d'un appel : c5a608d..6d637bd, relecture Opus approuvée (2026-12-19)
- [ ] Revue finale de toute la branche sur 6d637bd (2026-12-19) : « fusionnable après retouches » — 1) italique/gras/exposant perdus (`footnote.css` remplace `html.css`), 2) police, taille du livre et graisse du lecteur non reprises, 3) rotation gyroscope fenêtre ouverte → écriture hors tampon, 4) `is_note` inutilisé ; vague de corrections (Sonnet) en cours, puis une re-relecture ciblée ; affirmation `!important` du « Plus tard » vérifiée exacte ; reste « plus tard » : doublon `notes_document`, résolution d'URI copiée 3 fois (URI encodée : le saut de repli ne la résout pas, préexistant), fragment numérique `#12` intercepté par la regex DjVu (préexistant), tests dans `chapter_turn_tests`, ordre des attributs, appui long
- [ ] Tâche 5 — essai sur la Libra Colour (build de 1c83f54 copié le 2026-12-19, essai à faire ; avant, build de 6d637bd copié à 14:53 dans `.adds/reader-kobo/`, essai de Gabriel le 2026-12-19 : OK sur les notes d'une page du chapitre II de *Fiers de hache* ; note de plusieurs pages et rotation non essayées ; à refaire si la revue finale change le code), PR #85 sortie de brouillon, étiquette `à tester`, merge selon CLAUDE.md

**Next step** : verdict de la re-relecture Opus de la vague de corrections (6d637bd..1c83f54) ; retour de l'essai de Gabriel sur 1c83f54 (livre de test + italique de *Fiers de hache*) ; décision de Gabriel sur la note faite d'une image seule ; puis PR #85 prête, merge selon CLAUDE.md, issue `à tester` pour ce qui n'a pas été essayé.

**Decisions** :
- EPUB de test demandé par Gabriel (2026-12-19), généré par `~/.cache/claude-tmp/claude-1000/s/068662263314/scratchpad/make_epub.py` (perdu au reboot) et copié dans `/mnt/onboard/books/test-notes-84.epub`. À sa demande, le `Settings.toml` de la Libra Colour a reçu une bibliothèque « Local » (`/mnt/onboard/books`, filesystem) en position 0, et `selected-library` est passé à 1 pour que reader-hub reste sélectionné. Sauvegarde : `Settings.toml.avant-test-notes`. Après l'essai, proposer de revenir en arrière (restaurer la sauvegarde, effacer `books/`).
- Bande « n/N » réservée même pour une note d'une page (une note juste à la limite passe à deux pages) : accepté par Gabriel (2026-12-19).
- Note en fenêtre en bas de l'écran, défilement par pages ; note en bas de la page même abandonnée (Gabriel, 2026-12-19).
- Boutons physiques agissent sur la fenêtre quand elle est ouverte (Gabriel) ; « suivant » sur la dernière page ferme (ma proposition, dans le design approuvé).
- Masquage limité aux notes de bas de page ; notes de fin et encadrés `note` affichés ; note jamais appelée qui disparaît : Plus tard (design approuvé).
- Rulings d'exécution : tâche 4 logue « note sans texte » quand `note_html` rend une note mais `FootnotePopup::new` rend `None`, puis saute ; une seule PR brouillon (#85) pour toute la branche ; `note_html` rend `None` sans log pour les liens externes ; la fenêtre affiche l'ancêtre-note entier quand l'id est sur un enfant ; tâche 3 expose `pages()` pour le log de la tâche 4 ; le test « note sans texte » de la tâche 3 porte sur la fonction qui compte les mots de la première page ; le constat sur le test de la tâche 2 (imposé par le plan) est corrigé car le Review Focus du spec prime.
- Mineurs reportés à la revue finale : tâche 3 — appui long sur un bouton tourne la page de la note au relâchement ; graisse de police du lecteur non reprise ; tâche 4 — rotation par gyroscope fenêtre ouverte : la fenêtre garde son rect portrait (écriture hors tampon soupçonnée, `set_pixel` sans contrôle en release) ; pas de log quand `new` rend `None` (confié à la tâche 4) ; helper de test `notes_document` dupliqué avec `source_document` (epub/mod.rs) ; tests de la tâche 1 dans le module `chapter_turn_tests` ; ordre des attributs non déterministe dans `to_xml` (FxHashMap) ; `is_note` sans test direct ; `display: block !important` côté livre bat la règle (ajouté au « Plus tard » du design) ; feuilles utilisateur peuvent réafficher les notes (voulu).

**Blocked** : —

Branche : `feat/footnote-popup` (clone principal, poussée). PR brouillon : https://github.com/Crocmagnon/reader-kobo/pull/85

## En cours

- Re-relecteur Opus de la vague de corrections de la revue finale (agent a527b7deb282007b4), paquet `review-6d637bd..1c83f54.diff`, rapport du correcteur `final-fix-report.md`. Disparu sans verdict → relancer avec le même paquet et les quatre constats.

## Pour l'utilisateur, non lu

- Fin du travail : proposer la suppression des artifacts du design et du plan après le merge.
- Question : une note faite d'une image seule (Gabriel demande ce qu'elle afficherait). Aujourd'hui : pas de fenêtre, saut vers une page où la note est masquée, donc rien. Options : A) fenêtre « Cette note n'a pas de texte. » (petit, dans cette PR) ; B) A plus « Voir l'image » qui ouvre la visionneuse plein écran existante (PR suivante) ; C) ne pas masquer une note sans texte (le masquage est en CSS, qui ne sait pas voir « sans texte » : il faudrait toucher le moteur). Recommandation : A dans cette PR, B plus tard si un vrai livre en a besoin.
