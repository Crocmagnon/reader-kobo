# Dictionnaires français et anglais dans Plato (Kobo)

Carte `liseuses-dictionnaires`. Demande de Gabriel : définir des mots en français et en anglais
avec le dictionnaire de Plato sur la Libra Colour et la H₂O ; `dictionaries/` était vide.

## Décisions (Gabriel)

- Sources : reader.dict *Wiktionnaire (fr)* et *Wiktionary (en)*, version sans étymologie
  (définitions, formes fléchies comprises), et WikDict *fr-en* / *en-fr* (traductions). Toutes
  sous CC BY-SA 4.0, téléchargées à leur source par `tools/install_dictionaries.py`, jamais dans
  le paquet (≈ 180 Mo ; une OTA les garde). FreeDict écarté (8 500 mots, 2018).
- Les dictionnaires arrivent en branchant chaque liseuse une fois ; le correctif de Plato arrive
  par OTA (release). Un téléchargement depuis la liseuse serait une nouvelle fonction.
- Lenteur de la 1re recherche acceptée pour l'instant (carte `liseuses-dictionnaire-prechargement`,
  à valider).
- Implémentation par Sonnet, relue par une session ou un sous-agent indépendant.

## Ce que contient la PR #71 (branche `dictionaries`)

- `crates/core/src/dictionary/indexing.rs` : normalisation de l'index par tri stable, sur place
  (le tri par insertion prenait 200 s sur PC pour 2,1 M d'entrées) ; journal
  « Dictionary index loaded: N entries in X s » et échec du chargement.
- `crates/core/src/view/dictionary/mod.rs` : la langue du livre se compare par sa langue
  principale, sans casse, `fra`/`fre`/`French` → `fr`, `eng`/`English` → `en` (reader-hub donne
  `fra`, `eng`, `en-us`… : 1er essai sans aucun résultat) ; journal quand aucun dictionnaire ne
  correspond ; `<br>`/`<hr>` non fermés fermés avant l'analyseur XML (WikDict ne montrait que
  mot + prononciation).
- `tools/install_dictionaries.py` (+ `tools/tests/`, lancés par le workflow `contrib tests`) :
  télécharge dans `~/.cache/reader-kobo/dictionaries`, copie dans
  `<montage>/.adds/reader-kobo/dictionaries/<nom>/`, écrit sur le PC l'index dictd des WikDict
  (pointant dans leur `.dict` StarDict inchangé : la conversion de Plato n'a lieu qu'au démarrage
  du lanceur et casse sur un nom avec espace), lie chaque dictionnaire à sa langue dans
  `Settings.toml`.
- Doc : `doc/MANUAL.md` (« Dictionary »), `doc/BUILD.md`.

## Mesures

- Libra Colour (`info.log`) : 1re recherche 8,8 s (fr, 2 098 821 entrées), 4,8 s (en,
  1 490 392), 0,5 s / 0,1 s (WikDict) ; ensuite instantané jusqu'au redémarrage de Plato.
- PC (x86_64) : pic mémoire 408 Mo (fr), 298 Mo (en). Sur la liseuse (ARM 32 bits) estimé
  200-250 Mo pour le français, jamais mesuré. Un livre sans langue (101 dans la bibliothèque)
  interroge les 4 dictionnaires et charge les deux gros index.

## Handoff

État au 11/12 soir : PR #71 en brouillon, tête `8f0ba31` (+ ce plan). Relecture indépendante
(chef, `review-kobo71`) de `8f0ba31` : fusionnable sous réserve de l'essai sur la liseuse, aucun
défaut nouveau. Essai Colour réussi (Gabriel) : définitions FR/EN et traductions WikDict
affichées. `info.log` du dernier essai non relu (liseuse débranchée avant). Colour : Plato de test (binaire de la branche, version `dev`) + 4 dictionnaires
installés ; l'ancien binaire 2026.12.3 est sauvegardé dans `~/.cache/reader-kobo/colour-backup-2026.12.3`.
Ressource `kobo-readers` tenue par `kobo-dico` : à reprendre au board.

À faire, dans l'ordre :

1. Faire relire ce plan (commit docs) si le chef le demande.
2. Rebaser sur `main`, passer la PR en `ready`. Fusion : par Gabriel, ou par toi seulement s'il
   te le dit lui-même dans ta session.
3. Release : tag `kobo-2026.12.4` sur le commit fusionné de `main`, pousser le tag (voir
   `doc/BUILD.md`, « Releases ») ; la Colour reviendra de `dev` à une version publiée par l'OTA.
4. H₂O (512 Mo) : la brancher, avec l'accord de Gabriel dans ta session, lancer
   `tools/install_dictionaries.py` (après l'OTA 2026.12.4, sinon sa 1re recherche gèlerait des
   dizaines de minutes), essai, et lire `info.log`. Pas d'outil pour la mémoire : si Plato est tué
   (OOM) ou redémarre à la 1re recherche, c'est la mémoire. Repli : ne lier que le français, ou
   l'index compact de la carte `liseuses-dictionnaire-prechargement`.
5. Rendre la ressource `kobo-readers`, aucun artefact publié à supprimer.

À ne pas refaire : la recherche des sources ; FreeDict ; la conversion StarDict sur la liseuse.

Mineurs connus, non bloquants : les index WikDict, sans ligne `00-database-*`, se lisent en
entier au démarrage de Plato au lieu de la 1re recherche ; 4 synonymes WikDict fr-en en double ;
`sametypesequence` non vérifié ; seuls `br`/`hr` sont fermés (pas `img`).
