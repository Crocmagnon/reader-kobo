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
confirmés. Au démarrage, le fichier est lu puis effacé (les numéros repartent de 1). Ce qu'il ne
couvre pas est tranché au premier instantané : un document dont la bibliothèque a le statut
adopté, et la position adoptée s'il y en a une, est confirmé, les autres sont défaits. Une
synchro sans instantané avant elle les défait tous. L'interface envoie un instantané avant
toute lecture d'un livre de reader-hub : la comparaison porte sur la bibliothèque laissée par
l'arrêt.

## Options écartées

- Garder l'ancien état en mémoire seulement : un arrêt de Plato laissait l'état adopté sur
  disque, et la position reçue était perdue.
- Répondre au worker par une commande : il ne la lit qu'à la fin de sa passe, recherche de mise
  à jour comprise. Après un arrêt, un plan appliqué était défait : un document reçu pour la
  première fois était oublié, et la vieille page d'un livre recommencé ailleurs partait dans le
  nouveau cycle.
- Au démarrage, comparer la bibliothèque à l'état adopté sans le fichier : un plan appliqué puis
  des pages tournées, et un plan sauté puis des pages tournées, diffèrent tous deux de l'état
  adopté. Confirmer le second écrase la position reçue. La comparaison ne sert donc qu'aux plans
  que le fichier ne couvre pas, pour lesquels l'interface n'a pu traiter aucune page ensuite.
- Défaire d'office ce que le fichier ne couvre pas : un arrêt entre l'écriture de la bibliothèque
  et celle du fichier défaisait un plan appliqué, avec les mêmes pertes qu'au point précédent.
- N'enregistrer l'adoption qu'après la réponse de l'interface : les mises à jour acquittées par
  reader-hub repartiraient, et le worker peut enchaîner une autre passe avant de la lire.
- Reporter la partie sautée à la fermeture du livre, côté interface : elle passerait par-dessus
  les pages tournées entre-temps, au lieu de laisser le serveur arbitrer.

## Conséquences

- La position reçue est replanifiée à la synchro suivante. Une page tournée avant part avec
  l'ancienne base : reader-hub garde la plus avancée.
- Disque plein, la bibliothèque non écrite alors que le fichier l'est : le plan est tenu pour
  appliqué, comme avant #310.
- Après un retour à la version précédente, `unconfirmed` et le fichier sont ignorés.
