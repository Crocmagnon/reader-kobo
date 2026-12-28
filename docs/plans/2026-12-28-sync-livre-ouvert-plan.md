# Synchroniser sans fermer le livre : plan d'implémentation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** synchroniser un livre reader-hub sans le fermer, à la main ou à la mise en veille, et demander avant de suivre une position venue d'ailleurs.

**Architecture:** le worker existant détecte la position candidate (fonction pure du domaine) et l'annonce avant les téléchargements. La session de `reader_hub/ui.rs` garde la question en attente jusqu'à ce que le livre soit à l'écran, le lecteur l'affiche et enregistre avant de répondre. Pour la veille, le worker reçoit une demande numérotée, sans téléchargement, et annonce toujours sa fin ; `app.rs` attend cette fin ou 20 s avant de couper le Wi-Fi.

**Tech Stack:** Rust (`crates/core`, `crates/plato`, `crates/emulator`), `cargo test --workspace --locked`, scénarios `tools/e2e/run.py` (Python, pile locale de reader-hub).

**Spec:** `docs/plans/2026-12-28-sync-livre-ouvert-design.md`

## Global Constraints

- La page lue ne bouge jamais sans accord ; aucune position n'est perdue ni écrasée sans l'avoir demandé.
- Textes exacts : « Synchroniser », « Synchronisation… », « Position plus récente trouvée », « Ici : », « Reçue : », « Rester ici », « Y aller ». La notification de fin reprend `StatusLine::to_string()`.
- La question n'apparaît qu'après une synchro manuelle ou de veille.
- Limite de la synchro de veille : 20 s, constante de `app.rs`. Les délais existants (3 s, 15 s) ne changent pas.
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
- Wi-Fi connecté pendant les 3 s qui suivent l'écran de veille : la synchro en cours le voit. → tâche 8.
- Réveil puis nouvelle veille avant la fin de la première synchro : l'ancienne fin n'écourte pas la nouvelle attente. → tâches 7 et 8.
- Réveil sans nouvelle veille, ou fin reçue après la limite : la liseuse ne se rendort pas toute seule. → tâche 8.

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

- [ ] **Step 1: écrire les tests qui échouent**
  - `sleep_sync_skips_downloads_and_updates` : fichiers manquants, aucun `fetch`, aucun `latest` ; statuts et positions des livres présents appliqués ; la synchro complète suivante télécharge.
  - `sleep_sync_proposes` : une position étrangère donne `Proposed`.
  - `sleep_merged_with_a_full_sync_is_full` : `Sleep` et `Sync` en attente ensemble ; une passe, avec téléchargements, puis `SleepDone`.
  - `sleep_joins_a_running_wifi_wait` : `Sleep` pendant l'attente ; après `NetUp`, une passe et `SleepDone`.
  - `full_sync_during_a_sleep_wifi_wait_downloads` : `Sync` reçu pendant l'attente du Wi-Fi d'une passe de veille ; après `NetUp`, la passe télécharge.
  - `sleep_done_in_every_case` : succès, injoignable, jeton refusé, hors ligne, en pause (aucun envoi au serveur), mise à jour en cours d'installation (`restarting`).
  - `expire_during_the_wait_pauses` : `Paused(n)`, puis une synchro automatique n'envoie rien.
  - `expire_before_the_wait_does_not_pause` : `Expire` envoyé pendant la requête, qui échoue ensuite en `NoNetwork` ; `Interrupted(n)`, puis une synchro automatique passe.
  - `sleep_done_carries_the_latest_seq` : `Sleep` 1 puis 2 fusionnés donnent `SleepDone(2)` seulement.
- [ ] **Step 2: vérifier l'échec** : `cargo test -p plato-core reader_hub::worker`.
- [ ] **Step 3: implémenter.** `Ask` gagne `sleep: Option<u32>` (le plus grand à la fusion) et `light: bool` (vrai seulement si toutes les demandes fusionnées le sont). `wait_for_wifi` fusionne aussi : `Sync` ou `Update` reçu pendant l'attente met `light` à faux, `Sleep` y met à jour `sleep`. `wait_for_wifi` note l'instant de son début : `Expire` plus ancien vaut `Interrupted`, plus récent vaut `GaveUp`. Hors attente, `Expire` ne fait rien. La trace dit « sleep ».
- [ ] **Step 4: vérifier** : même commande puis tout le workspace, PASS. **Step 5: commit** : « Synchro de veille : sans téléchargement, avec une fin toujours annoncée ».

### Task 8: mise en veille dans app.rs

**Files:** Modify `crates/plato/src/app.rs`, `crates/core/src/reader_hub/ui.rs`, `crates/core/src/view/mod.rs` (`Event::SleepSyncLimit(u32)`).

**Interfaces — Consumes:** tâche 7. **Produces:**

```rust
// ui.rs
pub fn suspending(context: &mut Context) -> Option<u32>; // le numéro de la synchro de veille lancée, à attendre
// Logique dans des méthodes de `Session`, testables sans `Context`, comme `want_wifi`.
pub fn sleep_limit(context: &Context);            // envoie Expire
// app.rs
const SLEEP_SYNC_LIMIT: Duration = Duration::from_secs(20);
TaskId::SleepSync
fn sleep_sync_over(tasks: &[Task], expected: Option<u32>, seq: u32) -> bool; // tâche SleepSync présente et bon numéro
fn asleep(tasks: &[Task]) -> bool;                // PrepareSuspend, SleepSync ou Suspend
fn fall_asleep(...);                              // corps commun des trois déclencheurs
```

Décisions :
- `suspending` : livre reader-hub ouvert → `Snapshot` puis `Sleep`, sans `Interrupt`, et `Some(numéro)` ; sinon `Interrupt` comme aujourd'hui, et `None`. Le numéro augmente à chaque veille ; `app.rs` garde celui qu'il attend.
- `fall_asleep` appelle `save_reading` sur tous les `Reader` de la vue et de `history`, en plus d'`Event::Suspend` à la vue du dessus.
- `PrepareSuspend` garde son ordre (réglages, essai de version, flush, éclairage éteint). Ensuite, si `suspending` rend un numéro : tâche `SleepSync` de 20 s ; sinon coupure du Wi-Fi et tâche `Suspend`, comme aujourd'hui. `SleepDone(n)` et `SleepSyncLimit(n)` ne mènent à cette même suite que si `sleep_sync_over` ; sinon ils sont ignorés. La suite commence par retirer la tâche `SleepSync` : elle ne se joue qu'une fois, et jamais après un réveil. La limite envoie d'abord `Expire` et laisse une trace.
- Tous les tests de tâche passent par `asleep`, sauf : `resume(SleepSync)` retire la tâche, rétablit l'éclairage sans appeler `wifi.resume`, puis fait comme pour `PrepareSuspend` (retirer l'`Intermission`, `ClockTick`, `BatteryTick`) ; bouton, étui et prise USB appellent `resume(SleepSync)` quand cette tâche est présente ; la prise secteur et le débranchement traitent `SleepSync` comme `PrepareSuspend` ; la sortie de Plato ne relève pas l'éclairage si `SleepSync` est en cours (il vaut 0).
- `NetUp` reste ignoré avec la tâche `Suspend`, et avec `PrepareSuspend` si aucun livre reader-hub n'est ouvert (`book_open`) : la veille depuis l'accueil ne change pas. Avec `SleepSync`, ou `PrepareSuspend` et un livre ouvert, il atteint `net_up` et le worker, sans notification.
- La reprise de `Suspend` pendant la charge ne relance pas de synchro.

- [ ] **Step 1: écrire les tests qui échouent** : dans `ui.rs`, sur `Session` : livre ouvert → commandes `Snapshot`, `Sleep`, et numéro croissant ; pas de livre → `Interrupt` seul. Dans `app.rs`, `asleep` pour chaque `TaskId` et une liste vide ; `sleep_sync_over` : bon numéro et tâche présente → `true` ; ancien numéro après une nouvelle veille → `false` ; réveil sans nouvelle veille (tâche absente, bon numéro) → `false` ; fin après la limite (tâche `Suspend` seule) → `false`.
- [ ] **Step 2: vérifier l'échec** : `cargo test --workspace --locked reader_hub::ui` et `cargo test -p plato sleep`.
- [ ] **Step 3: implémenter.** **Step 4: vérifier** : `cargo test --workspace --locked`, puis `tools/e2e/run.py`, PASS ; build Kobo avec `tools/kobo-build.sh`.
- [ ] **Step 5: commit** : « Synchroniser à la mise en veille, livre ouvert ».

### Task 9: essai sur les liseuses et fusion

L'émulateur n'a pas de mise en veille : cette partie ne se vérifie que sur les liseuses.

- [ ] Relecture indépendante de la tête, installation sur la Colour et la H₂O, label `à tester`. Essais, chacun recoupé dans `info.log` :
  - veille à portée du Wi-Fi : position sur le serveur, liseuse endormie dès la fin ;
  - hors de portée : endormie après 20 s environ ; seconde veille immédiate, sans attente ;
  - mode Wi-Fi « Éteint » : la radio ne s'allume pas ;
  - réveil pendant la synchro : éclairage revenu, lecture possible, synchro finie en arrière-plan, et la liseuse reste allumée au moins 30 s ensuite ; puis nouvelle veille ;
  - réveil juste après la limite de 20 s, serveur injoignable : la liseuse reste allumée au moins 45 s ;
  - question arrivée pendant la veille, visible au réveil ;
  - veille avec le dictionnaire par-dessus le livre : la page courante arrive ;
  - Colour en charge : une seule synchro par mise en veille ;
  - bouton, étui et inactivité.
- [ ] Fusionner selon `CLAUDE.md` après l'essai réussi.
