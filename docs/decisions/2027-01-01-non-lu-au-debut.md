Date: 2027-01-01 · Status: accepted

# Un livre « non lu » ouvert à son début reste « non lu »

## Context

Ouvert puis fermé à sa première page, un livre « non lu » passait « en cours » sur la Kobo seule ; reader-hub et la X4 Pro le gardent « non lu » (#330). Après une restauration de reader-hub, la Kobo renvoyait ce début à la place de la position du serveur.

## Decision

- L'état de lecture porte une marque `atStart` tant que le livre n'a pas été lu au-delà de son début. Il est alors affiché « non lu » et rien n'est envoyé à reader-hub.
- La marque tombe à la première position enregistrée après le début, quand le livre est fini, quand il est marqué « lu » ou « en cours », et sur « Rester ici ». Lire ne la fait pas revenir : un livre « en cours » dont on revient au début reste « en cours », et sa position repart.
- Le risque d'un retour à une version antérieure de reader-kobo (voir « Consequences ») est accepté par Gabriel, comme il l'est déjà pour les livres annotés (`2026-12-31-non-lu-garde-les-annotations.md`).

## Rejected options and why

- **Une règle de synchro propre à la restauration du serveur** : le cas se règle ici, sans règle de plus.
- **Une protection contre le retour à une version antérieure** : du code pour une suite d'événements rare (un retour en arrière, puis une avance ailleurs, puis la nouvelle version remise trop tôt).

## Consequences

- Une version antérieure ignore la marque : le livre y réapparaît « en cours ». Si elle synchronise, qu'on avance dans ce livre sur une autre liseuse, et que la nouvelle version est remise avant que l'ancienne ait reçu cette avance, la Kobo envoie « non lu » et l'avance est effacée.
