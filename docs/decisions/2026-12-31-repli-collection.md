# Collection disparue ou vide : le repli de la X4 Pro

Date: 2026-12-31 · Status: accepted

## Contexte

Une synchro peut retirer ou vider la collection affichée : la liste restait vide, sans un mot.

## Décision

La règle de la X4 Pro (`restoreView`) : la collection, sinon son groupe, sinon tout, selon les
documents du manifeste, téléchargés ou non. Si rien n'a de document, on reste où l'on est tant
que le dossier existe. Elle est dans `Library::fallback_dir`, appliquée ici après chaque manifeste
reçu, pas quand le lecteur choisit un dossier : une collection vide reste consultable.

## Option écartée

Ne se replier que si la synchro vient de vider le dossier : il faudrait retenir son contenu
d'avant, et la X4 Pro ne le fait pas.

## Conséquences

Une collection vide choisie à la main est quittée à la synchro suivante.
