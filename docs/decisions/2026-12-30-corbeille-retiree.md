Date: 2026-12-30 · Status: accepted

# Retirer la corbeille : « Remove » supprime, après une question

## Context

« Remove » déplaçait le livre dans `.trash`, sous la bibliothèque, et le menu ne proposait que « Empty Trash » : rien ne permettait de restaurer (`docs/plans/2026-12-30-audit-hard-fork.md`, « Corbeille »). « Remove » est masqué sur les livres de reader-hub (#195) : il ne sert qu'aux EPUB déposés à la main.

## Decision

- « Remove » efface le fichier, son état de lecture et sa vignette. Un état illisible n'est pas effacé mais mis de côté en `.bad`.
- La suppression étant irréversible, elle est demandée par la boîte « Cancel / OK » déjà utilisée pour la mise à jour.
- Un dossier `.trash` existant reste sur la liseuse tel quel. Caché, il n'est ni importé ni listé.

## Rejected options and why

- **Supprimer sans question** : un appui de travers perdrait le livre, ses surlignages et ses notes.
- **Vider l'ancien `.trash` à la mise à jour** : effacer sans qu'on le demande des fichiers qu'on croyait récupérables depuis un ordinateur.

## Consequences

- Un ancien `.trash` (32 Mio au plus par défaut) occupe la place jusqu'à ce qu'on l'efface depuis un ordinateur.
- Le réglage `max-trash-size` est ignoré, puis effacé au prochain enregistrement des réglages.
- Le sous-dossier que le livre laisse vide est supprimé aussi : auparavant, il restait sur la liseuse, sans apparaître dans la bibliothèque.
