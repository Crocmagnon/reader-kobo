Date: 2026-12-19 · Status: accepted

# Ancre de position à la rotation

## Context

Dans un EPUB, `current_page` est l'offset du début de la page affichée. À la rotation, `Reader::resize` refait la mise en page puis résout cet offset avec `resolve_location(Location::Exact(offset))`, qui renvoie le début de la page contenant l'offset, donc une valeur inférieure ou égale. Ce résultat devenait la base du relayout suivant : à chaque aller-retour paysage/portrait, le livre reculait (issue #118). Mesure sur `contrib/unicode_test.epub` (600×800 / 800×600, police 11, 300 dpi, départ page 9, 5 allers-retours) : `[3227, 2957, 2896, 2621, …, 1404]`.

## Decision

Le lecteur garde `relayout_anchor: Option<(ancre, page obtenue)>`. `relayout_position` (dans `document`) réutilise l'ancre tant que la page courante est celle que l'ancre a produite ; sinon la page courante devient la nouvelle ancre. Seul `Reader::resize` l'utilise. Un test au niveau du document (`relayout_position_tests`) vérifie qu'on revient au même offset après 5 allers-retours. Un message de log sur stderr donne anciens et nouveaux rectangles, page de départ, ancre et page obtenue.

## Rejected options et pourquoi

- **Ancre au milieu de la page** : réduirait le recul après une navigation en paysage, mais pourrait faire avancer le livre ; un recul est moins gênant qu'un saut en avant qui fait sauter du texte non lu.
- **Ancre persistée** (dans les métadonnées de lecture) : aucun besoin vu ; l'ancre ne sert qu'entre deux rotations d'une même session.
- **Test passant par `Reader::resize`** : demande un `Hub`, un `Context` et un framebuffer, trop alambiqué pour ce que le test vérifie ; la logique est extraite dans une fonction pure.

## Consequences

- Il reste un recul d'une fraction de page à la première rotation après avoir tourné des pages, mais il n'est plus cumulatif.
- Les autres relayouts (police, marges, alignement : `reader/mod.rs` ~2984, 3139, 3224, 3441, 3480, 3513, 3553) ont le même motif de recul ; leur calcul de position n'est pas changé ici.
- L'ancre est oubliée à tout autre relayout (police, marges, alignement, interligne, graisse, CSS), parce qu'elle a été calculée dans une autre mise en page et pourrait faire sauter du texte.

## Complément du 2026-12-29 : le panneau de mise en page

L'ancre sert aussi aux changements faits dans le panneau de mise en page. Elle est oubliée à l'ouverture du panneau, puis réutilisée à chaque changement : la page de référence est celle affichée à l'ouverture, et cinq « + » suivis de cinq « − » y reviennent. Tourner une page panneau ouvert fait de la nouvelle page la référence. Le recul après les autres relayouts (retouches CSS) reste tel que décrit ci-dessus.

## Complément du 2026-12-31 : l'ancre survit au panneau, pas aux déplacements (#214)

Règle : tout déplacement voulu dans le livre oublie l'ancre ; seuls un changement de mise en page et une rotation la gardent. Ouvrir, fermer ou rouvrir le panneau ne l'efface pas. Cela remplace l'oubli à l'ouverture décrit au complément précédent : changer la taille, fermer le panneau puis recommencer faisait reculer le livre, chaque ouverture prenant pour référence le début de la page déjà reculée.

La comparaison avec la page produite par l'ancre ne suffit pas à reconnaître un déplacement : un saut, un résultat de recherche, une page tournée puis retournée ou une position reçue peuvent finir sur cette page, et le changement suivant revenait alors à l'ancienne place, parfois une autre page que celle visée. Le lecteur oublie donc l'ancre là où il se déplace : `go_to_page`, `go_to_neighbor`, `go_to_results_page`, `go_to_results_neighbor` et `keep_received`. Un nouveau chemin qui écrit `current_page` doit en faire autant.

L'ancre reste propre à la session, et la réouverture d'un livre repart du début de la page affichée. Fermer le livre à une autre taille, le rouvrir et revenir à la taille précédente peut donc encore faire reculer, que la position enregistrée soit ce début de page ou l'ancienne place, gardée par `kept_position`.
