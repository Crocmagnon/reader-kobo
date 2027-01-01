# Les dépendances inutiles du FreeType de Plato sont retirées, sans le compiler

Date: 2027-01-01 · Status: accepted

## Contexte

Issue #259 : livrer moins de bibliothèques C. Le FreeType de la version publiée de Plato déclare
(`DT_NEEDED`) zlib, bzip2 et libpng, mais aucun de ses symboles non définis ne vient d'elles : il
porte sa propre copie de zlib (WOFF) et ne lit ni les polices en bzip2 ni les glyphes en PNG.

## Décision (Gabriel, 2027-01-01)

- On garde la bibliothèque de Plato ; `dist.sh` retire les trois dépendances avec
  `patchelf --remove-needed`, et s'arrête si elle appelle une des trois.
- libbz2 et libpng ne sont plus livrées. libz l'est encore : `bin/utils/dictzip` s'en sert pour
  convertir les dictionnaires sur la liseuse.

## Écarté

- Compiler FreeType depuis ses sources à la construction (#296) : des sources à épingler et à
  mettre à jour, une compilation de plus, et un binaire différent de celui qui tourne déjà sur la
  liseuse, pour le même résultat.

## Conséquences

- Le code de FreeType ne change pas : seule sa table dynamique perd trois entrées.
- La méthode `./build.sh slow` compile désormais FreeType sans les trois, faute de quoi `dist.sh`
  la refuserait.
