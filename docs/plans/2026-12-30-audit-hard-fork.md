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
| 2 | Téléchargeur d'articles, importeur en ligne de commande, « hooks » (programmes lancés en ouvrant un dossier) | ≈ 1 000 | faible | une dizaine de dépendances et 2,1 Mo installés en moins |
| 3 | Kindle (code, outils, notes) | ≈ 4 800 | moyenne | le plus gros gain ; touche la boucle principale |
| 4 | DjVu | ≈ 675 | faible | une bibliothèque native et 1,1 Mo en moins |
| 5 | Mesures de vitesse intégrées, code mort | ≈ 1 100 | faible | à garder si des mesures sont prévues |
| 6 | Restes des thèmes, CSS tweaks | ≈ 750 | moyenne | les livres déjà retouchés perdent leur retouche |
| 7 | Écrans « Touch Events » et « Rotation Values » | ≈ 330 | faible | conseil : garder, utiles pour un diagnostic |
| 8 | Mode « fichiers » des bibliothèques, menus « Copy To » et « Move To », barre d'adresse | ≈ 400 | moyenne | garder le choix de bibliothèque, pour les EPUB de test |
| 9 | Autres formats (PDF, CBZ, FB2, MOBI, XPS, TXT), zoom, modes de défilement, rognage | ≈ 1 000 | forte | deux PR : refuser ces fichiers et retirer les menus, puis simplifier le lecteur |
| 10 | Autres modèles de Kobo | ≈ 480 | moyenne | peu de gain, essai sur chaque liseuse |

Total : ≈ 12 600 lignes si tout part, dont ≈ 9 000 de Rust (14 %) ; ≈ 12 300 en gardant les deux
écrans de diagnostic (7), ≈ 10 600 en gardant aussi les CSS tweaks et les autres formats (6 et 9). Les
étapes 1 à 5 en donnent ≈ 9 700. Paquet installé : ≈ 3,3 Mo de moins sur ≈ 48.

### Menus allégés

| Suppression | Entrées retirées |
|---|---|
| Translate et Wikipedia (1) | sous-menu « Online » de l'appui long |
| Hooks (2) | « Toggle Select », visible seulement s'il y a un hook |
| CSS tweaks (6) | « CSS tweaks » dans le menu du livre et, à l'appui long, le sous-menu « Debug » |
| Bibliothèques (8) | « Copy To », « Move To » sur un livre ; « Filesystem », visible seulement pour une bibliothèque en mode « fichiers » |
| Zoom et défilement (9) | « Zoom Mode » et « Scroll Mode » dans le menu du livre |

« Zoom Mode » et « Scroll Mode » sont dans le menu d'un EPUB aussi, où le second n'a pas d'effet : les retirer allège l'usage même si les
autres formats restent. Un pincement en diagonale ne zoomerait plus.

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
- Même piège pour ce qui est enregistré livre par livre (mode de zoom, de défilement, annotations de
  PDF) : si l'ancienne valeur n'est plus comprise, reader-kobo démarre, mais ce livre perd sans message
  sa position, ses surlignages, ses notes et ses marque-pages.
- Mettre un livre à la corbeille utilise le même code que « Move To » : retirer les menus, pas ce code.
- Réglages lus sur la Sage le 2026-12-30 : une bibliothèque en mode normal, aucun hook, les autres
  formats encore acceptés, aucune retouche CSS trouvée. La H₂O et la Colour ne répondaient pas : à lire
  avant les suppressions 2, 6, 8 et 9. Le fichier d'exemple du dépôt contient un hook : elles peuvent en avoir
  un, sans danger pour le démarrage.

## Qualité et fiabilité

Le code ajouté par le fork est plus sûr et mieux testé que celui hérité de Plato. Les faiblesses
sont dans la base : quelques très gros fichiers, et des écritures sur disque sans protection.

Étude par lecture du code, tests lancés sur PC, et environ 2 000 EPUB abîmés exprès. Rien n'a été
essayé sur liseuse.

### Défauts trouvés

| Gravité | Défaut | Ce qu'on verrait | Preuve |
|---|---|---|---|
| haute, mais rare | Les réglages et la liste des livres sont réécrits par-dessus l'ancien fichier (`helpers.rs:78`, `:95`) | batterie vide ou disque plein au mauvais moment : fichier coupé, reader-kobo ne démarre plus et rend la main à Nickel, jusqu'à une réparation par USB ou SSH | refus du fichier coupé prouvé ; suite de l'enchaînement lue dans le code |
| haute, mais rare | Même écriture fragile pour l'état de lecture de chaque livre | reader-kobo démarre, mais ce livre perd sans message sa position, ses surlignages, ses notes et ses marque-pages | prouvé |
| moyenne | Un `Settings.toml` vide est accepté | réglages perdus sans message, dont ceux de reader-hub | prouvé |
| moyenne | Disque plein : l'erreur est perdue ou seulement notée, et la bibliothèque se croit enregistrée (`library.rs:947`) | des changements disparaissent au redémarrage | prouvé pour l'erreur perdue |
| moyenne | Une feuille CSS qui s'arrête au milieu d'un sélecteur fait planter (`style.rs:77`) | le livre fait quitter reader-kobo, sauf si `ignore-document-css` est actif : c'est le cas de la Sage | prouvé |
| moyenne | La position, les surlignages, les notes et les marque-pages ne sont enregistrés qu'à certains moments : surtout fermeture du livre, veille, synchro demandée depuis le livre, sortie | après un plantage, tout ce qui a été lu ou annoté depuis est perdu | lu |
| faible | Livre anormal : police de 30 000 px, ou 10 000 balises HTML les unes dans les autres | plantage | prouvé sur PC |
| faible | Un livre disparu du disque peut faire planter à l'import, à l'ajout, ou quand on enregistre sa lecture, sa vignette ou son état (`library.rs:325`, `:505`, `:830`, `:852`, `:862`) | plantage | soupçonné |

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

Environ 530 tests, dont 11 de la boucle principale, et 37 scénarios de bout en bout. Bien couverts : la
synchro, les EPUB, le moteur de mise en page. Peu ou pas couverts : fichiers abîmés au démarrage et
disque plein, EPUB abîmés, écran de lecture et bibliothèque, code propre au matériel, et l'aspect de
l'image affichée.

Le scénario de veille qui échoue parfois en CI (`wake_while_preparing`) : l'étape attendue dure 2 s, et
l'émulateur ne peut pas répondre pendant qu'il dessine l'écran de veille. Si le dessin dépasse 2 s,
l'étape est déjà passée. C'est l'explication la plus probable ; la durée du dessin n'a pas été mesurée.
Remède pour les scénarios où le stade n'importe pas : attendre « endormi, quel que soit le stade ».
`wake_while_preparing`, lui, vérifie justement un réveil pendant cette étape : il faut y allonger
l'étape, ou envoyer les deux appuis à la suite, sans perdre ce qu'il teste.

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
| Gain | améliorations de vitesse reçues sans les écrire | suppressions, découpage et mise en forme automatique du code (`rustfmt`) possibles sans crainte |
| Coût | chaque suppression devient une source de conflits à la fusion suivante | plus d'améliorations reçues d'office ; recopier un commit devient plus dur à mesure que le code s'éloigne |
| Retour en arrière | — | possible au début, de moins en moins ensuite |

> [!TIP]
> Recommandation : hard fork. Les fusions n'ont pas encore coûté une journée, mais retirer 10 000 à
> 12 000 lignes et découper les gros fichiers revient à la réécriture prévue par la règle. L'amont
> ralentit, et il n'y a rien en attente : c'est un bon moment.

En pratique : l'écrire dans une décision (`docs/decisions/`), `docs/roadmap.md` et le `README.md` (qui
promet de rester proche de l'amont et compare à lui) ; retirer de `renovate.json` la règle qui garde `Cargo.toml`
identique à celui de thataboy, et le commentaire de `mise.toml` qui la rappelle ; reformater tout le code en une PR, puis ajouter `cargo fmt --check` aux
contrôles de chaque commit ; garder l'accès à `thataboy/plato` pour y lire les nouveautés de temps en temps.

## Ordre proposé

1. Écriture sûre des fichiers, erreurs remontées, et fichier illisible mis de côté au lieu de quitter.
2. Livres anormaux : CSS coupée, tailles et imbrications bornées, test avec des EPUB abîmés.
3. Attentes de veille des scénarios.
4. Enregistrement de la position pendant la lecture, et des surlignages, notes et marque-pages dès leur
   création (après 1, pour ne pas multiplier des écritures fragiles).
5. Hard fork, si Gabriel dit oui : décision écrite, puis `rustfmt`.
6. Suppressions, dans l'ordre du premier tableau.
7. Découpage de l'écran de lecture et de la boucle principale.

Les étapes 1 à 4 ne dépendent pas du hard fork. Translate, Wikipedia et le téléchargeur d'articles
(suppressions 1 et 2) sont assez isolés pour partir sans lui.

## À trancher par Gabriel

> [!IMPORTANT]
> 1. Hard fork : oui ou non ?
> 2. Corriger la fiabilité d'abord (étapes 1 à 4) : d'accord ?
> 3. Zoom et modes de défilement : supprimer ? Je conseille oui, ils encombrent aussi les EPUB.
> 4. Autres formats (PDF, CBZ, FB2, MOBI, XPS, TXT) : supprimer aussi ? C'est la suppression la plus
>    délicate ; avec le zoom et le défilement, environ 1 000 lignes. Je conseille oui, mais en dernier.
> 5. CSS tweaks : supprimer, en perdant les retouches déjà faites sur des livres ? Je conseille oui.
> 6. « Touch Events » et « Rotation Values » : je conseille de les garder.
