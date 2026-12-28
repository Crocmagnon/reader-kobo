# Bandeau de synchro sur l'écran de veille : plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:subagent-driven-development ou superpowers:executing-plans, tâche par tâche.

**But :** un bandeau en bas de l'écran de veille dit que la synchro de veille tourne, puis son résultat, qui reste affiché.

**Architecture :** `Notice::SleepDone` porte l'état final de la synchro. L'écran de veille (`Intermission`) reçoit une vue enfant, le bandeau, posée et mise à jour par `Sleep` (`crates/core/src/sleep.rs`), commun à la liseuse et à l'émulateur.

**Conception :** `docs/plans/2026-12-28-indicateur-veille-design.md`

## Contraintes globales

- Hauteur : trois hauteurs de « x » de `NORMAL_STYLE` (63 px à 300 ppp), trait noir `THICKNESS_LARGE` compris. Texte centré, noir sur blanc, en `NORMAL_STYLE`.
- Textes : ceux de `StatusLine` ; en cours, `StatusLine::Syncing(None)` ; à la limite de 20 s, exactement « Synchronisation interrompue ».
- Deux dessins au plus par veille, en `UpdateMode::Gui`. L'image de veille n'est jamais rouverte pour le bandeau.
- La fin de la synchro de veille est toujours envoyée : rien ne doit retenir la veille.
- Le chemin de veille du Kindle Voyage (`voyage_sleep.rs`) ne change pas.
- Une seule PR. Ne jamais committer `.thumbnail-cache/`, `state.md` ni `Settings.toml`.

## Points à surveiller

- Lecture en paysage, couverture en portrait : le bandeau est au bas de la couverture (tâche 2).
- Texte plus long que l'écran, comme `SaveRefused` : coupé par « … », sans déborder (tâche 2).
- Fin tardive, ou d'une veille précédente : le texte ne change pas (tâche 3).
- Réveil pendant la synchro : le bandeau part avec l'écran de veille, sans reste à l'écran (tâche 3, scénario existant).
- Seconde veille hors de portée : « En pause · n en attente » tout de suite, jamais « Synchronisation… » qui reste (tâche 1 et scénario).

### Tâche 1 : la fin de la synchro de veille dit comment elle s'est terminée

**Fichiers :** `crates/core/src/reader_hub/worker.rs` ; motifs de `SleepDone` dans `reader_hub/ui.rs`, `crates/plato/src/app.rs`, `crates/emulator/src/main.rs`.

**Produit :** `Notice::SleepDone(u32, StatusLine)`.

- [x] Étendre `sleep_done_in_every_case` : `slept-ok` donne `SyncedAt(_)`, `slept-unreachable` `Unreachable`, `slept-unauthorized` `Unauthorized`, `slept-given-up` `Paused(1)`, `slept-wifi-off` `WifiOff(1)`, `slept-interrupted` `Interrupted(1)`, `slept-paused` `Paused(1)`, `slept-restarting` `UpdateRestarting`. Le voir échouer (compilation).
- [x] Implémenter. Dans `sync`, l'état est `last_status`, pris une seule fois pour `ManualDone` et `SleepDone`, avant `after_sync`. S'il manquait, `Interrupted(self.queued())` : l'avis part toujours. Dans `handle`, `UpdateRestarting` ou `Paused(n)`.
- [x] `cargo test -p plato-core reader_hub` vert, commit.

### Tâche 2 : le bandeau

**Fichiers :** créer `crates/core/src/view/sleep_status.rs` ; modifier `view/mod.rs`, `view/intermission.rs`, `view/turn.rs`.

**Produit :**
- `SleepStatus` (`View`), avec `text(&self) -> &str` ;
- `Intermission::show_status(&mut self, text: String, rq: &mut RenderQueue, fonts: &mut Fonts)` : ajoute le bandeau, ou change son texte, et ne met en file que son rectangle ;
- `Intermission::status(&self) -> Option<&str>`.

**Décisions :**
- `Intermission::is_background` rend `true` : avec un enfant, il est encore dessiné lui-même, et seulement quand son propre rectangle est en file.
- L'orientation de l'image n'est connue qu'à son ouverture : `render` la garde dans un `Cell<i8>`, qui vaut au départ la rotation de l'écran. `show_status` s'en sert, sans rouvrir l'image.
- Le bandeau est composé droit dans un `Pixmap` large comme l'écran dans l'orientation de l'image, tourné par `turned`, puis dessiné. Son rectangle se place contre le bord où pointe le « bas » de l'image, d'après `Turn`.
- Mode nuit : aucun traitement, l'inversion de l'écran s'applique.

- [x] Tests, vus en échec d'abord :
  - la place du bandeau pour les quatre rotations de `monza`, `storm` et `frost` : contre le bon bord, sur toute sa longueur, de la bonne épaisseur ; sans rotation, `rect![0, H - h, W, H]` ;
  - avec un bandeau, `render` (`view/mod.rs`) pour son seul identifiant ne dessine rien hors de son rectangle ;
  - un second `show_status` garde un seul enfant, le même rectangle, et change `status()` ;
  - un texte de 200 caractères laisse des marges blanches aux deux bouts.
- [x] Implémenter, `cargo test -p plato-core view` vert, commit.

### Tâche 3 : brancher le bandeau sur la veille

**Fichiers :** `crates/core/src/sleep.rs`, `crates/plato/src/app.rs`, `crates/emulator/src/main.rs`, `crates/emulator/src/control.rs`, `tools/e2e/run.py`, `tools/e2e/README.md`, `README.md`.

**Consomme :** `Notice::SleepDone(u32, StatusLine)`, `Intermission::show_status`, `Intermission::status`.

**Produit :** `prepare`, `sync_over` (avec l'état final) et `sync_limit` reçoivent aussi `view: &mut dyn View` et `rq: &mut RenderQueue` ; `state` de l'émulateur gagne `sleep_status`, le texte du bandeau ou `null`.

- [x] Test unitaire dans `sleep.rs`, si la construction d'un `Context` de test existe déjà ; sinon les scénarios suffisent, le dire : une fin dont le numéro n'est pas attendu ne change pas le texte.
  Pas écrit : aucun `Context` de test n'existe ; `sleep_gives_up` vérifie qu'une fin tardive ne change rien.
- [x] Implémenter : « Synchronisation… » en entrant dans `Syncing` ; l'état final dans `sync_over` ; « Synchronisation interrompue » dans `sync_limit`. Les deux derniers après le contrôle `awaits(seq)`.
- [x] Compléter les scénarios existants : `sleep_sends_the_page` finit sur « Synchronisé à … », encore là à `asleep` ; `sleep_syncs_once_connected` montre « Synchronisation… » pendant `syncing` ; `sleep_gives_up` finit sur « Synchronisation interrompue », puis « En pause · … » à la seconde veille ; `sleep_with_a_frozen_hub` finit sur « Synchronisation interrompue » ; `sleep_and_wake_from_home` a `sleep_status` à `null`. Mettre à jour `tools/e2e/README.md` et la documentation de `state`.
- [x] Une ligne dans la liste du `README.md`, près des écrans de veille.
- [x] `cargo test --workspace` vert, puis ces cinq scénarios et `wake_during_the_sleep_sync` ; captures avec une vraie couverture (`suspend = "cover-fill:"`), en portrait et en paysage, regardées. Commit.

### Avant la fusion (session principale)

- [ ] Relecture indépendante, corrections en commits séparés, suite complète des scénarios.
- [ ] Construction Kobo, installation sur les deux Libra avec l'accord de Gabriel, essai décrit dans la conception, fusion.
