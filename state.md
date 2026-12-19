# Wi-Fi plus lent à se connecter que dans Nickel (issue #79)

https://github.com/Crocmagnon/reader-kobo/issues/79

- [x] Lecture du code (2026-12-19) : `scripts/wifi-enable.sh`, `crates/plato/src/app.rs` (`run_wifi_script`, `read_radio`), `crates/core/src/wifi_events.rs`.
- [x] Mesurer sur la liseuse où part le temps (2026-12-19, horodatages dans `wifi-enable.sh` édité par USB).
- [x] Corriger, mesurer à nouveau (2026-12-19, d2abf05) : Colour 5,6 à 6,0 s au lieu de 14,2 à 14,8 s ; PR https://github.com/Crocmagnon/reader-kobo/pull/81.
- [x] Revue indépendante (Opus, fusionnable sur d2abf05) ; PR #81 fusionnée le 2026-12-19 (0540ecf), issue #79 fermée.
- [ ] Suite (branche `fix/wifi-dhcp-wait-followup`) : remarques du relecteur, second `killall -q udhcpc` dans `wifi-disable.sh` (course enable/disable) et ligne `wifi: … associated, starting DHCP` / `not associated, starting DHCP anyway` dans `info.log` ; plus, selon l'essai, retrait du `sleep 1` MediaTek. À essayer sur la liseuse, puis PR, relecture, fusion.

**Next step** : à la rebranche de la Colour, lire les `wifi-timing:` d'`info.log` après la ligne 3438 (essai sans `sleep 1`, 5 connexions dont une après redémarrage). Puis mettre sur la liseuse le `wifi-enable.sh` de la branche de suite (avec ou sans sleep selon l'essai) et son `wifi-disable.sh`, faire essayer, ouvrir la PR.

**Diagnostic prouvé (3/3, 2026-12-19)** : 1er DISCOVER à +2,5 s, association `COMPLETED` à +3,6 s, 2e DISCOVER 10 s après le 1er (`-T10`), bail à +14,2 s. Perte ~8,5 s. Nickel : ~6 s. Correctif : `udhcpc` lancé quand `wpa_state=COMPLETED` (sous-shell en arrière-plan, quitte si wpa_supplicant s'arrête, 30 s max puis lance quand même).

Later : un disable puis enable très rapide pendant l'attente peut laisser deux `udhcpc` (l'ancienne attente voit le nouveau wpa_supplicant) ; bénin, le disable suivant les tue.

**Decisions** : aucune.

**Blocked** : aucun.

## En cours

- Essai sans `sleep 1` sur la Colour : son `wifi-enable.sh` est la variante chronométrée sans sleep (celui de la PR : `/home/gaugendre/.cache/claude-tmp/claude-1000/s/824408248924/scratchpad/wifi-enable.sh.pr`). Lire les `wifi-timing:` d'`info.log` après la ligne 3438, chercher `gave up` ou une interface absente ; puis remettre le script de la PR.


## Pour l'utilisateur, non lu

- Demandé : éjecter, 5 connexions (dont une après redémarrage) avec la variante sans `sleep 1`, rebrancher.

- PR #81 fusionnée (connexion Colour 5,6 à 6,0 s au lieu de ~14 s) ; H₂O non essayée. Suite préparée : second `killall` et ligne de journal (remarques du relecteur).
