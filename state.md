# Lien web : QR code et « Ajouter à Readeck » sans menu

- [x] Overlay QR avec bouton « Ajouter à Readeck », menu de lien supprimé (2026-12-19, bb6f25e)
- [ ] Relecture indépendante (Opus) sur bb6f25e
- [ ] Essai sur la liseuse par Gabriel (label `à tester` sur la PR)
- [ ] Merge squash par la session principale

**Next step** : traiter le retour du relecteur, puis attendre l'essai sur la liseuse.

**Decisions** : sans reader-hub, comportement inchangé (file `external_urls_queue`, pas de QR).

Branche `link-qr-direct`, PR https://github.com/Crocmagnon/reader-kobo/pull/77

## En cours
- Relecteur Opus sur la PR 77 (head bb6f25e) : corriger ce qu'il trouve dans le périmètre ; si perdu, relancer un relecteur avec le skill `relecture`.

## Pour l'utilisateur, non lu
- PR 77 ouverte, à essayer sur la liseuse (voir la section « À tester » de la PR).
