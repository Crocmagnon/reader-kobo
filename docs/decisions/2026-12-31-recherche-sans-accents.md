# Recherche dans la bibliothèque : normalisation de la X4 Pro, expressions conservées

Date: 2026-12-31 · Status: accepted

## Context

La recherche doit ignorer accents, ligatures et ponctuation comme la X4 Pro (`LibraryText.cpp` de reader-xteink), sans perdre les expressions régulières ni les sélecteurs (`'a`, `'s`…) déjà acceptés.

## Decision

Le texte et la saisie perdent accents et ligatures. La ponctuation (hors apostrophe) ne sépare plus que des mots quand la saisie ne contient aucun de `\ . * + ? ( ) [ ] { } | ^ $` ; sinon la saisie est une expression, comparée au texte avec sa ponctuation.

## Rejected options

- Retirer la ponctuation dans tous les cas : `tome.2`, `^L'` ou `\d$` ne voudraient plus rien dire.
- La comparaison par débuts de mots dans le désordre de la X4 Pro (`matchesQuery`) : elle remplacerait les expressions, et la demande porte sur la normalisation.

## Consequences

`?` ou `.` dans une saisie la font comparer au texte ponctué : `jean-paul ?` ne trouve pas *Jean Paul*. Le texte est normalisé à chaque recherche, sans index : 2 000 livres de quatre champs accentués coûtent 2,6 ms sur le poste (0,09 ms avant).
