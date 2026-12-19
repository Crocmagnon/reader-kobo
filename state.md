# Rotation : le livre recule en passant du paysage au portrait

Issue : https://github.com/Crocmagnon/reader-kobo/issues/118. Branche `fix/rotation-position` (depuis `main` 01a632d), pas encore poussée.

## Étapes

- [x] Branche `fix/rotation-position` depuis `main` à jour (2026-12-19, 01a632d).
- [x] Diagnostic Opus (2026-12-19) : `Reader::resize` (`crates/core/src/view/reader/mod.rs` ~5955) remplace la position par le début de la page qui contient l'ancien début de page dans la nouvelle mise en page (`resolve_location(Exact)`), toujours `<=` ; chaque rotation repart de là, d'où un recul cumulatif (mesuré : 3227 → 1404 en 5 allers-retours sur `contrib/unicode_test.epub`).
- [x] Test reproducteur `ac322d5` (échoue : `[3227, 2896, 2507, 2171, 1797, 1404]` au lieu de `3227` ×6), correctif `9fb8366` (test vert, `cargo test -p plato-core --lib` 347/347, `cargo build` OK) — 2026-12-19.
- [ ] Relecture Opus indépendante (skill `relecture`) sur `9fb8366` : en cours.
- [ ] Pousser, ouvrir la PR (`gh repo set-default Crocmagnon/reader-kobo` déjà fait ? vérifier), « Fixes #118 ».
- [ ] Build, copie sur la Libra Colour (lire `.kobo/version` du point de montage avant d'écrire), essai par Gabriel : plusieurs allers-retours paysage-portrait, la page doit rester la même.
- [ ] Merge selon `CLAUDE.md`.

**Next step** : attendre la relecture Opus ; corriger ce qu'elle trouve dans le périmètre, puis pousser et ouvrir la PR.

**Decisions** :
- Correctif minimal : une ancre de position gardée en mémoire dans `Reader` (`relayout_anchor`), invalidée dès que l'utilisateur navigue (la page courante ne correspond plus à celle obtenue). ADR : `docs/decisions/2026-12-19-ancre-de-position-a-la-rotation.md`.
- Log de `resize` en `eprintln!` (comme le reste de `plato-core`, où `tracing` n'est actif qu'avec des features de profilage). `relayout_position` vit dans `crates/core/src/document/mod.rs` (le test a besoin du champ privé `engine` de l'EPUB).
- Hors périmètre : les autres relayouts (taille de police, marges, alignement) ont le même motif de recul ; ils sont notés dans l'ADR, pas corrigés ici.

- Gabriel a confirmé le symptôme (2026-12-19) : le recul s'accumule à chaque alternance. Limite non testée ; à la lecture du code, elle serait le début du chapitre (non vérifié).

**Blocked** : —

## En cours

- Relecture Opus en arrière-plan de `01a632d..9fb8366`. À son retour : corriger ce qui est dans le périmètre (commits séparés), dire ce qui est rejeté et pourquoi ; puis push, PR « Fixes #118 », build et copie sur la Libra Colour pour l'essai de Gabriel. S'il n'est plus listé par `ListAgents` sans avoir rendu compte : relancer avec la même consigne (skill `relecture`, verdict avec SHA).

## Pour l'utilisateur, non lu

- Rotation (#118) : cause trouvée. Après une rotation, la liseuse se replace sur le début de la page qui contient l'ancien début de page, donc légèrement en arrière. La rotation suivante repart de cette position, et le recul s'accumule. Correctif en cours : garder une ancre fixe tant qu'on ne tourne pas de page. (Vu par Gabriel, avec la limite probable au début du chapitre.)
