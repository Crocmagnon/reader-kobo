# Le « lu » renvoyé après une restauration peut effacer un « non lu » fait ailleurs

Date: 2027-01-01 · Status: accepted

## Contexte

reader-hub restauré à une sauvegarde peut avoir perdu un « lu » sans qu'aucune révision recule.
La liseuse le renvoie dès qu'un livre est « lu » chez elle et pas sur le serveur, sans changement
de statut en file ni en vol, et que le cycle du serveur ne dépasse pas le sien (issue #307, règle
convenue avec reader-hub).

## Décision

Accepter ce cas : serveur restauré à un cycle antérieur, puis « non lu » fait ailleurs avant la
synchro de la Kobo. Les deux cycles ont le même numéro et le « lu » efface ce « non lu ».

## Options écartées

- Distinguer les deux cycles : le protocole n'a rien qui identifie une restauration, il faudrait
  le changer dans reader-hub et ses deux clients pour un cas très rare.

## Conséquences

Le « non lu » est à refaire.
