# Mise en page : un panneau, un seul réglage pour tous les livres

Date : 2026-12-29 · Statut : approuvée par Gabriel le 2026-12-29, flèches et slider revus à sa demande · Issues : [#155](https://github.com/Crocmagnon/reader-kobo/issues/155), puis [#156](https://github.com/Crocmagnon/reader-kobo/issues/156)

## Intention

Gabriel préfère lire que régler sa liseuse. Il ne règle rien livre par livre. Quand il ajuste la mise en page, il veut voir l'effet sur un vrai texte, en général dans un livre, puis garder le résultat.

La barre actuelle fait l'inverse : sept réglages présentés de trois façons, affichés à chaque ouverture, avec des menus de valeurs trop fines, et qui ne valent que pour le livre ouvert. Les étendre aux autres livres demande un appui long que rien n'annonce.

## Objectifs

- Une seule mise en page pour tous les EPUB et HTML.
- La régler depuis un livre, avec la page sous les yeux.
- Tous les réglages présentés et touchés de la même manière.
- Voir l'état de la synchro dans les barres du livre, sans dépendre d'une notification (demande de Gabriel).
- Aucun réglage de mise en page à l'écran quand on veut seulement tourner les pages, chercher ou ouvrir la table des matières.

## Non-objectifs

- Les PDF, DjVu et images : leurs barres (contraste, gris, recadrage, marge, slider, flèches) ne changent pas, ces réglages dépendent du document.
- La calculatrice, qui a ses propres menus de taille et de marge.
- La modale de luminosité : seconde PR, voir plus bas.
- Traduire le reste de l'interface.

**Ce serait raté si** le panneau faisait perdre la page en cours, ou si un livre gardait en douce une mise en page différente des autres.

## Ce qu'on voit

Les barres d'un livre EPUB ou HTML perdent leurs deux lignes de réglages. En bas, il reste :

```
        Synchronisé à 19 h 42
[Aa]  Chapitre 4 · …      128 / 412 (31 %)  [recherche]
```

La ligne du haut est l'état de la synchro, décrit plus bas.

« Aa » et la recherche prennent la place des flèches de page, inutiles dans ce bandeau (Gabriel). Un appui sur le chapitre ouvre toujours la table des matières.

**Le slider de page passe au second niveau** : Gabriel n'est pas sûr qu'il lui serve, mais veut le garder accessible. Un appui sur le numéro de page le fait apparaître au-dessus du bandeau, un second le retire :

```
[n°] ──────────●─────────────────────
[Aa]  Chapitre 4 · …      128 / 412 (31 %)  [recherche]
```

« n° » ouvre la saisie d'un numéro de page, qui s'ouvrait jusqu'ici en touchant le numéro. L'appui long sur le numéro et le geste du coin en bas à droite ne changent pas. Pendant le glisser, le slider n'affiche que la page visée, en pages entières (avec les décimales pour un document de moins de 10 pages), à droite de la piste, et il n'est redessiné que si elle change, au plus toutes les 250 ms ; le bouton de retour à la page de départ reste. Les autres sliders suivent la même règle, chacun à son pas.

Un appui sur « Aa » ferme les barres et ouvre le panneau en bas de l'écran :

```
│  …le texte du livre…                   │
├────────────────────────────────────────┤
│  Taille            −    11,5    +      │
│  Interligne        −    1,2     +      │
│  Marges            −    5 mm    +      │
│  Graisse           −     0      +      │
│  Police                 Literata   ›   │
│  Alignement             Justifié   ›   │
└────────────────────────────────────────┘
```

| Réglage | Pas | Bornes |
|---|---|---|
| Taille | 0,5 | `min-font-size` à `max-font-size` (5,5 à 16,5 par défaut) |
| Interligne | 0,1 | 1,0 à 2,5 |
| Marges | 1 mm | `min-margin-width` à `max-margin-width` (0 à 10 mm par défaut) |
| Graisse | 0,5 | −3 à +3 |
| Police | liste | les polices installées |
| Alignement | liste | les alignements existants |

- **« − » et « + »** changent la valeur d'un pas et la page se remet en page aussitôt. Une valeur hors de la grille (11,3) va au multiple voisin dans le sens demandé (11,5 ou 11). À une borne, le bouton est grisé.
- **Saisie directe** : un appui sur la valeur de Taille, Interligne, Marges ou Graisse ouvre une saisie au clavier numérique. Virgule ou point, signe moins pour la graisse. Une valeur hors bornes est ramenée à la borne, les marges sont entières, une valeur hors pas est gardée, et un texte qui n'est pas un nombre ne change rien. Valider ou annuler ferme la saisie, pas le panneau.
- **Police et Alignement** ouvrent la liste des choix, sans « Use default ». Toute la ligne se touche.
- **Zone touchée** : elle noircit en entier, qu'on touche une icône, un signe ou un texte.
- **Fermer** : un appui hors du panneau, ou le bouton retour s'il existe. Cet appui ne tourne pas la page.
- **Boutons de page** : ils tournent la page, panneau ouvert, pour juger le réglage sur un autre passage. Les glissements sur le texte sont sans effet.
- **En paysage** : deux colonnes de trois lignes, pour laisser du texte visible.
- Les nombres s'écrivent à la française, sans décimale inutile.

## État de la synchro

L'accueil montre déjà cet état en bas à gauche. Dans un livre, il faut aujourd'hui attendre une notification. Les barres du livre gagnent donc une ligne permanente, avec les mêmes textes que l'accueil : « Synchronisé à 19 h 42 », « Synchronisation… », « Hors ligne · 2 en attente », « Serveur injoignable »…

- **Sa propre ligne** : la barre du bas est déjà pleine, et le chapitre ouvre la table des matières. Les deux lignes de réglages retirées laissent la place.
- **En direct** : elle suit la synchro tant que les barres sont ouvertes.
- **Un appui** lance la synchro, comme « Synchroniser » dans le menu principal. Cette entrée quitte le menu ensuite, avec sa réorganisation (#167). Avant la première synchro, la ligne affiche « Synchroniser ».
- **Notifications** : barres ouvertes, une synchro demandée à la main n'en affiche plus, la ligne suffit. Barres fermées, elles restent, sinon rien ne dirait le résultat.
- **Présente** quand le livre ouvert vient de reader-hub, c'est-à-dire là où le menu propose « Synchroniser » aujourd'hui : rien ne se perd quand l'entrée part. Absente ailleurs, dans les pages temporaires et pendant une recherche. Un PDF n'est jamais concerné : reader-hub ne livre que des EPUB.

## Comportement

- **Portée.** Chaque changement s'écrit dans la section `[reader]` des réglages. Le livre ouvert le montre tout de suite, les autres à leur prochaine ouverture. `Settings.toml` est enregistré à la fermeture du panneau. Si l'écriture échoue, un message le dit.
- **Livres déjà réglés à part.** Ils suivent le réglage commun (accord de Gabriel). Leurs valeurs restent dans leurs métadonnées, mais plus rien ne les lit : ni l'ouverture du livre, ni les notes de bas de page, ni la rotation, ni la bascule de la barre de progression, ni la recherche (ses résultats viseraient une autre page), ni le comptage des pages du chapitre. Conséquence : au premier livre ouvert après la mise à jour, la mise en page peut changer ; il suffit de la régler une fois.
- **Ce qui reste propre à un livre** : les retouches CSS, faites exprès pour corriger un livre, et l'affichage de la barre de progression. Une retouche qui cite la taille, l'interligne ou l'alignement est réappliquée à chaque changement du panneau.
- **Pages temporaires** (Wikipédia, liste des annotations, état du CSS) : pas de « Aa », et leur mise en page ne change pas.
- **Position.** La page affichée à l'ouverture du panneau sert d'ancre à tous les changements jusqu'à sa fermeture ; si on tourne la page entre-temps, la nouvelle page devient l'ancre. Appuyer sur « + » puis « − » ramène exactement à la même page, et une série d'appuis ne fait pas reculer dans le livre. L'ADR `2026-12-19-ancre-de-position-a-la-rotation.md` décrit ce recul, laissé tel quel pour ces réglages.
- **Aucun appui perdu.** Aujourd'hui, un réglage est ignoré sans rien dire tant qu'une tâche de fond tient le document : préparation des pages voisines, écriture du cache de mise en page. Comme chaque remise en page peut lancer cette préparation, un appui pourrait faire ignorer le suivant. Dans le panneau, la valeur affichée et la page doivent toujours finir d'accord.
- **Rotation et veille** : le panneau se ferme, réglages enregistrés. Il n'empêche pas la rotation.

## Thèmes

Ils quittent l'interface : icône, menu, fenêtres et entrées du menu du titre. Les thèmes spéciaux `__inverted` et `__uninverted`, appliqués au changement de mode nuit, ne le sont plus. Le code devenu inutilisé est supprimé. La liste `themes` de `Settings.toml` est conservée telle quelle, sans effet.

Disparaissent aussi : l'appui long « définir par défaut », « Use default » et « Use default settings », sans objet avec un réglage unique, et `line-height-gradient`, remplacé par le pas de 0,1.

## Approches

- **A. Un panneau ouvert depuis le livre** : retenu par Gabriel le 2026-12-29. L'effet se voit sur la vraie page et rien ne traîne pendant la lecture. Contreparties : un appui de plus pour régler, et le bas de la page caché.
- **B. Une page de réglages à part, avec un extrait** : plus de place, mais l'aperçu ne serait pas le livre.
- **C. Garder la barre et l'uniformiser** : moins de travail, mais des réglages rarement touchés resteraient affichés à chaque ouverture.

## Livraison

1. **PR 1 : le panneau de mise en page** (#155 pour le livre) : tout ce qui précède, sauf l'état de la synchro.
2. **PR 2 : l'état de la synchro** dans les barres du livre.
3. **PR 3 : la modale de luminosité** (#156) : voir « Modale de luminosité » plus bas.

## Modale de luminosité

Demandée par Gabriel le 2026-12-29 ; il garde les sliders, qui fonctionnent bien maintenant (la ligne « − valeur + » prévue d'abord est abandonnée).

- Restent : le titre, la fermeture, les sliders d'intensité et de chaleur.
- Partent : « Save », « Guess », la liste des préréglages et le code qui ne sert qu'à eux. Gabriel ne les utilise pas. Un `Settings.toml` qui contient `frontlight-presets` se charge toujours ; la liste n'est plus lue ni réécrite.
- Arrive : « Invert Colors », une ligne à cocher sous les sliders, qui montre l'état courant ; la modale reste ouverte après l'appui. L'entrée du menu hamburger part avec #167.
- Le geste de coin qui devinait un préréglage allume ou éteint toujours la lumière, comme il le fait déjà avec moins de deux préréglages.

## Vérification

- **Tests unitaires** : pas, bornes et valeurs hors grille ; retour à la même page après une série d'appuis ; valeurs propres à un livre ignorées partout où la mise en page est calculée ; appui pendant la préparation des pages voisines.
- **Scénario de bout en bout** : ouvrir le panneau, changer la taille, revenir à la même page, fermer, ouvrir un autre livre et y retrouver la taille. La suite complète reste sous 3 min 30.
- **Scénario de la synchro** : barres ouvertes, un appui sur la ligne, « Synchronisation… » puis « Synchronisé à … », sans notification ; barres fermées, la notification reste. Le scénario `notifications_take_turns` est adapté si besoin.
- **Captures** en portrait et en paysage.
- **Essai sur liseuse** : lisibilité, rapidité d'un appui dans un gros livre, traces d'affichage.
- `doc/MANUAL.md`, `doc/THEMES.md` et `README.md` suivent le changement.

## Laissé au constructeur

La structure du composant « − valeur + » (la PR 3 le réutilise), le dessin de l'icône « Aa », les dimensions exactes, et la façon d'attendre les tâches de fond.

## Plus tard

- Regrouper les appuis rapides en une seule remise en page, si l'essai montre une attente gênante.
- Retirer le slider de page s'il ne sert pas.
- Appui maintenu sur « − » ou « + » pour défiler.
- Écrans qui ne sont pas à 300 ppp (aucune des deux Libra) : la marge de 8 mm y est calculée différemment à l'ouverture et au réglage, donc « + » puis « − » sur les marges peut ne pas redonner la même page.
- La même remise à plat pour la barre des PDF.
- Les autres menus à décharger : audit de l'issue [#149](https://github.com/Crocmagnon/reader-kobo/issues/149).
