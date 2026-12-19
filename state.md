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
- [ ] Tâche 5 — essai sur la Libra Colour (build de 6d637bd copié le 2026-12-19 à 14:53 dans `.adds/reader-kobo/`, essai de Gabriel le 2026-12-19 : OK sur les notes d'une page du chapitre II de *Fiers de hache* ; note de plusieurs pages et rotation non essayées ; à refaire si la revue finale change le code), PR #85 sortie de brouillon, étiquette `à tester`, merge selon CLAUDE.md

**Next step** : au retour du correcteur, `review-package` 6d637bd..HEAD et re-relecture ciblée (Sonnet, `re-review-prompt.md`, les quatre constats, skill `relecture`, SHA) ; puis nouveau build, copie sur la liseuse (lire `.kobo/version`), nouvel essai par Gabriel (italique dans la note de *Chaos sous la montagne*, police du livre) ; puis PR #85 prête, merge selon CLAUDE.md, issue `à tester` pour ce qui n'a pas été essayé.

**Decisions** :
- EPUB de test demandé par Gabriel (2026-12-19) : généré par `~/.cache/claude-tmp/claude-1000/s/068662263314/scratchpad/make_epub.py` (scratchpad, perdu au reboot), notes courte/longue/même fichier/image seule/fin + lien non-note ; emplacement sur la liseuse en cours de vérification (agent Explore a5c64bd5276e403ba), à copier une fois le build corrigé prêt.
- Bande « n/N » réservée même pour une note d'une page (une note juste à la limite passe à deux pages) : accepté par Gabriel (2026-12-19).
- Note en fenêtre en bas de l'écran, défilement par pages ; note en bas de la page même abandonnée (Gabriel, 2026-12-19).
- Boutons physiques agissent sur la fenêtre quand elle est ouverte (Gabriel) ; « suivant » sur la dernière page ferme (ma proposition, dans le design approuvé).
- Masquage limité aux notes de bas de page ; notes de fin et encadrés `note` affichés ; note jamais appelée qui disparaît : Plus tard (design approuvé).
- Rulings d'exécution : tâche 4 logue « note sans texte » quand `note_html` rend une note mais `FootnotePopup::new` rend `None`, puis saute ; une seule PR brouillon (#85) pour toute la branche ; `note_html` rend `None` sans log pour les liens externes ; la fenêtre affiche l'ancêtre-note entier quand l'id est sur un enfant ; tâche 3 expose `pages()` pour le log de la tâche 4 ; le test « note sans texte » de la tâche 3 porte sur la fonction qui compte les mots de la première page ; le constat sur le test de la tâche 2 (imposé par le plan) est corrigé car le Review Focus du spec prime.
- Mineurs reportés à la revue finale : tâche 3 — appui long sur un bouton tourne la page de la note au relâchement ; graisse de police du lecteur non reprise ; tâche 4 — rotation par gyroscope fenêtre ouverte : la fenêtre garde son rect portrait (écriture hors tampon soupçonnée, `set_pixel` sans contrôle en release) ; pas de log quand `new` rend `None` (confié à la tâche 4) ; helper de test `notes_document` dupliqué avec `source_document` (epub/mod.rs) ; tests de la tâche 1 dans le module `chapter_turn_tests` ; ordre des attributs non déterministe dans `to_xml` (FxHashMap) ; `is_note` sans test direct ; `display: block !important` côté livre bat la règle (ajouté au « Plus tard » du design) ; feuilles utilisateur peuvent réafficher les notes (voulu).

**Blocked** : —

Branche : `feat/footnote-popup` (clone principal, poussée). PR brouillon : https://github.com/Crocmagnon/reader-kobo/pull/85

## En cours

- Correcteur Sonnet de la revue finale (agent ab7bbc2bf0f66277a), base 6d637bd (+ commits `state.md`), rapport `.superpowers/sdd/2026-12-19-footnote-popup-plan/final-fix-report.md`. Disparu sans rapport ni commit → relancer avec les quatre constats (rapport de la revue finale : transcription de l'agent a9aa81f6092f7688c dans la session 1f981b9c…).

## Pour l'utilisateur, non lu

- Fin du travail : proposer la suppression des artifacts du design et du plan après le merge.
- Question : une note faite d'une image seule (ou sans texte) devient inaccessible, puisqu'elle est masquée dans le flux et que la fenêtre refuse de s'ouvrir sans texte. Le saut tombe alors sur une page où on ne la voit pas. Avant la PR, l'image se voyait. Le cas est rare, et les images dans les notes sont déjà dans « Plus tard ». Recommandation : l'accepter et l'écrire dans « Plus tard ». Autre option : ne masquer une note que si elle a du texte, ce qui demande plus de travail.
