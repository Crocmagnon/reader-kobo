Date: 2026-12-28 · Status: accepted

# Ne plus essayer sur liseuse ce que l'émulateur vérifie

## Context

Chaque PR qui touchait au code demandait un essai de Gabriel sur ses liseuses, y compris pour ce que les scénarios de bout en bout (`tools/e2e`) vérifient déjà. Depuis #145, la CI lance ces scénarios sur chaque PR qui change autre chose que la doc.

L'émulateur partage `crates/core` avec la Kobo : interface, lecture, synchro, enchaînement de la veille. Il a sa propre boucle principale : celle de la Kobo (`crates/plato/src/app.rs`), les scripts Wi-Fi et de veille, l'encre, l'éclairage, la batterie et l'étui n'y sont pas exercés.

## Decision

Un essai sur liseuse n'est demandé que si la PR change ce qui y est installé et touche à ce que l'émulateur n'exerce pas, à l'aspect ou à la vitesse ressentie, ou si aucun test ni scénario n'échoue sans elle. La règle est dans `CLAUDE.md`. Un cas non couvert que l'émulateur peut jouer devient un scénario.

| Vérifié par les scénarios | Reste sur liseuse |
|---|---|
| Question de position (« Y aller », « Rester ici », toucher à côté), y compris au réveil | Aspect sur l'encre : icônes, bandeau, couverture de veille |
| Signets ouverts et quittés pendant la lecture | Vrai Wi-Fi : connexion, durée |
| Veille sans réseau ou serveur injoignable, depuis l'accueil, pendant une synchro complète | Endormissement réel, éclairage, étui, charge |
| Enchaînement des messages | Lenteur ressentie, copie de livres par USB, installation d'une mise à jour |

## Rejected options et pourquoi

- **Garder l'essai pour toute PR de code** : refait à la main ce que la CI prouve à chaque passage.
- **Supprimer tous les essais** : un défaut de la boucle principale de la Kobo ou du matériel passerait inaperçu.

## Consequences

- Un défaut visible seulement sur la Kobo, dans une PR qui n'y touche pas en apparence, ne sera vu qu'à l'usage.
- Le partage dépend de ce que l'émulateur exécute : si la boucle principale devient commune, la liste de `CLAUDE.md` se réduit.
- 2026-12-29 (#152) : l'émulateur exécute la boucle principale de la Kobo. De `crates/plato`, il ne reste à essayer sur liseuse que `kobo.rs`, `main.rs` et les cas de la boucle que l'émulateur ne déclenche pas : étui, charge, batterie, partage USB, horloge de réveil, gestes à deux doigts, sens des boutons, retour du monochrome, du tramage et de l'inversion.
- 2026-12-29 (#157) : `crates/plato/tests/main_loop.rs` exécute la boucle pour l'étui, la veille sur le chargeur et la batterie faible. De ces cas, il ne reste à essayer sur liseuse que le branchement et le débranchement du câble, et ce que l'extinction affiche et enregistre. Le matériel lui-même (`battery`, `frontlight`, `input`…) reste à essayer.
- 2026-12-31 (#213) : `crates/plato/tests/main_loop.rs` exécute aussi le branchement et le débranchement du câble, l'acceptation du partage USB et l'extinction au bouton. Ne sont plus à essayer sur liseuse : ces cas de la boucle, ni ce que l'extinction affiche et enregistre. Le matériel, les scripts de partage USB, l'aspect et la rotation rétablie au partage restent à essayer.
