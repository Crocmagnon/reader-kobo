# Synchroniser sans fermer le livre : conception

Date : 2026-12-28 · Statut : approuvée par Gabriel le 2026-12-28 · Issue : https://github.com/Crocmagnon/reader-kobo/issues/125

## Intention

Passer d'une liseuse à l'autre sans fermer son livre. Aujourd'hui, la position n'est envoyée et reçue qu'à la fermeture du livre : pour reprendre ailleurs, il faut penser à fermer, attendre la synchro, puis rouvrir.

## Objectifs

- Lancer une synchro à la main pendant la lecture, qui envoie la page courante.
- Si une position venue d'ailleurs arrive, montrer où elle mène (chapitre, page, pourcentage) et demander avant de bouger.
- Continuer à lire pendant la synchro.
- Synchroniser aussi à la mise en veille, livre ouvert, sans retenir la veille plus de 20 s.
- Synchroniser au réveil, livre ouvert (ajouté le 2026-12-28, à la demande de Gabriel après les essais de la veille).

## Non-objectifs

- Synchro automatique pendant la lecture.
- Synchro à la mise en veille depuis l'accueil : rien ne change.
- Mise en veille du Kindle Voyage, qui a son propre chemin : rien ne change. La synchro à la main y fonctionne.
- Changer le serveur ou ses règles. reader-xteink a sa propre issue (#86).

## Anti-objectifs

- Déplacer la page lue sans accord.
- Perdre une position, ou en écraser une plus récente sans l'avoir demandé.
- Une liseuse qui ne s'endort pas, ou qui rallume le Wi-Fi à chaque veille loin de tout réseau.

## Approches

1. **Étendre la synchro actuelle** : retenue par Gabriel le 2026-12-28. Le même worker reçoit la page courante, signale la position reçue, et sait sauter les téléchargements. Un seul mécanisme touche à la file d'attente. Contrepartie : le code de mise en veille change, à éprouver sur les deux liseuses.
2. **Un échange séparé pour le livre ouvert** : deux mécanismes modifieraient les mêmes positions en attente, avec un risque d'en perdre une. Écartée.
3. **Fermer, synchroniser et rouvrir automatiquement** : peu de code, mais bloque la lecture 7 à 8 s et applique la position sans demander. Écartée.

## Ce que voit le lecteur

### Synchroniser à la main

Le menu principal du lecteur commence par « Synchroniser » quand le livre ouvert vient de reader-hub. Pour un autre livre, l'entrée n'existe pas.

- Au toucher, une notification : « Synchronisation… ».
- À la fin, une notification reprend le texte de la ligne d'état : « Synchronisé à 19 h 26 », « Hors ligne · 1 en attente », « Serveur injoignable »… Si une position est proposée, la question remplace cette notification.
- C'est une synchro manuelle ordinaire : elle a le droit d'allumer le Wi-Fi dans toutes ses positions, lève la pause, et télécharge les nouveautés.

### La question

```
┌──────────────────────────────────────┐
│  Position plus récente trouvée       │
│                                      │
│  Ici :    ch. 4, page 112 (31 %)     │
│  Reçue :  ch. 6, page 168 (47 %)     │
│                                      │
│   [ Rester ici ]     [ Y aller ]     │
└──────────────────────────────────────┘
```

« ch. 4 » est le titre du chapitre, coupé s'il est trop long, omis s'il est inconnu. Pages et pourcentages sont calculés sur cette liseuse, comme ceux que le lecteur affiche déjà, avec la même numérotation que « Go to page ». « Ici » est la page affichée quand la question apparaît, pas celle du début de la synchro.

- **Y aller** : le livre va à la position reçue. L'ancienne page entre dans l'historique de navigation, on peut donc y revenir.
- **Rester ici** : la page courante devient la référence. Elle part à la synchro suivante (à la main, à la veille ou à la fermeture) et remplace la position reçue, même si elle est moins avancée.
- **Toucher à côté** : la question se ferme et le livre reste à sa page, mais rien n'est décidé. À la prochaine synchro manuelle, de veille ou de réveil :
  - si tu as tourné des pages et dépassé la position reçue, ta page l'emporte sans question ;
  - sinon, la question revient.
- **Fermer le livre sans répondre** : comme aujourd'hui, la synchro de fermeture tranche. Si tu as tourné des pages, la position la plus avancée gagne ; sinon, c'est la position reçue. Quand la position reçue gagne, le livre s'y rouvrira.

### Quand la question apparaît

- Après une synchro manuelle, de veille ou de réveil seulement. Les synchros automatiques qui peuvent déjà tourner pendant la lecture (« Ajouter à Readeck », retour du réseau après une pause) restent muettes. *(Choix de conception : ne pas interrompre une lecture que personne n'a interrompue.)* Depuis le 2026-12-31, un livre ouvert pendant l'une d'elles, ou pour lequel une synchro est lancée à l'ouverture, reçoit la question (voir « À l'ouverture d'un livre »).
- Dès la réponse du serveur, sans attendre les téléchargements.
- Si elle arrive sous l'écran de veille, ou pendant qu'autre chose est affiché par-dessus le livre (dictionnaire…), elle attend que le livre soit de nouveau à l'écran. Rien ne se dessine sur l'écran de veille.
- Pas de question si la position reçue tombe sur la page affichée : elle est adoptée en silence.
- Arriver sur une position reçue ne compte pas comme une lecture : tant que la page n'a pas été tournée, rien n'est renvoyé. *(Choix de conception : sinon l'autre liseuse poserait une question alors que personne n'a lu.)*
- Pas de question si le livre a été remis à « non lu » ailleurs (nouveau cycle de lecture), ni si la position concerne une autre version du fichier que celle ouverte : le traitement à la fermeture reste celui d'aujourd'hui.
- Une seule question à la fois. La même position ne la rouvre pas ; une position encore plus récente la remplace.

### Mise en veille, livre ouvert

L'écran de veille s'affiche tout de suite et l'éclairage s'éteint au même moment qu'aujourd'hui. Derrière, une synchro envoie la page et reçoit positions et statuts, **sans télécharger de fichier ni chercher de mise à jour**. La veille suit dès qu'elle a fini, ou après 20 s.

| Situation | Effet |
|---|---|
| Wi-Fi « Toujours allumé » ou « Autorisé » | la synchro peut allumer la radio |
| Wi-Fi « Éteint » | n'allume pas la radio ; utilise une connexion déjà établie |
| Synchros en pause | rien n'est tenté, veille immédiate |
| Pas de connexion au bout de 20 s | veille ; position gardée en file ; synchros automatiques en pause |
| Serveur trop lent | veille ; position gardée en file ; pas de pause |
| Réveil pendant la synchro | la lecture reprend aussitôt, la synchro finit en arrière-plan |

Une synchro déjà en cours au moment de la veille n'est plus coupée si un livre reader-hub est ouvert : elle dispose des mêmes 20 s.

## Au réveil

Avec un livre reader-hub ouvert, un réveil lance la même passe que la mise en veille : positions et statuts, sans téléchargement ni recherche de mise à jour. Elle rattrape ce qui a été lu sur l'autre liseuse pendant la veille. La lecture reprend tout de suite ; si une autre page a été reçue, la question s'affiche quand la réponse arrive, 6 à 8 s après un réveil radio éteinte.

- Wi-Fi « Éteint » ou synchros en pause : la radio ne s'allume pas.
- Réveil avant que la radio soit coupée (synchro de veille encore en cours, ou pas commencée) : pas de seconde synchro.
- Nouvelle veille pendant cette synchro : elle suit les règles de la mise en veille, avec ses 20 s.

Contrepartie acceptée par Gabriel : le Wi-Fi s'allume à chaque réveil, et la question peut arriver alors que la lecture a repris. En mode « Autorisé », la radio reste allumée après la synchro jusqu'à `wifi-idle-off` minutes sans usage (3 par défaut), ou jusqu'à la veille suivante.

## À l'ouverture d'un livre

Ajouté le 2026-12-31 (`docs/decisions/2026-12-31-position-a-l-ouverture.md`). Ouvrir un livre reader-hub lance la même passe qu'au réveil, avec les mêmes limites, sans retarder l'ouverture ; aucune requête si la dernière synchro, réussie, date d'une minute ou moins. Une synchro en cours sert, même automatique et pendant ses téléchargements : la question s'affiche dès que la position est connue.

## Pourquoi 20 s

Journaux des deux liseuses, du 19 au 28/12, radio éteinte au départ, avec le script Wi-Fi de #81 :

- Libra Colour : 7 à 8 s dans 12 cas sur 14 ; 11 s et 16 s quand la box a refusé l'ancienne adresse (dont environ 6 s de téléchargements pour la seconde).
- Libra H₂O : 6 à 8 s dans 6 cas sur 8 ; 20 s avec l'ancien script ; 48 s une fois, sans bail DHCP avant environ 39 s.
- Wi-Fi déjà connecté : 0 à 1 s.

Avec 20 s, seul le cas de 48 s aurait été coupé. La limite est une constante, pas un réglage. Elle court à partir du lancement de la synchro, 3 s après l'écran de veille ; le délai existant de 15 s entre la coupure de la radio et la veille réelle ne change pas.

## Comment ça s'insère dans l'existant

### Règles sur les positions (`reader_hub/domain`)

- **Position candidate** : celle que `adopt` met de côté aujourd'hui pour le livre ouvert (révision différente de l'adoptée, pas écrite par cette liseuse). La détecter est une fonction pure de l'état, de la réponse et du livre ouvert. Rien de nouveau n'est enregistré : tant que la réponse n'est pas donnée, la révision adoptée n'avance pas, et la synchro suivante retrouve la même candidate, même après un redémarrage.
- **Réponse** : elle porte la position, la révision et l'identifiant d'écriture proposés, et ne fait rien si l'état a déjà adopté plus récent. Dans les deux cas, ils deviennent la base adoptée, et une position encore en file pour ce livre, prise avant la réponse, est retirée.
  - Y aller : la position reçue devient aussi la position locale connue.
  - Rester ici : la position locale connue est oubliée, si bien que l'enregistrement suivant remet la page courante en file, avec la nouvelle base. Le serveur l'accepte alors même si elle est moins avancée. C'est ce que prévoit la conception de reader-hub (« the reader declined the jump »).
- Une réponse donnée pendant une passe attend la fin de celle-ci, comme toute commande au worker.
- Un livre ouvert à un moment quelconque de la passe (depuis le 2026-12-31 ; auparavant à l'envoi de la demande ou à la réponse) reste traité comme ouvert jusqu'à la fin de celle-ci, même s'il est fermé pendant la requête, l'attente du Wi-Fi ou les téléchargements. Sinon la passe appliquerait la position reçue par-dessus la page enregistrée à la fermeture, et une réponse déjà donnée serait annulée. La synchro de fermeture, qui suit, tranche ; fermé pendant l'attente du Wi-Fi, elle se confond avec la passe et la position reçue attend la synchro ou l'ouverture suivante (contrepartie acceptée).

### Worker (`reader_hub/worker.rs`)

- Une demande de synchro dit aussi son origine (manuelle, automatique, veille). La passe de veille saute les téléchargements et la recherche de mise à jour. Fusionnée avec une demande complète, la passe est complète.
- Deux nouveaux avis : la candidate, convertie en position native ; la fin de la demande de veille, envoyée dans tous les cas, y compris en pause ou sans réseau, et après `Applied`.
- À l'expiration des 20 s, si le worker attendait déjà le Wi-Fi, cette attente se termine comme un échec (pause), et non comme l'interruption actuelle (sans pause). S'il attendait le serveur (une requête peut durer 30 s), pas de pause, même si la requête échoue ensuite faute de réseau : une expiration reçue avant le début de l'attente du Wi-Fi vaut une interruption.
- La limite de 20 s est tenue par l'enchaînement de la veille, pas par le worker, qui peut être bloqué dans une requête.
- Sans téléchargement, un document dont le fichier manque garde son état adopté : `adopt` et `downloads` le gèrent déjà, la synchro complète suivante le télécharge.

### Lecteur (`view/reader/mod.rs`)

- Enregistrer l'état de lecture est aujourd'hui dans `Reader::quit`, avec l'arrêt des tâches de fond. À séparer, pour enregistrer sans rien arrêter : avant une synchro, avant de répondre « Rester ici », et après le saut de « Y aller », avant d'envoyer la réponse. Sans ce dernier, un redémarrage brutal renverrait l'ancienne page par-dessus la position choisie.
- Le lecteur se cale sur le début de la page qui contient la position reçue. À l'enregistrement, si la position connue de la bibliothèque tombe toujours sur la page affichée, elle est gardée telle quelle au lieu d'être remplacée par le début de la page. La règle vaut aussi à l'ouverture d'un livre. Une position adoptée en silence est enregistrée dans la bibliothèque de la même façon.
- Annotations, signets et réglages CSS s'ouvrent dans un second lecteur, par-dessus le livre. Le quitter est pris aujourd'hui pour la fermeture du livre : une position reçue est alors adoptée sans question, puis écrasée par l'ancienne page. Bug existant, à corriger dans la première PR, avec un test qui le reproduit : seul le lecteur du livre lui-même le déclare fermé.
- `Dialog` n'a qu'une ligne et des boutons « OK » et « Cancel » : il faut des lignes multiples et des libellés choisis.

### Mise en veille (`crates/core/src/sleep.rs`, `crates/plato/src/app.rs`)

- L'enchaînement de la veille passe dans `plato_core`, et l'émulateur l'utilise aussi (demandé par Gabriel le 2026-12-28) : les scénarios de bout en bout éprouvent alors le code de la liseuse, pas une copie. Chaque binaire garde son matériel : scripts, charge et réveil programmé pour la liseuse ; radio et endormissement simulés pour l'émulateur. Contrepartie : `app.rs` s'écarte un peu plus de Plato d'origine à cet endroit, et la veille ordinaire est à réessayer sur les deux liseuses.
- Les trois déclencheurs (bouton, étui, inactivité) passent déjà par `PrepareSuspend` : la synchro part de là, et la coupure du Wi-Fi attend sa fin ou la limite.
- L'ordre d'enregistrer avant la veille n'atteint aujourd'hui que la vue du dessus. Il doit atteindre aussi le livre resté dessous (dictionnaire, annotations…), sinon la synchro de veille enverrait une page périmée.
- Pendant cette attente, la liseuse compte comme endormie pour tout le reste (rotation, batterie, inactivité), et le bouton ou l'étui la réveillent. Un réveil rétablit l'éclairage.
- `DeviceEvent::NetUp` est ignoré aujourd'hui dès que la veille est engagée. Il doit atteindre le worker pendant l'attente, sinon la synchro ne verra jamais la connexion. Sa notification ne s'affiche pas sur l'écran de veille. Les vues ne le reçoivent qu'au réveil : une page Wikipédia ou une traduction en attente du réseau agirait sinon sous l'écran de veille.
- La veille refusée pendant la charge (MediaTek) relance `Suspend`, pas `PrepareSuspend` : une seule synchro par mise en veille.
- Partage USB, extinction et redémarrage ne changent pas.

### Traces (`info.log`)

- Les lignes de synchro disent « sleep » comme elles disent « auto » ou « manual ».
- Une ligne quand une candidate est trouvée (positions locale et reçue, révision), une pour la réponse.
- Une ligne quand la limite de 20 s est atteinte.
- La durée d'application de la réponse sur le thread d'interface, pour savoir si elle gêne la lecture.

## Livraison

Trois PR, chacune utile seule et essayée sur les deux liseuses avant d'être fusionnée :

1. **Synchro à la main et question.**
2. **Synchro de mise en veille.**
3. **Synchro au réveil.**

## Ce qui montre que ça marche

Tests automatiques : détection de la candidate et effets des deux réponses (dont une position déjà en file, et « Rester ici » en arrière de la position reçue) ; passe de veille sans téléchargement ni mise à jour ; avis de fin dans tous les cas ; pause après expiration pendant l'attente du Wi-Fi, mais pas pendant une requête ; livre fermé pendant les téléchargements, avec et sans réponse donnée ; position reçue au milieu d'une page, non renvoyée tant que la page n'est pas tournée ; annotations ouvertes puis quittées, le livre reste ouvert. Un scénario de bout en bout dans l'émulateur avec la pile locale : une position posée par un autre appareil, puis chacune des deux réponses, vérifiées côté serveur. D'autres pour la veille : page envoyée, connexion pendant l'attente, limite atteinte sans Wi-Fi ou serveur gelé, réveil pendant la synchro, question au réveil, dictionnaire par-dessus le livre.

Essais sur la H₂O et la Colour :

- Lire sur l'une, synchroniser, synchroniser l'autre livre ouvert : la question s'affiche avec les bonnes pages, et chaque réponse fait ce qu'elle dit.
- Tourner des pages pendant une synchro qui télécharge. Si c'est gênant sur la H₂O (un seul cœur), les téléchargements d'une synchro lancée depuis un livre attendront sa fermeture.
- Mettre en veille : la position arrive sur le serveur, la liseuse s'endort. Même chose hors de portée du Wi-Fi, puis une seconde veille immédiate, sans attente.
- Mettre en veille avec le dictionnaire affiché par-dessus le livre : c'est la page courante qui arrive sur le serveur.
- Réveiller pendant la synchro ; trouver au réveil une question arrivée pendant la veille.

## Plus tard

- Si tu recules sur une liseuse et tournes une page sur l'autre avant de synchroniser, la position la plus avancée gagne sans question (règle du serveur).
- Livre ouvert pendant des téléchargements puis fermé avant leur fin : son fichier peut avoir été remplacé par une nouvelle version pendant qu'il était lu. *(La position reçue n'écrase plus la page tournée, y compris quand la requête repart après l'attente du Wi-Fi : corrigé le 2026-12-31.)*
- Livre fermé sans répondre à la question puis rouvert pendant les téléchargements de la même passe : la question ne revient qu'après eux. Rien n'est perdu.
- Réponse du serveur perdue, puis retour d'une page en arrière : la question peut proposer une page venue de cette même liseuse. Aucune position perdue. *(Accepté par Gabriel le 2026-12-28 ; à réexaminer avec la synchro de mise en veille.)*
- Après « Y aller » ou une adoption silencieuse, changer la taille du texte ou les marges sans tourner de page peut renvoyer une position en arrière d'environ une page au plus. *(Accepté par Gabriel le 2026-12-28.)*
- Plato arrêté entre l'adoption d'une position avec une nouvelle version du fichier et l'écriture de la bibliothèque : des pages lues ensuite peuvent être perdues si une position plus récente arrive à la fermeture, et une page immobile peut remplacer la position adoptée. Déjà le cas avant cette conception. *(Accepté par Gabriel le 2026-12-28.)*
- Ancienne version d'un livre abîmée sur la liseuse : la page immobile peut être renvoyée. Reprendre la version de la position connue quand son début correspond au nom du fichier, et ne calculer le sha256 qu'à défaut, réglerait l'essentiel ; ce calcul relit aujourd'hui le fichier entier à chaque synchro tant que la nouvelle version n'est pas adoptée.
- Fermer le livre sous la question n'écrit pas de trace « closed without an answer ».
- Synchro à intervalle pendant la lecture.
- Une veille loin de tout réseau met les synchros automatiques en pause : au réveil suivant, même revenu à portée, rien n'est tenté avant une synchro à la main ou une connexion.
- Synchro de veille depuis l'accueil : voir `2026-12-28-veille-menus-design.md`.
- Deux fichiers de même taille écrits dans la même seconde ont la même empreinte : le second remplace le premier dans la bibliothèque, et ils partageraient leur position. Déjà le cas avant cette conception.
- Dire dans la question de quelle liseuse vient la position : le serveur ne l'envoie pas.
- Proposer une position quand le fichier ouvert est une ancienne version.
- La notification d'une synchro lancée depuis le lecteur peut reprendre le « Synchronisé à … » d'une passe précédente qui se terminait à ce moment-là (cosmétique).

## Laissé au constructeur

- La forme de la boîte de dialogue (extension de `Dialog` ou vue dédiée) et la façon de garder une question en attente.
- Les noms des commandes, avis et tâches, et la façon de représenter l'attente de la veille.
- La façon de reconnaître le résultat d'une synchro lancée depuis le lecteur pour en afficher la notification.
