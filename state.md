# Lien web : QR code et « Ajouter à Readeck » sans menu

- [x] Overlay QR avec bouton « Ajouter à Readeck », menu de lien supprimé (2026-12-19, bb6f25e)
- [x] Relecture sur bb6f25e : overlay non dessiné (corrigé, af87f16, `is_background`)
- [x] URL trop longue pour un QR : overlay sans QR avec URL et bouton, pas d'ajout automatique, demande de Gabriel (2026-12-19, 1b0f80b)
- [x] Installé sur la Libra Colour (build de 1b0f80b, 2026-12-19)
- [x] Re-relecture (Opus) de bb6f25e à 1b0f80b : fusionnable (2026-12-19)
- [ ] Essai sur la liseuse par Gabriel (label `à tester` sur la PR)
- [ ] Merge squash par la session principale

**Next step** : attendre l'essai de Gabriel sur la Libra Colour, puis fusionner (`--match-head-commit` sur la tête si le diff depuis 1b0f80b ne touche que state.md).

**Decisions** : sans reader-hub, comportement inchangé (file `external_urls_queue`, pas de QR).

Branche `link-qr-direct`, PR https://github.com/Crocmagnon/reader-kobo/pull/77

## En cours
- Note : `tools/kobo-build.sh` casse l'édition de liens des tests sur l'hôte ; relancer `tools/dev-env.sh` après.

## Pour l'utilisateur, non lu
- Re-relecture passée sur 1b0f80b : seul ton essai sur la liseuse bloque la fusion.
- PR 77 installée sur la Libra Colour, à essayer (voir la section « À tester » de la PR). Ancien binaire sauvegardé dans le scratchpad de la session (plato.before).
