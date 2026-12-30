# Laisser la boucle principale entière, et tester le câble et l'extinction

Date: 2026-12-31 · Status: accepted

## Context

#213 prévoyait de découper deux gros fichiers : l'écran de lecture (`crates/core/src/view/reader/mod.rs`, 5 409 lignes) et la boucle principale (`crates/plato/src/app.rs`, 1 308 lignes, dont 1 072 dans `run`). La boucle reçoit chaque événement et gère la veille, le câble et l'extinction. Le branchement du câble et l'extinction depuis un livre n'ont pas de test automatique.

## Decision

Seul l'écran de lecture est découpé (`docs/plans/2026-12-30-decoupage-lecteur-plan.md`). La boucle reste entière ; elle reçoit à la place des tests du câble et de l'extinction dans `crates/plato/tests/main_loop.rs`. Une PR qui doit changer un gros cas de la boucle le sort d'abord en fonction, comme `wake` et `power_off`.

## Rejected options et pourquoi

- **Découper `run` en méthodes** : ses cas partagent une quinzaine de variables locales, et un `continue` y saute aussi l'affichage de fin de tour. Presque chaque ligne serait réécrite, dans la partie la plus risquée, pour un fichier qui se lit déjà d'un coup.
- **La laisser sans rien ajouter** : chaque PR qui touche au câble ou à l'extinction garderait un essai sur liseuse pour ce qu'un test peut vérifier.

## Consequences

- `run` reste une fonction de plus de 1 000 lignes.
- Pour le câble et l'extinction, il reste à essayer sur liseuse le matériel lui-même, les scripts de partage USB et les cas que ces tests ne couvrent pas. Les autres cas de la boucle listés dans `CLAUDE.md` (horloge de réveil, gestes à deux doigts, sens des boutons, retour du tramage et de l'inversion) ne changent pas.
