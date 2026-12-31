# Index de dictionnaire trié à l'installation

Date: 2026-12-31 · Status: accepted

## Contexte

La première recherche après chaque lancement chargeait tout l'index en mémoire : 8,8 s sur la
Colour, 15,8 s sur la H₂O (#271). Sur PC, pour les 2,1 millions d'entrées en français (0,9 s) :
lecture et découpage des lignes 0,2 s, normalisation des mots 0,4 s, tri 0,2 s.

Les index de reader.dict et de WikDict sont triés, mais pas dans l'ordre des mots normalisés que
l'on cherche (226 000 inversions dans le français) : une recherche dichotomique ne peut pas s'y
faire.

## Décision

`tools/install_dictionaries.py` récrit chaque index sur l'ordinateur : le même fichier *dictd*,
mots normalisés et triés par octets, l'original en quatrième colonne, et une première ligne qui le
dit. La liseuse y cherche sur le disque. Le tri est fait par le code de la liseuse
(`sort_index`), pour que la normalisation soit la même. Un index sans cette ligne est chargé comme
avant.

La recherche approchée lit toujours tout l'index. Les recherches se font hors de la boucle
principale, avec un écran d'attente annulable au-delà de 300 ms.

## Options écartées

- Chercher directement dans le fichier livré : son ordre n'est pas celui de la recherche.
- Construire un index sur la liseuse au premier usage (comme la X4 Pro) : l'attente reste, à
  chaque nouveau dictionnaire, et il faut suivre la péremption du fichier construit.
- Normaliser et trier en Python : `isalnum` et `lower` n'y donnent pas les mêmes mots qu'en Rust.
- Accélérer le chargement : lire 52 Mo sur la H₂O dépasse à lui seul la seconde visée.

## Conséquences

- Les dictionnaires déjà installés doivent l'être à nouveau ; l'ordinateur doit avoir Rust.
- Un changement de la normalisation demande un nouveau nom de première ligne et une réinstallation.
- Les autres dictionnaires gardent l'attente du premier usage, avec l'écran d'attente.
- Deux recherches ne lisent pas un même dictionnaire à la fois : après « Annuler », la suivante
  peut attendre la fin de la précédente.
