# Dépendances de reader-kobo : quoi garder, retirer ou remplacer (issue #320)

Base : e205d34b (tête de la PR #324). Analyse du 2027-01-01. Rien n'a été poussé.

## Comment les chiffres ont été obtenus

- **Mesuré** : le fichier `plato` de la liseuse, construit par `mise run build`, strippé comme dans `dist/`. Chaque essai est une compilation ARM complète, appliquée par-dessus les précédentes ; le gain donné est l'écart avec l'étape d'avant. Précision : une ou deux dizaines de Ko, car la taille du fichier avance par paliers (LazyLock « coûte » 33 Ko, rustc-hash en « gagne » 16 : c'est du même ordre que le bruit).
- **Poids par dépendance** (tableau, point 3) : carte de l'éditeur de liens, qui attribue chaque octet à sa crate. Le code générique est compilé dans l'application : il est compté à part (« + générique »), d'après le nom des symboles. C'est un ordre de grandeur, pas le gain d'un retrait.
- **Crates** : `cargo tree` pour la cible de la liseuse, dépendances normales ; le compte inclut `plato` et `plato-core`, et les macros de compilation.
- **Maintenance** : pages GitHub (archivé, dernier commit), crates.io (versions) et base RustSec du 2027-01-01, passée avec `cargo audit`.
- Les dix essais sont gardés en patchs dans `/home/gaugendre/.cache/claude-tmp/claude-1000/s/167363145908/scratchpad/deps320/essais/`. Ce sont des essais, pas du code relu.

## 1. Liste classée par intérêt

### À faire

| # | Quoi | Gain mesuré sur le binaire | Crates | Coût | Risque |
|---|---|---|---|---|---|
| 1 | **Remplacer bincode et kl-hyphenate** (abandonné / à l'arrêt) par postcard et hypher | **+1 130 Ko** dans le binaire, mais **−6,7 Mo** de fichiers de césure : −5,6 Mo installés | −2 | moyen | moyen |
| 2 | **Remplacer reqwest par ureq** (client HTTP) | **−926 Ko** | **−50** | moyen | moyen |
| 3 | **Remplacer zstd par flate2**, déjà présent (compression du cache) | **−770 Ko** (dont 188 par la seule réduction des fonctions) | −3 | faible | faible |
| 4 | **Remplacer chrono par jiff** (chrono est abandonné) | +152 Ko | 0 | moyen | moyen |
| 5 | **Réduire les fonctions de regex** | **−238 Ko** | 0 | une ligne | faible |
| 6 | **Remplacer fxhash par rustc-hash** (abandonné) | −16 Ko | 0 | faible, mécanique | faible |
| 7 | **Remplacer xi-unicode par unicode-linebreak** (projet arrêté) | −49 Ko | 0 | trois lignes | faible |
| 8 | **Retirer lazy_static** (archivé), pour `LazyLock` de la bibliothèque standard | +33 Ko (bruit compris) | −1 | faible, mécanique | très faible |
| 9 | **Retirer globset et byteorder**, et les fonctions inutiles de uuid, chrono et flate2 | −49 Ko en tout | −3 | faible | très faible |

**1. bincode + kl-hyphenate → postcard + hypher. Faire.**
Les deux vont ensemble : kl-hyphenate tire bincode, et les 78 fichiers de `hyphenation-patterns/` sont au format bincode.
- *Césure* : hypher (équipe de Typst, dernière version 2026-09, aucune dépendance) contient ses motifs dans le programme. Aujourd'hui, la première césure charge tous les dictionnaires en mémoire, quelle que soit la langue du livre ; ce chargement disparaît.
- *Même résultat en français* : comparé sur les mots distincts de quatre livres du domaine public (français, anglais, allemand, espagnol), aucun écart avec les motifs français, espagnols et italiens, à condition de garder les bornes actuelles du français (2 lettres avant, 3 après ; hypher met 2 et 2 par défaut). Anglais américain : 33 mots sur 7 523 dans le livre anglais. Allemand : 154 sur 7 716 dans le livre allemand.
- *Ce qui se perd* : l'anglais britannique est coupé comme l'américain ; plus de césure pour le roumain, le gallois, l'irlandais, le letton, le basque, l'occitan, l'espéranto, l'indonésien, le macédonien, le grec ancien et une douzaine d'autres ; l'essai ne garde pas le réglage par fichier `.bounds` décrit dans le README. Dans les 87 EPUB locaux, d'après la langue qu'ils déclarent : 59 en français, 27 en anglais (un seul en anglais britannique) et un déclaré en aragonais (`an`).
- *Cache des EPUB* : il se recalcule, ce n'est pas une donnée à garder. Preuves dans le code : un fichier illisible est supprimé et la mise en page refaite (`cache.rs`, `read`) ; la clé contient la version de reader-kobo, donc chaque nouvelle version ignore déjà l'ancien cache ; le marqueur `INVALIDATE_LAYOUT_CACHE` efface tout le dossier. Le petit fichier `.recent` (derniers réglages utilisés) est réécrit à la main, en 20 lignes, au même format que bincode.
- *Vitesse* (PC, chapitre de 43 pages) : lecture 3,0 ms avant et après ; écriture 3,3 → 3,0 ms ; fichier 4 % plus petit.
- *À essayer* : ouvrir un livre français justifié, vérifier les coupures, changer la taille, fermer et rouvrir.

Remplaçants comparés pour bincode :

| | État | Verdict |
|---|---|---|
| **postcard** 1.2.0 | version du 2026-12-29, 66 M téléchargements en 90 jours | **retenu** : se branche sur le code existant, essayé, binaire −8 Ko |
| bitcode 0.6.9 | version du 2025-12 | non essayé ; je n'ai pas vérifié qu'il permet de lire seulement le début d'un fichier, ce que le cache fait pour compter les pages |
| wincode 0.6.3 | version du 2026-10 | ne dépend pas de serde : il faudrait annoter tous les types du cache |
| rkyv 0.8 | actif, mais six avis RustSec | trop lourd pour ce besoin |
| bincode-next 3.2, oxicode 0.2 | reprises jeunes (71 et 21 étoiles) | pas éprouvés |

Pour kl-hyphenate : `hyphenation` 0.8.4 date de 2021 et dépend elle-même de bincode 1.3 ; hypher est le seul remplaçant maintenu trouvé.

**2. reqwest → ureq. Faire, dans sa propre PR.**
reqwest embarque un moteur asynchrone (tokio, hyper, tower, ICU…) pour quelques requêtes simples. ureq (actif, version du 2026-12-26, 122 M téléchargements en 90 jours) garde la même cryptographie (rustls, ring, mêmes autorités). Les 280 tests de synchro et de mise à jour passent, et une vraie connexion HTTPS aussi ; un certificat auto-signé est refusé.
- *Piège trouvé* : avec l'essai tel quel, un nom de serveur introuvable n'est plus reconnu comme « pas de réseau ». À corriger, avec un test : aucun test actuel ne le voit.
- *En plus* : `url` 2.5.8, signalée par RustSec (voir point 2), disparaît.
- *À essayer* : une synchro normale, une synchro Wi-Fi coupé, une mise à jour complète de l'application.

**3. zstd → flate2. Faire, avec le point 1** (le format du cache change déjà).
zstd est maintenu ; il ne sert qu'au cache et pèse 782 Ko de code C. Coût : fichiers de cache environ 25 % plus gros (plafond inchangé : 512 Mo) et, sur PC, 0,5 ms de plus à la lecture et 0,9 ms à l'écriture pour 43 pages. L'écart sur la liseuse n'est pas mesuré. *À essayer* : rouvrir un gros livre, l'ouverture ne doit pas paraître plus lente. Si c'est le cas, garder zstd avec les fonctions réduites (−188 Ko, une ligne).

**4. chrono → jiff. Faire, mais sans urgence** : aucun défaut connu, et c'est le seul changement qui alourdit sans contrepartie en taille.
jiff est recommandé par les auteurs de chrono eux-mêmes ; actif (version du 2026-12-31, 210 M téléchargements en 90 jours). Une trentaine d'endroits à changer. Les dates enregistrées gardent leur format.
- *Piège trouvé* : sans sa fonction `tzdb-zoneinfo`, jiff donne l'heure UTC si la variable `TZ` vaut `Europe/Paris`, là où chrono donne la bonne heure. Avec elle, mêmes heures que chrono dans les quatre cas essayés ; le chiffre ci-dessus la compte.
- `time`, l'autre remplaçant cité par RustSec, n'a pas été essayé.
- *À essayer* : l'heure affichée, la date de l'écran de veille, le réveil programmé pour l'extinction automatique.

**5. regex. Faire.** Garder `std`, `perf`, `unicode-case`, `unicode-perl`. Les tables retirées (scripts, catégories, âges Unicode) ne servent que si l'on tape `\p{…}` dans une recherche, qui serait alors refusée. Rien à essayer sur la liseuse.

**6. fxhash → rustc-hash. Faire.** C'est le remplaçant désigné par RustSec, avec les mêmes noms de types ; 26 fichiers, remplacement mécanique.

**7. xi-unicode → unicode-linebreak. Faire.** Il décide où une ligne peut être coupée. Sur les quatre livres (675 000 coupures possibles), aucun écart. Réserve : unicode-linebreak n'a pas eu de version depuis juillet 2023, sans annonce d'abandon. `icu_segmenter` (consortium Unicode, actif) donne 6 écarts sur le même texte et tire plus de crates ; son poids n'a pas été mesuré.

**8 et 9. Faire, en une PR de ménage** avec les points 5 et 6. globset ne sert qu'à reconnaître quatre extensions de fichier, byteorder à lire quelques nombres dans un dictionnaire.

Découpage proposé : (a) ménage : 5, 6, 8, 9 ; (b) cache et césure : 1, 3 ; (c) ureq ; (d) jiff ; (e) coupure des lignes : 7.

### À toi de choisir

**Le texte dans les images SVG : −1 569 Ko et −12 crates s'il est retiré.** C'est le plus gros gain possible. Mais un schéma SVG contenant du texte s'afficherait sans ce texte. Dans les 87 EPUB de ta bibliothèque présents sur ce poste (`pCloudSync/Lecture`), aucun ne contient d'image SVG avec du texte. Les articles du web envoyés par reader-hub n'ont pas été regardés, et les schémas techniques y sont plus probables. **Ma recommandation : ne pas faire**, pour ne pas risquer un schéma muet.

### À ne pas faire

- **Remplacer ring par aws-lc-rs** (cryptographie) : +590 Ko. À surveiller : rustls déclare ring déprécié depuis la 0.23.48 (pas d'algorithmes post-quantiques). Le projet est en 0.23.46 ; passer à 0.23.48 ou plus fera apparaître cet avertissement, que le lint du dépôt traite comme une erreur. ring lui-même est actif.
- **entities, septem, paragraph-breaker, levenshtein** : peu ou pas de versions récentes, mais ni abandon annoncé ni avis. Petits, stables, sans dépendance. Gain minime.
- **walkdir, uuid, rand_core, rand_xoshiro, thiserror, downcast-rs, signal-hook, qrcode, nix, percent-encoding** : maintenus et petits ; les récrire n'apporterait rien.

### Hors dépendances, en passant

Le profil `release-lto`, déjà écrit dans `Cargo.toml` mais inutilisé, donne à lui seul 13,60 Mo au lieu de 16,47 (−2,87 Mo, mesuré, non essayé sur la liseuse).

## 2. Projets abandonnés

### Dépendances directes

| Projet | Preuve | Lien |
|---|---|---|
| bincode 1.3.3 | avis « unmaintained » du 2025-12-16 ; dépôt GitHub archivé | https://rustsec.org/advisories/RUSTSEC-2025-0141 |
| chrono 0.4.46 | avis « unmaintained » du 2026-09-14 ; le README se dit « deprecated and no longer maintained » | https://rustsec.org/advisories/RUSTSEC-2026-0543 |
| fxhash 0.2.1 | avis « unmaintained » du 2025-09-05 ; dernière version en 2017 | https://rustsec.org/advisories/RUSTSEC-2025-0057 |
| lazy_static 1.5.1 | dépôt archivé ; le README (2026-09-16) renvoie à `LazyLock`, plus de mises à jour hors pannes et sécurité | https://github.com/rust-lang-nursery/lazy-static.rs |
| xi-unicode 0.3.0 | le README de xi-editor dit le projet « currently discontinued » ; corrections encore acceptées | https://github.com/xi-editor/xi-editor |

### Dépendances transitives

| Projet | Tiré par | Preuve | Que faire |
|---|---|---|---|
| bincode | kl-hyphenate | ci-dessus | disparaît avec hypher |
| xmlwriter 0.1.0 | resvg (par usvg, pour le texte) | dépôt archivé, dernier commit 2023-10-25 : https://github.com/RazrFalcon/xmlwriter | rien : c'est à resvg de le remplacer |
| cfg-if 1.0.5 | nix, sha2, ring, flate2… | dépôt archivé, README du 2026-09-16 : remplacé par une macro standard : https://github.com/rust-lang/cfg-if | rien |

`svgtypes` (par resvg) a un dépôt archivé, mais il a seulement déménagé dans celui de resvg : pas abandonné.

### Longue absence de version, sans annonce d'abandon

kl-hyphenate (2020), atlatl (2018, tiré par kl-hyphenate), paragraph-breaker (2021), septem (version de 2021, commit d'octobre 2026), levenshtein (2021, tests seulement), entities (2023). Parmi les transitives : unicode-vo, pico-args, strict-num, simplecss (resvg), fnv, quick-error, subtle, untrusted, adler2, byteorder-lite.

### Alertes qui ne sont pas des abandons

- `url` 2.5.8 (tirée par reqwest) : plantage possible sur une adresse piégée, https://rustsec.org/advisories/RUSTSEC-2026-0592, corrigé en 2.5.9. Je n'ai trouvé aucun appel à la fonction en cause dans reqwest, tower-http ni hyper-util : l'application ne semble pas exposée. `cargo update -p url` suffit en attendant ureq.
- `pin-project-lite` 0.2.17 (tirée par reqwest et tokio) : version retirée de crates.io ; la 0.2.19 existe.

## 3. Toutes les dépendances directes

Poids en Ko (milliers d'octets) : la crate et celles qu'elle est seule à tirer, puis le code générique attribué à ces crates dans l'application. « Seule » compte la crate elle-même.

| Dépendance | À quoi elle sert | Poids (+ générique) | Crates tirées seule | État | Verdict |
|---|---|---|---|---|---|
| resvg | dessiner les images SVG et les icônes | 3 101 (+1) | 34 | actif (2026-12) | garder ; texte au choix |
| reqwest | synchro et mises à jour par HTTP | 1 471 (+11) | 56 | actif (2026-12) | **remplacer par ureq** |
| zstd | compresser le cache des EPUB | 782 (+5) | 3 | actif (2026-12) | **remplacer par flate2** |
| rustls | connexions chiffrées | 545, partagé avec reqwest | 0 | actif (2026-12) | garder |
| image | décoder JPEG, PNG, GIF, WebP | 356 (+48) | 3 | actif (2026-03) | garder |
| toml | lire et écrire les réglages | 134 (+248) | 6 | actif (2026-11) | garder |
| chrono | heure, dates, réveil | 91 (+49) | 2 | **abandonné** | **remplacer par jiff** |
| unicode-normalization | recherche sans accents | 119 (+2) | 1 | actif (2026-10) | garder |
| zip | ouvrir les EPUB et les mises à jour | 46 (+58) | 3 | actif (2026-12) | garder |
| entities | traduire `&eacute;` et les autres | 86 | 1 | pas de version depuis 2023 | garder |
| png | captures d'écran, motif de tramage | 62, partagé avec image et resvg | 0 | actif (2026-02) | garder |
| walkdir | parcourir les dossiers | 53 (+1) | 2 | actif (2026-12) | garder |
| globset | reconnaître quatre extensions | 43 (+1) | 2 | actif (2026-11) | **retirer** |
| anyhow | messages d'erreur | 5 (+35) | 1 | actif (2027-01) | garder |
| qrcode | afficher un QR code | 32 | 1 | actif (2026-11) | garder |
| xi-unicode | où couper une ligne | 31 | 1 | **projet arrêté** | **remplacer par unicode-linebreak** |
| kl-hyphenate | césure | 15 (+3), plus 6,7 Mo de fichiers | 4 | pas de version depuis 2020, tire bincode | **remplacer par hypher** |
| signal-hook | recevoir un signal (SIGUSR1) | 14 (+3) | 3 | actif (2026-12) | garder |
| sha2 | vérifier les fichiers téléchargés | 10 (+1) | 7 | actif (2026-11) | garder |
| regex | recherche dans les livres, titres, liens | 7 (+2), et 1 119 dans ses trois moteurs, partagés avec globset | 1 | actif (2026-11) | garder, **réduire** |
| nix | écran, horloge, espace disque | 7 | 1 | actif (2026-11) | garder |
| paragraph-breaker | répartir les mots sur les lignes | (+6) | 1 | pas de version depuis 2021 | garder |
| downcast-rs | reconnaître le type d'une vue | (+5) | 1 | actif (2026-12) | garder |
| percent-encoding | décoder les `%20` des liens | 4, partagé | 0 | actif (2025-08) | garder |
| septem | chiffres romains | 3 | 1 | version de 2021, commit en 2026 | garder |
| bincode | format du cache | 2 (+31) | 0 | **abandonné** | **remplacer par postcard** |
| flate2 | dictionnaires compressés | 2 (+3), partagé | 0 | actif (2026-12) | garder |
| uuid | identifiants des envois | 2 | 1 | actif (2026-12) | garder, fonction `serde` inutile |
| rand_core, rand_xoshiro | page au hasard, image de veille | < 1 | 1 (xoshiro) | actifs (2026-09, 2026-11) | garder |
| serde, serde_json | lire et écrire les données | 22 (+343) | 0 | actifs (2026-12) | garder |
| fxhash | tables en mémoire | non isolable | 1 | **abandonné** | **remplacer par rustc-hash** |
| lazy_static | valeurs calculées une fois | non isolable | 1 | **archivé** | **retirer** |
| webpki-roots | autorités de certification | données comptées dans l'application | 1 | actif (2026-11) | garder |
| indexmap | liste des livres, dans l'ordre | (+11), partagé | 0 | actif (2026-12) | garder |
| thiserror | erreurs des polices | 0 mesurable | 2 (compilation) | actif (2027-01) | garder |
| bitflags, libc | constantes et appels système | 0 mesurable, partagés | 0 | actifs (2026-12) | garder |
| byteorder | lire des nombres dans les dictionnaires | 0 mesurable | 0 (fxhash la tire aussi) | actif (2026-12) | **retirer** |
| levenshtein | tests seulement | 0 | tests | pas de version depuis 2021 | garder |
| sdl2 | émulateur seulement | 0 | émulateur | actif (2026-11) | garder |

Les trois `Cargo.toml` ne déclarent aucune dépendance de build. `serde_json` et `zip` servent aussi aux tests de `plato`, `serde_json` à l'émulateur.

Fonctions activées sans servir : zstd (`legacy`, `zdict_builder`, `arrays`), regex (`unicode-age`, `-bool`, `-gencat`, `-script`, `-segment`), uuid (`serde`), chrono (`serde`), globset (`log`), flate2 (`rust_backend`, sans gain à la retirer : `png` l'active aussi). reqwest impose la lecture des certificats du système (environ 36 Ko), que l'application n'utilise pas.

## 4. Totaux

| | Départ | Avec les neuf recommandations | Écart |
|---|---|---|---|
| Binaire `plato` | 16 472 068 o | 15 738 284 o | **−734 Ko (−4,5 %)** |
| Dossier installé (`dist/`) | 30 222 754 o | environ 22,74 Mo | **−7,5 Mo (−25 %)** |
| Archive zip de `dist/` | 13,91 Mo | environ 12,2 Mo | −1,7 Mo |
| Crates dans la liseuse | 210 | 151 | **−59 (−28 %)** |
| `Cargo.lock` (émulateur et tests compris) | 274 | 198 | −76 |

Le binaire et les crates sont mesurés. `dist/` et le zip l'ont été juste avant d'ajouter `tzdb-zoneinfo` (+29 Ko), ajoutés ici par calcul.

## 5. Ce qui n'a pas été vérifié

- **Rien n'a tourné sur une liseuse** : ni vitesse, ni mémoire, ni affichage. Les durées viennent du PC ; seuls leurs rapports comptent.
- **Tests** : avec tous les changements, 825 tests sur 826 passent. Celui qui échoue est « la date est écrite en français » : j'ai mal adapté sa valeur attendue (jiff écrit le décalage `+02`, pas `+02:00`) ; la date affichée est bonne. Les scénarios de bout en bout (`tools/e2e`), le lint et la synchro avec un vrai serveur reader-hub n'ont pas été lancés.
- **Fuseau horaire de la liseuse** : je ne sais pas comment il y est réglé (`/etc/localtime` ou `TZ`).
- **Fichier `.recent`** : même format d'après le code ; aucun fichier écrit par l'ancienne version n'a été relu par la nouvelle.
- **Mémoire gagnée par hypher** : déduite du code, non mesurée.
- **Texte dans les images SVG des articles du web** : non cherché ; seuls les 87 EPUB locaux l'ont été.
- **Suppression des anciens fichiers de césure à la mise à jour** : d'après le code, seuls les fichiers de l'utilisateur sont repris ; non essayé.
- **aws-lc-rs** : compilé pour la liseuse, pas exécuté. **rustls 0.23.48 et l'échec du lint** : déduit, le lint n'a pas été lancé.
- **Dépôts hors GitHub** (constant_time_eq, version-compare) : état non consulté. Les dépendances transitives ont été triées par archivage, date et RustSec, pas lues une par une.
