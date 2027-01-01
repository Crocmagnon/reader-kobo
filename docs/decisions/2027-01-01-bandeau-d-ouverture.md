# À l'ouverture d'un livre, le bandeau suit la règle du réveil

Date: 2027-01-01 · Status: accepted

## Context

Ouvrir un livre de reader-hub demande sa position (`2026-12-31-position-a-l-ouverture.md`), sans
dire comment la synchro se termine : au mieux « Wi-Fi connecté · … », même serveur arrêté (issue
#329).

## Decision

La règle de `2026-12-31-bandeau-de-reveil.md` vaut aussi à l'ouverture. Rien non plus quand
aucune synchro n'est faite, la dernière, réussie, datant d'une minute ou moins.

## Rejected options and why

- Redire « Synchronisé à… » quand la synchro récente suffit : un bandeau à chaque livre ouvert
  depuis la liste, juste après la synchro de celle-ci.

## Consequences

Un livre ouvert pendant qu'une synchro court déjà, sans attendre le Wi-Fi, n'en montre pas la fin
si elle réussit : le worker ne lit l'ouverture qu'après, et la trouve récente. Si elle échoue, la
synchro lancée alors est dite.
