# Notifications en bandeau : plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:subagent-driven-development ou superpowers:executing-plans, tâche par tâche.

**But :** toutes les notifications passent dans un bandeau fin en bas, l'une après l'autre ; lumière et chaleur dans un bandeau en haut.

**Architecture :** `Context::notices` décide quoi montrer (logique pure, sans horloge ni vue). `notification::update`, appelée par les deux boucles principales avant le rendu, accorde les vues `Notification` de la vue courante à cet état.

**Conception :** `docs/plans/2026-12-28-notifications-bandeau-design.md`

## Contraintes globales

- Durées : 4 s ; 2 s si un autre message attend.
- Hauteur : trois hauteurs de « x » de `NORMAL_STYLE`, trait noir `THICKNESS_LARGE` compris, du côté de la page. Texte centré, une ligne, coupé par « … ». `UpdateMode::Gui`.
- Rien ne se dessine sur un `Intermission`.
- Une seule PR. Ne jamais committer `state.md`, `Settings.toml` ni `.thumbnail-cache/`.
- Ne pas toucher à `view/intermission.rs`, `reader_hub/worker.rs`, ni créer `view/sleep_status.rs` : l'issue #137 y travaille.

## Points à surveiller

- Changement de vue pendant un message : il continue dans la nouvelle vue, et ne reste pas dans l'ancienne au retour (tâche 2).
- Rotation pendant un message : le bandeau reprend la largeur et le bord de l'écran tourné (tâche 2).
- Page tournée en touchant le bandeau (tâche 2).
- Mise en veille pendant un message : aucun reste au réveil (tâche 2 et scénario).
- Message arrivé 3 s après le précédent : il le remplace aussitôt, sans attendre 4 s (tâche 1).

### Tâche 1 : la file

**Fichiers :** créer `crates/core/src/notices.rs` ; modifier `lib.rs`, `context.rs` (`notices: Notices`).

**Produit :**
- `Notices` (`Default`) ; `push(&mut self, text: String)` ; `show_level(&mut self, text: String)` pour le haut ; `replace_all(&mut self, text: String)` vide la file et le message affiché, puis montre `text` ;
- `advance(&mut self, now: Instant) -> bool` : passe au message suivant ou retire ce qui a expiré ; `true` si un bandeau commence ou change, donc s'il faut un réveil ;
- `message(&self) -> Option<&str>`, `level(&self) -> Option<&str>` : ce qui est affiché ;
- `clear(&mut self)` : vide tout, écrit dans le journal les messages jamais affichés.

- [x] Tests avec des `Instant` calculés, vus en échec d'abord : un message seul part à 4 s, pas à 3,9 s ; trois ensemble changent à 2 s et 4 s, fin à 8 s ; un second arrivé à 1 s attend 2 s, arrivé à 3 s s'affiche aussitôt ; un doublon du message affiché ou en attente est ignoré ; un niveau remplace le précédent, repart pour 4 s et ne change pas `message()` ; `replace_all` ; `clear`.
- [x] Implémenter, `cargo test -p plato-core notices` vert, commit.

### Tâche 2 : les bandeaux, à la place des cadres

**Fichiers :** `view/notification.rs`, `view/mod.rs`, `view/common.rs`, `view/light_gesture.rs`, `context.rs`, `sleep.rs` (`fall_asleep` seulement), `reader_hub/ui.rs`, tous les appels de `Notification::new`, les deux boucles principales.

**Produit :**
- `Notification::new(text: String, edge: Band, context: &mut Context) -> Notification`, `Band::{Top, Bottom}`, sans minuterie ; `text(&self) -> &str`. L'appelant met en file son rectangle.
- `notification::update(view: &mut dyn View, hub: &Hub, rq: &mut RenderQueue, context: &mut Context)` : ne fait rien si `view` porte un `Intermission` ; sinon appelle `advance(Instant::now())`, puis ajoute, remplace ou retire les bandeaux pour que la vue en porte exactement un par texte affiché. Rien n'est mis en file quand rien ne change ; un retrait expose le rectangle.
- `Event::NoticeTimer`, envoyé 2 s et 4 s après chaque début de bandeau par un fil d'exécution. Il ne fait que réveiller la boucle : l'heure est relue par `advance`, un réveil en retard ou en trop est sans effet. Il ne compte pas comme une activité pour la veille automatique.

**Décisions :**
- `update` est appelée juste avant `process_render_queue`, à côté de `show_question`.
- `handle_event` d'une `Notification` rend toujours `false`.
- Là où `context` est disponible, `Notification::new` + `push` devient `context.notices.push(…)` ; `Event::Notify` reste pour les autres fils, et y mène. Exceptions : `adjust_light` et `TouchEvents` appellent `show_level` ; `Prompt::Restart` appelle `replace_all` ; l'écran « Resume reading... » du démarrage pose directement sa `Notification`.
- `Home` peut traiter un événement sous un autre écran, avec un `hub` sans lecteur : ses messages, posés jusqu'ici dans une vue cachée, s'affichent désormais. C'est voulu.
- Supprimer `ViewId::MessageNotif`, `ViewId::LightNotif`, `Context::notification_index` et `Notification::new_light`. Les tests sur ces identifiants deviennent `is::<Notification>()`.
- `transfer_notifications` déplace les deux bandeaux et les redimensionne ; l'exception de la lumière disparaît.
- `fall_asleep` appelle `notices.clear()` et retire les `Notification` de la vue avant de poser l'écran de veille.

- [x] Tests, vus en échec d'abord : le rectangle des deux bandeaux en portrait et en paysage ; un toucher ou un balayage dans le bandeau n'est pas capturé ; texte trop long coupé, sans déborder. Si un `Context` de test n'existe pas, tester des fonctions pures (rectangle, texte) et laisser `update` aux scénarios : le dire dans la PR.
- [x] Implémenter ; `grep` ne trouve plus de `Notification::new` hors de `notification.rs` et du démarrage ; `cargo test --workspace` vert, commit.

### Tâche 3 : Wi-Fi, émulateur, documentation

**Fichiers :** `crates/plato/src/app.rs`, `crates/core/src/view/notification.rs`, `crates/emulator/src/control.rs`, `tools/e2e/run.py`, `tools/e2e/README.md`, `README.md`.

- [x] `wifi_connected(essid: &str) -> String`, testée : `"Maison"` donne « Wi-Fi connecté · Maison », vide ou blancs « Wi-Fi connecté ». `app.rs` l'utilise, sans appeler `scripts/ip.sh` ; le Voyage passe un nom vide.
- [x] `state` de l'émulateur gagne `notification` et `level`, lus sur les vues `Notification` réellement portées par la vue courante, ou `null`.
- [x] Scénario `notifications_take_turns` : livre ouvert, « Synchroniser » ; `notification` vaut « Synchronisation… », puis « Synchronisé à … », puis `null` ; pendant un message, un balayage au bord gauche donne « Lumière : … » dans `level` sans changer `notification` ; un toucher dans le bandeau du bas, à droite, tourne la page ; une mise en veille pendant un message, puis un réveil, laissent `notification` à `null`.
- [x] `tools/e2e/README.md` (scénario et `state`), une ligne dans la liste du `README.md`, et la phrase des gestes de lumière, où le niveau s'affiche désormais en haut.
- [x] `cargo test --workspace`, le nouveau scénario, `question_go`, `question_dismissed` et `sleep_and_wake_from_home` ; captures regardées : lecture avec un bandeau, avec les deux, accueil, paysage. Commit.

### Avant la fusion (session principale)

- [ ] Relecture indépendante, corrections en commits séparés, suite complète des scénarios.
- [ ] Construction Kobo, installation avec l'accord de Gabriel, essai décrit dans la conception, fusion.
