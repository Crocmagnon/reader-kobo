# Un téléchargement échoué se dit, par le nombre de fichiers qui manquent

Date: 2026-12-31 · Status: accepted

## Context

Un téléchargement raté (coupure, 404, disque plein) ne se voyait pas : la ligne d'état disait
« Synchronisé à… ». Rien ne vérifiait le fichier reçu. reader-hub donne déjà de quoi le faire : la
version d'un fichier est son SHA-256, et le manifeste porte sa taille (`file_size`).

## Decision

- Le fichier est vérifié (taille et SHA-256, calculé pendant l'écriture) avant d'être renommé. Sinon
  il est supprimé, la cause va au journal, et la synchro suivante le redemande.
- Le compte annoncé est celui des documents listés dont le fichier n'est pas là, hors livre ouvert,
  et non les seuls échecs de la passe : une synchro de veille, qui ne télécharge rien, ne doit pas
  effacer le compte.
- La forme de la X4 Pro, « Synchronisé à 19 h 26, 2 à télécharger », reste sur le bandeau de veille
  et le message d'une synchro demandée. La ligne d'état, coupée vers 21 caractères, ne dit que
  « 2 à télécharger », y compris quand une mise à jour est proposée.

## Rejected options and why

- « 19 h 26 · 2 à télécharger » sur la ligne d'état : trop long.
- Réessayer dans la même passe : une cause durable (disque plein, fichier abîmé côté serveur)
  coûterait de la batterie sans rien changer.

## Consequences

Après une synchro de veille qui a vu de nouveaux documents, ils comptent comme « à télécharger »
jusqu'à la synchro suivante. Le menu de la ligne d'état garde l'annonce de la mise à jour.

Un lien refusé par Readeck pendant la même synchro prend la place du compte, qui revient à la synchro
réussie suivante.

Plus tard, si le cas se présente : un fichier faux en permanence côté serveur (disque abîmé, proxy qui
altère le contenu) est téléchargé de nouveau à chaque synchro complète, et la version précédente du
document, gardée avec sa position et ses annotations, n'est plus listée tant que le serveur n'est pas
réparé.
