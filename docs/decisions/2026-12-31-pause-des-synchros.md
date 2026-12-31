# La pause des synchros automatiques dure 4 h

Date: 2026-12-31 · Status: accepted

## Context

En Wi-Fi « Autorisé », une synchro automatique sans réseau met les synchros automatiques en pause.
La liseuse ne rallumant pas le Wi-Fi d'elle-même, rentrer à portée ne suffisait pas à la lever
(issue #274). Règle commune avec la X4 Pro (reader-xteink #141).

## Decision

- 4 h après l'échec, la première occasion de synchro automatique (veille, réveil, livre ouvert ou
  fermé, article ajouté) essaie de nouveau. Un nouvel échec relance 4 h.
- Aucune minuterie : rien ne réveille la liseuse ni n'allume le Wi-Fi en dehors de ces occasions.
- Le délai se mesure à l'horloge murale : `Instant` (`CLOCK_MONOTONIC`) n'avance pas pendant la
  veille sous Linux.
- Une horloge reculée avant le début de la pause la termine. La X4 Pro (reader-xteink #157),
  elle, repart alors pour 4 h.

## Rejected options and why

- Une horloge monotone : 4 h de veille n'y compteraient pas.
- Une minuterie qui réessaie à l'heure dite : elle viderait la batterie loin de tout réseau.

## Consequences

Loin de tout réseau, le Wi-Fi s'allume au plus une fois par 4 h pour les synchros automatiques, et
une veille sur ces 4 h attend alors de nouveau la connexion (20 s au plus). Une horloge reculée de
peu après l'échec, sans repasser avant son début, allonge la pause d'autant.
