# Une seule boucle principale : plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:subagent-driven-development ou superpowers:executing-plans, tâche par tâche.

**But :** l'émulateur exécute la boucle principale de la Kobo (`crates/plato/src/app.rs`), et la sienne disparaît.

**Architecture :** `crates/plato` devient une bibliothèque (`plato_app`) et un binaire. La boucle ne touche au matériel qu'à travers `Platform`, que le binaire Kobo et l'émulateur implémentent chacun. `run` rend un `ExitStatus`, traité par chaque binaire.

**Conception :** `docs/plans/2026-12-28-boucle-commune-design.md`

## Contraintes globales

- Départ : `main` une fois la PR 147 fusionnée, qui modifie aussi `run.py`. Deux PR empilées : `refactor/platform` (tâches 1 et 2, avec ces documents), puis `feat/emulateur-boucle-commune` (tâches 3 à 5).
- `app.rs` reste à sa place, dans le même ordre : seulement des appels remplacés, pour les fusions depuis `thataboy/plato`. Aucun `if` sur l'émulateur.
- Voyage (`cfg(all(target_arch = "arm", target_env = "musl"))` et `VOYAGE`) : ses blocs ne bougent pas.
- Un défaut existant de la boucle de la Kobo se rapporte ; il ne se corrige pas ici.
- L'émulateur n'exécute aucun script de `scripts/` qui agit sur la machine (« System Info » lance `ip.sh`, en lecture seule, depuis `plato_core`, comme avant) et n'écrit aucun fichier de `/tmp` lu par le lanceur de la Kobo.
- Durée de la suite e2e (local) et du job `e2e` (CI) : mesurée et rapportée, elle ne bloque rien (Gabriel, 2026-12-28). Repères avant ce travail : 194 s et 353 s.
- Ne jamais committer `state.md`, `Settings.toml`, `.thumbnail-cache/`.

## Points à surveiller

- Position de lecture perdue quand l'émulateur est arrêté par `SIGTERM`, livre ouvert (tâche 4, scénario).
- Réveil après plus de 15 s « endormi », quand la suspension a déjà été redemandée (tâche 4, scénario).
- Émulateur utilisé plus longtemps que le délai de veille automatique : il ne doit pas s'endormir (tâche 3, essai).
- Connexion retenue par `netup hold`, ou arrivée radio éteinte : la boucle ne doit pas la voir (scénarios de veille existants).
- P maintenu : l'émulateur s'arrête sans créer `/tmp/power_off` (tâche 3, essai).

## PR 1 : l'interface sur la Kobo

### Tâche 1 : `Platform` et la version Kobo

**Fichiers :**
- Créer : `crates/plato/src/lib.rs`, `crates/plato/src/platform.rs`, `crates/plato/src/kobo.rs`
- Modifier : `crates/plato/Cargo.toml` (`[lib] name = "plato_app"`, `path = "src/lib.rs"`), `crates/plato/src/app.rs`, `crates/plato/src/main.rs`

**Produit :** dans `platform.rs`

```rust
pub trait Platform {
    // Ces quatre méthodes portent le `cfg` « pas Voyage », dans le trait et dans `Kobo`.
    fn framebuffer(&mut self) -> Result<Box<dyn Framebuffer>, Error>;
    fn battery(&mut self) -> Result<Box<dyn Battery>, Error>;
    fn frontlight(&mut self, levels: LightLevels) -> Result<Box<dyn Frontlight>, Error>;
    /// Démarre le toucher, les boutons et l'USB, qui arrivent dans `hub`. Rend la file des
    /// événements bruts, s'il y en a une.
    fn start_inputs(&mut self, context: &Context, hub: &Sender<Event>) -> Option<Sender<InputEvent>>;

    fn rtc(&mut self) -> Option<Rtc>;
    fn light_sensor(&mut self) -> Result<Box<dyn LightSensor>, Error>;
    /// L'événement suivant ; `None` si la file est fermée.
    fn next_event(&mut self, events: &Receiver<Event>, view: &dyn View, stage: Option<Stage>,
                  context: &mut Context) -> Option<Event>;
    fn apply_wifi(&mut self, action: Action, hub: &Sender<Event>);
    fn wait_for_wifi(&mut self);
    /// `None` : rien à lire, ou pas encore fiable.
    fn read_radio(&self) -> Option<Radio>;
    fn log_signal(&self);
    fn essid(&self) -> String;
    /// Rend la main au réveil.
    fn suspend(&mut self);
    /// Remet le matériel en route après `suspend`.
    fn resume(&mut self);
}
```

et dans `app.rs` : `pub fn run(platform: &mut dyn Platform) -> Result<ExitStatus, Error>`, `pub enum ExitStatus` (variantes inchangées). Les commentaires du code sont en anglais, comme le reste du dépôt.

**Décisions :**
- `lib.rs` déclare `app`, `platform`, et `kindle`, `voyage_sleep`, `voyage_usb` avec leurs `cfg` actuels. `main.rs` garde `layout_profile` et déclare `kobo`.
- `kobo.rs` contient `pub struct Kobo;` et `impl Platform for Kobo`, faits du code **déplacé** de `app.rs` : `FB_DEVICE`, `RTC_DEVICE`, les listes `*_INPUTS`, les constructeurs de `build_context`, les fils du toucher et de l'USB, `WIFI_SCRIPTS`, `WIFI_SCRIPTS_PENDING`, `wait_for_wifi_scripts`, `run_wifi_script`, `read_radio`, `log_signal`, l'appel à `essid.sh`, ceux à `suspend.sh` et `resume.sh`.
- `Kobo::read_radio` rend `None` tant qu'un script est en attente (le test est aujourd'hui dans la boucle). `build_context` prend `Radio::Off` quand il n'y a rien à lire.
- `app::apply_wifi` et `wake` reçoivent en plus `platform` et `hub` ; l'annonce et la branche `voyage_wifi` restent dans `apply_wifi`.
- Le `rx.recv()` de la boucle devient `platform.next_event(…)`, après la vérification de `radio_watch`. Le `try_recv` du Voyage reste.
- `run` rend la main après la sauvegarde des réglages et, pour `Share`, l'extinction de l'éclairage. `main.rs` écrit ensuite les fichiers de sortie (`plato_usb_share`, `plato_restart`, `reboot`, `power_off`, `PLATO_VOYAGE_USB_REQUEST`), avec les mêmes messages d'erreur et les mêmes erreurs ignorées qu'aujourd'hui.
- « Went to sleep » et « Woke up » restent dans la boucle : « Went to sleep », `platform.suspend()`, « Woke up », puis `platform.resume()`, l'ordre d'aujourd'hui autour de `suspend.sh` et `resume.sh`.

- [x] Relever `cargo test --workspace` et ses avertissements avant tout changement.
- [x] Déplacer le code. `git diff --color-moved=dimmed-zebra` : ce qui n'est pas déplacé se limite aux décisions ci-dessus.
- [x] `cargo test --workspace --locked` : même nombre de tests, verts, aucun avertissement nouveau.
- [x] `tools/e2e/run.py` vert : l'émulateur n'a pas changé.
- [x] Commit.

### Tâche 2 : compilation pour les liseuses

- [x] `tools/kobo-build.sh` réussit et `python3 tools/release_check.py` accepte le résultat (arguments : ceux de `reader-kobo-release.yml`).
- [x] Voyage : `rustup target add armv7-unknown-linux-musleabihf` puis `cargo check -p plato --target armv7-unknown-linux-musleabihf`, avec un dossier vide pour `PLATO_KINDLE_NATIVE` et le compilateur C de la Kobo pour les dépendances : types vérifiés, pas d'édition de liens. Ne pas installer Zig.
- [x] PR en brouillon. Elle n'est installée sur les liseuses qu'une fois la PR 2 verte.

## PR 2 : l'émulateur sur la boucle commune

### Tâche 3 : la version émulateur

**Fichiers :**
- Créer : `crates/emulator/src/platform.rs` (`EmulatorPlatform`), `crates/emulator/src/canvas.rs` (`FBCanvas`, déplacé tel quel)
- Modifier : `crates/emulator/Cargo.toml` (`plato = { path = "../plato" }`, utilisé sous le nom `plato_app`), `crates/emulator/src/main.rs`, réduit à la création de la plateforme, `run` et la relance

**Utilise :** `Platform`, `run`, `ExitStatus` (tâche 1).

**Décisions :**
- `next_event` boucle : lire SDL, rendre un événement déjà en file, sinon répondre aux requêtes de `control`, puis `events.recv_timeout(20 ms)`. Répondre avant d'avoir vidé la file donnerait un `state` en retard (`new_version_while_open` échoue). Une seule `EventPump`, gardée dans la structure.
- `netup_held` et `asleep` sont des champs. Un `NetUp` est écarté si `netup_held` ou si la radio est `Off`. `asleep` passe à vrai dans `suspend` et à faux dès que `stage` n'est plus `Suspending`. `state` garde les mêmes valeurs de `sleep`.
- `suspend` rend la main aussitôt, `resume` ne fait rien. La boucle redemande la suspension toutes les 15 s, sans effet visible.
- `start_inputs` lance `gesture_events` et `control::start`, et rend `None`. Le fil qui transmet les gestes à `hub` envoie `DeviceEvent::UserActivity` après chacun.
- `apply_wifi` : `SwitchOn` envoie `NetUp` après 2 s ; rien pour les autres actions. `wait_for_wifi` et `log_signal` ne font rien, `read_radio` rend `None`, `essid` une chaîne vide, `rtc` rend `None`.
- Fermeture de la fenêtre, Échap et `SIGTERM` (que SDL traduit en fermeture) : `Event::Select(EntryId::Quit)`.
- Maj+S, Maj+P et Maj+C sont retirés. Les autres touches ne changent pas.
- `ExitStatus::Restart` : la plateforme SDL est détruite, puis `exec`, comme aujourd'hui. Les autres valeurs : fin normale.

- [x] Écrire la plateforme et supprimer l'ancienne boucle. `cargo test --workspace --locked` vert, sans avertissement nouveau.
- [x] Essai : `auto-suspend = 1.0` dans `Settings.toml`, un toucher toutes les 20 s pendant 3 min → `sleep` reste `null` ; sans toucher pendant 3 min → l'émulateur s'endort.
- [x] Essai : `tools/emu button power 3000` → le processus s'arrête, et `/tmp/power_off` n'existe pas.
- [x] Commit.

### Tâche 4 : les scénarios

**Fichiers :** `tools/e2e/run.py`, `tools/e2e/README.md`

- [x] Nouveau scénario `book_reopened_after_restart` : Keeper ouvert et une page tournée, arrêt par `stop_emulator` puis `start_emulator` **sans** `write_settings` → `state()` donne `view == "reader"`, le même `path` et la même `page` ; `button home` ramène à l'accueil.
- [x] `sleep_and_wake_from_home` : rester endormi 16 s de plus avant le réveil ; `sleep` vaut toujours `asleep`, et le réveil garde ses vérifications actuelles.
- [x] `answer_survives_a_crash` : réécrire les réglages (`write_settings`) avant la relance, pour que le livre ne se rouvre pas selon le scénario précédent.
- [x] Adapter les scénarios que « Wi-Fi connecté » ou la réouverture dérange. Aucune assertion retirée ni affaiblie ; chaque adaptation est justifiée dans le message de commit.
- [x] Suite entière verte deux fois, durées notées. Si la durée s'allonge, le rapporter sans raccourcir de délai ni retirer de scénario.
- [x] Preuve : supprimer dans `app.rs` l'affectation de `context.settings.last_book` à l'ouverture → `book_reopened_after_restart` échoue ; annuler.
- [x] Commit.

### Tâche 5 : la règle des essais et la documentation

**Fichiers :** `CLAUDE.md`, `docs/decisions/2026-12-28-essais-delegues-a-l-emulateur.md`, `crates/emulator/src/control.rs` (commentaire d'en-tête), `crates/core/src/sleep.rs` (commentaire d'en-tête, qui parle de deux binaires)

- [x] `CLAUDE.md` : dans la liste de ce que l'émulateur n'exécute pas, remplacer `crates/plato` par `crates/plato/src/kobo.rs`, `crates/plato/src/main.rs` et les cas de la boucle que l'émulateur ne déclenche pas : étui, charge, batterie, partage USB, horloge de réveil.
- [x] ADR : une ligne datée dans « Consequences » : la boucle est commune depuis cette PR.
- [x] Commit, PR en brouillon sur `refactor/platform`.

## Fusion

- [x] Relecture indépendante (Opus, skill `relecture`) de chaque PR ; correctifs en commits séparés.
- [x] CI verte sur les deux, durée du job `e2e` de la PR 2 rapportée. Job `e2e` de la PR 2 : 5 min 41 s (35 scénarios).
- [x] Essai de la PR 1 par Gabriel sur la Libra Colour et la H₂O : la liste est dans « Vérification » de la conception. Label `à tester` sur la PR. Réussi le 2026-12-29, livre ouvert seulement (le cas le plus risqué) ; toutes les sessions finissent par « status 0 ».
- [x] Fusion de la PR 1, `git rebase --onto origin/main` de la PR 2, nouveau verdict sur sa tête, fusion. La PR 2 ne change pas ce qui est installé sur la Kobo : pas d'autre essai. PR 1 (#148) fusionnée le 2026-12-29 ; la PR 2 (#152) l'est avec ce plan.
- [x] Issue 146 fermée, avec ce qui reste dans « Plus tard ». Elle se ferme avec la fusion de #152.
