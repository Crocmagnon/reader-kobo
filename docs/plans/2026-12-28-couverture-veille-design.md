# Écran de veille : couverture étirée et image bien orientée

Date : 2026-12-28 · Statut : approuvé par Gabriel. Étude de départ : `2026-12-03-sleep-screen-study.md`.

## But

En veille, Gabriel veut une couverture qui remplit l'écran, sans bandes blanches, et une image
toujours dans sa meilleure orientation, quelle que soit celle du texte.

## Aujourd'hui

`crates/core/src/view/intermission.rs` agrandit l'image jusqu'à ce qu'elle tienne entière dans
l'écran, dans l'orientation du texte, et la centre sur fond blanc (noir à l'extinction).

## Comportement

1. **Orientation.** Une image plus haute que large s'affiche en portrait, une image plus large que
   haute en paysage, une image carrée en portrait. Vaut pour toutes les images des écrans de
   veille, d'extinction et de partage USB : `cover:`, `cover-fill:`, fichier, dossier. Les écrans de
   texte (`logo:`) ne changent pas.
2. **Sens.** Si l'écran est déjà dans l'orientation voulue, son sens est gardé. Sinon : portrait avec
   le logo Kobo en bas (`startup_rotation`), paysage à un quart de tour fixe (`from_canonical(1)`),
   côté à valider sur la liseuse.
3. **Remplissage.** Nouvelle valeur `cover-fill:` des réglages `[intermissions]` : la même
   couverture que `cover:`, étirée à la taille exacte de l'écran. `cover:` et les images
   personnelles restent entières et non déformées. Le réglage par défaut ne change pas.
4. **Limite.** Étirement = rapport entre la plus grande et la plus petite des deux échelles
   (largeur, hauteur). Au-delà de 1,25, l'image reste entière, avec ses bandes. Sur les 80
   couvertures de la bibliothèque de Gabriel, le maximum est 1,22.
5. Sans livre en cours, `cover-fill:` montre le texte, comme `cover:`. Un livre sans couverture
   montre sa première page.

## Comment

On tourne l'image, pas l'écran : le livre n'est pas remis en page et le réveil ne change pas. La
visionneuse d'images fait déjà cette rotation (`Turn`, `turned`) ; elle devient commune.

## Approches

- **Étirer** (choisie par Gabriel sur simulation) : rien n'est perdu, la déformation se voit peu.
- **Agrandir et couper** : des titres et noms d'auteur sont rognés (La Huitième Couleur, $ git commit
  murder), et un seuil sur le pourcentage coupé ne les protège pas.
- **Colorer ou flouter les bandes** : elles restent visibles sur la plupart des couvertures.
- **Tourner l'écran** (`set_rotation`) : remettrait le livre en page à la veille et au réveil. Écarté.

## Retour à une ancienne version

Une version sans `cover-fill:` y lit un chemin inexistant et montre le texte « En veille ».

## Plus tard

- Étirer aussi les images d'un dossier ou d'un fichier.
- Choisir le mode dans les menus.
- Écran tourné juste avant la veille : un changement d'orientation déjà en file quand la veille
  s'affiche pourrait laisser l'image dans l'ancien sens (déduit du code, pas reproduit). La
  correction serait dans `app.rs`, après la PR #128.
- Couverture d'EPUB dont l'en-tête se lit mais pas l'image : la première page prend l'orientation
  de la couverture.
