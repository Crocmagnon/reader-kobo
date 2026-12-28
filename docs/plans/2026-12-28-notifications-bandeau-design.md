# Notifications : un bandeau discret

Date : 2026-12-28 · Statut : approuvée par Gabriel le 2026-12-28 · Issue : https://github.com/Crocmagnon/reader-kobo/issues/138

## Intention

Les notifications s'affichent dans un cadre par-dessus le livre, s'empilent et bloquent les touches. « Network is up (ip, essid). » apparaît ainsi après chaque réveil. Elles doivent rester lisibles sans gêner la lecture, toutes de la même manière, en lecture et dans les menus.

## Non-objectifs

- Traduire les autres messages en anglais.
- L'écran de veille : c'est l'issue #137.

## Ce qu'on voit

Un bandeau blanc sur toute la largeur, haut de trois hauteurs de « x » (63 px sur les Libra, 5 mm), avec un trait noir du côté de la page et le texte centré. Là où une barre longe ce bord (accueil, menus de lecture, dictionnaire…), le bandeau prend exactement sa place : plus fin, il couperait son texte en deux (demande de Gabriel, sur capture).

- **Messages : en bas.** Un à la fois, dans l'ordre d'arrivée. Un message reste 4 s, ou 2 s si un autre attend : aucun n'en recouvre un autre. Un message identique à celui affiché ou à un message en attente n'est pas ajouté.
- **Lumière et chaleur : en haut** (demande de Gabriel). Tout de suite, 4 s, la nouvelle valeur remplace l'ancienne. Les deux bandeaux sont indépendants : un réglage n'interrompt pas un message.
- Les touches et les gestes traversent les bandeaux.
- Un texte trop long est coupé par « … ».
- « Network is up (ip, essid). » devient « Wi-Fi connecté · essid », ou « Wi-Fi connecté » sans nom de réseau. L'adresse IP n'est plus affichée.

En lecture, le bandeau du bas cache l'heure et la barre de progression. Avec la marge par défaut (8 mm), aucun des deux ne touche le texte ; en dessous de 6 mm environ, ils peuvent mordre sur une ligne.

## Approches

1. **Bandeau et file d'attente** : retenu. La place est constante et rien n'est perdu. Contrepartie : trois messages simultanés prennent 8 s.
2. **Le plus récent recouvre le précédent** : refusé par Gabriel, une information serait perdue.
3. **Réunir les messages sur une ligne** : déborde dès qu'un message est un peu long.
4. **Masquer le message Wi-Fi des synchros automatiques** : ne traite qu'une notification.
5. **Étiquette dans un coin** : plus haute à cause de sa marge, donc plus près du texte.

La lumière dans la même file, en priorité, a été remplacée par le bandeau du haut : plus simple, sans interruption ni reprise.

## Comment

- La file vit dans `Context`, pas dans une vue : elle survit aux changements de vue. Les boucles principales de la liseuse et de l'émulateur mettent les bandeaux à jour avant chaque rendu, par un code commun.
- Le message d'un redémarrage pour une mise à jour vide la file et s'affiche tout de suite.
- L'écran d'essai des gestes montre chaque geste dans le bandeau du haut : une file prendrait du retard.
- Mise en veille : les messages en attente sont écrits dans le journal et abandonnés, comme ceux qui arrivent pendant la veille.
- Le Kindle Voyage partage ce code et reçoit donc les bandeaux ; pas d'essai prévu dessus.

## Vérification

- Tests unitaires : durées, ordre, doublons, place des bandeaux, touches.
- Émulateur : les bandeaux dans `tools/emu state`, un scénario et des captures.
- Essai sur une liseuse : réveil avec un livre ouvert, « Synchroniser » en lecture, réglage de la lumière pendant un message.

## Plus tard

- Traduire les messages en anglais.
- Mettre en commun le dessin avec le bandeau de veille (#137) : à faire dans la seconde des deux PR à fusionner.
