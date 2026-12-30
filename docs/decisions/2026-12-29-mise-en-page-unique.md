# Mise en page unique pour tous les livres

Date: 2026-12-29 · Status: accepted

## Context

Chaque livre gardait ses propres taille, police, graisse, marges, interligne et alignement, avec un défaut global à poser par appui long, et des thèmes pour changer plusieurs réglages d'un coup. Les réglages étaient répartis sur deux rangées de la barre du bas, avec des gestes différents selon l'élément (issue #155). Gabriel ne règle rien livre par livre et garde ses réglages d'un livre à l'autre ; il n'utilise pas les thèmes. Détail : [conception](../plans/2026-12-29-panneau-mise-en-page-design.md).

## Decision

- Un seul réglage, la section `[reader]` de `Settings.toml`, changé dans un panneau ouvert par « Aa » depuis le livre.
- Les valeurs propres à un livre déjà enregistrées sont ignorées partout, mais conservées : rien n'est effacé, revenir en arrière reste possible. Restent par livre les retouches CSS et l'affichage de la barre de progression.
- Les thèmes sortent de l'interface. La liste `themes` de `Settings.toml` est conservée, lue et réécrite telle quelle.

## Options rejetées et pourquoi

- **Une page de réglages à part, avec un extrait** (B) : plus de place, mais l'aperçu ne serait pas le livre.
- **Garder la barre et l'uniformiser** (C) : moins de travail, mais des réglages rarement touchés resteraient affichés à chaque ouverture.

## Consequences

- Un livre réglé à part change d'aspect après la mise à jour.
- Ajuster la mise en page pour un seul livre passe par les retouches CSS.

Depuis #207 (hard fork, 2026-12-30), les retouches CSS n'existent plus et `themes` n'est plus lue : les deux sont ignorées à la lecture et effacées à l'enregistrement suivant.
