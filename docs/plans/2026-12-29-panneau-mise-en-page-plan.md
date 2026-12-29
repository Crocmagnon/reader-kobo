# Panneau de mise en page : plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:subagent-driven-development ou superpowers:executing-plans, tâche par tâche.

**But :** une seule mise en page pour tous les EPUB et HTML, réglée dans un panneau ouvert par « Aa », et des barres de livre réduites à l'essentiel.

**Architecture :** une fonction unique du lecteur écrit le réglage dans `context.settings.reader` et refait la mise en page depuis l'ancre. Le panneau est une vue enfant qui émet des événements et ne touche ni au document ni aux réglages.

**Conception :** `docs/plans/2026-12-29-panneau-mise-en-page-design.md`

## Contraintes globales

- PR 1 : tâches 1 à 4. PR 2 : tâche 5. PR 3 : tâche 6. PR 4 : tâche 7.
- Pas : taille 0,5 ; interligne 0,1 (1,0 à 2,5) ; marges 1 mm ; graisse 0,5 (−3 à +3). Taille et marges bornées par `min/max-font-size` et `min/max-margin-width`.
- Ce qui ne change pas : barres et marge d'écran des PDF, DjVu et images ; calculatrice ; mode recherche ; mise en page des pages temporaires (`from_html`).
- Les champs par livre de `ReaderInfo` restent dans la structure et dans les métadonnées enregistrées ; `themes` reste dans `Settings`.
- Textes du panneau en français, décimales avec une virgule.
- Ne jamais committer `state.md`, `Settings.toml` ni `.thumbnail-cache/`.

## Points à surveiller

- « + » plusieurs fois puis « − » autant : même page (tâche 1).
- Page tournée au bouton, panneau ouvert, puis « + » : on reste sur la nouvelle page (tâche 1).
- Appui juste après une remise en page, pendant la préparation des pages voisines : pris en compte (tâche 1).
- Livre avec une taille propre dans ses métadonnées : ouvert, cherché, compté et tourné avec le réglage commun (tâche 1).
- Livre avec une retouche CSS citant `%FONTSIZE%` : elle suit le panneau (tâche 1).

### Tâche 1 : un seul réglage, sans perte de position ni d'appui

**Fichiers :** créer `crates/core/src/view/reader/layout_setting.rs` ; modifier `view/reader/mod.rs`, `document/mod.rs` (tests).

**Produit :**
- `enum LayoutSetting { FontSize(f32), LineHeight(f32), MarginWidth(i32), FontWeight(f32), FontFamily(String), TextAlign(TextAlign) }`
- `enum Stepper { FontSize, LineHeight, MarginWidth, FontWeight }` ; `Stepper::next(self, up: bool, settings: &ReaderSettings) -> Option<LayoutSetting>` : multiple voisin dans le sens demandé, `None` à la borne ; `Stepper::text(self, settings: &ReaderSettings) -> String`.
- `Reader::apply_layout(&mut self, setting: LayoutSetting, hub, rq, context)`.

**Décisions :**
- `apply_layout` attend le verrou du document au lieu du test `Arc::strong_count(&self.doc) > 1`, qui abandonne l'appui. Le panneau n'existe pas pendant une recherche.
- Elle calcule la position avec `relayout_position` et `relayout_anchor`, sans remettre l'ancre à `None` ; l'ouverture du panneau la remet à `None`. L'ancre change déjà d'elle-même quand la page affichée a changé.
- Elle réapplique `extra_css`, met `margin_applied` à `true` pour une marge, met `self.font_size` à jour, vide `cache` et `text`, puis redessine. L'indicateur de chargement (`likely_slow`) est conservé.
- Tous les calculs de mise en page lisent `settings.reader` : ouverture, `resize`, recherche, comptage des pages, notes de bas de page, bascule de la barre de progression. `screen_margin_width`, `extra_css` et `show_progress_bar` restent propres au livre.

- [x] Tests vus en échec d'abord : `Stepper::next` pour 11,3 → 11,5 et 11,0 ; 11,5 → 12,0 ; bornes → `None` ; 1,2 → 1,3 sans dérive après 13 pas ; textes « 11,5 », « 12 », « 1,2 », « 5 mm », « 0 », « +0,5 », « −1 ». Au niveau du document, sur `contrib/unicode_test.epub` : cinq « + » puis cinq « − » de taille rendent le même offset ; après un changement de page, l'ancre est la nouvelle page.
- [x] Implémenter ; `grep` ne trouve plus de lecture de `r.font_size`, `font_family`, `font_weight`, `margin_width`, `text_align`, `line_height` d'un `ReaderInfo` dans `view/reader/` ; `cargo test -p plato-core` vert ; commit.

### Tâche 2 : le panneau

**Fichiers :** créer `view/reader/layout_panel.rs` ; modifier `view/mod.rs`, `view/reader/mod.rs`, `view/icon.rs` ; icône « Aa » en SVG à côté des autres.

**Produit :**
- `LayoutPanel::new(rect: Rectangle, settings: &ReaderSettings, context: &mut Context)`, `update(&mut self, settings: &ReaderSettings, rq)`, `LayoutPanel::rect_in(screen: Rectangle) -> Rectangle`.
- `ViewId::LayoutPanel` ; `Event::StepLayout(Stepper, bool)`. `Stepper` est donc visible depuis `view/mod.rs`.
- Une ligne réutilisable « libellé, −, valeur, + » dans `view/stepper_row.rs` : `StepperRow::new(rect, label: String, value: String, down: Option<Event>, up: Option<Event>)`, `None` grisant le bouton. La modale de lumière s'en servira.

**Décisions :**
- Portrait : six lignes ; paysage : deux colonnes de trois. Au plus la moitié de la hauteur de l'écran.
- Police et Alignement rouvrent les menus existants sans « Use default » ; leurs choix passent par `apply_layout`.
- Le panneau prend tous les gestes et touchers ; un appui dehors envoie `Close(ViewId::LayoutPanel)`. Il laisse passer les boutons physiques.
- Fermeture : `save_toml` vers `SETTINGS_PATH`, erreur notifiée. `resize` et la mise en veille le ferment aussi. `might_rotate` ne le mentionne pas.

- [x] Tests vus en échec d'abord : `rect_in` en 1264×1680 et 1680×1264 (hauteur ≤ moitié, collé en bas) ; un appui sur chaque moitié d'une `StepperRow` rend le bon événement, aucun pour un bouton grisé. Sans `Context` de test commode, tester des fonctions pures et le dire dans la PR.
- [x] Implémenter ; `cargo test -p plato-core` vert ; commit.

### Tâche 3 : les barres du livre, sans thèmes

**Fichiers :** `view/reader/{mod,tool_bar,scrubber,bottom_bar}.rs`, `view/page_label.rs`, `view/theme.rs` (supprimé), `view/mod.rs`, `settings/mod.rs`.

**Décisions :**
- EPUB et HTML : `toggle_bars` ne crée plus ni `ToolBar` ni `Scrubber`. Dans `BottomBar`, « Aa » remplace la flèche gauche et la recherche la flèche droite ; pages temporaires : pas de « Aa ». PDF : inchangé, flèches comprises.
- Un appui sur le numéro de page d'un EPUB ou HTML bascule le `Scrubber` au-dessus du bandeau, avec son trait de séparation. Son icône gauche devient « n° » (`Toggle(ViewId::GoToPage)`) ; il n'a plus d'icône de recherche. Accueil, PDF et recherche gardent l'appui actuel.
- Supprimer la branche « reflowable » de `ToolBar`, les menus de valeurs du lecteur devenus inaccessibles, `SetDefault`, `UseReaderDefault`, `ResetToDefaults`, `line_height_gradient`, tout le code des thèmes, `__inverted` et `__uninverted` compris. Garder `Theme` et `Settings::themes` pour ne pas perdre la liste.
- Une zone touchée noircit en entier : `LabeledIcon` compris, encore utilisé par les PDF et la calculatrice.

- [x] Test vu en échec d'abord : un `Settings.toml` avec des `themes` et `line-height-gradient` se charge, et les thèmes survivent à un enregistrement.
- [x] Implémenter ; `cargo test --workspace` vert, sans nouvel avertissement ; commit.

### Tâche 4 : scénario, documentation, PR 1

**Fichiers :** `tools/e2e/run.py`, `tools/e2e/README.md`, `crates/emulator/src/control.rs`, `doc/MANUAL.md`, `doc/THEMES.md` (supprimé, liens compris), `README.md`, `docs/decisions/2026-12-29-mise-en-page-unique.md`.

- [x] `tools/emu state` donne `layout` (`font_size`, `line_height`, `margin_width`) et `panel` (booléen) dans un livre.
- [x] Scénario `layout_for_every_book` : panneau ouvert ; trois « + » sur la taille : +1,5 ; trois « − » : même `page` ; un « + » ; bouton de page, puis « − » et « + » : même page ; appui dehors : panneau fermé, page inchangée, `Settings.toml` à jour ; un second livre dont les métadonnées portent une autre taille s'ouvre avec le réglage commun ; rotation panneau ouvert : fermé. Adapter les coordonnées des scénarios existants.
- [x] ADR : réglage unique, valeurs par livre ignorées mais gardées, thèmes retirés ; options B et C rejetées. Compléter l'ADR de l'ancre : elle sert aussi au panneau.
- [x] Captures regardées : barres, slider ouvert, panneau, en portrait et en paysage.
- [x] Suite complète verte et sous 3 min 30, durée avant et après dans la PR ; PR brouillon vers `Crocmagnon/reader-kobo`.
- [ ] Relecture indépendante, puis essai de Gabriel sur liseuse : lisibilité, rapidité d'un appui dans un gros livre, traces d'affichage.

### Tâche 5 : l'état de la synchro, PR 2

**Fichiers :** créer `view/reader/sync_line.rs` ; modifier `view/reader/mod.rs`, `reader_hub/ui.rs`, `tools/e2e/run.py`.

**Produit :** `SyncLine::new(rect: Rectangle, text: String)`, `update(&mut self, text: String, rq)`.

**Décisions :**
- Texte : `reader_hub::status_text(context)`, sinon « Synchroniser ». Créée par `toggle_bars` au-dessus du bandeau si `reader_hub::book_open` et livre non temporaire, hors recherche : la condition de l'entrée « Synchroniser » du menu, qui reste jusqu'à #167. reader-hub ne livre que des EPUB, donc jamais dans un PDF. Le slider s'ouvre au-dessus d'elle.
- Mise à jour sur `Event::ReaderHub(Notice::Status(_))`, une fois l'état de la session changé. Un appui envoie `Select(EntryId::ReaderHubSync)`.
- `ManualDone` et le message de départ ne notifient pas quand la vue porte une `SyncLine`. Les barres fermées en cours de synchro, la notification finale s'affiche.

- La suite de bout en bout dépasse déjà sa limite de 3 min 30 par moments : l'alléger d'abord, sans retirer une vérification. Piste : les scénarios de veille attendent les vrais délais (3 s, 15 s, 20 s) ; `Delays` porte déjà les deux premiers, y ajouter la limite de 20 s et laisser l'émulateur lire des délais plus courts dans une variable d'environnement que `run.py` donne. Ensuite seulement, essayer d'autres valeurs de `WORKERS`.

- [x] Suite allégée, durée avant et après mesurée.
- [x] Scénario vu en échec d'abord : barres ouvertes, appui sur la ligne, « Synchronisation… » puis « Synchronisé à … », `notification` toujours nul ; barres fermées, notification présente. `tools/emu state` donne `sync_line`.
- [x] Implémenter ; suite complète verte.
- [x] Relecture, essai de lisibilité sur liseuse (Sage, 2026-12-29 ; #188).

### Tâche 6 : la modale de luminosité, PR 3 (#156)

Conception : « Modale de luminosité ».

- [x] Scénario de bout en bout ou test vu en échec d'abord : modale ouverte, « Invert Colors » bascule l'inversion et son état affiché, modale toujours ouverte ; un `Settings.toml` avec `frontlight-presets` se charge ; le geste de coin bascule la lumière même avec deux préréglages dans le fichier.
- [x] Implémenter ; retirer le code des préréglages, `doc/` à jour ; captures en portrait et en paysage.
- [x] Relecture, essai sur liseuse (Sage, 2026-12-30 ; #190).

### Tâche 7 : le menu hamburger, PR 4 (#167), empilée sur la PR 3

```
Rotation         ▸  Auto, Portrait, Landscape, Ignore, puis 0, 90, 180, 270
Button Scheme    ▸  (inchangé, liseuses à boutons)
────────
USB Connect
System           ▸  About, System Info, SSH ▸, Touch Events, Rotation Values
Quit             ▸  Restart, Reboot, Quit
```

- Partent du menu : « Synchroniser » (la ligne de synchro s'affiche à la même condition), « Wi-Fi » (l'icône de la barre a les mêmes choix), « Invert Colors » (dans la modale de luminosité), « Applications ». Dictionary, Translate et Wikipedia restent par l'appui long sur un mot.
- Sketch et Calculator sont supprimés, réglages compris. Un `Settings.toml` qui a leurs réglages se charge toujours ; les dessins enregistrés sur la liseuse ne sont pas touchés.
- Sans gyroscope, « Rotation » ne contient que les quatre angles. « SSH » garde sa condition (`context.ssh`). La condition de modèle sur Restart et Reboot reste.
- Les entrées sont construites dans l'ordre, sans insertion à une position comptée à la main.

- [x] Tests vus en échec d'abord : contenu du menu à l'accueil et dans un livre, avec et sans gyroscope, boutons et SSH ; ancien `Settings.toml` chargé.
- [x] Implémenter ; sous-menu « SSH » dans « System » : affichage et fermeture vérifiés ; `doc/`, `README.md` et `contrib/Settings-sample.toml` à jour ; captures en portrait et en paysage.
- [x] Relecture, essai sur liseuse (Sage, 2026-12-30 ; #191).
