# Notes de bas de page en fenêtre — design

Date : 2026-12-19 · Statut : approuvé par Gabriel le 2026-12-19 · Issue : https://github.com/Crocmagnon/reader-kobo/issues/84

## Intention

Dans un EPUB, toucher un appel de note (« ¹ ») doit montrer le texte de la note sans quitter la page lue. Aujourd'hui, le lecteur suit l'appel comme n'importe quel lien interne : il saute à la note, affichée comme un bloc ordinaire à la fin du chapitre, et il faut toucher le numéro de la note pour revenir.

Cas d'origine : *Fiers de hache* (John Lang), chapitre « II - Le Jour de Crôm ». Appels dans `chap2.xhtml` :

```html
<a class="apnb" epub:type="noteref" role="doc-noteref" href="chap2-2.xhtml#ntb-001">1</a>
```

Notes dans un autre fichier du spine, `chap2-2.xhtml` :

```html
<section class="defnotes" epub:type="footnotes">
  <aside class="ntb" epub:type="footnote" id="ntb-001" role="doc-footnote">
    <p><a href="chap2.xhtml#ap_ntb-001-1" epub:type="referrer" role="doc-backlink">1</a>. Lire <i>Chaos sous la montagne</i>, roman.</p>
  </aside>
  …
</section>
```

## Objectifs

- Toucher un appel dont la cible est une note ouvre une fenêtre en bas de l'écran, par-dessus la page, avec le texte de la note.
- Une note plus haute que la fenêtre se lit page par page, en glissant vers le haut ou vers le bas.
- Toucher hors de la fenêtre la ferme ; la page lue n'a pas bougé.
- Les notes ne s'affichent plus dans le flux du texte (fin de chapitre).

## Non-objectifs

- Note placée en bas de la page même (envisagée, abandonnée par Gabriel le 2026-12-19 : touche à toute la pagination).
- Défilement continu au pixel : rend mal sur e-ink (traînées, rafraîchissements).
- Formats autres qu'EPUB (PDF, DjVu, CBZ, HTML seul).

## Anti-objectifs

- Un lien interne qui n'est pas une note change de comportement : il doit toujours sauter à sa cible.
- Une note devient inaccessible : si la fenêtre ne peut pas être construite (cible introuvable, fichier illisible), le toucher retombe sur le saut actuel.

## Contraintes

- La note peut être dans un autre fichier du spine que l'appel : on la lit dans l'archive, pas dans le display list de la page.
- La mise en page des chapitres est cachée sur disque (`document/epub/cache.rs`), clé par version de reader-kobo : masquer les notes change la mise en page, une nouvelle version suffit à invalider le cache.

## Approches

1. **Fenêtre par-dessus la page, en bas de l'écran, défilement par pages** — retenue. Reprend le mécanisme du dictionnaire et de la traduction (`HtmlDocument` rendu dans une image, une page à la fois).
2. **Plein écran via `Event::OpenHtml`**, comme la liste des annotations : presque gratuit, mais on perd la page de vue. Écartée : ce n'est pas une fenêtre.
3. **Note en bas de la page même** : réserver la place pendant la pagination (31 contrôles du bas de page dans `engine.rs`). Écartée par Gabriel au profit de la fenêtre.

Le défilement continu au pixel a été écarté d'emblée (e-ink).

## Ce qui est décidé

**Reconnaître une note par sa cible.** Un lien est une note si l'élément visé par son fragment (`#id`) est, ou se trouve dans, un élément dont `epub:type` contient `footnote`, `endnote`, `rearnote` ou `note`, ou dont `role` vaut `doc-footnote`, `doc-endnote` ou `doc-note`. L'attribut de l'appel (`noteref`) n'est pas exigé : la cible fait foi, ce qui couvre les livres qui balisent la note mais pas l'appel. On ne modifie ni le moteur de mise en page ni le display list pour savoir qu'un lien est une note.

**Lire la note.** Nouvelle méthode du trait `Document`, avec une implémentation par défaut qui renvoie `None` et une implémentation pour l'EPUB : à partir de la position courante et de l'URI du lien (relative au fichier de l'appel, comme le fait déjà `Location::LocalUri`), elle charge le fichier visé depuis l'archive, le parse, trouve l'élément par son id (`find_by_id` existe dans `dom.rs`), vérifie que c'est une note (règle ci-dessus) et renvoie son HTML. Le lien de retour (`doc-backlink` / `epub:type="referrer"`) est retiré du HTML de la fenêtre ou rendu inerte : dans la fenêtre il ne mène nulle part d'utile.

**Toucher un lien** (`view/reader/mod.rs`, branche du lien interne `Location::LocalUri`) : avant de résoudre la cible, demander la note au document ; si elle existe, ouvrir la fenêtre au lieu de sauter. Sinon, comportement actuel inchangé.

**La fenêtre.** Une vue enfant du lecteur, sur le modèle de `QrOverlay` pour l'empilement et la fermeture :

- en bas de l'écran, sur toute la largeur moins une marge, au plus 40 % de la hauteur environ, bordée, fond blanc ;
- le texte est mis en page par un `HtmlDocument` à la taille de la zone intérieure, avec la police et la taille du lecteur, la feuille de style du livre n'est pas reprise (les feuilles `css/html.css` et `css/html-user.css` du lecteur s'appliquent : italique, gras, exposant) ;
- une note qui tient en une page donne une fenêtre ajustée à sa hauteur, pas une fenêtre vide aux trois quarts ;
- plusieurs pages : glisser vers le haut montre la suite, vers le bas la page précédente ; un indicateur « 1/2 » en bas à droite ;
- les boutons physiques de page (Libra Colour) agissent sur la fenêtre tant qu'elle est affichée, au lieu de tourner la page du livre (Gabriel) : « suivant » montre la page suivante de la note, « précédent » la page précédente ; sur la dernière page, « suivant » ferme la fenêtre, sur la première, « précédent » ne fait rien (proposition, pour enchaîner lecture de la note et retour au texte d'un seul geste) ;
- toucher hors de la fenêtre la ferme ; toucher dedans ne fait rien, sauf sur le lien « Voir l'image » (pas d'autres liens dans la note pour cette version) ;
- la marge haute du premier paragraphe n'ajoute pas de ligne blanche, et les jambages du bas (g, ç) ne sont pas coupés ; les marges gauche et droite sont celles du lecteur (essai du 2026-12-19, Gabriel) ;
- une note qui contient une image (seule ou avec du texte) se termine par un lien « Voir l'image », dernier paragraphe ajouté au HTML de la note avant la mise en page (href réservé, libellé constant, le chemin de l'image n'est pas dans le HTML) : le moteur le met en page avec la police, la taille, la graisse, les marges et le style de lien de la note, sur une note longue à la fin de la dernière page. Un toucher dans la fenêtre qui tombe sur ce lien de la page affichée (position convertie en point de la page, en tenant compte de la marge de la fenêtre et du cadrage de la page 0 sur l'encre) ouvre la première image de la note dans la visionneuse plein écran du lecteur (celle de l'appui long sur une image du texte) ; ailleurs, le toucher garde son comportement. Sans texte, la fenêtre affiche « Cette note n'a pas de texte. » suivie du lien. Image introuvable dans l'archive : pas de lien, comportement d'une note sans texte (saut, log). Le premier essai dessinait le libellé à la main dans la bande du bas : police de l'interface, hors des marges, Gabriel l'a jugé laid (essai du 2026-12-19) ;
- rafraîchissement partiel de la zone de la fenêtre à l'ouverture et à chaque page, complet du lecteur à la fermeture.

**Masquer les notes dans le flux.** Seules les notes de bas de page sont masquées (`display: none` dans la mise en page EPUB) : les éléments dont `epub:type` contient `footnote` ou `footnotes` (le conteneur, pour que son éventuel titre ne reste pas seul) ou dont `role` vaut `doc-footnote`. Les notes de fin (`endnote`, `rearnote`, `doc-endnote`, et leurs conteneurs) restent affichées : elles forment souvent un chapitre « Notes » de la table des matières que certains lecteurs parcourent ; la fenêtre s'ouvre quand même sur leurs appels. Les encadrés `epub:type="note"` restent affichés : rien ne les appelle forcément, les masquer les rendrait inaccessibles. La règle de masquage est donc plus étroite que celle de reconnaissance (mon choix).

**Appels de note en exposant.** Beaucoup de livres (*Fiers de hache*, le livre de test) marquent l'appel par `<a epub:type="noteref">` ou `role="doc-noteref"` sans `<sup>`, et il est alors rendu au niveau du texte (essai du 2026-12-19, Gabriel). `css/epub.css` met en exposant ces éléments (`vertical-align: super`, `font-size: 0.83em`, comme `sup` dans `css/html.css`). Un appel déjà dans un `<sup>` ne reçoit que `font-size: 1em` (règle descendante `sup [epub|type~="noteref"]`) : il ne rapetisse pas deux fois, et il monte, ce que le moteur ne faisait pas pour un `<a>` dans un `<sup>` (`vertical-align` n'est pas hérité par un élément en ligne). Un élément en ligne à l'intérieur de l'appel (`<a epub:type="noteref"><sup>5</sup></a>`, `<span>`) reçoit `font-size: 1em` et `vertical-align: super` (règle `[epub|type~="noteref"] *`) : il a la taille et la hauteur d'un `<sup>` simple, sans reprendre 0.83em de l'appel. Une règle du livre qui met déjà l'appel en exposant par sa classe donne le même rendu : les propriétés se remplacent, elles ne s'additionnent pas.

**Observabilité.** Une ligne de log quand une note est ouverte (URI, taille du HTML, nombre de pages) et quand une cible n'est pas une note ou est introuvable (URI, raison), pour diagnostiquer un livre où la fenêtre ne s'ouvre pas.

## Laissé au constructeur

- Comment masquer les notes : règle CSS dans `css/epub.css` si le parseur gère les sélecteurs sur `epub:type` (à vérifier, `css.rs` gère `[attr~=value]` mais le nom avec `:` est à tester), sinon test dans `build_display_list`.
- Nom et signature exacte de la méthode du trait.
- Hauteurs, marges et taille de police exactes de la fenêtre.
- Seuil exact de glissement (reprendre celui du dictionnaire).

## Vérification

- Tests unitaires : reconnaissance d'une note par sa cible (footnote, endnote, role, ancêtre), lien interne ordinaire non reconnu, note dans un autre fichier du spine, lien de retour retiré, note de bas de page et conteneur `footnotes` masqués dans la mise en page, note de fin et encadré `note` toujours affichés.
- Sur la liseuse, *Fiers de hache*, chapitre « Le Jour de Crôm » : toucher l'appel 1 ouvre la fenêtre avec « 1. Lire *Chaos sous la montagne*, roman. », la page ne bouge pas ; toucher hors de la fenêtre la ferme ; les quatre notes n'apparaissent plus à la fin du chapitre ; un lien du sommaire saute toujours au chapitre.
- Note longue : à trouver dans un autre livre de la liseuse ou à fabriquer ; glisser montre la suite.
- Sur la Libra Colour, fenêtre ouverte : les boutons de page tournent les pages de la note, pas celles du livre ; sur la dernière page, « suivant » ferme la fenêtre et la page du livre n'a pas bougé.

## Plus tard

- Liens actifs dans la fenêtre (note qui renvoie à une autre note).
- Livres sans balisage sémantique : fait pour un appel numéroté ou en astérisque dont la cible commence par un lien de retour vers lui (#361, *Le Huitième Sortilège*). Ces notes restent affichées dans le flux. Restent les notes sans lien de retour, et celles en plusieurs paragraphes dont seul le premier porte l'identifiant (la fenêtre ne montre que lui). Autres cas vus à la relecture, sans livre connu qui les montre :
  - le lien saute encore : ancre de retour vide à côté de l'appel (`<a id="r1"></a><a href="…">1</a>`), crochet hors du lien de retour (`[<a href="…">1</a>]`), appel en exposant Unicode (`¹`), numéro et texte dans deux blocs (`dt` et `dd`, cellules d'un tableau) ;
  - la fenêtre en montre trop : cible posée entre les blocs, dans un conteneur de plusieurs notes ;
  - la fenêtre s'ouvre à tort : lien de retour vers un conteneur de l'appel (index numéroté), ou paragraphe du texte qui commence par son appel, quand on touche le lien de retour de sa note.
- Plusieurs images dans une note : seule la première est proposée (« Voir les images (n) » si un livre le demande).
- Image en petit dans la fenêtre (demande de donner à `HtmlDocument` un accès à l'archive et de borner la taille de la vignette).
- `<svg>` en ligne dans une note : pas de lien.
- Reprendre la feuille de style du livre dans la fenêtre.
- Formats autres qu'EPUB (le HTML seul a le même moteur).
- Un fichier du spine fait seulement de notes de bas de page devient une page blanche (`build_display_list` garde une page avec un `Marker`) ; le cas d'origine n'est pas concerné (`chap2-2.xhtml` contient aussi du texte). Sauter ces fichiers touche les tournes de page : à faire si un livre réel le montre.
- Une note de bas de page qu'aucun appel ne vise disparaît du texte. Ne masquer que les notes appelées demanderait de recenser les appels de tout le livre avant la mise en page (appel et note souvent dans deux fichiers) : à faire si un livre réel le montre.
- Surlignages, annotations ou signets posés autrefois dans une note de bas de page deviennent invisibles (rien n'est effacé du stockage) ; une position de lecture sauvegardée dans une note se résout vers la page voisine. Accepté (mon choix, signalé à Gabriel).
- Une règle de livre `display: block !important` sur une classe de note l'emporte sur la règle du lecteur (les feuilles du livre viennent après la feuille du lecteur, `style.rs` : le dernier `!important` gagne) : à traiter dans le moteur de mise en page plutôt qu'en CSS si un livre réel le montre.
