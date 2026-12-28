# Synchro légère à chaque mise en veille : plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:subagent-driven-development ou superpowers:executing-plans, tâche par tâche.

**But :** toute mise en veille lance la synchro légère, pas seulement avec un livre reader-hub ouvert.

**Architecture :** la condition « livre ouvert » quitte `Session::suspending` et ne reste que pour le réveil. `process_render_queue`, commun à la liseuse et à l'émulateur, ne dessine que l'écran de veille tant qu'il est affiché.

**Conception :** `docs/plans/2026-12-28-veille-menus-design.md`

## Contraintes globales

- Une seule PR, empilée sur `feat/sleep-screen-sync-status` (#137).
- Réveil et `voyage_sleep.rs` : inchangés.
- La fin de la synchro de veille est toujours envoyée : rien ne doit retenir la veille.
- Ne jamais committer `.thumbnail-cache/`, `state.md` ni `Settings.toml`.

## Points à surveiller

- Autre bibliothèque sélectionnée : ses livres ne passent jamais pour des documents reader-hub (tâche 1).
- Connexion établie pendant les 3 s avant la synchro, sans livre ouvert : elle compte (tâche 1).
- Synchro complète en cours au moment de la veille : la veille attend sa fin (tâche 3).
- Accueil redessiné pendant la synchro : la couverture n'est ouverte qu'une fois par veille (tâches 2 et 3).
- Réveil : l'accueil montre l'état et la liste à jour (tâche 3).

### Tâche 1 : toute veille lance la synchro

**Fichiers :** `crates/core/src/reader_hub/ui.rs`, `crates/core/src/reader_hub/worker.rs`, `crates/core/src/sleep.rs`, `crates/plato/src/app.rs`, `crates/emulator/src/main.rs`.

**Produit :**
- `Session::suspending(&mut self, library: &Library, may_ask_wifi: bool) -> u32` : toujours une synchro. `ui::suspending(context) -> Option<u32>` ne rend `None` que sans `[reader-hub]`.
- `Session::waking` garde ses conditions : bibliothèque reader-hub sélectionnée et livre ouvert.
- `ui::configured(context: &Context) -> bool`, passé à `Sleep::hears_net_up` (paramètre renommé `will_sync`) à la place de `book_open`, dans les deux binaires.
- Relevé (`snapshot`) avant la synchro : `library` si c'est celle de reader-hub, sinon `Library::new(&self.library_path, LibraryMode::Database)`, comme `on_notice`. En échec : trace, puis synchro sans relevé.
- `Command::Interrupt` n'a plus d'émetteur : le retirer, avec ses tests. Garder `WaitEnd::Interrupted`, encore produit par `Expire`, et une couverture de ce cas.

- [x] Tests, vus en échec d'abord :
  - `sleeping_without_a_book_syncs_too` (remplace `sleeping_without_a_book_only_ends_the_wifi_wait`) : sans livre ouvert, `Snapshot` puis `Sleep { seq: 1, .. }` ;
  - `sleeping_with_another_library_reads_reader_hubs` : un document en lecture dans la bibliothèque reader-hub sur disque, une autre passée à `suspending` ; le `Snapshot` contient ce document, avec sa position ;
  - `waking_with_a_book_open_starts_the_next_light_sync` : passe toujours sans affaiblir ses assertions sur le réveil.
- [x] Implémenter, `cargo test -p plato-core reader_hub` et `cargo test -p plato-core sleep` verts, commit.

### Tâche 2 : rien ne se dessine sous l'écran de veille

**Fichiers :** `crates/core/src/view/mod.rs` (`process_render_queue`).

**Décision :** si `view` a des enfants `Intermission`, seules les entrées de la file portant l'identifiant de l'un d'eux ou de ses descendants (le bandeau) sont dessinées ; les autres, `expose` compris, sont jetées. Vérifier que chaque retrait d'une `Intermission` est suivi d'un dessin complet (veille, partage USB) ; sinon, le dire au lieu de contourner.

- [x] Tests, vus en échec d'abord, avec une vue portant un enfant ordinaire et une `Intermission` :
  - l'enfant ordinaire en file : aucune mise à jour de l'écran ;
  - l'`Intermission`, puis son bandeau, en file : dessinés ;
  - l'`Intermission` retirée et un `expose` complet : l'enfant ordinaire est dessiné.
- [x] Implémenter, `cargo test -p plato-core view` vert, commit.

### Tâche 3 : scénarios et documentation

**Fichiers :** `tools/e2e/run.py`, `tools/e2e/README.md`, `README.md` (lignes sur la synchro et le bandeau de veille), `crates/emulator/src/control.rs` si son commentaire parle du livre ouvert, `docs/plans/2026-12-28-sync-livre-ouvert-design.md` (« Plus tard » : la synchro de veille depuis l'accueil renvoie à la nouvelle conception).

- [ ] `sleep_and_wake_from_home` : une position écrite par une autre liseuse avant la veille est adoptée ; le bandeau dit « Synchronisé à … » et reste à `asleep` ; le journal ne montre qu'une ouverture de l'image de veille ; au réveil, l'état de l'accueil est à jour.
- [ ] `sleep_during_a_full_sync` : reader-hub gelé, « Synchroniser » depuis l'accueil, bouton ; `syncing` ; dégelé, `suspending` suit avant la limite et le bandeau dit « Synchronisé à … ».
- [ ] `sleep_from_home_gives_up` : hors réseau, `suspending` 20 s après `syncing`, bandeau « Synchronisation interrompue », une seule ouverture de l'image ; la veille suivante n'attend pas.
- [ ] `sleep_from_another_library` : une autre bibliothèque sélectionnée, la veille adopte une position venue d'ailleurs. Remettre la configuration de départ ensuite.
- [ ] Revoir les scénarios qui utilisent `radio_off` : cette veille synchronise désormais.
- [ ] `tools/e2e/run.py` complet vert, commit.
