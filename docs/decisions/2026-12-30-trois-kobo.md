Date: 2026-12-30 · Status: accepted

# Ne garder que trois modèles de Kobo

## Context

reader-kobo ne sert qu'à la Libra H₂O (`storm`, modèle 384), à la Sage (`cadmus`, 383) et à la Libra Colour (`monza`, 390). Plato en gérait 28, avec leurs protocoles tactiles, leurs éclairages et leurs chemins de framebuffer (#210).

## Decision

`device.rs` ne connaît plus que ces trois `PRODUCT`. Tout autre fait quitter reader-kobo au démarrage, avec ce `PRODUCT` dans `info.log` ; le lanceur rend alors la main à Nickel. Le binaire de la Kobo refuse de même de démarrer sans variable `PRODUCT`, avant d'ouvrir l'écran : les firmwares 5.x et 6.0 ne l'exportent plus ([faisabilité](../plans/2026-12-02-libra-colour-feasibility.md)). En 4.x, `plato.sh` la tient de Nickel et aucun chemin de lancement ne la retire. Seuls les tests et l'émulateur prennent alors la Libra H₂O.

Les scripts gardent leurs branches selon `PLATFORM` et `WIFI_MODULE` : le dépôt ne dit pas lesquelles ces trois liseuses prennent.

## Rejected options and why

- Garder le modèle par défaut de Plato (Touch A/B, 600×800, tactile simple) : il obligeait à garder le code des anciens modèles, et donnait un écran inutilisable sur une liseuse récente.
- Prendre un des trois modèles pour une liseuse inconnue : les pilotes d'écran diffèrent, mieux vaut le dire.

## Consequences

Ajouter une liseuse demande de reprendre ses valeurs et son code dans l'historique ou chez thataboy/plato. La fenêtre de l'émulateur sans `PRODUCT` passe de 600×800 à 1264×1680.
