# Synchro reader-hub : Wi‑Fi, batterie, synchro auto — plan d'implémentation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** La synchro marche dès qu'il y a du réseau, n'allume le Wi‑Fi que faute de réseau et sans
toucher au réglage Wi‑Fi, ne s'acharne plus hors ligne, peut être coupée, montre qu'elle avance et se
trace dans `info.log`.

**Architecture:** Toute la politique (requête d'abord, attente du Wi‑Fi, pause, interrupteur, compteur,
log) vit dans le worker (`crates/core/src/reader_hub/worker.rs`), testée avec ses doubles existants.
`ui.rs` ne fait plus que relayer (déclencheur auto/manuel, interrupteur, Wi‑Fi « à nous »).
`app.rs` sépare le lancement des scripts Wi‑Fi du réglage `settings.wifi`.

**Tech Stack:** Rust (workspace Plato), `reqwest` bloquant, `std::sync::mpsc`, `std::thread::scope`.

**Spec:** `docs/superpowers/specs/2026-12-01-sync-wifi-battery-design.md`

## Global Constraints

- Textes d'interface en français, avec « Wi-Fi » écrit avec un trait d'union ASCII (la police n'a
  pas forcément U+2011).
- Libellés exacts : « Synchronisation… », « Synchronisation… 14 s », « Connexion au Wi-Fi… »,
  « Connexion au Wi-Fi… 12 s », « Hors ligne, 3 en attente · auto en pause »,
  « Hors ligne, 3 en attente », « Synchro auto coupée, 3 en attente », entrée de menu
  « Synchro auto ».
- Délai d'attente du Wi‑Fi : 45 s (inchangé). Compteur affiché après 10 s, mis à jour toutes les 2 s.
- Réglage `[reader-hub] auto-sync`, vrai par défaut.
- Le code reader-hub reste dans `crates/core/src/reader_hub/` ; le reste de Plato n'est touché que par
  de petits points d'accroche (voir README).
- Le portage Kindle Voyage (`VOYAGE`, `voyage_wifi`) n'est pas modifié au-delà de ce qu'il faut pour
  compiler : l'utilisateur a une Kobo Libra H₂O.
- Tests : `cargo test -p plato-core reader_hub` ; build : `cargo check -p plato -p emulator`.

## Review Focus

1. **Le Wi‑Fi de la synchro reste allumé** si l'utilisateur coupe le Wi‑Fi depuis le menu pendant
   l'attente, ou si la liseuse se met en veille pendant l'attente : il doit être éteint et ne pas être
   rallumé au réveil (Task 5, tests de `Session`).
2. **Un compteur s'affiche après le statut final** (le fil du compteur publie après « Synchronisé à… »
   ou « Hors ligne ») : aucun statut de compteur après le statut final (Task 4).
3. **Une synchro manuelle bloquée par la pause ou l'interrupteur coupé** : la manuelle part toujours
   (Task 3).
4. **Wi‑Fi allumé par l'utilisateur mais serveur arrêté** : connexion refusée → `NoNetwork` ; la
   synchro ne doit pas attendre 45 s ni mettre en pause (sonde vraie → une seconde tentative →
   « Serveur injoignable ») (Task 2).
5. **Liens « Ajouter à Readeck » et états de lecture avec synchro auto coupée** : toujours enregistrés
   localement et comptés « en attente » (Task 3).

---

### Task 1: Distinguer « pas de réseau » de « serveur injoignable »

**Files:**
- Modify: `crates/core/src/reader_hub/domain/ports.rs` (enum `HubError`)
- Modify: `crates/core/src/reader_hub/adapters/wire.rs:178-184` (`checked`) et son test
  `http_statuses_map_to_hub_errors`
- Modify: `crates/core/src/reader_hub/worker.rs` (le `match` de `post` doit rester exhaustif)

**Interfaces:**
- Produces: `HubError::NoNetwork` — la connexion n'a pas pu être établie (`reqwest::Error::is_connect()`:
  DNS, pas de route, connexion refusée). Les délais dépassés et les statuts non 2xx restent
  `Unreachable`.

- [ ] **Step 1: Write the failing test** — dans `http_statuses_map_to_hub_errors`, le cas du port fermé
  attend désormais `Err(HubError::NoNetwork)` au lieu de `Err(HubError::Unreachable)`.
- [ ] **Step 2: Run** `cargo test -p plato-core http_statuses_map_to_hub_errors` — FAIL (variante
  inexistante).
- [ ] **Step 3: Implement** — ajouter `NoNetwork` (doc-commentée) à `HubError` ; dans `checked`,
  `is_connect()` → `NoNetwork`, sinon `Unreachable`. Dans `worker.rs`, traiter provisoirement
  `NoNetwork` comme `Unreachable` (Task 2 le remplace).
- [ ] **Step 4: Run** `cargo test -p plato-core reader_hub` — PASS.
- [ ] **Step 5: Commit** `fix(reader-hub): tell a missing network from an unreachable server`

---

### Task 2: Requête d'abord, Wi‑Fi seulement faute de réseau, log

**Files:**
- Modify: `crates/core/src/reader_hub/worker.rs`
- Modify: `crates/core/src/reader_hub/ui.rs` (appel de `spawn`, `Command::Sync`)
- Modify: `crates/core/tests/reader_hub_integration.rs` (`Command::Sync { manual: true }`)

**Interfaces:**
- Consumes: `HubError::NoNetwork` (Task 1).
- Produces:
  - `Command::Sync { manual: bool }` remplace `Sync { online: bool }`. Plusieurs synchros reçues
    pendant une passe se regroupent en une seule, manuelle si l'une l'est.
  - `pub(crate) struct Timing { pub wifi_wait: Duration, pub progress_every: Duration, pub show_after: Duration, pub tick: Duration }`
    avec `Default` = 45 s, 2 s, 10 s, 2 s (`WIFI_WAIT` et `PROGRESS_EVERY` restent les constantes
    publiques). `show_after` sert en Task 4 ; `tick` sert dès maintenant d'intervalle de sonde.
  - `spawn_with(hub, store, dir, open, timing: Timing, auto: bool, probe: impl Fn() -> bool + Send + 'static, notices: impl Fn(Notice) + Send + Sync + 'static) -> Sender<Command>`
    (`auto` sert en Task 3 ; le stocker dès maintenant).
  - `pub fn spawn(settings: ReaderHubSettings, open: Open, notices: impl Fn(Notice) + Send + Sync + 'static) -> Sender<Command>` :
    sonde réelle = `scripts/ip.sh` lancé depuis le répertoire courant, vrai si sa sortie standard
    rognée n'est pas vide ; `auto` = `true` jusqu'à la Task 5, qui le lit dans les réglages.

Déroulé d'une synchro (`fn sync(&mut self, manual: bool)`) :
1. Statut « Synchronisation… », ligne de log de début.
2. `post()` ; s'il échoue en `NoNetwork` (et seulement là, sans avoir appelé `finish`) :
   `WantWifi(true)`, puis attente jusqu'à `timing.wifi_wait` : prête dès `Command::NetUp` **ou** dès
   que `probe()` est vrai (vérifiée tous les `timing.tick`, via `recv_timeout(tick)`). Les autres
   commandes reçues pendant l'attente sont appliquées comme aujourd'hui.
   - Prête : `post()` à nouveau ; un nouveau `NoNetwork` finit en `Unreachable`.
   - Délai écoulé : `finish(SyncResult::Offline, StatusLine::Offline(..))`.
   - Dans les deux cas, `WantWifi(false)` à la fin.
3. Ligne de log de fin.

Log (`eprintln!`, heure locale `%Y-%m-%d %H:%M:%S`), par exemple :
`reader-hub: 2026-12-01 19:03:48 sync auto` puis
`reader-hub: 2026-12-01 19:04:33 sync auto: Offline after 45 s, Wi-Fi asked`
(déclencheur, résultat `SyncResult`, durée en secondes, Wi‑Fi demandé ou non ; l'erreur `HubError`
s'il y en a une).

Tests (dans `worker.rs`, `mod tests`) : remplacer `ONLINE`/`OFFLINE` par `AUTO`
(`Sync { manual: false }`) et `MANUAL` ; « hors ligne » se simule en mettant `Err(HubError::NoNetwork)`
en tête de `FakeHub::replies`. Le `rig` prend un `Timing` et une sonde (`Arc<AtomicBool>`, fausse
par défaut).

- [ ] **Step 1: Write the failing tests**
  - `online_sync_never_asks_wifi` (ex-`worker_posts_queue_and_applies_reply`, inchangé sauf `AUTO`).
  - `no_network_asks_wifi_then_syncs_on_netup` : réponses `[NoNetwork]` puis la fixture ; `AUTO`
    puis `NetUp` → `hub.sent.len() == 2`, notices commencent par `Status(Syncing)`,
    `WantWifi(true)`, finissent par `WantWifi(false)`, statuts finissent par `synced()`.
  - `no_network_syncs_when_probe_sees_an_address` : idem sans `NetUp`, sonde vraie, `tick` 10 ms →
    `hub.sent.len() == 2`, `synced()`.
  - `worker_gives_up_without_network` (adapté) : `wifi_wait` 20 ms, `[NoNetwork]`, sonde fausse →
    `hub.sent.len() == 1`, `state.queue.len() == 1`, statut final `Offline`, dernier notice
    `WantWifi(false)`.
  - `server_error_does_not_ask_wifi` : `[Unreachable]` → aucun `WantWifi`, statut `Unreachable`.
  - `no_network_with_network_up_is_unreachable` : `[NoNetwork, NoNetwork]`, sonde vraie → statut
    final `Unreachable`, `WantWifi(false)` émis, `hub.sent.len() == 2`.
  - `syncs_coalesce` (adapté) : pendant une passe bloquée, `[AUTO, MANUAL, AUTO]` → une seule passe de
    plus (`hub.sent.len() == 2`).
- [ ] **Step 2: Run** `cargo test -p plato-core reader_hub` — FAIL (compilation).
- [ ] **Step 3: Implement** le déroulé ci-dessus ; `post` rend `Result<(), HubError>` avec `Err` seulement
  pour `NoNetwork` non encore finalisé. Mettre à jour `ui.rs` (`Command::Sync { manual: false }`
  partout pour l'instant ; `always_online` n'est plus transmis au worker) et le test d'intégration.
- [ ] **Step 4: Run** `cargo test -p plato-core reader_hub` et `cargo check -p plato -p emulator` — PASS.
- [ ] **Step 5: Commit** `feat(reader-hub): try the server first, ask for Wi-Fi only without a network`

---

### Task 3: Interrupteur « Synchro auto » et pause après un échec

**Files:**
- Modify: `crates/core/src/reader_hub/worker.rs`

**Interfaces:**
- Consumes: `Command::Sync { manual }`, `spawn_with(.., auto, ..)` (Task 2).
- Produces:
  - `Command::SetAuto(bool)`.
  - `StatusLine::Offline { pending: usize, paused: bool }` remplace `Offline(usize)` ;
    `StatusLine::AutoOff(usize)` (en attente).
  - Affichage : `Offline { pending: 3, paused: true }` → « Hors ligne, 3 en attente · auto en pause » ;
    `paused: false` → « Hors ligne, 3 en attente » ; `AutoOff(3)` → « Synchro auto coupée, 3 en
    attente ». « En attente » = `queue.len() + pending_links.len()` (comme aujourd'hui).

Règles (état en mémoire du worker : `auto: bool`, `paused: bool` ; la pause n'est pas enregistrée) :
- Synchro auto avec `auto == false` : rien n'est envoyé, statut `AutoOff(n)`.
- Synchro auto avec `paused` : rien n'est envoyé, statut `Offline { pending: n, paused: true }`.
- Synchro manuelle : part toujours, lève la pause avant de partir.
- Résultat `Offline` (attente du Wi‑Fi écoulée) : `paused = true` ; le statut porte `paused: auto`.
  Les autres échecs ne mettent pas en pause.
- `NetUp` hors attente : si `paused && auto`, lève la pause et lance une synchro auto ; sinon ignoré.
- `SetAuto(true)` : `auto = true`, lève la pause, lance une synchro (comme manuelle).
  `SetAuto(false)` : `auto = false`, statut `AutoOff(n)`.
- `Snapshot` et `Save` restent enregistrés quel que soit l'état.

- [ ] **Step 1: Write the failing tests**
  - `status_line_is_french` : les trois libellés ci-dessus.
  - `auto_off_skips_auto_syncs` : `auto = false`, état `queued()` ; `AUTO` → `hub.sent` vide, statut
    `AutoOff(1)` ; puis `MANUAL` → `hub.sent.len() == 1`.
  - `auto_off_still_records` : `auto = false`, `Command::Save(url)` puis `AUTO` → `AutoOff(1)` et
    `state.pending_links.len() == 1`.
  - `offline_pauses_auto_syncs` : `wifi_wait` 20 ms, `[NoNetwork]` ; `AUTO` → `Offline { 1, true }` ;
    `AUTO` encore → `hub.sent.len() == 1` et `Offline { 1, true }` réémis ; `NetUp` →
    `hub.sent.len() == 2` et `synced()`.
  - `manual_sync_lifts_pause` : après une pause, `MANUAL` → `hub.sent.len() == 2`.
  - `unreachable_does_not_pause` : `[Unreachable]`, `AUTO`, `AUTO` → `hub.sent.len() == 2`.
  - `set_auto` : `auto = false` ; `SetAuto(true)` → une synchro part ; `SetAuto(false)` → `AutoOff(_)`.
- [ ] **Step 2: Run** `cargo test -p plato-core reader_hub` — FAIL.
- [ ] **Step 3: Implement** les règles dans `handle`/`run`/`sync` ; adapter `reader_hub_integration.rs`
  (`StatusLine::Offline { .. }`).
- [ ] **Step 4: Run** `cargo test -p plato-core reader_hub` — PASS.
- [ ] **Step 5: Commit** `feat(reader-hub): pause automatic syncs after going offline, and a switch for them`

---

### Task 4: Compteur de temps écoulé

**Files:**
- Modify: `crates/core/src/reader_hub/worker.rs`
- Modify: `crates/core/tests/reader_hub_integration.rs` si besoin (motifs sur `StatusLine`)

**Interfaces:**
- Consumes: `Timing { show_after, tick }` (Task 2).
- Produces: `StatusLine::Syncing(Option<u64>)` et `StatusLine::Connecting(Option<u64>)` (secondes
  entières écoulées depuis le début de la synchro ; `None` = sans compteur).
  `Syncing(None)` « Synchronisation… », `Syncing(Some(14))` « Synchronisation… 14 s »,
  `Connecting(None)` « Connexion au Wi-Fi… », `Connecting(Some(12))` « Connexion au Wi-Fi… 12 s ».

Comportement :
- Début de synchro : `Syncing(None)`. Début de l'attente du Wi‑Fi : `Connecting(None)`. Retour à la
  requête après l'attente : `Syncing(..)`.
- Pendant les phases connexion et requête, une fois `show_after` écoulé depuis le début de la
  synchro, le statut de la phase courante est republié avec le temps écoulé tous les `tick`.
  Pendant le téléchargement, rien : « Téléchargement N/M » garde la main.
- La requête HTTP bloque le worker : le compteur tourne dans un fil à part (`thread::scope` dans
  `sync`), qui lit la phase courante dans un état partagé. Il est arrêté et joint **avant** le statut
  final : aucun statut de compteur après lui. C'est pour ce fil que `notices` exige `Sync` (Task 2).

- [ ] **Step 1: Write the failing tests**
  - `status_line_is_french` : les quatre libellés.
  - `quick_sync_shows_no_elapsed` : `Timing::default()`, `AUTO` → statuts exactement
    `[Syncing(None), downloading(0, 2), downloading(2, 2), synced()]`.
  - `long_request_shows_elapsed` : hub à porte (`gated()`), `show_after` 0, `tick` 10 ms ; `AUTO`,
    attendre l'entrée, dormir 50 ms, relâcher → les statuts contiennent au moins un `Syncing(Some(_))`,
    le dernier est `synced()`, aucun `Syncing(Some(_))` après un `Downloading`.
  - `wifi_wait_shows_connecting_elapsed` : `[NoNetwork]`, `wifi_wait` 50 ms, `show_after` 0, `tick`
    10 ms → contient `Connecting(None)` puis au moins un `Connecting(Some(_))` ; dernier statut
    `Offline { .. }`.
  - Les autres tests passent `Timing::default()` (ou un `show_after` d'une heure) pour garder des
    séquences de statuts déterministes.
- [ ] **Step 2: Run** `cargo test -p plato-core reader_hub` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p plato-core reader_hub` (deux fois, les tests touchent au temps) — PASS.
- [ ] **Step 5: Commit** `feat(reader-hub): show how long a sync has been running`

---

### Task 5: Réglage, menu, déclencheurs, Wi‑Fi de la synchro séparé du réglage

**Files:**
- Modify: `crates/core/src/settings/mod.rs:163-179` (`ReaderHubSettings`)
- Modify: `crates/core/src/reader_hub/ui.rs`
- Modify: `crates/core/src/reader_hub/worker.rs` (`spawn` lit `settings.auto_sync`)
- Modify: `crates/core/src/view/mod.rs:624` (`EntryId`)
- Modify: `crates/core/src/view/home/mod.rs:1013` (menu), `:1568-1577` (déclencheurs)
- Modify: `crates/plato/src/app.rs` (`set_wifi` 247-266, mise en veille 902-907, partage USB 982-987,
  `WantWifi` 1288-1292, `reader_hub::start` 493)
- Modify: `crates/emulator/src/main.rs:283` (`ui::start`)
- Modify: `README.md` (mentionner « Synchro auto » dans la liste de ce qu'ajoute reader-kobo)

**Interfaces:**
- Consumes: `Command::Sync { manual }`, `Command::SetAuto` (Tasks 2-3).
- Produces:
  - `ReaderHubSettings.auto_sync: bool` (`auto-sync`, défaut `true`).
  - `EntryId::ToggleReaderHubAuto`.
  - `ui::start(context, hub)` (sans `always_online`, qui disparaît de `Session`).
  - `ui::sync(context: &Context, manual: bool)` ; manuelle seulement depuis « Synchroniser ».
    `save_link` envoie `Save` puis `sync(context, false)` sans condition (le worker décide).
  - `ui::auto_sync(context: &Context) -> bool` ; `ui::set_auto(context: &mut Context, on: bool)` (écrit
    le réglage, envoie `SetAuto`).
  - `ui::take_wifi(context: &mut Context) -> bool` : vrai si le Wi‑Fi est allumé pour une synchro ; il
    cesse alors d'être « à nous » (l'appelant l'éteint ou le reprend à son compte).
  - Logique testable sur `Session` : `Session::want_wifi(&mut self, user_wifi: bool, enable: bool) -> Option<bool>`
    et `Session::take_wifi(&mut self) -> bool` ; les fonctions `ui::` sur `Context` y délèguent.

Câblage `app.rs` :
- Extraire `fn run_wifi_script(enable: bool, context: &mut Context)` (scripts `wifi-enable.sh` /
  `wifi-disable.sh` ; à l'extinction, `context.online = false`). Il n'écrit jamais `settings.wifi`.
- `Notice::WantWifi` : `reader_hub::want_wifi` puis `run_wifi_script` (Voyage : envoi sur
  `voyage_wifi` comme aujourd'hui) — plus d'appel à `set_wifi`.
- `set_wifi` (choix de l'utilisateur) : `let ours = reader_hub::take_wifi(..)` ; ne sort tôt que si
  `settings.wifi == enable && !ours` ; écrit `settings.wifi`, puis `run_wifi_script(enable)` si l'état
  de la radio change (`settings.wifi || ours` avant ≠ `enable`).
- Mise en veille et partage USB : `let ours = reader_hub::take_wifi(..)` ; éteindre si
  `settings.wifi || ours`. Le réveil (`resume`) reste sur `settings.wifi` seul : le Wi‑Fi de la
  synchro n'est pas rallumé. Le worker qui attendait finit en `Offline` après son délai ; son
  `WantWifi(false)` ne fait alors plus rien.

Menu de la ligne d'état (home, bibliothèque Reader hub active) : « Synchroniser », puis
`EntryKind::CheckBox("Synchro auto", EntryId::ToggleReaderHubAuto, ui::auto_sync(context))`. Le
gestionnaire bascule via `ui::set_auto`.

- [ ] **Step 1: Write the failing tests**
  - `settings` : `[reader-hub]` sans `auto-sync` → `auto_sync == true` ; `auto-sync = false` → faux.
  - `ui.rs` `mod tests` (un `Session` construit avec un `mpsc::channel()` jetable) :
    `want_wifi_is_ours_only_when_user_wifi_is_off` — `want_wifi(false, true) == Some(true)`, puis
    `want_wifi(false, false) == Some(false)` ; `want_wifi(true, true) == None` et ensuite
    `want_wifi(true, false) == None`.
    `take_wifi_hands_it_over` — après `want_wifi(false, true)`, `take_wifi() == true`, puis
    `take_wifi() == false` et `want_wifi(false, false) == None`.
- [ ] **Step 2: Run** `cargo test -p plato-core reader_hub settings` — FAIL.
- [ ] **Step 3: Implement** le réglage, `ui.rs`, le menu, les déclencheurs, le câblage `app.rs`,
  l'émulateur, le README.
- [ ] **Step 4: Run** `cargo test -p plato-core` et `cargo check -p plato -p emulator` — PASS.
- [ ] **Step 5: Commit** `feat(reader-hub): « Synchro auto » switch, and sync Wi-Fi kept out of the Wi-Fi setting`

---

### Task 6: Vérification réelle

- [ ] **Step 1: Émulateur** (`./run-emulator.sh`, piloté par `tools/emu`, stack reader-hub locale
  démarrée) : « Synchro auto » apparaît dans le menu et bascule ; une synchro passe ; stack arrêtée →
  « Serveur injoignable » sans attente de 45 s ; `auto-sync` est relu après redémarrage.
- [ ] **Step 2: Liseuse** (par l'utilisateur, après `tools/kobo-build.sh` et copie dans
  `.adds/reader-kobo/`) : couper le Wi‑Fi une fois depuis le menu (le `wifi = true` actuel) ; fermer un
  article hors de portée → « Connexion au Wi-Fi… N s », puis « Hors ligne, … · auto en pause » ;
  l'article suivant ne relance rien ; passage par Nickel puis retour → synchro immédiate ;
  `info.log` contient les lignes `reader-hub: … sync …`.
