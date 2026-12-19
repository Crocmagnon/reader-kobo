# Wi-Fi plus lent à se connecter que dans Nickel (issue #79)

https://github.com/Crocmagnon/reader-kobo/issues/79

- [x] Lecture du code (2026-12-19) : `scripts/wifi-enable.sh`, `crates/plato/src/app.rs` (`run_wifi_script`, `read_radio`), `crates/core/src/wifi_events.rs`.
- [x] Mesurer sur la liseuse où part le temps (2026-12-19, horodatages dans `wifi-enable.sh` édité par USB).
- [ ] Corriger, mesurer à nouveau, PR.

**Next step** : Gabriel refait 3 connexions sur la Colour avec le correctif (branche `fix/wifi-dhcp-after-association`, non committé) ; relire les `wifi-timing:` d'`info.log` (après 13:26:25). Puis remettre sur la liseuse le `scripts/wifi-enable.sh` du dépôt (sans horodatages), CHANGELOG, commit, PR, revue indépendante (Opus, skill `relecture`), essai sur la H₂O aussi si possible.

**Diagnostic prouvé (3/3, 2026-12-19)** : 1er DISCOVER à +2,5 s, association `COMPLETED` à +3,6 s, 2e DISCOVER 10 s après le 1er (`-T10`), bail à +14,2 s. Perte ~8,5 s. Nickel : ~6 s. Correctif : `udhcpc` lancé quand `wpa_state=COMPLETED` (sous-shell en arrière-plan, quitte si wpa_supplicant s'arrête, 30 s max puis lance quand même).

Later : un disable puis enable pendant l'attente peut laisser deux `udhcpc` (l'ancienne attente voit le nouveau wpa_supplicant).

**Decisions** : aucune.

**Blocked** : attente des 3 connexions avec le correctif.

## Pour l'utilisateur, non lu

- Demandé : éjecter, 3 connexions avec le correctif, rebrancher.
