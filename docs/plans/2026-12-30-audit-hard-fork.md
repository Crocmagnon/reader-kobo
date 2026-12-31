# Audit de reader-kobo et question du hard fork

État : tranché par Gabriel le 2026-12-30 (« Décisions », à la fin). Issue : #149. Code étudié :
`0d83dca` (2026-12-30), celui de la version 2026.12.8. Rien n'est encore supprimé ni corrigé.

> [!TIP]
> Recommandation, acceptée : corriger d'abord les défauts de fiabilité (cinq petites PR, utiles dans tous les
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
| 5 | Mesures de vitesse intégrées, code mort | ≈ 1 100 | faible | la mesure prévue pour MuPDF (12) ne s'en sert pas : décodage d'images, pas mise en page |
| 6 | Restes des thèmes, CSS tweaks | ≈ 750 | moyenne | aucun livre retouché sur les trois liseuses |
| 7 | Écrans « Touch Events » et « Rotation Values » | ≈ 330 | faible | gardés, utiles pour un diagnostic |
| 8 | Mode « fichiers » des bibliothèques, menus « Copy To » et « Move To », barre d'adresse | ≈ 400 | moyenne | garder le choix de bibliothèque, pour les EPUB de test |
| 9 | Autres formats (PDF, CBZ, FB2, MOBI, XPS, TXT), zoom, modes de défilement, rognage | ≈ 1 000 | forte | deux PR : refuser ces fichiers et retirer les menus, puis simplifier le lecteur |
| 10 | Autres modèles de Kobo | ≈ 480 | moyenne | peu de gain, essai sur chaque liseuse |
| 11 | Corbeille | non compté | non estimée | voir « Corbeille » |
| 12 | MuPDF, à remplacer | non compté | non estimée | après 9, si la mesure sur la H₂O est bonne ; voir « Remplacer MuPDF » |

Total des lignes 1 à 10 : ≈ 12 600 lignes si tout part, dont ≈ 9 000 de Rust (14 %) ; ≈ 12 300 en gardant les deux
écrans de diagnostic (7), comme décidé, plus la corbeille et MuPDF. Les
lignes 1 à 5 en donnent ≈ 9 700. Paquet installé : ≈ 3,3 Mo de moins sur ≈ 48, sans compter MuPDF.

### Menus allégés

| Suppression | Entrées retirées |
|---|---|
| Translate et Wikipedia (1) | sous-menu « Online » de l'appui long |
| Hooks (2) | « Toggle Select », visible seulement s'il y a un hook |
| CSS tweaks (6) | « CSS tweaks » dans le menu du livre et, à l'appui long, le sous-menu « Debug » |
| Bibliothèques (8) | « Copy To », « Move To » sur un livre ; « Filesystem », visible seulement pour une bibliothèque en mode « fichiers » |
| Zoom et défilement (9) | « Zoom Mode » et « Scroll Mode » dans le menu du livre |
| Corbeille (11) | « Empty Trash » ; « Remove » sur les livres de reader-hub |

« Zoom Mode » et « Scroll Mode » sont dans le menu d'un EPUB aussi, où le second n'a pas d'effet : les retirer allège
aussi la lecture d'un EPUB. Un pincement en diagonale ne zoomerait plus.

### Corbeille

« Remove » met le livre à la corbeille, et le menu ne propose que de la vider : rien ne permet de
restaurer. Un livre de reader-hub ainsi supprimé est retéléchargé à la synchro suivante, sans sa
position, ses surlignages, ses notes ni ses marque-pages.

La perte ne s'arrête pas à cette liseuse : revenu sans état de lecture, le livre est annoncé « non lu »
à reader-hub, qui remet sa position au début ; les autres liseuses l'appliquent et perdent à leur tour
position, surlignages, notes et marque-pages. L'annonce « non lu » est prouvée par un test ; la suite est
lue dans le code, pas essayée. « Remove » est donc à masquer dès les étapes de fiabilité.

Donc : plus de corbeille, « Remove » masqué sur les livres de reader-hub,
et suppression directe pour les EPUB de test.

### Remplacer MuPDF

Fait le 2026-12-31 : [les images sont décodées par `image` et `resvg`](../decisions/2026-12-31-images-sans-mupdf.md). Ce qui suit est l’état avant.

MuPDF (19,4 Mo) décode les images et couvertures des EPUB, dessine les icônes de l'interface et fournit
les polices de secours : retirer le PDF ne suffit pas à s'en passer. Une fois les autres formats
supprimés, deux bibliothèques Rust, `image` et `resvg`, peuvent prendre le relais, avec quelques polices
de secours livrées à côté, sans police chinoise, japonaise ni coréenne pour le moment.

- Essai jetable sur PC : elles décodent les 80 icônes et images du dépôt, pour 1,9 Mo.
- Gain estimé : ≈ 17 Mo sur ≈ 48, avec les bibliothèques natives qui ne servent qu'à MuPDF.
- Un texte chinois, japonais ou coréen ne s'afficherait plus, sauf si le livre apporte sa police.
- Non vérifié : taille une fois compilé pour la Kobo, vitesse et mémoire sur liseuse, grosses images d'un EPUB. À mesurer d'abord sur la H₂O ;
  si c'est mauvais, on garde MuPDF.

### Ce qui doit rester, malgré les apparences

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
- Mettre un livre à la corbeille utilise le même code que « Move To » : tant que la corbeille existe,
  retirer les menus (8), pas ce code.
- Réglages lus sur les trois liseuses le 2026-12-30 : aucun hook, aucune bibliothèque en mode
  « fichiers », aucune retouche CSS, aucun fichier d'un autre format. Les autres formats y sont encore
  acceptés : le filtre à l'import reste nécessaire.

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
| moyenne | Une feuille CSS qui s'arrête au milieu d'un sélecteur fait planter (`style.rs:77`) | le livre fait quitter reader-kobo, sauf si `ignore-document-css` est actif : c'est le cas des trois liseuses | prouvé |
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

- Dernier commit d'amont fusionné : `a2c9b8a` (2026-12-25). `thataboy/plato` en a publié trois autres le
  2026-12-29 (pagination des EPUB en arrière-plan), en cours de reprise par #193 : ce sera la dernière
  fusion. Rythme : 40 commits en novembre, 9 en décembre.
- Deux fusions faites : #66 (12 commits, 5 conflits triviaux), #124 (4 commits, quelques conflits). Celle
  de #193 : 3 commits, des conflits dans 8 fichiers, dont l'écran de lecture et la boucle principale.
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
> Recommandation, acceptée : hard fork. Les fusions n'ont pas encore coûté une journée, mais retirer 10 000 à
> 12 000 lignes et découper les gros fichiers revient à la réécriture prévue par la règle. L'amont
> ralentit, et #193 reprend ce qui restait en attente : c'est un bon moment.

En pratique, la décision étant écrite (`docs/decisions/2026-12-30-hard-fork.md`) : mettre à jour `docs/roadmap.md` et le `README.md` (qui
promet de rester proche de l'amont et compare à lui) ; retirer de `renovate.json` la règle qui garde `Cargo.toml`
identique à celui de thataboy, et le commentaire de `mise.toml` qui la rappelle ; reformater tout le code en une PR, puis ajouter `cargo fmt --check` aux
contrôles de chaque commit ; garder l'accès à `thataboy/plato` pour y lire les nouveautés de temps en temps.

## Ordre proposé

1. « Remove » masqué sur les livres de reader-hub, puis écriture sûre des fichiers, erreurs remontées, et fichier illisible mis de côté au lieu de quitter.
2. Attentes de veille des scénarios.
3. Enregistrement de la position pendant la lecture, et des surlignages, notes et marque-pages dès leur
   création (après 1, pour ne pas multiplier des écritures fragiles).
4. Livres anormaux : CSS coupée, tailles et imbrications bornées, test avec des EPUB abîmés. En dernier,
   car les trois liseuses ignorent la CSS des livres.
5. Hard fork, une fois #193 fusionnée : documents et outils mis à jour, puis `rustfmt`.
6. Suppressions, dans l'ordre du premier tableau ; MuPDF en dernier.
7. Découpage de l'écran de lecture et de la boucle principale.

La première attend #193, qui touche les mêmes zones du code. Les étapes 1 à 4 ne dépendent pas du hard fork. Translate, Wikipedia et le téléchargeur d'articles
(suppressions 1 et 2) sont assez isolés pour partir sans lui.

## Décisions

> [!IMPORTANT]
> Prises par Gabriel le 2026-12-30 :
>
> 1. Hard fork : oui, après la reprise des trois derniers commits d'amont (#193).
> 2. Fiabilité d'abord (étapes 1 à 4) : oui.
> 3. Zoom et modes de défilement : supprimés.
> 4. Autres formats (PDF, CBZ, FB2, MOBI, XPS, TXT) : supprimés.
> 5. CSS tweaks : supprimés.
> 6. « Touch Events » et « Rotation Values » : gardés.
> 7. MuPDF : remplacé après la suppression des autres formats, si la mesure sur la H₂O est bonne ; pas de
>    police chinoise, japonaise ni coréenne pour le moment.
> 8. Corbeille : retirée, « Remove » masqué sur les livres de reader-hub, suppression directe pour les
>    EPUB de test.
