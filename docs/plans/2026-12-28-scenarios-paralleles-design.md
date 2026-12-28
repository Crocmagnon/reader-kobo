# Scénarios de bout en bout : les répartir sur plusieurs émulateurs

Date : 2026-12-28 · Statut : approuvée par Gabriel le 2026-12-28

## Intention

La suite complète (`tools/e2e/run.py`) prend un peu plus de 8 min : 497 s pour 27 scénarios le 2026-12-28. C'est trop lent pour la boucle de feedback. Les scénarios passent presque tout leur temps à attendre : ils peuvent attendre en même temps.

## Objectifs

- La suite complète en 3 min 30 au plus sur le poste de Gabriel, démarrage compris.
- Les mêmes scénarios, avec les mêmes vérifications et les vrais délais de veille (3 s, 15 s, 20 s).
- La même commande : `tools/e2e/run.py`, avec ou sans noms de scénarios.

## Non-objectifs

- Accélérer un scénario lancé seul : le démarrage (environ 34 s) reste payé à chaque lancement.
- Raccourcir les délais de veille dans l'émulateur.
- Lancer ces scénarios dans la CI.

## Anti-objectifs

- Des échecs aléatoires dus au parallélisme : une suite rapide à laquelle on ne se fie pas ne sert à rien.
- Laisser des serveurs ou des conteneurs allumés après un échec ou un Ctrl-C.

## Approches

| Approche | Suite complète (estimation) | Contrepartie |
|---|---|---|
| **1. Plusieurs émulateurs, chacun avec ses serveurs** (choisie par Gabriel le 2026-12-28) | 2 min 30 à 3 min 30 | isoler les fichiers, petite PR dans reader-hub |
| 2. Délais de veille raccourcis | environ 6 min 30 | les vraies durées ne sont plus vérifiées |
| 3. Serveurs gardés entre deux lancements | environ 7 min 45 | remise à zéro des données ; n'aide que les scénarios lancés seuls |

## Fonctionnement

`run.py` compile l'émulateur une fois, puis démarre 5 exécutants, ou moins s'il y a moins de scénarios. Chacun a sa pile de serveurs, son émulateur et sa bibliothèque. Dès qu'un exécutant est libre, il prend le scénario suivant dans une file commune. Les scénarios de veille, les plus longs, passent en premier, pour ne pas finir sur un seul exécutant encore occupé.

Le nombre vient des mesures du 2026-12-28, avec les 32 scénarios de la suite après les PR 141 à 143 : 252 s à 3 exécutants, 205 à 215 s à 4, 176 à 178 s à 5. La conception en prévoyait 4, avec 27 scénarios ; l'objectif de 3 min 30 (210 s) n'était plus tenu à chaque fois.

### Affichage et échecs

- Une ligne par scénario terminé, avec sa durée, puis le total.
- Au premier échec, plus aucun scénario n'est distribué ; ceux en cours se terminent. Tous les échecs sont affichés, chacun avec sa trace et sa capture `failure`, et le code de sortie est non nul.
- Dans tous les cas, Ctrl-C compris, chaque exécutant arrête son émulateur et ses serveurs.
- `--keep` n'utilise qu'un exécutant : on garde une seule pile et un seul émulateur, avec la commande pour les piloter.

### Isolement dans reader-kobo

Chaque exécutant a son dossier `target/e2e/<n>/` : `Settings.toml`, bibliothèque, serveurs, journal et PID de l'émulateur. L'émulateur y est lancé, avec des liens vers les ressources du dépôt (`fonts`, `icons`, `css`…), car il lit tout depuis son dossier courant. Son code ne change pas.

- `run.py` ne touche donc plus au `Settings.toml` à la racine, qu'il remplace aujourd'hui puis restaure.
- Le socket de contrôle va dans un dossier temporaire au chemin court : Linux limite ce chemin à 107 octets, et celui d'un worktree peut les dépasser.
- `tools/emu-start.sh` et `tools/emu`, lancés à la main, se comportent comme avant.

### Isolement dans reader-hub (PR séparée, fusionnée d'abord)

`up.sh`, `down.sh` et `stack.py` lisent une variable `STACK_RUN`, le dossier de la pile, par défaut `dev/stack/run`. Les ports sont déjà choisis libres à chaque démarrage.

- `down.sh` ne doit arrêter que les processus et conteneurs de sa pile : leur étiquette Docker porte ce dossier, et non plus celui des scripts.
- Le premier téléchargement de Readeck et de Miniflux doit supporter plusieurs démarrages simultanés.

Au passage, deux sessions pourront lancer les scénarios en même temps sans copier reader-hub.

## Contraintes

- Mémoire : environ 700 Mo par exécutant, mesurés le 2026-12-28 sur les piles en cours, donc environ 3,5 Go pour 5. Le poste a 30 Go.
- Les scénarios s'exécuteront dans un ordre variable. Le README dit que chacun marche seul ; celui qui dépendrait d'un autre sera corrigé.
- Les PR 141, 142 et celle de l'issue 140 modifient aussi `run.py`, surtout la liste des scénarios : la branche sera rebasée après leur fusion.

## Vérification

- 5 suites complètes d'affilée sans échec, chacune en 3 min 30 au plus.
- Une suite pendant qu'une autre session lance la sienne.
- Un échec provoqué et un Ctrl-C : aucun processus ni conteneur ne reste.
- Pas d'essai sur liseuse : rien de ce qui y est installé ne change.

## Laissé à l'implémentation

- La façon de lancer les exécutants (processus ou autre) et de leur passer les scénarios.
- Le nombre d'exécutants, si les mesures montrent que 3 ou 5 vont mieux que 4.

## Plus tard

- Réutiliser les serveurs d'un lancement à l'autre, pour un scénario seul.
- Une option pour le nombre d'exécutants, si plusieurs sessions se gênent.
- Chercher ce qui est lent dans les scénarios de questions de position (15 à 25 s chacun).
