# Le mot derrière une élision

Date: 2026-12-31 · Status: accepted

## Contexte

Le dictionnaire retire l'apostrophe quand l'index l'a retirée : « l'homme » donnait la fiche du nom
propre « Lhomme » (#266). La même règle vaut sur la X4 Pro (Crocmagnon/reader-xteink#130).

## Décision

Pour un mot qui commence par `l d j m t s n c qu jusqu lorsqu puisqu quoiqu` suivi de `'` ou `’` :
le mot entier s'il figure au dictionnaire avec son apostrophe (« d'abord »), sinon ce qui suit
l'apostrophe, avant la recherche approchée. La règle ne dépend pas de la langue du livre.

## Options écartées

- Se rabattre sur le mot collé (« lhomme ») quand le reste est absent : c'est le défaut corrigé.
- Limiter la règle aux livres en français : aucun mot anglais courant ne commence ainsi (« don't »
  et « it's » ne sont pas touchés), et la langue des métadonnées est souvent fausse ou absente.

## Conséquences

- Un index écrit par dictfmt a perdu les apostrophes : le mot collé y passe pour le mot entier, et
  « l'homme » y donne encore « Lhomme » s'il y figure.
- Un mot étranger de cette forme, absent avec son apostrophe (« d'ye »), est cherché sans le début.
