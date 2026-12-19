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
- [x] Lien « Voir l'image » : b3b2ef1 (2026-12-19). Type `FootnoteContent` (`Note` existait déjà), `new` prend `&FootnoteContent` et `&NoteStyle`. Pas de test automatique de `FootnotePopup::new` (il faut un `Context`).
- [x] Relecture Opus de bf8d796^..b3b2ef1 (2026-12-19) : « fusionnable après retouches » (clippy +1 ; marges décalées hors 300 dpi avec la marge par défaut). Tests et reproducteur vérifiés par le relecteur.
- [ ] Retouches de la relecture (clippy, marge hors 300 dpi, log des images `data:`) : implémenteur en cours, puis nouveau SHA au relecteur (agent a12c0d9ebb51d3c3d) par `SendMessage`.
- [ ] Build de b3b2ef1 (tête b92cda7) copié sur la Libra Colour le 2026-12-19 ; essai par Gabriel en attente : livre de test (bibliothèque « Local »), *Fiers de hache*, haut de la fenêtre, g et ç, marges, « Voir l'image » sur la note 4 du livre de test.
- [ ] Mettre à jour le plan (cases, retouches), PR #85 prête (`gh pr ready`), merge selon CLAUDE.md. Issue `à tester` pour ce qui n'aura pas été essayé.
- [ ] Après le merge : proposer de défaire la bibliothèque « Local » sur la liseuse, et de supprimer les artifacts du design et du plan.

**Next step** : retour de Gabriel sur l'essai ; rapport de l'implémenteur des retouches (agent ae3ebe1a849324e82) ; puis `SendMessage` du nouveau SHA au relecteur a12c0d9ebb51d3c3d (range-diff).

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

- Tâche annexe Renovate (2026-12-19) : Gabriel a coché « Create all awaiting schedule PRs » (sdl2 0.38.1, zstd 0.13.6, `Cargo.lock` seul) et m'a confié la suite : PR n°120 et n°121 créées, `Cargo.lock` seul vérifié ; CI suivie en tâche de fond (b2otq9byh) ; verte → fusionner en squash. Disparue sans résultat → relancer `gh pr checks --watch`.
- Implémenteur Sonnet des retouches (agent ae3ebe1a849324e82), dans le clone principal : 3 commits (clippy, marge, log `data:`). DONE : `SendMessage` au relecteur a12c0d9ebb51d3c3d avec le nouveau SHA ; s'il n'est plus listé, nouveau relecteur Opus avec b3b2ef1 et son rapport. Absent sans rapport : regarder les commits après b92cda7, relancer pour ce qui manque.
  - À essayer sur la liseuse (implémenteur) : image seule, texte + image, toucher « Voir l'image », retour à la page.
  - `main` a bougé (fusions Renovate) : rebaser `feat/footnote-popup` sur `origin/main` avant le merge, une fois l'implémenteur fini.

## Pour l'utilisateur, non lu

- Build copié sur la Libra Colour : à éjecter, quitter reader-kobo, relancer depuis NickelMenu, puis essayer : haut de la fenêtre, g et ç, marges, note longue (saut d'environ 10 px au changement de page, connu), « Voir l'image » sur la note 4 du livre de test, image seule, retour au livre.
