Date: 2026-12-31 · Status: accepted

# Position inapplicable d'un nouveau cycle : la page affichée sert de repère

## Context

Un nouveau cycle de lecture venu d'ailleurs vide la position connue ici. Si la position qu'il porte est inapplicable (#264), la Kobo reste sur son ancienne page, que la synchro suivante envoyait dans le nouveau cycle : reader-hub gardant la plus avancée, elle écrasait la lecture faite ailleurs.

## Decision

Quand une position inapplicable accompagne un passage à « en cours », la page enregistrée ensuite sert seulement de repère (`awaits_reference`) : elle n'est pas envoyée. Les suivantes, différentes, le sont, sur l'ancienne base.

## Rejected options and why

- **Garder l'ancienne position connue** : un livre terminé peut n'en avoir aucune, et une nouvelle version du fichier la rend incomparable. Dans les deux cas la page affichée partirait.

## Consequences

- La page de repère est celle que la synchro lit avant qu'on ait pu en tourner une : toute ouverture de livre et toute synchro commencent par lire la bibliothèque. La lecture faite à l'ouverture peut toutefois être jetée (« read before the last reply was applied ») : la première page lue ensuite sert alors de repère et ne part pas ; la suivante part. Limite acceptée, rien n'est écrasé.
- Un document jamais adopté n'est pas concerné : sa base reste 0.
