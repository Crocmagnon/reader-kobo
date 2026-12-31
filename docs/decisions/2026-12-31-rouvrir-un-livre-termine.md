Date: 2026-12-31 · Status: accepted

# Rouvrir un livre terminé ne le remet pas en lecture

## Context

Ouvrir un livre terminé le remettait à la première page et « en cours » : « non lu » partait vers reader-hub à la fermeture, et un coup d'œil effaçait la lecture sur toutes les liseuses (#265).

## Decision

Comme la X4 Pro :

- Un livre terminé le reste, quoi qu'on y fasse. Relire passe par « Marquer comme non lu ».
- Il s'ouvre à sa dernière position, donc à la dernière page s'il a été terminé en lisant. Sans position connue (au début du livre), à la dernière page.
- « Le début » a une seule définition, pour le lecteur et la synchro : aucun texte compté du premier fichier ne précède la position (fraction 0 du premier fichier).
- Une page tournée dans un livre terminé est envoyée à reader-hub, qui le garde « lu ».
- Laissé ouvert à l'extinction, il est rouvert au démarrage ; en veille, c'est sa couverture qui s'affiche.

## Rejected options and why

- **Le début jusqu'au premier mot affiché** : la synchro compte aussi du texte non affiché (espace insécable, `display:none`). Elle envoyait une position que le lecteur prenait pour le début, puis la dernière page par-dessus.
- **Toujours ouvrir à la dernière page** : la X4 Pro reprend là où on était revenu.
- **Ne jamais envoyer la position d'un livre terminé** : les autres liseuses ne verraient pas où on est revenu.
- **Envoyer toute position d'un livre terminé qui diffère de la dernière connue** : après la mise à jour, ou à la seule ouverture d'un livre terminé ailleurs, des positions que personne n'a lues partiraient.

## Consequences

- Sur un livre terminé, la première position vue par la synchro sert de repère : seules les suivantes, différentes, sont envoyées.
- Un livre terminé refermé au tout début se rouvre à la dernière page.
- Un livre terminé refermé sur une première page qui commence après du texte non affiché se rouvre sur cette page : sa position est connue.
- Passer par le début d'un livre terminé, avec une synchro, une veille ou une fermeture à ce moment, fait oublier la position connue : la page suivante sert de repère et n'est pas envoyée. De même quand le début est reçu de reader-hub. La garder ferait envoyer la dernière page, à la réouverture, par-dessus la position connue : une page non envoyée vaut mieux qu'une position écrasée.
