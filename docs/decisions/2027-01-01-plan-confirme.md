Date: 2027-01-01 · Status: accepted

# Un plan que l'interface n'a pas appliqué est défait

## Contexte

Le worker adopte la réponse de reader-hub puis envoie à Plato le plan à appliquer. Un livre
ouvert entre les deux est laissé tel quel : sa position reçue était tenue pour connue, et la
page locale l'écrasait à la fermeture (#310).

## Décision

L'état enregistré garde, pour chaque document d'un plan, son `DocState` d'avant l'adoption
(`unconfirmed`). Une fois la bibliothèque sur disque, l'interface note dans
`.reader-hub-applied.json` le numéro du plan et les documents qu'elle a sautés. Le worker le lit
avant chaque instantané et chaque synchro : les sautés reprennent leur état, les autres sont
confirmés. Au démarrage, ce que ce fichier ne couvre pas est défait, puis le fichier est effacé
(les numéros repartent de 1).

## Options écartées

- Garder l'ancien état en mémoire seulement : un arrêt de Plato laissait l'état adopté sur
  disque, et la position reçue était perdue.
- Répondre au worker par une commande : il ne la lit qu'à la fin de sa passe, recherche de mise
  à jour comprise. Après un arrêt, un plan appliqué était défait : un document reçu pour la
  première fois était oublié, et la vieille page d'un livre recommencé ailleurs partait dans le
  nouveau cycle.
- Au démarrage, deviner en comparant la bibliothèque à l'état adopté : un plan appliqué puis des
  pages tournées, et un plan sauté puis des pages tournées, diffèrent tous deux de l'état
  adopté. Confirmer le second écrase la position reçue.
- N'enregistrer l'adoption qu'après la réponse de l'interface : les mises à jour acquittées par
  reader-hub repartiraient, et le worker peut enchaîner une autre passe avant de la lire.
- Reporter la partie sautée à la fermeture du livre, côté interface : elle passerait par-dessus
  les pages tournées entre-temps, au lieu de laisser le serveur arbitrer.

## Conséquences

- La position reçue est replanifiée à la synchro suivante. Une page tournée avant part avec
  l'ancienne base : reader-hub garde la plus avancée.
- Un arrêt entre l'écriture de la bibliothèque et celle du fichier défait un plan appliqué : le
  reçu repart comme un geste d'ici, et un document reçu pour la première fois est oublié jusqu'à
  la réponse suivante. La fenêtre est d'une écriture de fichier.
- Après un retour à la version précédente, `unconfirmed` et le fichier sont ignorés.
