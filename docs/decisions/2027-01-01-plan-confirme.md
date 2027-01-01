Date: 2027-01-01 · Status: accepted

# Un plan non confirmé par l'interface est défait

## Contexte

Le worker adopte la réponse de reader-hub puis envoie à Plato le plan à appliquer. Un livre
ouvert entre les deux est laissé tel quel : sa position reçue était tenue pour connue, et la
page locale l'écrasait à la fermeture (#310).

## Décision

L'état enregistré garde, pour chaque document d'un plan, son `DocState` d'avant l'adoption
(`unconfirmed`). L'interface répond à chaque plan par les documents qu'elle a sautés : ceux-là
reprennent leur état, les autres sont confirmés. Au démarrage du worker, ce qui n'est pas
confirmé est défait.

## Options écartées

- Garder l'ancien état en mémoire seulement : un arrêt de Plato entre la réponse et celle de
  l'interface laissait l'état adopté sur disque, et la position reçue était perdue.
- N'enregistrer l'adoption qu'après la réponse de l'interface : les mises à jour acquittées par
  reader-hub repartiraient, et le worker peut enchaîner une autre passe avant de la lire.
- Reporter la partie sautée à la fermeture du livre, côté interface : elle passerait par-dessus
  les pages tournées entre-temps, au lieu de laisser le serveur arbitrer.

## Conséquences

- La position reçue est replanifiée à la synchro suivante. Une page tournée avant part avec
  l'ancienne base : reader-hub garde la plus avancée.
- Si Plato s'arrête après avoir appliqué un plan mais avant que le worker ne l'ait su, la
  position ou le statut reçus sont renvoyés à reader-hub comme des gestes d'ici. Sans effet en
  général ; un « non lu » venu d'ailleurs ouvre alors un cycle de plus.
- Le worker ne lit la réponse qu'à la fin de sa passe, recherche de mise à jour comprise.
- Après un retour à la version précédente, `unconfirmed` est ignoré.
