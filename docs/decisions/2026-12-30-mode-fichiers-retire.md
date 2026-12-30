# Retirer le mode « fichiers » des bibliothèques

Date: 2026-12-30 · Status: accepted

## Context

Une bibliothèque pouvait être en `mode = "database"` (liste dans `.metadata.json`) ou `"filesystem"` (liste lue sur le disque). Aucune des trois liseuses n'utilise le second (#208). Les deux modes rangent les états de lecture au même endroit, `.reading-states/<empreinte>.json`.

## Decision

Le réglage `mode` est retiré : sa valeur est ignorée, puis effacée à l'enregistrement suivant. Une ancienne bibliothèque « fichiers » devient une bibliothèque à liste ; l'import la remplit et chaque livre reprend son état par son empreinte.

Pour éviter deux pertes à la conversion, l'import change sur deux points :

- quand un livre disparaît, seuls son état et sa vignette sont effacés, plus tous ceux absents de la liste : un livre laissé hors de la liste (format non accepté, fichier caché) garde son état ;
- quand un fichier a été remplacé sous le même nom et qu'un état existe pour sa nouvelle empreinte, cet état n'est pas écrasé par celui de la liste en retard.

## Rejected options et pourquoi

- **Convertir explicitement `"filesystem"` en `"database"`** : garderait un réglage à une seule valeur.
- **Mettre de côté une ancienne `.metadata.json` à la conversion** : demande de se souvenir de l'ancien mode, pour le seul cas que le second point ci-dessus couvre.

## Consequences

- Les états et les vignettes sans livre ne sont plus balayés en bloc : ils restent sur le disque (quelques Ko par état, une image PNG par vignette), sans borne ni moyen de les nettoyer depuis la liseuse.
- Une bibliothèque convertie ne montre que les formats acceptés et les fichiers non cachés, et reste vide jusqu'à un import (automatique au démarrage, sauf `startup-trigger = false`).
- Deux fichiers de même empreinte partageaient un état en mode « fichiers » ; à l'import, un seul le garde, le premier rencontré.

## Later

- Ancienne bibliothèque « fichiers » qui a gardé une liste en retard : un fichier renommé, à la date décalée d'une seconde (précision de FAT32), reprend l'état de la liste, qui écrase le plus récent.
- Un état illisible sans livre, à l'empreinte même d'un fichier remplacé, l'emporte sur l'état lisible de la liste : le livre est signalé perdu.
