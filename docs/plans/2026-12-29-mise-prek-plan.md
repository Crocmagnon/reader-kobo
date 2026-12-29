# mise, prek et CI uniformes (#172)

But : les mêmes versions d'outils et les mêmes tâches sur le poste, dans les hooks de commit et en CI, définies une seule fois dans `mise.toml`.

Décidé avec Gabriel le 2026-12-29 : MuPDF installé par mise, CI par mise, hooks prek qui appellent les tâches mise, Clippy dans `lint`.

## Approches

- **Retenue : `mise.toml` porte versions et tâches ; prek et la CI appellent `mise run`.** Même modèle que reader-hub.
- Hooks prek avec leurs propres commandes : deux définitions à garder d'accord.
- `shellcheck` seul au commit : un test cassé attendrait la CI.

## PR 1 : poste, hooks, workflows de tests

- [x] `mise.toml`, outils : Rust 1.99.1 (avec `clippy`), prek 0.6.1, shellcheck 0.11.0, et `http:mupdf` 1.27.0 : sources, `sha256:ae2442416de499182d37a526c6fa2bacc7a3bed5a888d113ca04844484dfe7c6`, `strip_components = 1`, compilées par `postinstall` avec les options `make` de `tools/dev-env.sh`. Une copie pour tous les worktrees (18 s, 300 Mo, essayé).
- [x] `mise.toml`, tâches : `setup`, `lint` (`lint:shell`, `lint:rust`), `test` (`test:rust`, `test:scripts`), `emulator`, `e2e`, `build`. Celles qui compilent pour le poste dépendent d'une tâche qui compile `mupdf_wrapper.c` et pose les liens dans `target/mupdf_wrapper/Linux`, sautée quand elle est à jour. `setup` signale les paquets système manquants et lance `prek install --allow-missing-config` : les hooks valent pour tous les worktrees du clone, dont des branches sans configuration. `tools/dev-env.sh` disparaît.
- [x] Clippy : `-D warnings -A clippy::style -A clippy::complexity`, options sur la ligne de commande et non dans `Cargo.toml`, qui reste identique à celui de l'amont. Les 52 avertissements sont corrigés dans un commit à part, sans changer le comportement. `misnamed_getters` (`framebuffer/kobo1.rs`, `kobo2.rs`) : `allow` avec sa raison, sauf bug prouvé.
- [x] `shellcheck -S warning` sur les scripts shell suivis par git, hors `thirdparty` et `tools/kindle-*` : 5 avertissements à corriger.
- [x] `.pre-commit-config.yaml` : hooks locaux qui lancent `mise run lint:shell`, `lint:rust`, `test:rust`, `test:scripts`, filtrés par fichiers.
- [x] CI : `jdx/mise-action` épinglée par SHA remplace l'installation de Rust et le cache MuPDF de `host-build`. Le job `cargo-test` garde son nom (contrôle obligatoire) et lance `prek run --all-files`. `contrib tests` ne garde que BusyBox ash. `e2e` passe par `mise run e2e`.
- [x] Renovate : gestionnaire `mise` activé.
- [x] `doc/BUILD.md`, `README.md`, `tools/e2e/README.md`, `CLAUDE.md` à jour, dont : changer les options `make` de MuPDF demande `mise install --force http:mupdf`.
- [x] `CLAUDE.md` : une section « Commands » courte, par situation, pour que les sessions suivantes sachent quoi utiliser quand (demandé par Gabriel).

## PR 2 : outils de compilation Kobo

- [x] koxtoolchain `kobov4` 2026.08 et `patchelf` 0.19.3 installés par mise avec somme de contrôle, comme outils de la tâche `build` : seul un build les télécharge, et tout reste dans `mise.toml` (pas d'environnement mise à part). Version écrite en dur dans les URL (`{{ version }}` n'y est pas accepté), sans Renovate.
- [x] `tools/kobo-build.sh` et `reader-kobo-release.yml` les utilisent ; `~/.cache/kobo-tc` ne sert plus. Rust de la release vient aussi de `mise.toml`.
- [x] Le `dist/` obtenu est comparé à celui d'avant : les 216 fichiers sont identiques.

## Plus tard

- `rustfmt`, Clippy style et complexité : avec la décision du hard fork (#149).
- `cargo-deny` : pas dans `lint`, un avis publié bloquerait la CI sans changement de code.
- Paquets système : pacman ou apt.
