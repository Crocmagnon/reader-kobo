# Écran de veille : montrer la synchro et son résultat

Date : 2026-12-28 · Statut : approuvée par Gabriel le 2026-12-28 · Issue : https://github.com/Crocmagnon/reader-kobo/issues/137

## Intention

À la mise en veille avec un livre reader-hub ouvert, une synchro tourne derrière l'écran de veille. Rien ne dit si elle est en cours, ni si elle a réussi. Un coup d'œil sur la liseuse endormie doit suffire pour le savoir.

## Objectifs

- Montrer que la synchro de veille est en cours.
- Montrer son résultat, réussite ou échec, et le laisser affiché une fois la liseuse endormie.

## Non-objectifs

- Lancer une synchro à la mise en veille depuis les menus : issue #140. L'indicateur suit la synchro de veille, pas la vue ouverte : il vaudra aussi pour ces veilles.
- Montrer la synchro du réveil : l'écran de veille a déjà disparu.
- Le Kindle Voyage, qui a son propre chemin de veille.

## Anti-objectifs

- Laisser « Synchronisation… » affiché sur une liseuse endormie.
- Retarder ou empêcher la veille.
- Recharger la couverture à chaque changement de texte.

## Ce qu'on voit

Un bandeau blanc en bas de l'écran, sur toute la largeur, avec un trait noir au-dessus et le texte centré :

```
│                        │
│      (couverture)      │
│                        │
├────────────────────────┤
│  Synchronisé à 17 h 05 │
└────────────────────────┘
```

- Hauteur : 63 px sur l'écran de 1680 px des deux Libra, soit 5 mm (trois hauteurs de « x »). Texte à la taille des notifications.
- Il apparaît au départ de la synchro, 3 s après l'écran de veille. Sans synchro de veille, il n'y a pas de bandeau.
- Il disparaît avec l'écran de veille, au réveil.

| Situation | Texte |
|---|---|
| Synchro en cours, attente du Wi-Fi comprise | Synchronisation… |
| Réussie | Synchronisé à 17 h 05 |
| Synchros automatiques en pause | En pause · 1 en attente |
| Wi-Fi réglé sur « Éteint », sans réseau | Wi-Fi éteint · 1 en attente |
| Serveur injoignable | Serveur injoignable |
| Jeton refusé | Jeton refusé |
| Pas finie après 20 s | Synchronisation interrompue |

Les textes sont ceux de la ligne d'état de l'accueil, sauf le dernier. Les autres résultats possibles (ajout à Readeck refusé, redémarrage pour une mise à jour) gardent aussi leur texte de l'accueil, coupé par « … » s'il dépasse la largeur.

## Approches

1. **Bandeau sur toute la largeur** : retenu par Gabriel le 2026-12-28 sur maquettes, dans sa version la plus fine (63 px, contre 84, 105 et 147). Chaque texte recouvre le précédent. Contrepartie : le bas de la couverture est caché.
2. **Étiquette de largeur fixe, centrée en bas** : monte plus haut à cause de sa marge et coupe les textes de la couverture. Écartée.
3. **Étiquette ajustée au texte** : oblige à garder la couverture en mémoire pour effacer l'ancien texte. Écartée.

Pour ce qui reste affiché une fois endormie, Gabriel a choisi le résultat dans tous les cas, plutôt que les échecs seuls ou rien.

## Comment

- Le bandeau est une petite vue enfant de l'écran de veille (`Intermission`). Seul son rectangle est redessiné : l'image de veille n'est pas rouverte.
- L'enchaînement de la veille (`crates/core/src/sleep.rs`) le pose en entrant dans `Syncing`, puis change son texte à la fin de la synchro ou à la limite de 20 s. La liseuse et l'émulateur partagent ce code.
- `Notice::SleepDone` porte aussi le dernier état de la synchro, comme `ManualDone`. Les états intermédiaires sont ignorés : pas de compteur de secondes, donc deux dessins par veille.
- À la limite de 20 s, le worker peut être bloqué dans une requête : le nombre d'éléments en attente n'est pas connu, le texte n'en donne pas.
- Le reste ne change pas : rien d'autre ne se dessine sur l'écran de veille, et la durée de la veille est la même. Le dernier dessin précède d'environ 15 s la veille réelle.
- *(Choix de conception)* Écran tourné : quand la couverture est affichée dans sa propre orientation, le bandeau suit la couverture, pour être en bas une fois la liseuse tenue dans ce sens.
- *(Choix de conception)* Mode nuit : le bandeau est inversé comme le reste de l'interface, donc noir à texte blanc.

## Vérification

- Tests unitaires : le texte pour chaque fin de synchro ; une fin de synchro tardive ou d'une veille précédente ne change rien ; la place du bandeau pour chaque rotation ; seul le bandeau est redessiné.
- Émulateur : `tools/emu state` donne le texte du bandeau ; un scénario couvre la réussite, un autre la limite de 20 s ; capture d'écran avec une vraie couverture, en portrait et en paysage.
- Essai sur les deux Libra, avec un livre reader-hub ouvert : mettre en veille près du Wi-Fi, « Synchronisation… » puis « Synchronisé à … » s'affiche et reste ; recommencer hors de portée, « Synchronisation interrompue » reste ; juger la lisibilité du bandeau.

## Plus tard

- Un réglage pour masquer le bandeau.
- Le détail « Connexion au Wi-Fi… » pendant l'attente.
