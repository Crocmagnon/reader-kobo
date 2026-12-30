Date: 2026-12-30 · Status: accepted

# Ne garder que trois modèles de Kobo

## Context

reader-kobo ne sert qu'à la Libra H₂O (`storm`, modèle 384), à la Sage (`cadmus`, 383) et à la Libra Colour (`monza`, 390). Plato en gérait 28, avec leurs protocoles tactiles, leurs éclairages et leurs chemins de framebuffer (#210).

## Decision

`device.rs` ne connaît plus que ces trois `PRODUCT`. Tout autre fait quitter reader-kobo au démarrage, avec ce `PRODUCT` dans `info.log` ; le lanceur rend alors la main à Nickel. Sans variable `PRODUCT` (tests, émulateur lancé à la main), c'est une Libra H₂O : sur une Kobo, la variable est toujours là.

Les scripts gardent leurs branches selon `PLATFORM` et `WIFI_MODULE` : le dépôt ne dit pas lesquelles ces trois liseuses prennent.

## Rejected options and why

- Garder le modèle par défaut de Plato (Touch A/B, 600×800, tactile simple) : il obligeait à garder le code des anciens modèles, et donnait un écran inutilisable sur une liseuse récente.
- Prendre un des trois modèles pour une liseuse inconnue : les pilotes d'écran diffèrent, mieux vaut le dire.

## Consequences

Ajouter une liseuse demande de reprendre ses valeurs et son code dans l'historique ou chez thataboy/plato. La fenêtre de l'émulateur sans `PRODUCT` passe de 600×800 à 1264×1680.
