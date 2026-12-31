# Découper l'écran de lecture : plan

État : validé par Gabriel le 2026-12-30. Issue : #213. Mesures sur `289ca18`, après les suppressions
du hard fork et avant le remplacement de MuPDF (#212) : à refaire au début de la première PR.

> [!TIP]
> Deux PR sur l'écran de lecture, puis s'arrêter. La boucle principale reste entière
> (`docs/decisions/2026-12-31-boucle-principale-entiere.md`) et reçoit des tests du câble et de l'extinction.

But : qu'une session trouve et modifie un comportement sans charger tout le fichier, avec moins de
risque de casse. Rien ne change à l'usage.

## État mesuré

| Fichier | Lignes | Taille | Plus grosses fonctions |
|---|---|---|---|
| `crates/core/src/view/reader/mod.rs` | 5 409 | 214 Ko | `process_event` 1 578 (103 cas), `render` 259, `toggle_bars` 236, `search` 203, `new` 188 |
| `crates/plato/src/app.rs` | 1 308 | 53 Ko | `run` 1 072 (34 cas, dont `Event::Device` : 232 lignes) |
| `crates/plato/src/main.rs` | 34 | — | rien à découper |

L'écran de lecture a déjà 13 fichiers à côté de `mod.rs` : ses éléments affichés (barres, sommaire, notes…). Ce qui reste
dans `mod.rs`, par responsabilité (lignes de fonctions, hors `process_event`) :

| Responsabilité | Fonctions | Lignes |
|---|---|---|
| Barres, menus, clavier, sommaire | 15 | 760 |
| Recherche | 9 | 516 |
| Affichage de la page | 9 | 479 |
| Sélection, surlignages, notes, marque-pages | 14 | 363 |
| Chapitres, compte des pages, pied de page | 15 | 322 |
| Réglages de mise en page | 6 | 285 |
| Aller à une page, un chapitre | 4 | 161 |
| Ouverture, enregistrement, divers | le reste | ≈ 500 |

Dans `process_event`, six cas de plus de 30 lignes font 622 lignes à eux seuls : toucher (237), toucher pour
ajuster une sélection (117), doigt qui glisse pendant une sélection (102), appui long (86), « aller à la
page » (47), note enregistrée (33). Les 97 autres font 10 lignes en moyenne.

## Découpage proposé

Des fichiers à côté de `mod.rs`, chacun avec un bloc `impl Reader`. La structure `Reader`, ses champs et
l'ordre des cas ne changent pas. Un fichier enfant voit les champs et fonctions privés de `mod.rs` ; seules les
fonctions déplacées passent de `fn` à `pub(super) fn`.

| Fichier | Contenu | Lignes ≈ |
|---|---|---|
| `menus.rs` | barres, menus, clavier, sommaire, nom de page, « aller à la page » | 830 |
| `selection.rs` | sélection, surlignages, notes, marque-pages, et leurs quatre cas de `process_event` | 720 |
| `search.rs` | recherche, sa barre, ses résultats | 540 |
| `chapters.rs` | chapitre courant, compte des pages, pied de page, horloge | 340 |
| `layout.rs` | panneau « Aa », valeurs saisies, application d'un réglage | 300 |
| `taps.rs` | le toucher : liens, coins, bords, centre | 245 |
| `mod.rs` | tout le reste | 2 600, au lieu de 5 409 |

Restent dans `mod.rs` :
- `process_event`, ≈ 990 lignes : la table de ce que fait chaque événement. L'ordre et les conditions des cas
  comptent (« ajuster la sélection » passe avant le toucher ordinaire) : une seule table reste, sans la
  répartir par thème ;
- navigation, affichage et ouverture : ils touchent aux mêmes champs, et presque tout les appelle ;
- `impl View for Reader`, que Rust ne permet pas de répartir.

## Étapes

Préalable aux deux PR sur l'écran de lecture : le remplacement de MuPDF (#212) fusionné, pour éviter les conflits.
Les tests de la boucle principale n'attendent rien.

### [x] Tests du câble et de l'extinction dans la boucle principale

Dans `crates/plato/tests/main_loop.rs`, sans changer le code de la boucle. Chaque test est montré en échec quand on
casse la ligne qu'il protège. Aucun essai sur liseuse : rien de ce qui est installé ne change.

- [x] Câble d'un ordinateur, étui ouvert : la question « Share storage via USB? » s'affiche ; avec `auto-share`, le
  partage part sans question ; sur la liseuse en veille, elle se réveille. Étui fermé : ni question ni réveil.
- [x] Chargeur : pas de question, et la liseuse en veille y reste.
- [x] Débranchement pendant une veille retenue par la charge : elle s'endort au lieu de se réveiller. Veille non
  retenue, étui ouvert : elle se réveille.
- [x] Partage accepté dans un livre : écran de partage affiché, page enregistrée, sortie `Share`.
- [x] Bouton d'extinction tenu dans un livre : page enregistrée, écran d'extinction affiché en entier, sortie
  `PowerOff`.
- [x] `CLAUDE.md` et l'ADR du 2026-12-28 : retirer de la liste des essais ce que ces tests couvrent, et cela seulement.

Deux pièges du banc :
- le partage exige la variable d'environnement `PLATO_USB_SUPERVISOR`, commune à tout le processus : la retirer
  après chaque test ;
- aucune étape du scénario ne voit l'écran de partage ni celui d'extinction, la boucle sort avant : les observer par
  les mises à jour de l'écran (`run_on`).

### [x] 1. Déplacer les fonctions dans cinq fichiers

`menus.rs`, `selection.rs`, `search.rs`, `chapters.rs`, `layout.rs` : un commit par fichier, ≈ 2 250 lignes
déplacées, aucune réécrite. Risque : très faible.

Mesuré à nouveau sur `3e3b65b`, avec #241 empilée dessous : `mod.rs` passe de 5 420 lignes (214 Ko) à 3 101
(128 Ko), `process_event` en garde 1 583. Les 59 fonctions déplacées vont dans `menus.rs` (814 lignes),
`search.rs` (560), `selection.rs` (395), `chapters.rs` (358) et `layout.rs` (321).

Preuve :
- [x] un script jetable extrait chaque fonction avant et après, retire espaces, virgules finales et
  `pub(super)`, et compare : les deux ensembles sont identiques. Le script et sa sortie vont dans la PR ;
- [x] `git diff --color-moved` ne laisse que des `mod`, des `use`, des `impl Reader` et des signatures ;
- [x] `mise run lint`, `mise run test`, scénarios en CI.

### [ ] 2. Sortir les six gros cas de `process_event`

PR empilée sur la première, ≈ 620 lignes. Chaque cas devient une méthode qui rend le même `bool`, dans
`taps.rs` (`on_tap`), `selection.rs` (quatre) ou `menus.rs` (`go_to_typed_page`). Le motif et sa condition
restent dans la table. Risque : faible ; le piège est un `return` ou une condition perdus.

Fait : `process_event` passe de 1 583 à 986 lignes et `mod.rs` à 2 498 (98 Ko). Les tests sont dans
`crates/core/tests/reader_gestures.rs`, les zones redessinées comparées une à une.

- [x] Premier commit, avant toute sortie : des tests pour ce qui n'en a aucun. Glisser le doigt en avant puis en
  arrière, ajuster une sélection des deux côtés, et les saisies de « aller à la page » (`12`, `+2`, `-2`,
  `50%`, `(`, `)`, `'nom`). Ils vérifient la sélection, les zones redessinées et la page, passent sur l'ancien
  code, et ne changent plus ensuite. Partir de `crates/core/tests/book_turns.rs`, qui ouvre un vrai EPUB.
  `Reader::selection` est privé : l'observer par le surlignage enregistré, sans changer de visibilité, et garder la file
  de rendu, que `send` y jette.
- [x] Un commit par cas ; même script, qui compare le corps du cas à celui de la méthode.
- [x] `mise run lint`, `mise run test`, scénarios en CI.
- [ ] Essai sur liseuse (ci-dessous), qui vaut pour les deux PR.

Pas de comparaison d'images de l'émulateur avant et après : le script prouve déjà que le code est le même, et
`tools/emu` ne sait pas appuyer longuement puis glisser, le geste le plus délicat.

### [ ] Fin

- [ ] Issue fermée.

## Essai sur liseuse

Aucune étape ne touche au matériel, à l'aspect ni à la vitesse. Mais `CLAUDE.md` demande un essai dès qu'aucun
test n'échoue sans la PR, ce qui est toujours le cas d'un déplacement. Donc un seul essai, sur une seule
liseuse, avec la version de la deuxième PR, avant de fusionner les deux :

1. Ouvrir un livre et tourner quelques pages : elles tournent comme d'habitude.
2. Appuyer longuement sur un mot, glisser sur deux lignes, lever le doigt, surligner : le bon passage est surligné.
3. Chercher un mot, ouvrir un résultat : la page s'ouvre, le mot est marqué.
4. Toucher un appel de note : la note s'ouvre.
5. « Aa », puis « + » : le texte grossit.

## Pourquoi pas la boucle principale

- **Peu à gagner** : 53 Ko, soit de l'ordre de 15 000 jetons (estimation), contre environ 60 000 pour l'écran de
  lecture. Son plus gros cas, l'ouverture d'un livre, fait 83 lignes, hors `Event::Device`, déjà divisé en petits cas.
- **Pas un simple déplacement** : ses cas partagent une quinzaine de variables locales. Il faudrait une nouvelle
  structure et réécrire presque chaque ligne.
- **Un piège** : 24 `continue` et 6 `break`. Un `continue` saute aussi l'affichage et l'envoi des
  événements en attente, à la fin du tour ; une méthode devrait le signaler à chaque fois.
- **Un essai plus lourd** : câble, partage USB, extinction et réveil programmé ne sont pas exercés par
  l'émulateur.

À la place : quand une PR doit changer un gros cas de la boucle, elle le sort d'abord en fonction, comme le
sont déjà `wake` et `power_off`.

## À ne pas faire

- Répartir `Reader` en plusieurs structures, ou créer un trait par responsabilité : nouvelle architecture sans besoin
  constaté.
- Fusionner les deux codes de sélection (glisser, ajuster), presque identiques : ils ne calculent pas les zones à
  redessiner de la même façon.
- Sortir les cas courts : on lirait deux endroits au lieu d'un.
- Corriger un défaut au passage : la preuve par comparaison ne tiendrait plus. Il va dans sa propre PR.

## Later

- `render` (259 lignes) et `Reader::new` (188) : à découper le jour où on les change.
- La boucle répète quatre fois « tourner l'écran » presque à l'identique, et quatre fois « ouvrir un écran
  par-dessus » : à réunir si l'un des deux doit changer.
- `document/html/engine.rs` (4 804 lignes) et `reader_hub/worker.rs` (4 556) sont presque aussi gros ; hors de
  cette issue, non étudiés.
