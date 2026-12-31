# Au réveil, le bandeau ne dit que la fin d'une synchro qui a eu lieu

Date: 2026-12-31 · Status: accepted

## Context

Réveillée dans un livre, la liseuse synchronise d'elle-même. Elle ne montrait au mieux que
« Wi-Fi connecté · … ». La X4 Pro montre le début et le résultat.

## Decision

- La fin de la synchro du réveil prend la place de « Wi-Fi connecté · … » : « Synchronisé à… »,
  « Serveur injoignable », « Jeton refusé » ou l'ajout à Readeck refusé.
- Rien quand la synchro n'a pas eu lieu : en pause, Wi-Fi éteint, ou réseau introuvable.
- Rien non plus si la question sur la position ou la ligne de synchro des barres le dit déjà.
- Une synchro demandée pendant ce temps garde ses messages habituels.

## Rejected options and why

- « En pause · n en attente » au premier réveil sans réseau, comme la X4 Pro : loin de chez soi,
  c'est le cas normal, pas un échec à annoncer.
- Le bandeau « Synchronisation… » au début, comme la X4 Pro : un bandeau de plus à chaque réveil.
- Ne montrer que les échecs : « Wi-Fi connecté » disparaîtrait sans rien dire du résultat.

## Consequences

Sans réseau, un réveil n'affiche rien : seule la ligne de synchro des barres dit « En pause ».
