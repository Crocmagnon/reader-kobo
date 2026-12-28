# Synchroniser sans fermer le livre : plan d'implémentation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** synchroniser un livre reader-hub sans le fermer, à la main ou à la mise en veille, et demander avant de suivre une position venue d'ailleurs.

**Architecture:** le worker existant détecte la position candidate (fonction pure du domaine) et l'annonce avant les téléchargements. La session de `reader_hub/ui.rs` garde la question en attente jusqu'à ce que le livre soit à l'écran, le lecteur l'affiche et enregistre avant de répondre. Pour la veille, le worker reçoit une demande numérotée, sans téléchargement, et annonce toujours sa fin ; l'enchaînement de la veille, commun à la liseuse et à l'émulateur (`sleep.rs`), attend cette fin ou 20 s avant de couper le Wi-Fi.

**Tech Stack:** Rust (`crates/core`, `crates/plato`, `crates/emulator`), `cargo test --workspace --locked`, scénarios `tools/e2e/run.py` (Python, pile locale de reader-hub).

**Spec:** `docs/plans/2026-12-28-sync-livre-ouvert-design.md`

## Global Constraints

- La page lue ne bouge jamais sans accord ; aucune position n'est perdue ni écrasée sans l'avoir demandé.
- Textes exacts : « Synchroniser », « Synchronisation… », « Position plus récente trouvée », « Ici : », « Reçue : », « Rester ici », « Y aller ». La notification de fin reprend `StatusLine::to_string()`.
- La question n'apparaît qu'après une synchro manuelle ou de veille.
- Limite de la synchro de veille : 20 s, constante de `sleep.rs`. Les délais existants (3 s, 15 s) ne changent pas.
- Rien ne se dessine sur l'écran de veille.
- Rien ne change pour : la veille depuis l'accueil, la veille du Kindle Voyage, le partage USB, l'extinction, le redémarrage, le serveur.
- Aucun nouveau champ dans le fichier d'état du client (`ClientState`).
- Traces avec `eprintln!`, préfixe `reader-hub:`. Pas de `CHANGELOG.md` dans ce dépôt.
- Un seul gros processus à la fois ; `target/e2e` et l'émulateur sont une ressource exclusive.

## Review Focus

- Fermer le livre pendant la requête, sans page tournée : la position reçue n'est pas écrasée par l'ancienne page. → tâche 2.
- Page immobile après un redémarrage, question restée sans réponse : rien ne part. → tâche 2.
- Répondre puis fermer le livre pendant que les téléchargements continuent : la réponse et la dernière page survivent. → tâche 2.
- Convertir une position candidate ne doit pas faire passer la page immobile pour une page tournée. → tâche 2.
- Plantage juste après une réponse : la bibliothèque sur disque contient déjà la page choisie. → tâche 5.
- Wi-Fi connecté pendant les 3 s qui suivent l'écran de veille : la synchro en cours le voit. → tâche 9.
- Réveil puis nouvelle veille avant la fin de la première synchro : l'ancienne fin n'écourte pas la nouvelle attente. → tâches 7 et 9.
- Réveil sans nouvelle veille, ou fin reçue après la limite : la liseuse ne se rendort pas toute seule. → tâche 9.
- Déplacer la veille dans `plato_core` ne change rien à la veille ordinaire, charge, étui et Voyage compris. → tâche 8.

## PR 1 : synchro à la main et question

Branche `sync-livre-ouvert` (conception et plan compris).

### Task 1: règles du domaine

**Files:**
- Modify: `crates/core/src/reader_hub/domain/types.rs`, `domain/adopt.rs` (tests dans le module `tests` de `adopt.rs`)
- Modify: `crates/core/src/reader_hub/worker.rs` (appel d'`adopt`, sans changer son comportement)

**Interfaces — Produces:**

```rust
// types.rs
pub struct Candidate { pub id: String, pub position: Position, pub position_rev: i64, pub write_id: String }
pub enum Choice { Go, Stay }
// adopt.rs
pub fn candidate(state: &ClientState, sent: &[String], reply: &Reply,
                 held: &BTreeMap<String, String>, open: Option<&str>) -> Option<Candidate>;
pub fn answer(state: &mut ClientState, c: &Candidate, choice: Choice) -> bool; // false : sans effet
pub fn adopt(state, sent, reply, held, open: &[&str]) -> Plan; // était Option<&str>
```

- [x] **Step 1: écrire les tests qui échouent**, avec les fixtures `client`, `manifest`, `doc`, `server_state`, `held`. Point de départ : révision adoptée 3, position locale `pos(0.1)`.

| Test | Situation | Attendu |
|---|---|---|
| `foreign_position_is_a_candidate` | réponse révision 4, écriture « other », 0,5, livre ouvert | `Some`, avec ces valeurs |
| `candidate_can_be_behind` | idem à 0,05 | `Some` |
| `no_candidate_without_a_foreign_position` | même révision ; écriture égale à `last_write_id` ; révision plus basse ; livre fermé ; document jamais adopté | `None` à chaque fois |
| `no_candidate_in_a_new_cycle` | cycle serveur 2, adopté 1 ; puis `pending_cycle_token` présent | `None` |
| `no_candidate_for_another_file` | `position.file` ou version détenue différente de `doc.file` | `None` |
| `candidate_ignores_only_sent_positions` | position en file dans `sent`, puis absente de `sent` | `Some`, puis `None` |
| `candidate_returns_until_answered` | `adopt` livre ouvert, puis même réponse | encore `Some` |
| `go_adopts_the_position` | `answer(Go)`, puis `record_local` à la position reçue | révision adoptée 4, file vide |
| `stay_resends_the_current_page` | position locale 0,1 en file, `answer(Stay)`, puis `record_local(0.1)` | une seule position en file : 0,1, `base_rev` 4 |
| `late_answer_does_nothing` | adopté révision 5, réponse à une candidate révision 4 | `false`, état inchangé |
| `adopt_defers_every_open_document` | `open: &["d", "e"]` | ni statut ni position planifiés pour les deux |

- [x] **Step 2: vérifier l'échec** : `cargo test -p plato-core reader_hub::domain`. Attendu : erreurs de compilation sur les noms ci-dessus.
- [x] **Step 3: implémenter.** `candidate` exige : document ouvert et déjà adopté, même cycle, `position_rev` supérieure à l'adoptée, écriture différente de `last_write_id`, aucune position en file hors `sent`. `answer` ne fait rien si la révision adoptée est supérieure ou égale à celle de la candidate, ou si le cycle a changé (`pending_cycle_token`) ; sinon elle retire les `SetPosition` en file du document, remplace position, révision et écriture dans `adopted` (statut et cycle inchangés), et met `local.position` à la position reçue (`Go`) ou à `None` (`Stay`).
- [x] **Step 4: vérifier** : même commande, PASS ; puis `cargo test --workspace --locked`, PASS.
- [x] **Step 5: commit** : « Détecter une position reçue pour le livre ouvert, et y répondre ».

### Task 2: worker

**Files:** Modify `crates/core/src/reader_hub/worker.rs` (et ses tests), `reader_hub/ui.rs` (bras de `match` seulement).

**Interfaces — Consumes:** tâche 1. **Produces:**

```rust
pub struct Proposal { pub candidate: Candidate, pub offset: usize } // offset natif dans le fichier ouvert
Command::Answer(Proposal, Choice)
Notice::Proposed(Proposal)       // avant les téléchargements, passe manuelle seulement
Notice::ManualDone(StatusLine)   // dernier statut d'une passe manuelle, dans tous les cas, après Applied et avant la recherche de mise à jour
```

- [x] **Step 1: écrire les tests qui échouent** (avec `rig`, `gated`, `ARTICLE` copié sous le nom du document)
  - `manual_sync_proposes_before_downloading` : `Proposed` précède le premier `Status(Downloading…)`, `offset == epub::to_native(...)`.
  - `auto_sync_never_proposes` : synchro automatique, même réponse, aucun `Proposed`.
  - `unreadable_position_is_not_proposed` : `format: 2`, aucun `Proposed`, synchro `Ok`.
  - `proposing_does_not_move_the_current_page` : le document a pour position locale une position exacte du serveur (`approximate: false`) déjà appliquée ; après `Proposed`, un `Snapshot` au même offset ne met rien en file.
  - `unmoved_page_stays_unmoved_after_a_restart` : position locale venue d'ailleurs qu'une Kobo (fraction 0,47, `approximate: true`), candidate en arrière reçue et enregistrée dans le manifeste, question sans réponse ; un nouveau worker sur le même état, `Snapshot` au même offset : file vide.
  - `book_closed_during_the_request_stays_deferred` (avec `gated`) : livre ouvert au départ du lot ; pendant la requête, `open` vidé, `Snapshot` à la même page et `Sync` envoyés ; la réponse apporte une position étrangère. La première passe n'applique rien pour lui, le deuxième lot est vide et la deuxième passe applique la position reçue.
  - `book_closed_during_downloads_stays_deferred` : livre ouvert à la réponse, `open` vidé pendant `fetch` (ajouter à `FakeHub` une porte sur `fetch`) ; `Applied` ne contient ni position ni statut pour lui, la révision adoptée n'a pas bougé.
  - `answer_then_close_during_downloads_keeps_both` : idem, avec `Answer(Go)`, `Snapshot` plus loin et `Sync` envoyés pendant `fetch` ; le lot suivant contient la page finale avec `base_rev` égale à la révision reçue. Même test avec `Stay` et une page en arrière.
  - `manual_done_closes_every_manual_sync` : succès, serveur injoignable, jeton refusé, hors ligne ; un seul `ManualDone`, avec le statut final. Aucun pour une synchro automatique.
- [x] **Step 2: vérifier l'échec** : `cargo test -p plato-core reader_hub::worker`.
- [x] **Step 3: implémenter.**
  - `post` reçoit l'`Ask`. Lire `open` à la constitution du lot, à l'arrivée de la réponse et juste avant `adopt`, et passer les trois lectures à `adopt`. La candidate se cherche avec la lecture faite à l'arrivée de la réponse.
  - `local_doc` : si la position locale connue (`state.docs[id].local.position`) est dans le même fichier et tombe sur le même offset, la rendre telle quelle, avant de regarder celle du manifeste.
  - Convertir la candidate sans toucher à `Positions::memo` ; `Answer(Go)` y inscrit `(offset, position)`, pour que la page relue rende exactement la position du serveur.
  - `finish` garde le dernier statut pour `ManualDone`.
  - Traces : candidate (document, positions locale et reçue, révision) ; réponse (choix, révision, « ignored » si `answer` rend `false`). L'état est enregistré (`self.save()`) après une réponse.
- [x] **Step 4: vérifier** : même commande puis tout le workspace, PASS.
- [x] **Step 5: commit** : « Annoncer la position reçue avant les téléchargements ».

### Task 3: lecteur, enregistrer sans fermer

**Files:** Modify `crates/core/src/document/mod.rs` (à côté de `relayout_position`), `crates/core/src/document/epub/mod.rs` (tests, à côté de `relayout_position_tests`), `crates/core/src/view/reader/mod.rs` (`quit`, « Ajouter à Readeck »), `crates/plato/src/app.rs` et `crates/emulator/src/main.rs` (`Event::Back`), `tools/e2e/run.py`, `tools/e2e/README.md`.

**Interfaces — Produces:**

```rust
// document/mod.rs : `saved` s'il tombe toujours sur la page `current`, sinon `current`
pub fn kept_position(doc: &mut dyn Document, saved: usize, current: usize) -> usize;
// `saved` : la position de la bibliothèque, pas `self.info.reader`, que « Y aller » ne met pas à jour.
// Reader
pub fn is_ephemeral(&self) -> bool;
pub fn save_reading(&mut self, context: &mut Context); // ce que `quit` enregistre, sans arrêter les tâches de fond
```

```python
# run.py : écrit la position comme une autre liseuse, POST /api/v1/sync avec le jeton de la pile
def move_elsewhere(title, fraction): ...   # base_rev, cycle, file et spine lus dans l'état du client ; nouvel id d'écriture
def adopted_rev(title): ...                # révision adoptée, lue dans .reader-hub-state.json
```

- [x] **Step 1: reproduire le bug existant** : scénario `bookmarks_keep_the_book_open`. Ouvrir Keeper, tourner une page, poser un signet, `move_elsewhere(KEEPER, 0.9)`, ouvrir puis quitter la liste des signets. Attendre 3 s : `adopted_rev` n'a pas changé et `last_sync()` non plus.
- [x] **Step 2: vérifier l'échec** : `tools/e2e/run.py bookmarks_keep_the_book_open`. Attendu : la révision adoptée a avancé, livre à l'écran. Noter la sortie dans la PR.
- [x] **Step 3: corriger** : dans les deux `Event::Back`, seul un `Reader` non éphémère appelle `reader_closed`. Relancer le scénario, PASS. Commit séparé : « Quitter les annotations ne ferme plus le livre pour la synchro ».
- [x] **Step 4: écrire les tests de `kept_position` qui échouent**, sur `contrib/unicode_test.epub` comme `relayout_position_tests` : offset au milieu de la page affichée → gardé ; page suivante ou précédente → `current` ; offset égal au début → lui-même.
- [x] **Step 5: implémenter** `kept_position` et `save_reading` ; `quit` arrête les tâches de fond puis appelle `save_reading`. « Ajouter à Readeck » appelle `save_reading` avant `save_link`.
- [x] **Step 6: vérifier** : `cargo test --workspace --locked` et `tools/e2e/run.py read_then_close finish_archives`, PASS.
- [x] **Step 7: commit** : « Enregistrer la page sans fermer, et garder la position reçue tant que la page n'est pas tournée ».

### Task 4: boîte de dialogue à plusieurs lignes

**Files:** Modify `crates/core/src/view/dialog.rs`.

**Interfaces — Produces:**

```rust
pub fn choice(view_id: ViewId, lines: Vec<String>, cancel: (String, Event), validate: (String, Event),
              context: &mut Context) -> Dialog;
pub fn lines(&self) -> &[String];
pub fn button_rects(&self) -> Vec<Rectangle>; // de gauche à droite
```

- [x] **Step 1: écrire le test qui échoue** de la géométrie, extraite dans une fonction pure `layout(display: (u32, u32), padding, button_height, text_width, button_width, lines: usize, two_buttons: bool) -> Layout { rect, lines: Vec<Rectangle>, buttons: Vec<Rectangle> }` : quatre lignes ne se chevauchent pas, tout tient dans `rect` et dans l'écran, sur 1264×1680 et 1680×1264 ; avec une ligne, hauteur `2 * button_height + 3 * padding` comme aujourd'hui.
- [x] **Step 2: vérifier l'échec** : `cargo test -p plato-core view::dialog`.
- [x] **Step 3: implémenter.** `new` et `resize` utilisent `layout` ; `Dialog::new` garde sa signature, « OK » et « Cancel ». Dans `choice`, chaque bouton émet son évènement ; toucher à côté ferme sans rien émettre.
- [x] **Step 4: vérifier** : même commande, PASS. **Step 5: commit** : « Dialog : plusieurs lignes et libellés choisis ».

### Task 5: menu, question et réponses

**Files:** Modify `crates/core/src/reader_hub/ui.rs`, `view/common.rs` (`toggle_main_menu`), `view/mod.rs` (`EntryId`, `ViewId::PositionDialog`), `view/reader/mod.rs`, `crates/plato/src/app.rs`, `crates/emulator/src/{main,control}.rs`, `tools/e2e/{run.py,README.md}`.

**Interfaces — Consumes:** tâches 1 à 4. **Produces:**

```rust
// ui.rs
pub fn book_open(context: &Context) -> bool;      // bibliothèque reader-hub active et livre à elle ouvert
pub fn sync_from_reader(context: &mut Context);   // sync(manual) + attend ManualDone pour notifier
pub fn show_question(view: &mut dyn View, hub: &Hub, rq: &mut RenderQueue, context: &mut Context);
pub fn answer(context: &mut Context, choice: Choice) -> Option<Proposal>; // prend la question affichée, sans l'envoyer
pub fn send_answer(context: &Context, proposal: Proposal, choice: Choice);
// EntryId::ReaderHubPosition(Choice)
// Reader
pub fn place(&self, offset: usize) -> Place;      // Place { page: usize, label: String }
```

Décisions :
- L'entrée « Synchroniser », suivie d'un séparateur, est la première du menu principal (☰) d'un lecteur non éphémère quand `book_open`. L'ajouter après les `entries.insert(5, …)` de `toggle_main_menu`, qui comptent les entrées. Le lecteur traite `EntryId::ReaderHubSync` : `save_reading`, `context.library.flush()`, `sync_from_reader`, notification « Synchronisation… ».
- Libellé d'une position : `ch. <titre>, page <n> (<p> %)`. Titre coupé à 17 caractères (pour tenir sur les 1072 px du Voyage) avec « … », partie « ch. …, » omise si le titre est vide. Page numérotée comme « Go to page » : `offset / BYTES_PER_PAGE` à une décimale pour un document synthétique, `offset + 1` sinon.
- La session a trois champs : `pending` (à afficher), `shown` (dans la boîte) et `answered` (document et révision de la dernière réponse, adoption silencieuse comprise). `Proposed` remplit `pending` si le livre est toujours celui ouvert ; `reader_closed` vide `pending` et `shown`. `shown` ne vaut que tant que `ViewId::PositionDialog` est dans la vue : boîte absente (toucher à côté), `show_question` le vide d'abord.
- `show_question` est appelée par les deux boucles principales juste avant le rendu. Elle n'agit que si la vue du dessus est le lecteur non éphémère du livre, sans `Intermission`, et si aucun enfant du lecteur ne couvre le livre : seuls sont permis les barres, leurs séparateurs, les notifications et la question elle-même. Table des matières, image, menu, clavier ou autre boîte la font attendre. Position reçue sur la page affichée : adoption silencieuse, comme `Go` sans saut. Boîte déjà ouverte sur la même révision : rien. Révision plus récente : la boîte est remplacée. Révision déjà répondue (`answered`, égale ou plus récente) : `pending` est vidé sans question ; une passe partie avant la réponse peut la réannoncer.
- **Y aller** : `go_to_page(offset, true)`, `current_page` de la bibliothèque mis à l'offset reçu, `save_reading`, `flush`, puis `send_answer`. **Rester ici** : `save_reading`, `flush`, puis `send_answer`. L'ordre compte : la réponse ne part qu'une fois la page sur disque.
- `ManualDone` : notification avec le statut, seulement si la synchro vient du lecteur, si aucune question n'est en attente ou affichée, et hors écran de veille. L'attente de `ManualDone` prend fin dans tous les cas, même sans notification.
- Trace : durée d'application d'`Applied` dans `on_notice`, en ms.

- [x] **Step 1: écrire les tests unitaires qui échouent** : `position_label` (fonction pure : titre long, titre vide, synthétique ou non, pourcentage arrondi) ; transitions de la session extraites dans une fonction pure `next_question(pending, shown_rev, answered, open_id, current_page, received_page) -> Question::{None, Adopt, Show}` : autre livre → `None`, même page → `Adopt`, même révision déjà affichée → `None`, boîte fermée sans réponse puis même révision → `Show`, révision déjà répondue → `None`, plus récente → `Show`.
- [x] **Step 2: vérifier l'échec** : `cargo test -p plato-core reader_hub::ui`.
- [x] **Step 3: implémenter**, puis ajouter à `tools/emu state` en vue lecteur `"question": null | {"lines": [...], "stay": [x, y], "go": [x, y]}`.
- [x] **Step 4: écrire les scénarios de bout en bout**, Keeper ouvert et une page tournée, position posée par `move_elsewhere` :
  - `question_go` : `question.lines` contient les deux positions ; après « Y aller », `page` a changé, la révision adoptée est celle du serveur ; une seconde synchro sans tourner de page laisse la révision du serveur inchangée ; retour à l'accueil puis réouverture à la même page.
  - `question_stay` : « Rester ici », puis synchro ; le serveur porte la page courante, bien qu'elle soit en arrière.
  - `question_dismissed` : toucher à côté, `page` inchangée ; nouvelle synchro, la question revient ; toucher à côté, fermer le livre, le livre rouvre à la position reçue.
  - `question_waits_for_the_toc` : table des matières ouverte pendant la synchro, `question` est `null` ; elle paraît une fois la table fermée.
  - `answer_survives_a_crash` : « Y aller », `kill -9` de l'émulateur, redémarrage : le serveur garde la position reçue après la synchro de démarrage.
- [x] **Step 5: vérifier** : `cargo test --workspace --locked`, puis `tools/e2e/run.py` (tous les scénarios), PASS. Regarder les captures : entrée de menu, notification, question en portrait et en paysage.
- [x] **Step 6: commit** : « Synchroniser depuis le lecteur, et demander avant de suivre une position reçue ».

### Task 6: essai sur les liseuses et fusion

- [x] Ouvrir la PR en brouillon dès la tâche 1 ; relecture indépendante (Opus, skill `relecture`) sur la tête finale.
- [x] Installer sur la Colour et la H₂O (lire `.kobo/version` avant d'écrire). Label `à tester` sur la PR, avec les essais : question avec les bonnes pages, dans les deux sens et pour chaque réponse ; tourner des pages pendant une synchro qui télécharge ; « Ajouter à Readeck » pendant la lecture ne pose pas de question ; fermer le livre et tourner les pages sur la H₂O ne paraît pas plus lent qu'avant.
- [x] Lire `info.log` : durée d'application d'`Applied` sur la H₂O. Si tourner les pages gêne, différer les téléchargements d'une synchro lancée du lecteur jusqu'à la fermeture (prévu par la conception).
- [x] Fusionner selon `CLAUDE.md` après l'essai réussi. PR #127, fusionnée le 2026-12-28 après la question essayée dans les deux sens. Restent à essayer (label `à tester` sur la PR) : tourner des pages pendant une synchro qui télécharge, « Ajouter à Readeck », quitter les annotations.

## PR 2 : synchro de mise en veille

Branche `sync-veille`, depuis `main` une fois la PR 1 fusionnée.

### Task 7: worker, passe de veille

**Files:** Modify `crates/core/src/reader_hub/worker.rs`, `ui.rs` (bras de `match`).

**Interfaces — Produces:**

```rust
Command::Sleep { seq: u32, may_ask_wifi: bool }
Command::Expire { at: Instant }   // la limite est atteinte
Notice::SleepDone(u32)            // toujours envoyé, en dernier, après Applied et WantWifi { on: false }
```

- [x] **Step 1: écrire les tests qui échouent**
  - `sleep_sync_skips_downloads_and_updates` : fichiers manquants, aucun `fetch`, aucun `latest` ; statuts et positions des livres présents appliqués ; la synchro complète suivante télécharge.
  - `sleep_sync_proposes` : une position étrangère donne `Proposed`.
  - `sleep_merged_with_a_full_sync_is_full` : `Sleep` et `Sync` en attente ensemble ; une passe, avec téléchargements, puis `SleepDone`.
  - `sleep_joins_a_running_wifi_wait` : `Sleep` pendant l'attente ; après `NetUp`, une passe et `SleepDone`.
  - `full_sync_during_a_sleep_wifi_wait_downloads` : `Sync` reçu pendant l'attente du Wi-Fi d'une passe de veille ; après `NetUp`, la passe télécharge.
  - `sleep_done_in_every_case` : succès, injoignable, jeton refusé, hors ligne, en pause (aucun envoi au serveur), mise à jour en cours d'installation (`restarting`).
  - `expire_during_the_wait_pauses` : `Paused(n)`, puis une synchro automatique n'envoie rien.
  - `expire_before_the_wait_does_not_pause` : `Expire` envoyé pendant la requête, qui échoue ensuite en `NoNetwork` ; `Interrupted(n)`, puis une synchro automatique passe.
  - `Sleep` puis `Expire` en file derrière une autre passe : `Interrupted`, sans `WantWifi` ni pause ; avec une demande arrivée après `Expire`, le Wi-Fi est demandé.
  - `ModeChanged { may_ask_wifi: true }` pendant l'attente d'une veille : la passe télécharge.
  - `sleep_done_carries_the_latest_seq` : `Sleep` 1 puis 2 fusionnés donnent `SleepDone(2)` seulement.
- [x] **Step 2: vérifier l'échec** : `cargo test -p plato-core reader_hub::worker`.
- [x] **Step 3: implémenter.** `Ask` gagne `sleep: Option<u32>` (le plus grand à la fusion) et `light: bool` (vrai seulement si toutes les demandes fusionnées le sont). `wait_for_wifi` fusionne aussi : `Sync` ou `Update` reçu pendant l'attente met `light` à faux, `Sleep` y met à jour `sleep`. `wait_for_wifi` note l'instant de son début : `Expire` plus ancien vaut `Interrupted`, plus récent vaut `GaveUp`. Hors attente, `Expire` marque la demande de veille encore en file : si sa requête échoue ensuite faute de réseau, la passe finit en `Interrupted`, sans demander le Wi-Fi ; toute demande de synchro arrivée après l'annule (`ModeChanged { may_ask_wifi: false }` n'en est pas une). Sans demande de veille en file, il ne fait rien. `ModeChanged { may_ask_wifi: true }` reçu pendant l'attente met aussi `light` à faux. La trace dit « sleep ».
- [x] **Step 4: vérifier** : même commande puis tout le workspace, PASS. **Step 5: commit** : « Synchro de veille : sans téléchargement, avec une fin toujours annoncée ».

### Task 8: veille partagée avec l'émulateur, sans rien changer à la veille

But : la liseuse et l'émulateur passent par le même enchaînement de mise en veille. Sur la liseuse, rien ne change pour qui l'utilise.

**Files:** Create `crates/core/src/sleep.rs` ; modify `crates/core/src/lib.rs`, `crates/plato/src/app.rs`, `crates/emulator/src/main.rs`, `crates/emulator/src/control.rs`, `tools/emu`, `tools/e2e/run.py`, `tools/e2e/README.md`.

**Interfaces — Produces** (`sleep.rs`, sur le modèle de `wifi_events.rs` : la logique commune rend l'action Wi-Fi, chaque binaire garde son matériel) :

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage { Preparing, Suspending }          // PrepareSuspend (3 s) ; Suspend (15 s)
#[derive(Default)]
pub struct Sleep { .. }                           // l'étape en cours et sa minuterie annulable ; au plus une étape
impl Sleep {
    pub fn stage(&self) -> Option<Stage>;         // None : éveillée
    pub fn fall_asleep(&mut self, view: &mut dyn View, hub: &Hub, bus: &mut Bus, rq: &mut RenderQueue, context: &mut Context);
    pub fn prepare(&mut self, hub: &Hub, context: &mut Context) -> Option<Action>; // corps de PrepareSuspend, puis étape Suspending
    pub fn retry_suspend(&mut self, hub: &Hub);   // reprogramme Suspend dans 15 s
    pub fn wake(&mut self, view: &mut dyn View, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) -> Option<Action>;
}
```

Décisions :
- `Sleep` remplace `PrepareSuspend` et `Suspend` dans la liste `tasks` d'`app.rs`, où ne reste que `CheckBattery`. Les deux étapes ne coexistent jamais aujourd'hui : `PrepareSuspend` retire sa tâche avant de poser `Suspend`.
- `app.rs` garde : `wait_for_all`, l'essai de version (`trial.validate`), le refus de dormir en charge, le réveil programmé, `suspend.sh` et `resume.sh`, les scripts Wi-Fi, `voyage_wifi`. `wait_for_all` et `trial.validate` passent avant `prepare`, qui enregistre les réglages, prévient reader-hub, écrit la bibliothèque, éteint l'éclairage et rend l'action Wi-Fi, dans cet ordre.
- `PrepareSuspend` reçu hors de l'étape `Preparing`, ou `Suspend` hors de l'étape `Suspending`, est ignoré : la minuterie a pu envoyer l'évènement juste avant un réveil. C'est le seul changement de comportement. `PrepareShare`, qui vide `tasks`, remet aussi `Sleep` à zéro.
- Le chemin de veille du Kindle Voyage (`voyage_sleep.rs`) n'est pas touché. Ni la CI ni le build Kobo ne compilent ses blocs d'`app.rs` : lancer une fois son build (`tools/kindle-build`), ou dire dans la PR qu'il n'a pas été compilé.
- Émulateur : le bouton d'alimentation relâché endort ou réveille, comme sur la liseuse. À `Suspend`, il ne fait que noter « endormi » et le tracer ; il ne se rendort pas de lui-même. Les entrées tactiles sont sans effet sur le livre tant qu'il dort, comme sous l'écran de veille de la liseuse. Majuscule+S/P/C, qui affichent les écrans sans rien endormir, ne changent pas. À la sortie ou au redémarrage pendant `Suspending` ou « endormi », il n'enregistre pas l'éclairage (il vaut 0), comme la liseuse.
- Une radio éteinte ne coupe pas le vrai réseau de la machine : pour simuler l'absence de Wi-Fi, un scénario arrête reader-hub (connexion refusée, lue comme « pas de réseau ») et retient la connexion simulée.
- `tools/emu state` gagne `sleep` (`null`, `"preparing"`, `"suspending"`, `"asleep"`), `sleep_screen` (l'`Intermission` est affichée : `view` rend `home` ou `reader` même dessous), `light` (intensité courante) et `radio`. Nouvelle commande `netup hold|release` : `hold` retient le `NetUp` simulé, `release` l'envoie si la radio est allumée.

- [x] **Step 1: écrire les tests qui échouent.** Dans `sleep.rs`, sur la partie testable sans `Context` (étape et minuterie) : une étape remplace l'autre ; une minuterie annulée n'envoie rien ; un évènement en retard est ignoré. Scénarios : `sleep_and_wake_from_home` (radio d'abord allumée et vérifiée, car l'émulateur démarre radio éteinte : reader-hub arrêté, « Synchroniser », reader-hub relancé ; bouton : `sleep_screen`, éclairage à 0 et radio coupée à l'étape `suspending`, `asleep` 15 s après ; bouton : plus de `sleep_screen`, éclairage revenu, un livre s'ouvre) ; `wake_while_preparing` (réveil avant 3 s : plus de `sleep_screen`, toujours éveillée 5 s plus tard).
- [x] **Step 2: vérifier l'échec.** **Step 3: implémenter.** Deux commits : la veille déplacée dans `plato_core`, puis l'émulateur et ses scénarios.
- [x] **Step 4: vérifier** : `cargo test --workspace --locked`, `tools/e2e/run.py` en entier, build Kobo avec `tools/kobo-build.sh`.

### Task 9: synchro à la mise en veille

**Files:** Modify `crates/core/src/sleep.rs`, `crates/core/src/reader_hub/ui.rs`, `crates/core/src/view/mod.rs` (`Event::SleepSyncLimit(u32)`), `crates/plato/src/app.rs`, `crates/emulator/src/main.rs`, `tools/e2e/run.py`, `tools/e2e/README.md`.

**Interfaces — Consumes:** tâches 7 et 8. **Produces:**

```rust
// ui.rs
pub fn suspending(context: &mut Context) -> Option<u32>; // le numéro de la synchro de veille lancée, à attendre
// Logique dans des méthodes de `Session`, testables sans `Context`, comme `want_wifi`.
pub fn sleep_limit(context: &Context);            // envoie Expire
// sleep.rs
const SLEEP_SYNC_LIMIT: Duration = Duration::from_secs(20);
Stage::Syncing                                    // entre Preparing et Suspending ; porte le numéro attendu
impl Sleep {
    pub fn sync_over(&mut self, seq: u32, hub: &Hub, context: &mut Context) -> Option<Action>; // SleepDone
    pub fn sync_limit(&mut self, seq: u32, hub: &Hub, context: &mut Context) -> Option<Action>; // SleepSyncLimit
    pub fn hears_net_up(&self, book_open: bool) -> bool;
}
```

Décisions :
- `suspending` : livre reader-hub ouvert → `Snapshot` puis `Sleep`, sans `Interrupt`, et `Some(numéro)` ; sinon `Interrupt` comme aujourd'hui, et `None`. Le numéro augmente à chaque veille ; l'étape `Syncing` garde celui qu'elle attend.
- `fall_asleep` reçoit aussi les vues de `history` (`impl Iterator<Item = &'a mut Box<dyn View>>`, avec `'a` déclaré sur la fonction : les deux binaires ne les rangent pas dans le même type) et appelle `save_reading` sur tous leurs `Reader`, en plus d'`Event::Suspend` à la vue du dessus.
- `prepare` : réglages, écriture de la bibliothèque, éclairage éteint, puis `suspending`. S'il rend un numéro : étape `Syncing`, limite de 20 s, pas d'action Wi-Fi ; sinon coupure du Wi-Fi et étape `Suspending`, comme aujourd'hui.
- `sync_over` et `sync_limit` ne mènent à cette même suite que si l'étape est `Syncing` avec ce numéro ; sinon ils ne font rien. La suite ne se joue donc qu'une fois, et jamais après un réveil. Une fonction interne sans `Context`, que `plato_core` ne sait pas construire dans ses tests, décide si un numéro termine l'attente. `sync_limit` envoie d'abord `Expire` et laisse une trace.
- `wake` pendant `Syncing` : rétablit l'éclairage sans appeler `wifi.resume`, puis fait comme pour `Preparing` (retirer l'`Intermission`, `ClockTick`, `BatteryTick`).
- `app.rs` : rotation, batterie et inactivité traitent toute étape comme endormie ; bouton, étui et prise USB réveillent à toute étape ; prise secteur et débranchement traitent `Syncing` comme `Preparing` ; la sortie de Plato, comme celle de l'émulateur, n'enregistre pas l'éclairage pendant `Syncing` (il vaut 0).
- `hears_net_up` : faux à l'étape `Suspending`, et à `Preparing` si aucun livre reader-hub n'est ouvert (`book_open`) : la veille depuis l'accueil ne change pas. Vrai à `Syncing`, ou à `Preparing` avec un livre ouvert : `context.online` passe à vrai et le worker reçoit son `NetUp`, mais aucune vue. Une page Wikipédia en attente du réseau s'ouvrirait sinon par-dessus l'écran de veille (relecture de la branche, 2026-12-28). Au réveil depuis `Preparing` ou `Syncing`, un `NetUp` retenu ainsi est rejoué comme éveillée ; depuis `Suspending`, la reconnexion produit le sien.
- À `Syncing` et `Suspending`, le bouton lumière est ignoré : il enregistrerait 0. À toute étape, une notification est tracée, pas affichée.
- La reprise de `Suspend` pendant la charge ne relance pas de synchro.
- Après la limite, la requête encore en cours peut échouer faute de réseau : le worker envoie alors `WantWifi { on: true }`, relâché aussitôt. À l'étape `Suspending` ou endormie, cette demande tardive ne doit pas rallumer la radio.

- [x] **Step 1: écrire les tests qui échouent.** Dans `ui.rs`, sur `Session` : livre ouvert → commandes `Snapshot`, `Sleep`, et numéro croissant ; pas de livre → `Interrupt` seul. Dans `sleep.rs` : bon numéro à l'étape `Syncing` → suite ; ancien numéro après une nouvelle veille, réveil sans nouvelle veille, fin après la limite → rien ; `hears_net_up` à chaque étape, avec et sans livre ouvert. Scénarios :
  - `sleep_sends_the_page` : page tournée, bouton ; la page est sur reader-hub, et `suspending` arrive moins de 10 s après la fin de `preparing` ;
  - `sleep_syncs_once_connected` : reader-hub arrêté et `netup hold`, bouton ; étape `syncing`, radio allumée ; reader-hub relancé, `netup release` ; la page arrive, puis `suspending` ;
  - `sleep_gives_up` : pareil sans relancer reader-hub ni la connexion ; `suspending` entre 18 et 25 s après `syncing`, puis « En pause » dans les 5 s ; une seconde veille atteint `suspending` moins de 5 s après `preparing` (l'étape `syncing` peut exister un instant) ;
  - `sleep_with_a_frozen_hub` : reader-hub gelé (`SIGSTOP`, `SIGCONT` dans un `finally`) ; `suspending` entre 18 et 25 s après `syncing` (sans limite, la requête expirerait à 30 s) ; réveil, reader-hub dégelé : la synchro finit, pas de pause, toujours éveillée 5 s après ;
  - `wake_during_the_sleep_sync` : reader-hub gelé pour retenir `syncing` ; réveil, puis reader-hub dégelé ; éclairage revenu, plus de `sleep_screen`, une page se tourne, la synchro finit, toujours éveillée 30 s plus tard ; une nouvelle veille va jusqu'à `suspending` ;
  - `question_on_wake` : position étrangère reçue à la veille ; pas de question sous l'écran de veille ; la question au réveil, sans que la page bouge ;
  - `sleep_under_the_dictionary` : dictionnaire ouvert par-dessus le livre après une page tournée ; la page courante arrive.

  Chaque scénario marche seul et dans la suite : ceux qui attendent le Wi-Fi vérifient d'abord que la radio n'est pas connectée, et l'éteignent sinon ; tous rendent la main éveillés, reader-hub en marche, `netup release`, et une synchro à la main levant la pause.
- [x] **Step 2: vérifier l'échec** : `cargo test -p plato-core sleep`, `cargo test -p plato-core reader_hub::ui` et les scénarios.
- [x] **Step 3: implémenter.** **Step 4: vérifier** : `cargo test --workspace --locked`, puis `tools/e2e/run.py` en entier, PASS ; build Kobo avec `tools/kobo-build.sh`.
- [x] **Step 5: commit** : « Synchroniser à la mise en veille, livre ouvert ».

### Task 10: essai sur les liseuses et fusion

Les scénarios couvrent l'enchaînement. Restent propres aux liseuses : le vrai Wi-Fi, l'éclairage, l'endormissement réel, l'étui, la charge.

- [x] Relecture indépendante de la tête, installation sur la Colour et la H₂O, label `à tester` (2026-12-28 ; liste réduite à la demande de Gabriel, ce qui a été essayé est dans la description de la PR 128). Essais, chacun recoupé dans `info.log` :
  - veille à portée du Wi-Fi : position sur le serveur, liseuse endormie dès la fin ;
  - hors de portée : endormie après 20 s environ ; seconde veille immédiate, sans attente ;
  - mode Wi-Fi « Éteint » : la radio ne s'allume pas ;
  - réveil pendant la synchro : éclairage revenu, lecture possible, synchro finie en arrière-plan, et la liseuse reste allumée au moins 30 s ensuite ; puis nouvelle veille ;
  - réveil juste après la limite de 20 s, serveur injoignable : la liseuse reste allumée au moins 45 s ;
  - question arrivée pendant la veille, visible au réveil ;
  - veille avec le dictionnaire par-dessus le livre : la page courante arrive ;
  - Colour en charge : une seule synchro par mise en veille ;
  - bouton, étui et inactivité ;
  - Wikipédia en attente du réseau par-dessus le livre, puis veille : écran de veille intact, article au réveil ; pareil avec Traduire ;
  - bouton lumière pendant la synchro, puis dans les 15 s qui suivent : éclairage intact au réveil ;
  - pendant la synchro : appui long puis redémarrage (éclairage correct) ; chargeur branché et débranché ; ordinateur branché ; étui fermé puis ouvert ;
  - réveil pendant la synchro et fermeture immédiate du livre : la bonne page sur le serveur ;
  - veille pendant une synchro à la main qui télécharge ;
  - Wi-Fi « toujours », livre ouvert : radio coupée après la synchro, revenue au réveil ;
  - veille ordinaire depuis l'accueil, sur les deux, car la tâche 8 a déplacé ce code :
    - bouton, plus de 20 s, réveil : éclairage (intensité et chaleur) revenu, une page se tourne ;
    - bouton deux fois en moins de 3 s : elle reste éveillée ;
    - réveil entre 3 et 18 s : éclairage revenu, toujours éveillée 30 s après ;
    - étui fermé puis rouvert ; inactivité ;
    - Wi-Fi « toujours » : coupé à la veille, reconnecté au réveil ; à la demande : reste éteint ;
    - sur secteur : la Colour trace « Not suspending while charging » puis s'endort au débranchement ; la H₂O endormie, étui ouvert, se réveille au débranchement ;
    - branchée à un ordinateur pendant la veille : réveil, partage USB, retour normal ;
    - appui long pendant la veille : extinction, éclairage correct au démarrage suivant.
- [x] Fusionner selon `CLAUDE.md` après l'essai réussi (52a6b96).
