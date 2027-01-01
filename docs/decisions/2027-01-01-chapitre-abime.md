# Chapitre abîmé : aucun balisage

Date: 2027-01-01 · Status: accepted

## Context

Un EPUB dont les chapitres font 0 octet sur la liseuse rendait toute position reçue convertible
(« début du chapitre ») : la page locale tombait à 0, puis partait vers reader-hub une fois le
fichier réparé. Or une couverture, une page d'image ou de titre n'a pas de texte non plus.

## Decision

Un document du spine sans aucun élément XML est abîmé : une position reçue dedans est
inapplicable, comme un chapitre hors limites (#264). Un document avec du balisage mais sans texte
reste à son début. La page locale que le fichier abîmé ne permet pas de convertir ne fait pas
oublier la dernière connue.

## Rejected

- « Sans texte » : rendrait inapplicables les couvertures et les BD en EPUB.
- « 0 octet » (taille) : laisse passer un fichier rempli d'octets nuls.
- Exiger `<body>` ou `<svg>` : refuserait un balisage inhabituel mais lisible.

## Consequences

Un chapitre tronqué après sa première balise n'est pas reconnu. Les positions locales restent
des octets cumulés : des chapitres vidés avant la page lue la décalent, et la position décalée peut
partir vers reader-hub comme une page lue (déduit du code, pas reproduit). Accepté par Gabriel : il
faut un fichier abîmé à cet endroit, et un fichier téléchargé est vérifié avant d'être gardé (#270).
