# Mises à jour : une vérification par jour, la version trouvée gardée

Date: 2026-12-31 · Status: accepted

## Context

La vérification automatique, après une synchro réussie, partait au plus une fois par heure, comptée
en mémoire : elle repartait à chaque lancement. Les deux liseuses passent à une fois par jour
(reader-hub, comparaison des liseuses, K18 ; X4 Pro : reader-xteink #140). L'annonce « màj » ne
vivait qu'en mémoire : sans nouvelle vérification au lancement, elle disparaissait jusqu'à 24 h.

## Decision

- Le fichier d'état garde la date (heure murale) de la dernière vérification qui a eu une réponse, du
  menu comprise, et la version que reader-hub avait alors. Une vérification en échec ne compte pas :
  elle est retentée à la synchro complète réussie suivante.
- Au lancement, cette version est annoncée comme après une vérification, sans interroger reader-hub,
  si elle vaut toujours d'être proposée (plus récente que l'installée, pas refusée par un retour
  arrière).
- Une date en avance sur l'horloge (horloge fausse ou reculée) ne retarde rien.

## Rejected options and why

- Ne garder la date que quand il n'y a rien à installer, pour revérifier au lancement : une mise à
  jour en attente referait une vérification à chaque lancement.

## Consequences

Une version publiée juste après une vérification n'est annoncée que le lendemain ; le menu la trouve
aussitôt. L'annonce au lancement peut nommer une version remplacée depuis : le menu revérifie avant
de demander confirmation. Elle s'affiche aussi quand une autre bibliothèque que celle de reader-hub
est choisie, où le menu n'a pas d'entrée de mise à jour.
