# L'ancien décalage d'une nouvelle version peut encore partir dans deux cas rares

Date: 2027-01-01 · Status: accepted

## Contexte

Quand un document arrive en nouvelle version, la bibliothèque reprend le décalage en octets de
l'ancienne. Si le texte a changé avant la page lue, il désigne un autre endroit, que la liseuse
envoyait à reader-hub comme une page lue.

## Décision

Corriger le cas courant dans `adopt.rs` : une position reçue dans un autre fichier que celle
adoptée passe par le plan, qui amène Plato à la position que reader-hub a convertie.

Accepter deux cas rares, déjà présents auparavant, où l'ancien décalage part encore :

- le livre est ouvert, ou la liseuse s'arrête brutalement, entre la reprise du décalage et
  l'application de la position : il part sur la base courante et écrase la position du serveur ;
- reader-hub est restauré à la même synchro que l'arrivée de la nouvelle version : il part avec
  la base 0 et ne gagne que s'il est plus loin.

## Options écartées

- Revoir la façon dont la nouvelle version reprend l'ancien décalage : une correction plus large
  pour une coïncidence rare, et un décalage a priori faible.

## Conséquences

Dans ces deux cas, les liseuses peuvent rouvrir le document à côté de la page lue, d'autant plus
loin que le texte a changé avant elle.
