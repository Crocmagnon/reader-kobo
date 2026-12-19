# Notes de bas de page en fenêtre — plan d'implémentation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** dans un EPUB, toucher un appel de note ouvre une fenêtre en bas de l'écran avec le texte de la note, sans quitter la page ; les notes de bas de page ne s'affichent plus dans le flux.

**Architecture:** le document EPUB sait extraire, pour un lien, le HTML de la note visée (cible reconnue par `epub:type` / `role`), dans n'importe quel fichier de l'archive. Le lecteur, au toucher d'un lien interne, demande d'abord cette note ; s'il y en a une, il empile une vue `FootnotePopup` qui la met en page avec un `HtmlDocument` (comme le dictionnaire) et la montre page par page. Une règle CSS de `css/epub.css` masque les notes de bas de page dans le flux.

**Tech Stack:** Rust, crate `plato-core` (`crates/core`), tests `cargo test`.

**Spec:** `docs/plans/2026-12-19-footnote-popup-design.md`

## Global Constraints

- Note reconnue par sa cible : l'élément visé par le fragment, ou un de ses ancêtres, a un `epub:type` dont un mot vaut `footnote`, `endnote`, `rearnote` ou `note`, ou un `role` qui vaut `doc-footnote`, `doc-endnote` ou `doc-note`.
- Masqués dans le flux : seulement `epub:type` contenant le mot `footnote` ou `footnotes`, et `role="doc-footnote"`. Notes de fin et encadrés `note` restent affichés.
- Un lien interne qui n'est pas une note garde exactement son comportement (saut à la cible). Si la note ne peut pas être construite, le toucher retombe sur ce saut.
- Le lien de retour de la note (`role="doc-backlink"` ou `epub:type` contenant `referrer`) n'apparaît pas dans la fenêtre.
- Fenêtre : en bas de l'écran, au plus 40 % de la hauteur du lecteur, ajustée à la hauteur du texte quand la note tient en une page ; bordée, fond blanc ; indicateur « n/N » quand N > 1.
- Glisser vers le haut : page suivante de la note ; vers le bas : page précédente.
- Boutons physiques, fenêtre ouverte : « suivant » → page suivante, et ferme la fenêtre sur la dernière ; « précédent » → page précédente, rien sur la première. Ils ne tournent jamais la page du livre tant que la fenêtre est ouverte.
- Toucher hors de la fenêtre la ferme ; toucher dedans ne fait rien.
- Logs (`eprintln!`, comme le reste du lecteur) : note ouverte (URI, octets de HTML, nombre de pages) ; cible introuvable ou pas une note (URI, raison).
- Pas de `CHANGELOG.md` dans ce dépôt : rien à y ajouter.

## Review Focus

- Appel dont l'URI ne porte qu'un fragment (`#ntb-001`, note dans le même fichier) : la note s'ouvre comme pour une note dans un autre fichier. → test dans la tâche 1.
- URI encodée (`chap%202.xhtml#n1`) ou chemin relatif avec `../` : la note est trouvée. → test dans la tâche 1.
- Note dont l'id est porté par un enfant de l'`aside` (`<aside epub:type="footnote"><p id="n1">…`) : reconnue grâce à l'ancêtre. → test dans la tâche 1.
- Feuille du livre qui force `display: block` sur la classe de la note (`.ntb { display: block }`) : la note reste masquée. → test dans la tâche 2.
- Page de note vide ou HTML sans texte (note faite d'une image seule, image non gérée) : la fenêtre ne s'ouvre pas vide, le toucher retombe sur le saut. → test dans la tâche 3.

---

### Task 1: extraire le HTML d'une note depuis l'EPUB

**Files:**
- Modify: `crates/core/src/document/html/dom.rs` (sérialisation d'un nœud)
- Modify: `crates/core/src/document/mod.rs:92-160` (trait `Document`)
- Modify: `crates/core/src/document/epub/mod.rs` (implémentation, tests dans le module `tests` existant)

**Interfaces:**
- Produces:
  - `impl NodeRef { pub fn to_xml(&self, skip: &dyn Fn(NodeRef) -> bool) -> String }` dans `dom.rs` : sérialise le nœud et ses descendants (balises, attributs, texte échappé `&`, `<`, `>`, `"`), en omettant tout nœud pour lequel `skip` renvoie vrai.
  - `pub fn is_note(node: NodeRef) -> bool` dans `epub/mod.rs` : la règle de reconnaissance (Global Constraints), appliquée au nœud et à ses ancêtres.
  - Méthode du trait : `fn note_html(&mut self, offset: usize, uri: &str) -> Option<String> { None }` ; `offset` est une position dans le livre (la page courante), `uri` le texte du lien tel que `links()` le donne.

- [x] **Step 1: écrire les tests qui échouent** (module `tests` de `epub/mod.rs`, avec un helper `notes_document(files: &[(&str, &str)]) -> EpubDocument` bâti comme `source_document`, qui fixe `doc.spine` sur les fichiers donnés)

```rust
#[test]
fn note_in_another_spine_file_is_extracted_without_backlink() {
    let mut doc = notes_document(&[
        ("text/a.xhtml", r#"<html><body><p>Call<a epub:type="noteref" href="b.xhtml#n1">1</a>.</p></body></html>"#),
        ("text/b.xhtml", r#"<html><body><p>More.</p><aside epub:type="footnote" id="n1"><p><a role="doc-backlink" href="a.xhtml">1</a>. Lire <i>Chaos</i>, roman.</p></aside></body></html>"#),
    ]);
    let offset = doc.offset(0);
    let html = doc.note_html(offset, "b.xhtml#n1").unwrap();
    assert!(html.contains("Lire <i>Chaos</i>, roman."));
    assert!(!html.contains("doc-backlink"));
}

#[test]
fn fragment_only_uri_targets_the_current_file() { /* note dans a.xhtml, uri "#n1" → Some */ }

#[test]
fn encoded_and_relative_uris_are_resolved() { /* "../notes/b%20c.xhtml#n1" depuis text/a.xhtml → Some */ }

#[test]
fn note_is_recognised_by_an_ancestor() { /* <aside epub:type="footnote"><p id="n1">… → Some */ }

#[test]
fn endnote_and_role_targets_are_notes() { /* epub:type="rearnote", role="doc-endnote" → Some */ }

#[test]
fn ordinary_internal_link_is_not_a_note() { /* cible <h2 id="c2"> → None */ }

#[test]
fn missing_target_is_none() { /* id absent, fichier absent → None */ }
```

- [x] **Step 2: lancer les tests, ils échouent**

Run: `cargo test -p plato-core note_ 2>&1 | tail -20` (et les autres noms ci-dessus)
Expected: échec de compilation, `note_html` n'existe pas.

- [x] **Step 3: implémenter**

`to_xml` dans `dom.rs`, `is_note` et `note_html` dans `epub/mod.rs`. Résolution de l'URI comme `pending_layout_bytes` le fait pour `Location::LocalUri` (`epub/mod.rs:1053-1058`) : fichier de `offset` via `vertebra_coordinates`, fragment seul → ce fichier, sinon chemin relatif au dossier du fichier, normalisé, puis `percent_decode_str`. Lire le fichier dans `self.archive`, `XmlParser::new(&text).parse()`, `find_by_id(fragment)`, vérifier `is_note`, sérialiser l'élément trouvé avec `to_xml` en omettant les liens de retour, envelopper dans `<html><body>…</body></html>`. Un `eprintln!` pour chaque `None` dû à une cible introuvable ou non note (URI, raison).

- [x] **Step 4: lancer les tests, ils passent**

Run: `cargo test -p plato-core 2>&1 | tail -5`
Expected: tous verts.

- [x] **Step 5: commit** — `git commit -m "EPUB : extraire le HTML d'une note visée par un lien (#84)"`

### Task 2: masquer les notes de bas de page dans le flux

**Files:**
- Modify: `css/epub.css`
- Test: `crates/core/src/document/html/engine.rs` (module `tests`, helper `layout(markup, css, height, y)` existant)

**Interfaces:**
- Consumes: rien.
- Produces: rien (règle CSS).

- [x] **Step 1: écrire le test qui échoue**

```rust
#[test]
fn footnotes_are_hidden_but_endnotes_stay() {
    let css = concat!(include_str!("../../../../../css/epub.css"), ".ntb { display: block }");
    let (_, pages) = layout(r#"<html><body><p>Texte</p>
        <section epub:type="footnotes"><h2>Notes</h2>
        <aside class="ntb" epub:type="footnote" id="n1"><p>Pied</p></aside></section>
        <aside role="doc-footnote"><p>Role</p></aside>
        <aside epub:type="endnote"><p>Fin</p></aside>
        <div epub:type="note"><p>Encadré</p></div></body></html>"#, css, 800, 0);
    let words: Vec<_> = texts(&pages).iter().map(|t| t.text.as_str()).collect();
    assert!(words.contains(&"Texte") && words.contains(&"Fin") && words.contains(&"Encadré"));
    assert!(!words.contains(&"Pied") && !words.contains(&"Role") && !words.contains(&"Notes"));
}
```

- [x] **Step 2: lancer, il échoue** — `cargo test -p plato-core footnotes_are_hidden` → FAIL (« Pied » présent).

- [x] **Step 3: ajouter à `css/epub.css`** des règles `display: none !important` pour `[epub|type~="footnote"]`, `[epub|type~="footnotes"]`, `[role="doc-footnote"]` (le parseur traduit `epub|type` en `epub:type`, `css.rs:262-268`). Si le helper `layout` du test ne passe pas la feuille comme feuille du lecteur, ajuster le test, pas la règle.

- [x] **Step 4: lancer, il passe** — `cargo test -p plato-core 2>&1 | tail -5` → tous verts.

- [x] **Step 5: commit** — `git commit -m "EPUB : masquer les notes de bas de page dans le flux (#84)"`

### Task 3: la vue `FootnotePopup`

**Files:**
- Create: `crates/core/src/view/reader/footnote_popup.rs`
- ~~Create: `css/footnote.css`~~ : abandonné à la revue finale. La fenêtre garde la feuille du lecteur par défaut de `HtmlDocument` (`css/html.css`, avec `css/html-user.css`) et reprend la police, la taille et la graisse du livre.
- Modify: `crates/core/src/view/reader/mod.rs:1-12` (`mod footnote_popup;`)
- Modify: `crates/core/src/view/mod.rs:488` (variante `ViewId::FootnotePopup`)

**Interfaces:**
- Consumes: rien des autres tâches (reçoit du HTML).
- Produces:
  - `pub struct FootnotePopup` qui implémente `View`, `view_id()` = `Some(ViewId::FootnotePopup)`.
  - `pub fn FootnotePopup::new(reader_rect: Rectangle, html: &str, rq: &mut RenderQueue, context: &mut Context) -> Option<FootnotePopup>` : `None` si la note ne donne aucun texte (première page sans mots).
  - Fonctions pures, testées : `fn popup_rect(reader_rect: Rectangle, content_height: i32, margin: i32) -> Rectangle` (bas de l'écran, hauteur = `min(content_height + 2*margin, 40 % de reader_rect)`) ; `fn button_action(page: usize, pages: usize, forward: bool) -> ButtonAction` avec `enum ButtonAction { Page(usize), Close, Nothing }`.

Comportement (Global Constraints) : mise en page par `HtmlDocument::new_from_memory`, `layout(largeur intérieure, hauteur intérieure maximale, context.settings.reader.font_size, dpi)`, la feuille du lecteur par défaut de `HtmlDocument` (le `set_viewer_stylesheet("css/footnote.css")` prévu a été abandonné à la revue finale), pages parcourues à l'ouverture avec `resolve_location(Location::Next(..))` pour connaître N et leurs positions ; hauteur du contenu d'une note d'une page = bas du plus bas des rectangles de `words(Location::Exact(0))`. Rendu : bordure (`THICKNESS_MEDIUM`), fond blanc, pixmap de la page courante, « n/N » en bas à droite si N > 1. Événements, sur le modèle de `QrOverlay` (`reader_hub/qr.rs`) : capture tous les gestes et boutons ; `Tap` hors du rect → `hub.send(Event::Close(ViewId::FootnotePopup))` ; `Swipe` `Dir::North`/`Dir::South` partant du rect → page suivante/précédente ; bouton `Forward`/`Backward` `Released` → `button_action`. Rafraîchissement partiel (`UpdateMode::Gui`) du rect à l'ouverture et à chaque page.

- [x] **Step 1: tests qui échouent** (dans le fichier)

```rust
#[test]
fn short_note_fits_its_content() {
    let r = popup_rect(rect![0, 0, 1000, 1400], 100, 20);
    assert_eq!((r.min.y, r.max.y), (1400 - 140, 1400));
}
#[test]
fn long_note_is_capped_at_forty_percent() {
    let r = popup_rect(rect![0, 0, 1000, 1400], 2000, 20);
    assert_eq!(r.height(), 560);
}
#[test]
fn forward_on_last_page_closes_and_backward_on_first_does_nothing() {
    assert_eq!(button_action(0, 2, true), ButtonAction::Page(1));
    assert_eq!(button_action(1, 2, true), ButtonAction::Close);
    assert_eq!(button_action(0, 2, false), ButtonAction::Nothing);
    assert_eq!(button_action(1, 2, false), ButtonAction::Page(0));
}
#[test]
fn note_without_text_gives_no_popup() { /* new(..., "<html><body><p></p></body></html>", …) == None, avec Context de test si le dépôt en a un ; sinon tester la fonction qui compte les mots de la première page */ }
```

- [x] **Step 2: lancer, ils échouent** — `cargo test -p plato-core footnote_popup` → échec de compilation.
- [x] **Step 3: implémenter** la vue.
- [x] **Step 4: lancer, ils passent** — `cargo test -p plato-core 2>&1 | tail -5` → tous verts.
- [x] **Step 5: commit** — `git commit -m "Vue de fenêtre de note (#84)"`

### Task 4: ouvrir la fenêtre au toucher d'un appel

**Files:**
- Modify: `crates/core/src/view/reader/mod.rs:4418-4446` (branche lien interne du `Tap`)

**Interfaces:**
- Consumes: `Document::note_html(offset, uri)` (tâche 1), `FootnotePopup::new(...)` (tâche 3).

- [x] **Step 1: brancher** : dans la branche `else` qui construit `Location::LocalUri(self.current_page, link.text.clone())`, avant `show_loading_for`, appeler `doc.note_html(self.current_page, &link.text)` (verrou relâché avant de créer la vue) ; si `Some(html)` et que `FootnotePopup::new(self.rect, &html, rq, context)` rend `Some`, pousser la vue dans `self.children`, logguer « note ouverte » (URI, octets, pages), `return true`. Sinon, code actuel inchangé. Les liens `http(s)` ne passent pas par `note_html` (le test d'URI externe vient avant ou `note_html` rend `None` pour eux sans log).
- [x] **Step 2: vérifier la compilation et les tests** — `cargo test --workspace --locked 2>&1 | tail -5` → tous verts ; `cargo clippy -p plato-core 2>&1 | grep -c warning` pas plus qu'avant la branche.
- [x] **Step 3: commit** — `git commit -m "Lecteur : une note s'ouvre en fenêtre au toucher de son appel (#84)"`

### Task 5: essai sur la liseuse

- [x] Construire avec `tools/kobo-build.sh` et copier `dist/` dans `.adds/reader-kobo/` de la Libra Colour, comme le décrit `README.md` (lire `.kobo/version` du point de montage avant d'écrire ; reader-kobo quitté pendant la copie).
- [x] *Fiers de hache*, « Le Jour de Crôm » : appel 1 → fenêtre « 1. Lire *Chaos sous la montagne*, roman. », la page ne bouge pas ; toucher hors → fermée ; les quatre notes absentes de la fin du chapitre ; un lien du sommaire saute toujours au chapitre.
- [x] Boutons physiques, fenêtre ouverte : « suivant » ferme (note d'une page) sans tourner la page du livre.
- [x] Note longue (autre livre, ou EPUB d'essai fabriqué) : glisser et boutons parcourent les pages, « n/N » affiché.
- [x] Essais faits par Gabriel sur la Libra Colour ; une issue `à tester` garde ce qui n'a pas pu l'être (H₂O).

### Retouches après le premier essai (2026-12-19)

L'essai sur la Libra Colour a relevé des défauts d'affichage et le cas des notes avec image (voir le design, section des retouches).

- [x] Point (séparateur du lien retour) en tête de note.
- [x] Ligne blanche en haut, texte trop bas, bas des g et ç coupé : la fenêtre est cadrée sur les lignes d'encre de la page 0, sans toucher au moteur ; marges gauche et droite du lecteur ; log des mesures.
- [x] Lien « Voir l'image » vers la visionneuse plein écran ; « Cette note n'a pas de texte. » quand la note n'a qu'une image.
- [x] Retouches de la relecture : avertissement clippy, marge par défaut calculée à 300 dpi comme le moteur, image `data:` non résolue et absente du log.
- [x] Deuxième essai sur la Libra Colour : haut de la fenêtre, g et ç, marges, retour au livre, boutons physiques et note longue (Task 5).

### Retouches après le deuxième essai (2026-12-19)

- [x] « Voir l'image » dessiné avec la police de l'interface, hors des marges : il devient un paragraphe-lien ajouté à la fin de la note, mis en page avec elle.
- [x] Appels de note rendus au niveau du texte (la Libra Colour ignore la feuille du livre) : `css/epub.css` met en exposant les appels `noteref` et `doc-noteref`, ainsi qu'un `<sup>` ou un `<span>` à l'intérieur, sans double réduction dans un `<sup>`.
- [x] Troisième essai sur la Libra Colour, avec le livre de test enrichi (appels 7 à 10) : lien et appels OK.
