# Les images sont décodées par `image` et `resvg`, plus par MuPDF

Date: 2026-12-31 · Status: accepted

## Contexte

L'application n'importe plus que des EPUB. MuPDF (19 Mo, sa compilation et cinq bibliothèques) ne
servait plus qu'aux images des livres, aux icônes et aux polices de secours.

## Décision

- `crates/core/src/picture.rs` est la seule porte d'entrée : dimensions lues dans l'en-tête, image
  rendue à une échelle ou dans un rectangle.
- Les tailles restent celles de MuPDF (points selon la résolution inscrite dans le fichier, page de
  612 × 792 pour un SVG sans taille) : la mise en page et les positions de lecture en dépendent. Les
  valeurs des tests sont celles que MuPDF 1.27.0 donnait pour les mêmes fichiers.
- Les polices de secours de MuPDF utiles sont copiées dans `crates/core/fallback-fonts/`.

## Écarté

- Garder MuPDF pour les seuls cas rares (CMJN, chinois) : il faudrait garder toute sa compilation.
- Les polices chinoises, japonaises et coréennes : leur poids, pour des livres que personne ne lit.
- La conversion CMJN par profil ICC : une bibliothèque de plus pour un cas rare dans un EPUB.

## Conséquences

- Un JPEG CMJN sort avec des couleurs différentes (plus vives, noir plus noir ; en gris, un écart
  de 20 à 30 niveaux sur 255).
- Les profils ICC des images sont ignorés.
- Un texte chinois, japonais ou coréen ne s'affiche que si le livre apporte sa police.
- BMP, TIFF et SVG compressé (`.svgz`) ne sont plus lus ; WebP l'est.
- Un SVG qui a un `viewBox` et une seule de ses deux dimensions, ou une largeur en pourcentage sans
  hauteur, est centré au lieu d'être dessiné depuis le coin.
