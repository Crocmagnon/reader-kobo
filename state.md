# Rotation : le livre recule en passant du paysage au portrait

Issue : https://github.com/Crocmagnon/reader-kobo/issues/118. Branche `fix/rotation-position` (depuis `main` 01a632d), pas encore poussée.

## Étapes

- [x] Branche `fix/rotation-position` depuis `main` à jour (2026-12-19, 01a632d).
- [x] Diagnostic Opus (2026-12-19) : `Reader::resize` (`crates/core/src/view/reader/mod.rs` ~5955) remplace la position par le début de la page qui contient l'ancien début de page dans la nouvelle mise en page (`resolve_location(Exact)`), toujours `<=` ; chaque rotation repart de là, d'où un recul cumulatif (mesuré : 3227 → 1404 en 5 allers-retours sur `contrib/unicode_test.epub`).
- [x] Test reproducteur `ac322d5` (échoue : `[3227, 2896, 2507, 2171, 1797, 1404]` au lieu de `3227` ×6), correctif `9fb8366` (test vert, `cargo test -p plato-core --lib` 347/347, `cargo build` OK) — 2026-12-19.
- [x] Relecture Opus sur `9fb8366` (2026-12-19) : 347/347, reproducteur confirmé ; un défaut : l'ancre survit aux autres relayouts (police, marges…) et peut faire sauter du texte (2 cas sur 240 en sonde).
- [x] Retouche `5383b14` (ancre remise à `None` dans 10 chemins de relayout ; 347/347, build OK) + ADR `2357053` — 2026-12-19 ( pas de reproducteur automatisé : il demanderait `Reader` complet, diagnostic déjà prouvé par la sonde de la relecture).
- [x] Re-relecture Opus de `9fb8366..2357053` : fusionnable (2026-12-19).
- [x] PR https://github.com/Crocmagnon/reader-kobo/pull/123, label `à tester` (2026-12-19).
- [ ] Build, copie sur la Libra Colour (lire `.kobo/version` du point de montage avant d'écrire), essai par Gabriel : plusieurs allers-retours paysage-portrait, la page doit rester la même.
- [ ] Merge selon `CLAUDE.md`.

**Next step** : à la fin du build, vérifier `dist/`, puis copier `dist/` dans `.adds/reader-kobo/` de la Libra Colour (montée en `/run/media/gaugendre/KOBOeReader`, `.kobo/version` N428 = Libra Colour ; reader-kobo quitté pendant la copie, cf. README), puis demander l'essai à Gabriel. Après son essai réussi : merge selon `CLAUDE.md` (la relecture vaut pour `2357053` ; les commits suivants ne touchent que `state.md`).

**Decisions** :
- Correctif minimal : une ancre de position gardée en mémoire dans `Reader` (`relayout_anchor`), invalidée dès que l'utilisateur navigue (la page courante ne correspond plus à celle obtenue). ADR : `docs/decisions/2026-12-19-ancre-de-position-a-la-rotation.md`.
- Log de `resize` en `eprintln!` (comme le reste de `plato-core`, où `tracing` n'est actif qu'avec des features de profilage). `relayout_position` vit dans `crates/core/src/document/mod.rs` (le test a besoin du champ privé `engine` de l'EPUB).
- Hors périmètre : les autres relayouts (taille de police, marges, alignement) ont le même motif de recul ; ils sont notés dans l'ADR, pas corrigés ici.

- Gabriel a confirmé le symptôme (2026-12-19) : le recul s'accumule à chaque alternance. Limite non testée ; à la lecture du code, elle serait le début du chapitre (non vérifié).

**Blocked** : —

## En cours

- Build Kobo (`tools/kobo-build.sh` sous `systemd-run` 4G) en arrière-plan, log dans le scratchpad de session (`kobo-build.log`). À la fin : vérifier, copier sur la Libra Colour. Si perdu : relancer `tools/kobo-build.sh` dans le dépôt sur la branche.

## Pour l'utilisateur, non lu

- Rotation (#118) : cause trouvée. Après une rotation, la liseuse se replace sur le début de la page qui contient l'ancien début de page, donc légèrement en arrière. La rotation suivante repart de cette position, et le recul s'accumule. Correctif en cours : garder une ancre fixe tant qu'on ne tourne pas de page. (Vu par Gabriel, avec la limite probable au début du chapitre.)
- Relecture : un défaut rare (ancre réutilisée après un changement de police) corrigé, re-relecture fusionnable. PR #123 ouverte.
