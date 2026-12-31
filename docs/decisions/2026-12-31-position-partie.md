# Une position partie dans une requête n'est plus remplacée

Date: 2026-12-31 · Status: accepted

## Contexte

Une réponse perdue ne dit pas si reader-hub a appliqué les positions envoyées. Remplacer alors
la position en file, avec la base d'avant l'envoi, faisait refuser un retour en arrière : le
serveur ne le reconnaissait pas comme la suite de sa dernière écriture.

## Décision

Comme la X4 Pro : chaque mise à jour est marquée « partie » et l'état enregistré avant l'envoi ;
une position marquée reste en file et la suivante la cite (`prev_write_id`). La marque est
reprise quand la requête n'a rien pu appliquer : connexion qui n'a pas pu s'établir (rien n'a
quitté la liseuse, c'est le cas ordinaire hors ligne) ou jeton refusé (reader-hub répond 401
avant de lire le corps).

## Options écartées

- Garder la marque aussi sans connexion, comme la X4 Pro : hors ligne, chaque synchro allongerait
  la file, et « en attente » compterait des pages déjà dépassées.

## Conséquences

Après un échec ambigu (délai dépassé, réponse coupée), la file peut tenir plusieurs
positions d'un même livre. Si la première n'était jamais arrivée et qu'elle est plus avancée que
la position d'une autre liseuse, la suivante, même en arrière, l'emporte aussi.

Après un retour à la version précédente avec deux positions en file pour un même livre, l'ancien
code remplace la première : après un recul, la dernière page lue peut être perdue au profit de la
seconde (l'écart est celui du recul).
