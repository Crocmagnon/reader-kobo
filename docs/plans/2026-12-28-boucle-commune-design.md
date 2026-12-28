# Une seule boucle principale pour la Kobo et l'émulateur

Date : 2026-12-28 · Statut : approuvée par Gabriel le 2026-12-28 · Issue : [146](https://github.com/Crocmagnon/reader-kobo/issues/146)

## Intention

La boucle principale reçoit chaque événement (toucher, bouton, fin de synchro…) et décide quoi en faire. La Kobo et l'émulateur ont chacun la leur : 43 cas en 675 lignes dans `crates/plato/src/app.rs`, 37 en 285 dans `crates/emulator/src/main.rs`, une quinzaine seulement identiques. Les scénarios de bout en bout ne voient donc pas un défaut de la boucle de la Kobo, et il faut l'essayer sur liseuse.

## Objectifs

- L'émulateur exécute la boucle de la Kobo. Sa propre boucle est supprimée.
- Sur la Kobo, rien ne change à l'usage.
- Les scénarios actuels passent sur cette boucle, et la durée de la suite est mesurée.
- `app.rs` reste à sa place et garde sa structure, pour que les fusions depuis `thataboy/plato` restent faisables.

## Non-objectifs

- Simuler l'étui, la charge, une batterie faible ou le partage USB (voir « Plus tard »).
- Réorganiser la boucle, ou corriger ses défauts au passage.
- Toucher au code propre au Kindle Voyage, que `app.rs` contient aussi.

## Anti-objectifs

- Des `if émulateur` dans la boucle : elle ne serait plus celle de la Kobo.
- Un émulateur qui lance les scripts de la Kobo ou écrit ses fichiers `/tmp/reboot`, `/tmp/power_off` sur le poste.

## Approches

| Approche | Pour | Contre |
|---|---|---|
| **A. L'émulateur exécute la boucle de la Kobo** (choisie par Gabriel le 2026-12-28) | les scénarios testent le vrai code ; une seule boucle | l'affichage et le contrôle de l'émulateur sont à raccorder |
| B. Mettre en commun dans `crates/core` les cas indépendants du matériel | petits pas | deux boucles restent ; chaque changement amont d'un cas déplacé se reporte à la main |

## Fonctionnement

```text
   crates/plato (bibliothèque)
   ┌──────────────────────────────┐
   │ app.rs : la boucle           │
   │   ne connaît que `Platform`  │
   └──────┬────────────────┬──────┘
          │                │
   ┌──────┴───────┐ ┌──────┴──────────────┐
   │ Kobo         │ │ émulateur           │
   │ écran, Wi-Fi,│ │ fenêtre SDL, radio  │
   │ scripts…     │ │ simulée, tools/emu  │
   └──────────────┘ └─────────────────────┘
```

`crates/plato` devient une bibliothèque avec un petit binaire ; le binaire de l'émulateur dépend de cette bibliothèque. `app::run` reçoit une `Platform` et rend la façon dont l'appli se termine (quitter, redémarrer, partager, éteindre…).

### L'interface `Platform`

| Ce que la boucle demande | Kobo | Émulateur |
|---|---|---|
| créer l'écran, l'horloge de réveil, la batterie, l'éclairage, le capteur de lumière | le code actuel, déplacé | les simulations actuelles ; pas d'horloge de réveil |
| démarrer les entrées (toucher, boutons, USB) | `/dev/input/…`, événements USB | file alimentée par SDL et `tools/emu` |
| attendre l'événement suivant | attente sur la file | lit SDL, répond à `tools/emu`, puis attend la file 20 ms, en boucle |
| exécuter une action Wi-Fi, attendre la fin des actions, lire la radio, le nom du réseau, noter le signal | scripts et `/sys`, `/proc` | connexion simulée après 2 s ; rien à lire ni à noter, pas de nom de réseau |
| suspendre | `suspend.sh` puis `resume.sh` | note « endormi » et rend la main |

Pour répondre à `tools/emu`, l'attente de l'événement suivant reçoit aussi la vue affichée, l'étape de veille et le `Context`.

La fin de l'appli est traitée par chaque binaire, d'après ce que rend `run` : la Kobo écrit les fichiers que lit son lanceur, l'émulateur se relance pour « Redémarrer » et s'arrête dans les autres cas. L'extinction de l'éclairage avant un partage USB reste dans `run`, avant son retour.

Les blocs du Voyage restent où ils sont, derrière leurs `cfg`. Seuls les blocs « pas Voyage » passent par `Platform` ; le Voyage reçoit une version minimale, qui garde son comportement actuel.

### Points délicats dans l'émulateur

- **Veille** : la boucle de la Kobo redemande la suspension toutes les 15 s tant qu'on ne la réveille pas. L'émulateur reste « endormi » pendant ce temps ; l'état s'efface dès que la veille se termine.
- **`netup hold`** : une connexion retenue par un scénario, ou arrivée radio éteinte, est écartée pendant l'attente de l'événement suivant. La boucle ne la voit pas.
- **Veille automatique** : elle existe dans la boucle de la Kobo (30 min par défaut). Chaque geste reçu par l'émulateur envoie donc aussi `UserActivity`, sinon il s'endormirait en pleine utilisation.
- **Fermeture de la fenêtre, Échap, `SIGTERM`** : envoient « Quitter » à la boucle, qui enregistre la position et les réglages.
- **Relance** : la fenêtre SDL est détruite avant de relancer le processus, comme aujourd'hui.

### Ce qui change dans l'émulateur

Il prend les comportements de la Kobo :

- en quittant un livre, l'écran reprend l'orientation d'avant l'ouverture, au lieu de revenir toujours au portrait ;
- au démarrage, il rouvre le livre qui était ouvert à la dernière sauvegarde des réglages (mise en veille ou arrêt normal) ;
- le message « Wi-Fi connecté » s'affiche ;
- l'affichage est mis à jour après chaque événement, et non après un lot ;
- « Connexion USB » répond que le lanceur de la Kobo manque ;
- le verrou d'orientation, l'ouverture d'un nouveau livre sur sa table des matières et le bouton de lumière ont un effet ;
- l'orientation enregistrée d'un livre n'est reprise que si elle fait passer du portrait au paysage ou l'inverse.

Les scénarios que cela dérange sont adaptés, sans retirer de vérification. Un cas connu : `answer_survives_a_crash` tue l'émulateur puis le relance. Selon le scénario passé avant lui, le livre se rouvrira ou non ; il doit repartir de réglages neufs.

L'affichage après chaque événement peut ralentir la suite, qui prend environ 3 min 15 en local et 6 min en CI. La durée est mesurée dès que la seconde PR tourne ; l'allongement ne bloque pas.

Les raccourcis Maj+S, Maj+P et Maj+C, qui affichent les écrans de veille, d'extinction et de partage, disparaissent : ils modifient la vue hors de la boucle. P montre toujours l'écran de veille. Les écrans d'extinction et de partage ne se voient plus dans l'émulateur : le premier n'apparaît qu'un instant, avant que la fenêtre se ferme.

## Livraison

Deux PR empilées :

1. **Interface sur la Kobo** : `Platform`, la bibliothèque et la version Kobo. L'émulateur garde sa boucle. Le code est déplacé, pas réécrit.
2. **Émulateur sur la boucle commune** : la version émulateur, la suppression de l'ancienne boucle, les scénarios adaptés, la règle des essais de `CLAUDE.md` et `tools/e2e/README.md` mis à jour.

La première n'est donnée à essayer qu'une fois la suite verte sur la seconde : si l'interface doit changer, tu n'essaies qu'une fois. Un défaut de la Kobo trouvé en route est corrigé dans sa propre PR.

## Vérification

- **Automatique** : `cargo test --workspace` et la suite e2e sur les deux PR ; compilation pour Kobo (`tools/kobo-build.sh`) et, si l'outillage le permet, pour le Voyage (`tools/kindle-build`), sinon le rapport le dit.
- **Preuve que les scénarios voient la boucle de la Kobo** : un défaut introduit exprès dans `app.rs` fait échouer un scénario, puis est retiré.
- **Sur la Libra Colour et la H₂O, avant de fusionner la première PR** : démarrer, lire, tourner l'écran, régler l'éclairage, synchroniser en Wi-Fi, endormir et réveiller (bouton, étui), brancher et débrancher, partager en USB, redémarrer, éteindre. Partager, redémarrer et éteindre aussi avec un livre ouvert : les fichiers que lit le lanceur sont écrits après la fermeture du livre. Endormir la Libra Colour pendant la charge.

## Conséquences

- Un changement de la boucle est ensuite vérifié par les scénarios. Reste à essayer sur liseuse ce qui touche à la version Kobo de `Platform`, aux scripts, au vrai matériel et à l'aspect.
- Un événement nouveau venu de l'amont arrive aussi dans l'émulateur, sans report. Un accès au matériel nouveau doit passer par `Platform`.

## Plus tard

- Accélérer la suite en CI, qui prend environ 6 min.
- Tester la boucle en Rust, sans fenêtre, avec une `Platform` de test (écran en mémoire, liste d'événements), en commençant par l'étui, la charge et la batterie faible. Les scénarios restent pour la synchro avec les vrais serveurs.
- Simuler l'étui, la charge, une batterie faible, le partage USB : une commande `tools/emu` et un scénario chacun, au besoin.
- Simuler le gel de l'appareil pendant la suspension : dans l'émulateur, les minuteurs continuent.
- Vérifier dans l'émulateur l'inversion des boutons et des couleurs, le tramage et le monochrome, qu'il ignore déjà aujourd'hui.

## Laissé à l'implémentation

Les noms et signatures exacts, le découpage des fichiers, l'emplacement de la file des scripts Wi-Fi.
