# Lien web : QR code et « Ajouter à Readeck » sans menu

- [x] Overlay QR avec bouton « Ajouter à Readeck », menu de lien supprimé (2026-12-19, bb6f25e)
- [x] Relecture sur bb6f25e : overlay non dessiné (corrigé, af87f16, `is_background`)
- [x] URL trop longue pour un QR : overlay sans QR avec URL et bouton, pas d'ajout automatique, demande de Gabriel (2026-12-19, 1b0f80b)
- [x] Installé sur la Libra Colour (build de 1b0f80b, 2026-12-19)
- [ ] Re-relecture (Opus) de bb6f25e à 1b0f80b
- [ ] Essai sur la liseuse par Gabriel (label `à tester` sur la PR)
- [ ] Merge squash par la session principale

**Next step** : traiter la re-relecture, puis attendre l'essai de Gabriel sur la Libra Colour.

**Decisions** : sans reader-hub, comportement inchangé (file `external_urls_queue`, pas de QR).

Branche `link-qr-direct`, PR https://github.com/Crocmagnon/reader-kobo/pull/77

## En cours
- Re-relecteur Opus (même agent que la première relecture) sur 1b0f80b : corriger ce qu'il trouve ; si perdu, relancer un relecteur avec le skill `relecture` sur bb6f25e..head.
- Note : `tools/kobo-build.sh` casse l'édition de liens des tests sur l'hôte ; relancer `tools/dev-env.sh` après.

## Pour l'utilisateur, non lu
- PR 77 installée sur la Libra Colour, à essayer (voir la section « À tester » de la PR). Ancien binaire sauvegardé dans le scratchpad de la session (plato.before).
