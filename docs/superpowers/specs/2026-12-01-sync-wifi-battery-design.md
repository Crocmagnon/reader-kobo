# Synchro reader-hub : Wi‑Fi, batterie, synchro auto

## Pourquoi

Journée du 1er décembre 2026 en déplacement (Libra H₂O, partage de connexion) : batterie vidée, synchros
bloquées sur « Synchronisation… » puis « Hors ligne », obligation de passer par Nickel pour changer de
réseau, et, au retour à la maison, synchro qui échoue alors que la liseuse est connectée.

`info.log` et `Settings.toml` montrent trois causes :

1. **`wifi = true` enregistré.** Le Wi‑Fi allumé par une synchro passe par `set_wifi`, qui met
   `context.settings.wifi = true`. Quitter Plato (pour Nickel) pendant ce temps enregistre ce réglage :
   le Wi‑Fi est alors rallumé à chaque réveil (`resume`), toute la journée, et la synchro ne l'éteint
   plus (`want_wifi` : Wi‑Fi pas « à nous »).
2. **En ligne invisible après Nickel.** `context.online` et `NetUp` ne viennent que de l'uevent
   `network bound` émis par le `udhcpc` que lance `wifi-enable.sh`. Si Nickel a laissé le Wi‑Fi
   connecté, le module est chargé, `wifi-enable.sh` sort aussitôt, l'événement ne vient jamais :
   la synchro attend 45 s puis affiche « Hors ligne » alors que la liseuse est connectée.
3. **Aucune retenue hors ligne.** Chaque fermeture d'article relance une synchro qui allume le Wi‑Fi et
   attend 45 s, même juste après un échec.

Rien dans `info.log` ne dit quand une synchro a eu lieu ni pourquoi elle a échoué.

## Objectifs

- Une synchro réussit dès que la liseuse a du réseau, quelle que soit la façon dont il a été obtenu.
- Le Wi‑Fi allumé pour une synchro ne survit pas à la synchro.
- En déplacement, pas de tentatives répétées qui vident la batterie ; possibilité de couper les synchros
  automatiques.
- Une synchro longue montre qu'elle avance, et dit si elle attend le Wi‑Fi ou le serveur.
- Chaque synchro laisse une trace exploitable dans `info.log`.

## Non-objectifs

- Choisir ou ajouter un réseau Wi‑Fi dans Plato (on passe par Nickel).
- Les gestes de luminosité (conçus séparément).
- Changer le délai d'attente du Wi‑Fi (45 s gardés : l'obtention du bail sur le partage de connexion a
  déjà été lente).

## Anti-objectifs

- Toucher au réglage Wi‑Fi de l'utilisateur, en lecture ou en écriture, au-delà de la synchro.
- Une synchro manuelle qui ne part pas : « Synchroniser » essaie toujours, synchro auto coupée ou en
  pause.
- Perdre des liens « Ajouter à Readeck » ou des états de lecture : ils restent en file d'attente.

## Approches considérées

- **A. Interrupteur « Synchro auto »** seul : simple, mais à penser à rallumer en rentrant.
- **B. Pause après un échec** seule : rien à penser, une seule tentative ratée par sortie.
- **A + B** (choisi par l'utilisateur) : la pause évite le gaspillage sans y penser, l'interrupteur
  permet de tout couper volontairement.

Pour la détection du réseau, une seule voie sensée : tenter la requête avant d'allumer le Wi‑Fi, puis,
pendant l'attente, regarder si une adresse IP est attribuée plutôt que de dépendre du seul uevent.

## Conception

### Connexion réelle

- Une synchro commence par tenter la requête au serveur, quel que soit `context.online`.
- Si la requête échoue faute de réseau (connexion impossible, pas de route, DNS), et seulement alors,
  elle demande le Wi‑Fi et attend jusqu'à 45 s. Pendant l'attente, elle considère le réseau prêt dès
  que `NetUp` arrive **ou** qu'une adresse IP est attribuée à l'interface (vérification périodique,
  par exemple via `scripts/ip.sh`), puis tente la requête.
- Un serveur joignable qui répond une erreur (401, 5xx) n'allume pas le Wi‑Fi.

### Wi‑Fi de la synchro séparé du réglage

- Le Wi‑Fi allumé pour une synchro n'écrit pas `settings.wifi` : il n'est donc jamais enregistré dans
  `Settings.toml` et n'est pas rallumé au réveil.
- Il est éteint à la fin de la synchro, réussie ou non. Une mise en veille pendant l'attente l'éteint
  aussi, et il n'est pas rallumé au réveil.
- Si l'utilisateur a allumé le Wi‑Fi lui-même, la synchro ne l'éteint pas (comportement actuel).
- Le `wifi = true` déjà présent sur la liseuse n'est pas corrigé automatiquement : l'utilisateur le coupe
  une fois depuis le menu.

### Synchro auto

- Sont automatiques : fermeture d'un document, « Marquer comme », sélection de la bibliothèque
  Reader hub, démarrage, « Ajouter à Readeck ». Est manuelle : « Synchroniser » du menu de la ligne
  d'état.
- **Interrupteur « Synchro auto »** dans le menu de la ligne d'état, à côté de « Synchroniser » ;
  enregistré dans `[reader-hub]` (par exemple `auto-sync = true`, vrai par défaut). Coupé : seules les
  synchros manuelles partent ; les états de lecture et liens sont toujours enregistrés localement
  (snapshot, file d'attente).
- **Pause après un échec réseau** (résultat « Hors ligne ») : les synchros automatiques ne partent plus
  jusqu'à une synchro manuelle réussie ou non, ou jusqu'à ce que le réseau revienne (`NetUp`), qui
  relance une synchro. La pause n'est pas enregistrée : un redémarrage de Plato la lève.
- Les échecs non réseau (serveur injoignable alors que le réseau est là, refus d'autorisation) ne
  mettent pas en pause : ce n'est pas la batterie qui est en jeu. *(Choix de conception, à corriger si
  besoin.)*
- La ligne d'état le dit : « Hors ligne, 3 en attente · auto en pause », et quand l'interrupteur est
  coupé, par exemple « Synchro auto coupée, 3 en attente ».

### Compteur

- Après 10 s, la ligne d'état affiche le temps écoulé depuis le début de la synchro, mis à jour toutes
  les 2 s : « Connexion au Wi‑Fi… 12 s » pendant l'attente du réseau, « Synchronisation… 14 s » pendant
  la requête. Avant 10 s, les libellés sans compteur.
- « Téléchargement N/M » reste tel quel.

### Log

Chaque synchro écrit dans `info.log` (via `eprintln!`, comme le reste de Plato) une ligne horodatée en
heure locale au début et à la fin : déclencheur (auto / manuel), Wi‑Fi demandé ou non, durée, résultat
et, en cas d'échec, l'erreur.

## Laissé au constructeur

- Où calculer le temps écoulé (worker ou côté UI) ; la requête HTTP bloque le worker, donc un compteur
  pendant la requête ne peut pas venir d'une boucle du worker seule.
- La forme exacte de la vérification d'adresse IP et son intervalle.
- Le libellé exact des entrées de menu, en français comme le reste de l'interface Reader hub.
- Les tests : la logique de pause, d'interrupteur et de Wi‑Fi « à nous » se teste dans le worker et
  `ui.rs` avec les doubles existants ; le comportement réel se vérifie dans l'émulateur
  (`tools/emu`) et sur la liseuse.
