# Dernière collection : un fichier par bibliothèque, écrit au choix

Date: 2026-12-31 · Status: accepted

## Contexte

Le dossier affiché n'était gardé qu'en mémoire. `Settings.toml` n'est écrit qu'à la sortie de
Plato, et la bibliothèque reader-hub n'y figure pas.

## Décision

Comme la X4 Pro : un petit fichier à part, `.current-directory`, à la racine de la bibliothèque,
écrit dès que le dossier change. Il contient le chemin relatif. À l'ouverture, il passe par le
repli de la collection disparue ([repli](2026-12-31-repli-collection.md)).

## Options écartées

- `Settings.toml` : perdu à un arrêt brutal, ou bien il faudrait le réécrire en cours de route.
- Les identifiants reader-hub, comme la X4 Pro : Plato ne connaît que des dossiers, nommés d'après
  les collections.

## Conséquences

Une collection renommée sur reader-hub n'est pas retrouvée. Sans manifeste en cache, tout est
affiché et le choix reste pour le démarrage suivant. Seul un geste du lecteur écrit le fichier, pas
un repli après synchro : une collection vidée puis remplie est retrouvée au redémarrage.
