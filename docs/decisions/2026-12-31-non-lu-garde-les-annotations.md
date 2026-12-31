Date: 2026-12-31 · Status: accepted

# « Non lu » garde ce qui a été écrit dans le livre

## Context

Un livre « non lu » était un livre sans état de lecture, et passer à « non lu » (ici, ou reçu de reader-hub) supprimait le fichier d'état, avec surlignages, notes et marque-pages (#262). La X4 Pro les garde.

## Decision

- L'état de lecture porte un drapeau `unread`. Il n'est écrit que si le livre a des annotations, des marque-pages ou des noms de page, et ne garde qu'eux : position, statut et réglages d'affichage repartent de zéro. Sinon le fichier est supprimé, comme avant.
- Partout où « non lu » compte (liste, tris, filtres, ouverture, synchro), `Info::reading()` répond : un état `unread` y vaut l'absence d'état.

## Rejected options and why

- **Un fichier à part pour les annotations** : deux fichiers à écrire, renommer, mettre de côté et transmettre à une nouvelle version du document.
- **Toujours écrire un état `unread`, même vide** : des fichiers sans rien à garder.

## Consequences

- Une version antérieure de reader-kobo (retour arrière après une mise à jour) lit un état `unread` comme une lecture à la première page, annotations gardées, et envoie une seule fois cette position, que reader-hub tient pour « non lu » : l'écart reste sur la Kobo. Confirmé par un essai : si la version antérieure a synchronisé un « non lu » annoté sans que le livre soit rouvert, revenir à la nouvelle version envoie un « non lu » (`MarkUnread`), qui remet à zéro une position avancée ailleurs entre-temps.
