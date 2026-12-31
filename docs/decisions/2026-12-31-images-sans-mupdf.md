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
- Les polices de secours de MuPDF utiles sont copiées dans `crates/core/fallback-fonts/` ; les
  filets et les blocs viennent de la police à chasse fixe livrée.
- Ce que MuPDF tolérait est imité ou réparé quand quelques lignes suffisent : sa lecture de la
  résolution Photoshop, erreur comprise ; les SVG en UTF-16 ou windows-1252, avec un préfixe non
  déclaré, `&nbsp;`, une ligne vide avant `<?xml` ou du texte après `</svg>`.
- Accepté par Gabriel le 2026-12-31 : la perte des autres écritures (tamoul, bengali, amharique,
  tibétain…) et des images de plus de 56 Mpx environ. Aucun des 79 EPUB vérifiables de sa
  bibliothèque n'en contient (plus grande image : 9,5 Mpx).
- Un seul caractère de ces 79 livres perd son dessin : « ￡ » (U+FFE1, livre sterling pleine
  chasse), une fois, affiché en carré vide.

## Écarté

- Garder MuPDF pour les seuls cas rares (CMJN, chinois) : il faudrait garder toute sa compilation.
- Les polices chinoises, japonaises et coréennes : leur poids, pour des livres que personne ne lit.
- La conversion CMJN par profil ICC : une bibliothèque de plus pour un cas rare dans un EPUB.
- Réparer un SVG qui répète un attribut : il faudrait analyser ses balises.

## Conséquences

- Un texte dans une de ces écritures ne s'affiche que si le livre apporte sa police : chinois,
  japonais, coréen (ponctuation et caractères pleine chasse compris), tamoul, bengali, gujarati,
  gurmukhi, kannada, malayalam, télougou, oriya, singhalais, birman, khmer, lao, tibétain, mongol,
  amharique, syriaque, thâna, n'ko, cherokee, runes, ogham, et les autres écritures que seul MuPDF
  couvrait.
- Ne sont plus lus : BMP, TIFF, SVG compressé (`.svgz`), JPEG 2000, PPM, JPEG arithmétique, et un
  SVG qui a une faute non réparée (attribut répété). Le JPEG 12 bits n'est pas lu (MuPDF sur PC ne
  le décodait pas non plus). WebP l'est.
- Un PNG tronqué (données incomplètes, `IEND` absent) laisse sa place vide.
- D'un GIF animé, seule la première image s'affiche.
- Une image de plus de 56 Mpx environ en couleur, ou de plus de 16,7 Mpx dans un SVG, laisse sa
  place vide.
- Un JPEG CMJN sort avec des couleurs différentes (plus vives, noir plus noir ; en gris, un écart
  de 20 à 30 niveaux sur 255, mesuré sur PC).
- Les profils ICC des images sont ignorés ; la liseuse les ignorait déjà (MuPDF y était compilé
  avec `FZ_ENABLE_ICC=0`).
- Un SVG qui a un `viewBox` et une seule de ses deux dimensions, ou une largeur en pourcentage sans
  hauteur, est centré au lieu d'être dessiné depuis le coin.
- Un SVG à dimension illisible s'affiche maintenant.
