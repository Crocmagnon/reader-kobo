# Synchro légère à chaque mise en veille

Date : 2026-12-28 · Statut : approuvée par Gabriel le 2026-12-28 · Issue : https://github.com/Crocmagnon/reader-kobo/issues/140

## Intention

Endormir la liseuse suffit pour que ses positions et statuts soient à jour, où que l'on soit dans l'interface. Remplace, sur ce point, le non-objectif « Synchro à la mise en veille depuis l'accueil » de `2026-12-28-sync-livre-ouvert-design.md`.

## Ce qui change

- Toute mise en veille lance la passe légère du livre ouvert (positions et statuts, ni téléchargement ni recherche de mise à jour) : depuis l'accueil, un livre hors reader-hub, une autre bibliothèque ou une application.
- Mêmes règles : 20 s au plus, radio jamais allumée en Wi-Fi « Éteint », rien n'est tenté quand les synchros automatiques sont en pause. Le bandeau de l'écran de veille (#137) vaut pour toutes ces veilles.
- Une synchro complète déjà en cours n'est plus interrompue : elle dispose des 20 s, puis la radio est coupée.
- Un relevé lu avant que la bibliothèque ait reçu la dernière réponse ne vaut pas pour les livres que cette réponse a déplacés : sinon leur ancienne page passerait pour un geste du lecteur et écraserait la position d'une autre liseuse. Les autres livres du relevé sont enregistrés. Vaut pour toute synchro, pas seulement la veille.
- Une autre bibliothèque est sélectionnée : les positions envoyées sont lues dans celle de reader-hub, chargée depuis le disque, jamais dans celle affichée. Si elle ne se charge pas, la synchro part sans relevé, et une trace le dit.
- Sous l'écran de veille, rien d'autre que lui n'est dessiné. Sinon, chaque étape de la synchro redessine la barre de l'accueil, donc la couverture par-dessus, rouverte à chaque fois. Le réveil redessine déjà tout.

## Non-objectifs

- Le réveil : il ne synchronise toujours qu'avec un livre reader-hub ouvert.
- Le Kindle Voyage, qui a son propre chemin de veille.
- Sans `[reader-hub]` dans `Settings.toml`, la veille reste sans synchro ni bandeau.

## Contrepartie acceptée

La radio s'allume à chaque veille, en général 6 à 8 s. Hors de portée, la première veille attend 20 s ; les suivantes n'attendent plus, les synchros automatiques étant en pause.

## Approches

1. **Étendre la synchro de veille existante** : retenue. Un seul chemin de veille, les mêmes règles partout.
2. **Couper une synchro complète en cours, puis lancer la légère** : endort plus vite, mais laisse plus souvent des téléchargements inachevés, et demande de savoir interrompre une requête. Écartée.
3. **Ne synchroniser que si la bibliothèque reader-hub est sélectionnée** : plus simple, mais ne couvre pas « toute mise en veille ». Écartée.

Pour les dessins sous l'écran de veille : le filtre est posé une fois, là où la file de rendu est traitée, plutôt que dans l'accueil, car l'indicateur Wi-Fi a le même effet.
