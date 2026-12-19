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
- [x] Revue finale de toute la branche sur 6d637bd (2026-12-19) : 3 importants + `is_note` corrigés en 1c83f54 (html.css gardée, police/taille/graisse du livre, rotation bloquée fenêtre ouverte), re-relecture Opus « fusionnable » sur 1c83f54. Mineurs restants : possible ligne vide en haut de la fenêtre (marge de `p` dans html.css, à voir à l'essai) ; test du constat 1 ne couvre que `note_document` ; spec l. 68 « seule html.css » oublie `html-user.css` ; plan cite encore `css/footnote.css`. Plus tard : doublon `notes_document`, résolution d'URI copiée 3 fois, `#12` intercepté par la regex DjVu, tests dans `chapter_turn_tests`, ordre des attributs, appui long
- [ ] Tâche 5 — essai sur la Libra Colour (build de 1c83f54 essayé le 2026-12-19 : le reste marche ; à corriger : ligne blanche en haut, texte trop bas avec bas des g/ç coupés, point en tête de note, marges gauche et droite du livre à appliquer ; avant, build de 6d637bd copié à 14:53 dans `.adds/reader-kobo/`, essai de Gabriel le 2026-12-19 : OK sur les notes d'une page du chapitre II de *Fiers de hache* ; note de plusieurs pages et rotation non essayées ; à refaire si la revue finale change le code), PR #85 sortie de brouillon, étiquette `à tester`, merge selon CLAUDE.md

**Next step** : attendre l'implémenteur (affichage puis « Voir l'image »). Causes trouvées par le diagnostic Opus : la marge haute de `p` (html.css) n'est pas rognée en début de page (engine.rs:1530, 51 px) ; le rognage s'arrête au descender métrique et coupe l'encre épaissie par la graisse ; les tests de la fenêtre ne chargeaient jamais html.css (chemin relatif). Faits : correction du point faite en bf8d796 (hook `text` ajouté à `to_xml`, `strip_backlink_separator`, 3 tests, RED montré sur le premier seulement) ; puis notes avec image : lien « Voir l'image » (option b de l'étude, écrite dans le design en bd2f71e) ; plan de l'étude : `note_target` collecte le chemin de la première `img`/`image` (résolu depuis le fichier de la note), `note_html` renvoie aussi `image: Option<String>`, texte de repli « Cette note n'a pas de texte. », lien dessiné dans la bande du bas, toucher → événement sur le bus → le lecteur lit les octets dans l'archive et ouvre `ImageViewer` (enfant direct du lecteur, `app.rs:1364-1383`) ; ensuite relecture indépendante de l'ensemble 1c83f54..HEAD, nouveau build, nouvel essai.

**Decisions** :
- Après l'essai de 1c83f54 (Gabriel, 2026-12-19) : corriger la ligne blanche en haut, le texte trop bas et les descendantes coupées, le point qui suivait le lien de retour ; appliquer les marges gauche et droite du lecteur à la fenêtre. Notes avec image (Gabriel, 2026-12-19) : traiter aussi une note qui a du texte et une image ; au choix, le plus facile : (a) image en petit dans la fenêtre, qui s'ouvre en plein écran comme les images du texte, ou (b) texte ou « Cette note n'a pas de texte. » plus un lien « Voir l'image » vers la visionneuse plein écran. Je l'inclus dans cette PR pour ne pas livrer de note inaccessible.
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

- Implémenteur Sonnet (agent af4542a4b2ca3f179), base 8f35c52+ : partie 1, ligne blanche et jambages (rognage sur les lignes d'encre de la pixmap de la page 0, test reproducteur donné par le diagnostic), marges gauche et droite du lecteur, log de mise en page ; partie 2, lien « Voir l'image ». Rapport : `after-test-report.md`. Au retour : relecture Opus indépendante de bf8d796^..HEAD (point, affichage, image), nouveau build, essai. Disparu sans rapport → le reprendre là où les commits s'arrêtent.

## Pour l'utilisateur, non lu

- Fin du travail : proposer la suppression des artifacts du design et du plan après le merge.
