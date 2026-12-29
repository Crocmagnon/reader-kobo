# Mise en page unique pour tous les livres

Date: 2026-12-29 · Status: accepted

## Context

Chaque livre gardait ses propres taille, police, graisse, marges, interligne et alignement, avec un défaut global à poser par appui long, et des thèmes pour changer plusieurs réglages d'un coup. Les réglages étaient répartis sur deux rangées de la barre du bas, avec des gestes différents selon l'élément (issue #155). Gabriel ne règle rien livre par livre et garde ses réglages d'un livre à l'autre ; il n'utilise pas les thèmes. Détail : [conception](../plans/2026-12-29-panneau-mise-en-page-design.md).

## Decision

- Un seul réglage, la section `[reader]` de `Settings.toml`, changé dans un panneau ouvert par « Aa » depuis le livre.
- Les valeurs propres à un livre déjà enregistrées sont ignorées partout, mais conservées : rien n'est effacé, revenir en arrière reste possible. Restent par livre les retouches CSS et l'affichage de la barre de progression.
- Les thèmes sortent de l'interface. La liste `themes` de `Settings.toml` est conservée, lue et réécrite telle quelle.

## Rejected options et pourquoi

- **Réglage par livre avec un défaut global plus visible** (B) : garde deux niveaux à comprendre pour un besoin qui n'existe pas.
- **Réglage global avec des exceptions par livre** (C) : ajoute un état de plus (ce livre suit-il le réglage commun ?) à afficher et à défaire, sans usage vu.

## Consequences

- Un livre réglé à part change d'aspect après la mise à jour.
- Ajuster la mise en page pour un seul livre passe par les retouches CSS.
