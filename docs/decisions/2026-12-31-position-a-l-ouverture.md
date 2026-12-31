# Ouvrir un livre demande sa position à reader-hub

Date: 2026-12-31 · Status: accepted

## Contexte

La position d'une autre liseuse n'arrivait au réveil que livre ouvert. Réveillé sur la
bibliothèque, un livre ouvert juste après ne posait aucune question, même pendant une synchro
si elle était automatique (issue #280).

## Décision

- Ouvrir un livre de reader-hub lance la synchro légère du réveil, avec les mêmes limites
  (Wi-Fi « Éteint », pause). L'ouverture n'attend pas le réseau.
- Une synchro en cours sert : la question vient dès que la position est connue, même d'une synchro
  automatique, et pendant les téléchargements. Une synchro automatique lancée livre déjà ouvert
  reste muette.
- Pas de requête si la dernière synchro, réussie, date d'une minute ou moins (règle commune avec la
  X4 Pro) : la question porte alors sur la position que cette synchro a laissée en attente, s'il y
  en a une.

Pendant une passe, le worker ne lit pas ses commandes. L'état partagé avec l'interface porte donc,
avec le livre ouvert, les positions reçues pour les autres : le livre ouvert ensuite est interrogé
aussitôt, puis laissé tel quel jusqu'à la fin de la passe, comme un livre ouvert à la réponse.

## Options écartées

- Attendre la fin de la passe pour proposer : la question arriverait après les téléchargements,
  alors que la lecture a repris.
- Lire les commandes entre deux téléchargements : un seul gros fichier retarderait la question
  d'autant.
- Se fier à l'horloge monotone pour la minute : elle s'arrête pendant la veille.

## Conséquences

Hors ligne et hors de portée, ouvrir un livre allume le Wi-Fi là où le mode le permet, puis met les
synchros automatiques en pause après l'échec, comme le fait déjà sa fermeture.
