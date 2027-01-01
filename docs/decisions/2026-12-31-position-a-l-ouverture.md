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
  en a une. La minute se compte depuis la réponse du serveur, pas depuis la fin des
  téléchargements : une position écrite pendant ceux-ci n'est pas dans la réponse.

Pendant une passe, le worker ne lit pas ses commandes. L'état partagé avec l'interface porte donc,
avec le livre ouvert, les positions reçues pour les autres, et tout livre ouvert à un moment de la
passe : celui ouvert sur une position reçue est interrogé aussitôt, et aucun n'est modifié avant la
passe suivante. L'attente du Wi-Fi fait partie de la passe : la requête relancée après elle ne
repart pas d'une liste vide, car la page enregistrée pendant l'attente peut être encore en file
derrière la connexion.

## Options écartées

- Attendre la fin de la passe pour proposer : la question arriverait après les téléchargements,
  alors que la lecture a repris.
- Lire les commandes entre deux téléchargements : un seul gros fichier retarderait la question
  d'autant.
- Se fier à l'horloge monotone pour la minute : elle s'arrête pendant la veille.

## Conséquences

- Un livre ouvert pendant une passe puis refermé n'est pas repositionné par elle, position reçue
  ou non. Sa page part avec l'ancienne base et le serveur arbitre.
- Contrepartie acceptée : cela vaut aussi pour un livre fermé pendant l'attente du Wi-Fi ; la
  position d'une autre liseuse reste en attente jusqu'à la synchro ou l'ouverture suivante.
- Un livre fermé sans répondre à la question puis rouvert pendant les téléchargements de la même
  passe ne revoit la question qu'après eux. Rien n'est perdu.
- Une position reçue mais non proposable (autre version du fichier, nouveau cycle de lecture,
  position illisible) n'est pas demandée à l'ouverture.
- Hors de portée, ouvrir un livre allume le Wi-Fi là où le mode le permet puis, après l'échec, met
  les synchros automatiques en pause dès l'ouverture : le refermer une fois rentré, dans les 4 h,
  ne synchronise pas, et la page reste en file. Une veille ne lève pas cette pause avant ce délai
  (`2026-12-31-pause-des-synchros.md`) ; une synchro à la main, une connexion, un changement de
  mode Wi-Fi ou un redémarrage la lèvent.
