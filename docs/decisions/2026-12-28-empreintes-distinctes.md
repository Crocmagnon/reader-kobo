Date: 2026-12-28 · Status: accepted

# Deux fichiers de même taille écrits dans la même seconde

## Context

Plato reconnaît un fichier à une empreinte faite de sa date de modification (en secondes) et de sa taille. C'est la clé de la base, des états de lecture, des vignettes et du cache de mise en page. Deux fichiers de même taille écrits dans la même seconde ont la même : le second remplaçait le premier (issue #130). L'import avait le même défaut, y compris pour deux dates à une seconde d'écart, à cause de sa tolérance à la dérive de FAT32.

## Decision

`Library` garantit des empreintes distinctes, à l'ajout d'un document comme à l'import. Quand l'empreinte d'un fichier appartient déjà à un autre fichier, toujours présent sur le disque avec cette empreinte, la date du nouveau est avancée de 2 s (la précision de FAT32) jusqu'à en obtenir une libre, et une ligne de log le dit. Si l'autre fichier n'est plus là, ou si les deux chemins mènent au même fichier (FAT32 ignore la casse : un livre renommé de `a` en `A` se trouve encore à `a`), c'est un déplacement, traité comme avant.

## Rejected options et pourquoi

- **Empreinte du contenu** : il faudrait lire chaque livre en entier à l'import, et à chaque affichage d'un dossier en mode « système de fichiers », ou garder un cache dont la clé serait encore la date et la taille. Deux copies du même livre auraient toujours la même empreinte. Il faudrait migrer la base, les états de lecture, les vignettes et le cache, et un EPUB modifié sur place changerait toujours d'empreinte.
- **Empreinte d'une partie du contenu** : moins de lecture, mais les mêmes autres défauts, et de nouvelles collisions entre articles issus du même gabarit.
- **Empreinte du chemin** : un livre déplacé ou renommé perdrait sa position.
- **Décaler la date au téléchargement** (piste de l'issue) : le téléchargement ne connaît pas la bibliothèque, et les fichiers copiés par USB resteraient confondus.

## Consequences

- Aucune migration. Un livre perdu par le défaut revient à l'import ou à la synchro suivante ; un état de lecture déjà mélangé n'est pas réparé.
- La date de modification d'un fichier concerné avance de quelques secondes.

## Later

- Mode « système de fichiers » : pas de base, donc deux fichiers de même empreinte partagent encore leur état de lecture.
- Copier ou déplacer un livre vers une autre bibliothèque qui a déjà un fichier de même empreinte (`copy_to`, `move_to`) remplace encore son entrée.
- Deux livres séparés par ce décalage, dont l'un est supprimé et l'autre recopié depuis l'ordinateur avec sa date d'origine : le second reprend l'empreinte du premier, donc son titre et sa position, et garde aussi son ancienne entrée. Plus généralement, l'import ne retire pas l'ancienne entrée d'un chemin quand un fichier déplacé le remplace.
