# Notes de bas de page en fenêtre

Issue : https://github.com/Crocmagnon/reader-kobo/issues/84
Design : `docs/plans/2026-12-19-footnote-popup-design.md`, approuvé le 2026-12-19 et complété en bd2f71e (retouches après l'essai, lien « Voir l'image »). Artifact https://claude.ai/artifact/XS6Z7vQNcFPhhHkxUhDP2G, pas republié depuis.
Plan : `docs/plans/2026-12-19-footnote-popup-plan.md`, artifact https://claude.ai/artifact/HA3vCzrYgRE3wfRYFh8TLG. Ses cases ne sont pas cochées et il cite encore `css/footnote.css` : le mettre à jour avant le merge (tâches 1-4 faites, retouches après l'essai).

Exemple : *Fiers de hache* (John Lang), chapitre « II - Le Jour de Crôm ». Les appels `epub:type="noteref"` sont dans `chap2.xhtml`, les notes `aside epub:type="footnote"` dans `chap2-2.xhtml`. Sur la liseuse : `.reader-hub/2ef4364b546e40a235ecd60d2ea7f67c-8018f0ca8c06.epub`. La Libra Colour se monte en `/run/media/gaugendre/KOBOeReader` : lire `.kobo/version` avant d'écrire.

Exécution : subagent-driven (choix de Gabriel, 2026-12-19). Implémenteurs Sonnet, relecteurs et diagnostics Opus. L'espace SDD, git-ignoré, est `.superpowers/sdd/2026-12-19-footnote-popup-plan/` : briefs, rapports, paquets `review-A..B.diff` produits par `scripts/review-package` (dans `~/.claude/plugins/cache/claude-plugins-official/superpowers/7.0.2/skills/subagent-driven-development/`).

Build et essai :
1. `tools/kobo-build.sh` produit `dist/`.
2. Copier `dist/.` dans `/run/media/gaugendre/KOBOeReader/.adds/reader-kobo/` (pas de suppression ; le `Settings.toml` n'est pas dans `dist`), puis `sync`.
3. Gabriel éjecte, quitte reader-kobo et le relance depuis NickelMenu.

## Étapes

- [x] Tâche 1 — extraire le HTML d'une note depuis l'EPUB : eb32db3..cba0c37, relue (2026-12-19).
- [x] Tâche 2 — masquer les notes de bas de page (`css/epub.css`) : cba0c37..70d1560, relue.
- [x] Tâche 3 — vue `FootnotePopup` : 04a7243..9572a9a, relue.
- [x] Tâche 4 — ouvrir la fenêtre au toucher d'un appel : c5a608d..6d637bd, relue.
- [x] Revue finale de la branche sur 6d637bd. Corrections en 1c83f54 : `html.css` gardée, police, taille et graisse du livre, rotation bloquée fenêtre ouverte, `is_note` retiré. Re-relecture Opus « fusionnable » sur 1c83f54.
- [x] Essai sur la Libra Colour de 1c83f54 avec le livre de test (2026-12-19) : le reste marche. À corriger : ligne blanche en haut, texte trop bas avec le bas des g et ç coupé, point en tête de note, marges gauche et droite du livre. Notes avec image : lien « Voir l'image ».
- [x] Point en tête de note : bf8d796 (hook `text` de `to_xml`, `strip_backlink_separator`, 3 tests).
- [x] Ligne blanche, jambages, marges gauche et droite, log de mise en page : b27a6e0 (2026-12-19), pas encore relu.
- [ ] Lien « Voir l'image » : même implémenteur, partie 2, en cours (modifications non commitées dans le clone principal : ne pas y toucher).
- [ ] Relecture Opus indépendante de bf8d796^..HEAD (point, affichage, image), skill `relecture`, SHA. Lui passer les mineurs restants listés sous Décisions.
- [ ] Nouveau build, copie sur la liseuse, nouvel essai par Gabriel : livre de test (bibliothèque « Local »), *Fiers de hache*, haut de la fenêtre, g et ç, marges, « Voir l'image » sur la note 4 du livre de test.
- [ ] Mettre à jour le plan (cases, retouches), PR #85 prête (`gh pr ready`), merge selon CLAUDE.md. Issue `à tester` pour ce qui n'aura pas été essayé.
- [ ] Après le merge : proposer de défaire la bibliothèque « Local » sur la liseuse, et de supprimer les artifacts du design et du plan.

**Next step** : attendre le rapport de l'implémenteur (agent af4542a4b2ca3f179). Ensuite, `review-package` bf8d796^..HEAD et relecteur Opus.

**Decisions** :
- Causes trouvées par le diagnostic Opus (2026-12-19), vérifiées en exécutant du code :
  - la marge haute de `p` (`css/html.css:33`) n'est pas rognée en début de page (`engine.rs:1530`, 51 px) ;
  - le rognage s'arrête au descender métrique et coupe l'encre épaissie par la graisse ;
  - les tests de la fenêtre ne chargeaient jamais `html.css` (chemin relatif).
  Correctif retenu : cadrer la fenêtre sur les lignes d'encre de la pixmap de la page 0. Le moteur n'est pas modifié, sinon le début de chaque chapitre de tous les livres bougerait.
- Notes avec image (Gabriel, 2026-12-19, « le plus facile ») : un lien « Voir l'image » dans la bande du bas ouvre la première image dans la visionneuse plein écran. Sans texte, la fenêtre affiche « Cette note n'a pas de texte. ». L'image en petit dans la fenêtre est écartée : il faudrait que `HtmlDocument` accède à l'archive et borner la taille de l'image (étude Opus). C'est inclus dans cette PR pour ne pas livrer de note inaccessible. Écrit dans le design.
- Marges gauche et droite de la fenêtre : celles du lecteur, texte aligné avec celui du livre (Gabriel).
- Livre de test demandé par Gabriel, copié dans `/mnt/onboard/books/test-notes-84.epub`. Le générateur est dans le scratchpad, qu'un reboot peut vider : `~/.cache/claude-tmp/claude-1000/s/068662263314/scratchpad/make_epub.py`.
  À sa demande, le `Settings.toml` de la Libra Colour a reçu une bibliothèque « Local » (`/mnt/onboard/books`, filesystem) en position 0, et `selected-library` est passé à 1 pour que reader-hub reste choisi au démarrage. Sauvegarde : `.adds/reader-kobo/Settings.toml.avant-test-notes`.
- Bande « n/N » réservée même pour une note d'une page : accepté par Gabriel.
- Fenêtre en bas de l'écran, défilement par pages ; les boutons physiques agissent sur la fenêtre ; « suivant » sur la dernière page ferme (design approuvé).
- Masquage limité aux notes de bas de page ; notes de fin et encadrés `note` restent affichés.
- Rulings d'exécution :
  - une seule PR brouillon (#85) ;
  - `note_html` rend `None` sans log pour les liens externes ;
  - la fenêtre affiche l'ancêtre-note entier quand l'id est porté par un enfant ;
  - log « note sans texte », puis saut, quand `new` rend `None`.
- Mineurs restants, pour la relecture : le test « html.css » de 1c83f54 ne couvre que `note_document`.
- Plus tard :
  - doublon du helper de test `notes_document` ;
  - résolution d'URI copiée trois fois ;
  - fragment `#12` intercepté par la regex DjVu ;
  - tests de la tâche 1 dans `chapter_turn_tests` ;
  - ordre des attributs de `to_xml` ;
  - un appui long sur un bouton tourne la page de la note au relâchement ;
  - plusieurs images dans une note, image en petit dans la fenêtre, `<svg>` écrit dans la note.

**Blocked** : —

Branche : `feat/footnote-popup` (clone principal, poussée). PR brouillon : https://github.com/Crocmagnon/reader-kobo/pull/85

## En cours

- Tâche annexe, PR Renovate (2026-12-19) : 11 mises à jour de `Cargo.lock` et 5 PR d'actions (n°109 à 113) fusionnées ; 15 refusées. CI de `main` sur aed298f suivie en tâche de fond (bs1tj0ium) ; échec → le dire à Gabriel. N°87 « Pin dependencies » : Renovate doit la rebaser ou la fermer ; si elle reste avec un contenu non vide, la fusionner. download-artifact v8 n'est exercé qu'au prochain tag `kobo-*`.
- Implémenteur Sonnet (agent af4542a4b2ca3f179), à partir de 526075d.
  - Partie 1 : rognage sur les lignes d'encre (`ink_rows`, `shown_rows`), avec le test reproducteur donné par le diagnostic ; marges gauche et droite du lecteur ; log de mise en page. Commit « Fenêtre de note : sans ligne blanche, jambages entiers, marges du lecteur (#84) ».
  - Partie 2 : lien « Voir l'image », avec un `Note { html, image }` renvoyé par `note_html`, un événement pour que le lecteur ouvre `ImageViewer`, et la réutilisation d'`open_image_at`. Commit « Fenêtre de note : lien « Voir l'image » (#84) ».
  - Rapport : `.superpowers/sdd/2026-12-19-footnote-popup-plan/after-test-report.md`.
  - Au retour, DONE : relecture. Autre statut : traiter ce qu'il demande.
  - Absent de `ListAgents` sans rapport : regarder les commits faits après 526075d et relancer un implémenteur Sonnet pour ce qui manque, avec le même brief (le design en est la source).
  - `main` a bougé (fusions Renovate) : rebaser `feat/footnote-popup` sur `origin/main` avant le merge, une fois l'implémenteur fini.

## Pour l'utilisateur, non lu

- (Répété à la reprise du 2026-12-19, puis vu par Gabriel ; à retirer au prochain passage.) Le diagnostic a trouvé, en exécutant du code, la cause des défauts d'affichage :
  - la marge haute du premier paragraphe (51 px) restait en haut de la fenêtre et comptait dans sa hauteur, d'où la ligne blanche et le texte trop bas ;
  - la fenêtre coupait l'image du texte au bas théorique de la police, et l'encre épaissie par la graisse dépasse de 1 à 2 pixels.
  La correction cadre la fenêtre sur l'encre réelle, sans toucher au moteur. Un implémenteur la code avec un test qui reproduit les deux défauts, puis les marges gauche et droite, un log des mesures de la fenêtre et le lien « Voir l'image ». Ensuite viendront une relecture, un build et un essai.
