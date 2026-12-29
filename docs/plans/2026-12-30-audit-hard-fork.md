# Audit de reader-kobo et question du hard fork

État : à lire et à trancher. Issue : #149. Code étudié : `0d83dca` (2026-12-30), celui de la version
2026.12.8. Rien n'a été supprimé ni corrigé : ce document propose, Gabriel décide.

> [!TIP]
> Recommandation : corriger d'abord les défauts de fiabilité (quatre petites PR, utiles dans tous les
> cas), puis faire le hard fork, puis supprimer. La fiabilité ne justifie pas le hard fork à elle
> seule ; ce qui le justifie, c'est de pouvoir alléger et découper le code sans payer chaque fusion.

Un *hard fork* veut dire ici : ne plus fusionner `thataboy/plato`, et recopier au cas par cas un
commit qui nous intéresse.

Critère de tri, donné par Gabriel : lire sur ses trois Kobo (H₂O, Colour, Sage) des EPUB fournis par
reader-hub. À garder : dictionnaires, surlignages, notes, marque-pages. Supprimables : Translate,
Wikipedia, et tout ce qui ne sert pas à ces trois liseuses.

## Ce qui est supprimable

Lignes mesurées ou estimées (≈), sur environ 66 000 lignes de Rust. Déjà partis avec les menus
(#190, #191) : dessin, calculatrice, préréglages de lumière.

| Ordre | Quoi | Lignes | Difficulté | À savoir |
|---|---|---|---|---|
| 1 | Translate et Wikipedia | ≈ 2 100 | faible | isolés, déjà décidés |
| 2 | Téléchargeur d'articles, importeur en ligne de commande, « hooks » de dossiers | ≈ 1 000 | faible | 8 dépendances et 2,1 Mo installés en moins |
| 3 | Kindle (code, outils, notes) | ≈ 4 800 | moyenne | le plus gros gain ; touche la boucle principale |
| 4 | DjVu | ≈ 675 | faible | une bibliothèque native et 1,1 Mo en moins |
| 5 | Mesures de vitesse intégrées, code mort | ≈ 1 100 | faible | à garder si des mesures sont prévues |
| 6 | Restes des thèmes, CSS tweaks | ≈ 750 | moyenne | les livres déjà retouchés perdent leur retouche |
| 7 | Écrans « Touch Events » et « Rotation Values » | ≈ 330 | faible | conseil : garder, utiles pour un diagnostic |
| 8 | Mode « fichiers » des bibliothèques, copie et déplacement, barre d'adresse | ≈ 400 | moyenne | garder le choix de bibliothèque, pour les EPUB de test |
| 9 | PDF, CBZ, FB2, MOBI, XPS, TXT, zoom, défilement, rognage | ≈ 1 000 | forte | deux PR : fermer l'entrée, puis simplifier le lecteur |
| 10 | Autres modèles de Kobo | ≈ 480 | moyenne | peu de gain, essai sur chaque liseuse |

Total : ≈ 12 600 lignes, dont ≈ 9 000 de Rust (14 %). Les étapes 1 à 5 en donnent ≈ 9 700. Paquet
installé : ≈ 3,3 Mo de moins sur ≈ 48.

### Ce qui doit rester, malgré les apparences

- **MuPDF** (19,4 Mo) : il décode les images et couvertures des EPUB, dessine les icônes de
  l'interface et fournit les polices de secours. Retirer le PDF ne l'allège pas.
- **Le lecteur HTML** : notes de bas de page, dictionnaire, annotations.
- **La liste des bibliothèques** : reader-hub n'en utilise qu'une, ajoutée au démarrage ; une seconde
  reste utile pour les EPUB de test déposés à la main.

### Pièges à éviter

- Retirer une valeur possible d'un réglage peut empêcher reader-kobo de démarrer : une bibliothèque
  en `mode = "filesystem"` rendrait `Settings.toml` illisible. Lire celui des trois liseuses avant,
  ou convertir l'ancienne valeur.
- Un réglage retiré, lui, est ignoré, puis effacé à l'enregistrement suivant.
- Les formats acceptés sont déjà écrits dans `Settings.toml` : changer la valeur par défaut ne suffit
  pas, il faut filtrer à l'import, sinon des livres resteraient listés sans s'ouvrir.
- Les annotations de documents paginés doivent rester lisibles, sinon la bibliothèque qui en
  contient une ne se charge plus.
- Supposé, non vérifié : aucune des trois liseuses n'a de bibliothèque en mode « fichiers » ni de hook.

## Qualité et fiabilité

Le code ajouté par le fork est plus sûr et mieux testé que celui hérité de Plato. Les faiblesses
sont dans la base : quelques très gros fichiers, et des écritures sur disque sans protection.

Étude par lecture du code, tests lancés sur PC, et environ 2 000 EPUB abîmés exprès. Rien n'a été
essayé sur liseuse.

### Défauts trouvés

| Gravité | Défaut | Ce que tu verrais | Preuve |
|---|---|---|---|
| haute, mais rare | Les réglages, la bibliothèque et les positions de lecture sont réécrits par-dessus l'ancien fichier (`helpers.rs:78`, `:95`) | batterie vide ou disque plein au mauvais moment : fichier coupé, reader-kobo ne démarre plus et rend la main à Nickel, jusqu'à une réparation par USB ou SSH | refus du fichier coupé prouvé ; suite de l'enchaînement lue dans le code |
| moyenne | Un `Settings.toml` vide est accepté | réglages perdus sans message, dont ceux de reader-hub | lu |
| moyenne | Disque plein : l'erreur est perdue ou seulement notée, et la bibliothèque se croit enregistrée (`library.rs:943`) | des changements disparaissent au redémarrage | prouvé pour l'erreur perdue |
| moyenne | Une feuille CSS qui s'arrête au milieu d'un sélecteur fait planter (`style.rs:77`) | le livre fait quitter reader-kobo | prouvé |
| moyenne | La position n'est enregistrée qu'à la fermeture du livre, à la veille, à une synchro demandée depuis le livre ou à la sortie | après un plantage, les pages tournées depuis sont perdues | lu |
| faible | Taille de police CSS démesurée (30 000 px), ou 10 000 balises imbriquées | plantage | prouvé sur PC |
| faible | Un livre effacé du disque pendant l'import peut faire planter (`library.rs:505`, `:830`, `:852`, `:862`) | plantage | soupçonné |

Ce qui résiste : chapitre vide, texte mal encodé, image absente, tableau vide, marges énormes. À la
lecture, aucune coupure du réseau ne semble pouvoir faire planter, et un téléchargement interrompu ne
laisse pas de livre à moitié écrit. L'état de la synchro est déjà écrit de façon sûre : il suffit
d'étendre sa méthode aux autres fichiers.

### Ce qui rend le code difficile à changer

- L'écran de lecture (`view/reader/mod.rs`) fait 5 534 lignes, dont une seule fonction d'environ 1 680.
- La boucle principale (`app.rs`) tient presque dans une fonction d'environ 1 130 lignes, où le code
  Kindle est entremêlé.
- Les écrans désignent leurs éléments par leur numéro d'ordre, sans que le compilateur vérifie.

### Tests

Environ 530 tests, 11 tests de la boucle principale et 37 scénarios de bout en bout. Bien couverts : la
synchro, les EPUB, le moteur de mise en page. Peu ou pas couverts : fichiers abîmés au démarrage et
disque plein, EPUB abîmés, écran de lecture et bibliothèque, code propre au matériel, et l'aspect de
l'image affichée.

Le scénario de veille qui échoue parfois en CI (`wake_while_preparing`) : l'étape attendue dure 2 s, et
l'émulateur ne peut pas répondre pendant qu'il dessine l'écran de veille. Si le dessin dépasse 2 s,
l'étape est déjà passée. C'est l'explication la plus probable ; la durée du dessin n'a pas été mesurée.
Le remède est d'attendre « endormi, quel que soit le stade », pas d'allonger l'attente.

### Dépendances

- Versions figées et vérifiées, mises à jour mensuelles par Renovate.
- Les bibliothèques natives (MuPDF, polices…) viennent de la version 0.9.45 publiée par
  `baskerville/plato` : si ce fichier disparaît, nous ne pouvons plus construire. Renovate ne les suit pas.
- Aucun contrôle automatique des failles connues ; non vérifié ici.

## Hard fork : coût et gains

Faits au 2026-12-30 :

- `thataboy/plato` n'a rien que nous n'ayons déjà (dernier commit `a2c9b8a`, 2026-12-25). Rythme :
  40 commits en novembre, 6 en décembre.
- Deux fusions faites : #66 (12 commits, 5 conflits triviaux), #124 (4 commits, quelques conflits).
- Depuis cette base, sous `crates/` : 73 fichiers d'amont modifiés (+5 136, −3 859 lignes), 11
  supprimés (−2 106) et 47 nouveaux (+14 008).
- Les fichiers que nous changeons le plus sont aussi les plus gros et les plus risqués : écran de
  lecture, boucle principale, EPUB, bibliothèque. C'est là qu'une fusion coûterait.
- Règle du 2026-12-04 : suivre l'amont jusqu'à ce qu'une fusion coûte plus d'une journée ou qu'une
  réécriture soit prévue (`docs/plans/2026-12-04-plato-upstream.md`).

| | Continuer à suivre | Hard fork |
|---|---|---|
| Gain | améliorations de vitesse reçues sans les écrire | suppressions, découpage et `rustfmt` (3 504 écarts) possibles sans crainte |
| Coût | chaque suppression devient une source de conflits à la fusion suivante | plus d'améliorations reçues d'office ; recopier un commit devient plus dur à mesure que le code s'éloigne |
| Retour en arrière | — | possible au début, de moins en moins ensuite |

> [!TIP]
> Recommandation : hard fork. Les fusions n'ont pas encore coûté une journée, mais retirer environ
> 12 600 lignes et découper les gros fichiers revient à la réécriture prévue par la règle. L'amont
> ralentit, et il n'y a rien en attente : c'est un bon moment.

En pratique : l'écrire dans une décision (`docs/decisions/`) et dans `docs/roadmap.md`, garder l'accès à
`thataboy/plato` pour y lire les nouveautés de temps en temps, reformater tout le code en une PR.

## Ordre proposé

1. Écriture sûre des fichiers, erreurs remontées, et fichier illisible mis de côté au lieu de quitter.
2. CSS coupée, tailles et imbrications bornées, test avec des EPUB abîmés.
3. Attentes de veille des scénarios.
4. Enregistrement de la position pendant la lecture (après 1, pour ne pas multiplier des écritures
   fragiles).
5. Hard fork si tu dis oui : décision écrite, puis `rustfmt`.
6. Suppressions, dans l'ordre du premier tableau.
7. Découpage de l'écran de lecture et de la boucle principale.

Les étapes 1 à 4 ne dépendent pas du hard fork. Translate, Wikipedia et le téléchargeur d'articles
(suppressions 1 et 2) sont assez isolés pour partir sans lui.

## À trancher par Gabriel

> [!IMPORTANT]
> 1. Hard fork : oui ou non ?
> 2. Corriger la fiabilité d'abord (étapes 1 à 4) : d'accord ?
> 3. PDF, bandes dessinées (CBZ), FB2, MOBI, TXT : supprimer aussi ? C'est la suppression la plus
>    délicate, pour environ 1 000 lignes.
> 4. CSS tweaks : supprimer, en perdant les retouches déjà faites sur des livres ?
> 5. « Touch Events » et « Rotation Values » : je conseille de les garder.
