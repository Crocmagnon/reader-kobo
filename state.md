# Wi-Fi plus lent à se connecter que dans Nickel (issue #79)

https://github.com/Crocmagnon/reader-kobo/issues/79

- [x] Lecture du code (2026-12-19) : `scripts/wifi-enable.sh`, `crates/plato/src/app.rs` (`run_wifi_script`, `read_radio`), `crates/core/src/wifi_events.rs`.
- [x] Mesurer sur la liseuse où part le temps (2026-12-19, horodatages dans `wifi-enable.sh` édité par USB).
- [x] Corriger, mesurer à nouveau (2026-12-19, d2abf05) : Colour 5,6 à 6,0 s au lieu de 14,2 à 14,8 s ; PR https://github.com/Crocmagnon/reader-kobo/pull/81.
- [x] Revue indépendante (Opus, fusionnable sur d2abf05) ; PR #81 fusionnée le 2026-12-19 (0540ecf), issue #79 fermée.
- [ ] Suite (branche `fix/wifi-dhcp-wait-followup`) : remarques du relecteur, second `killall -q udhcpc` dans `wifi-disable.sh` (course enable/disable) et ligne `wifi: … associated, starting DHCP` / `not associated, starting DHCP anyway` dans `info.log` ; le `sleep 1` MediaTek reste (plantages sans lui). À essayer sur la liseuse, puis PR, relecture, fusion.

**Next step** : cause probable trouvée : à froid, Nickel charge les modules puis lance `/usr/bin/wmt_launcher -p /lib/firmware` (threads `mtk_stp_psm`, `mtk_stp_btm`, `mtk_wmtd` ensuite), avant d'allumer le Wi-Fi ; notre script ne lance jamais `wmt_launcher` et le noyau plante sur `echo 1 > /dev/wmtWifi` (trace synchronisée). Préexistant, pas dû à #81. Essai en cours sur la Colour : son `wifi-enable.sh` (main + trace) lance `wmt_launcher` s'il ne tourne pas, attend `[mtk_wmtd]` (5 s max). Gabriel : Wi-Fi coupé dans Nickel, arrêt complet, lancer Reader hub, dire si ça plante, rebrancher. Lire `.adds/reader-kobo/wifi-trace.log` et `wifi-dmesg.log`. Si OK : tester le retour à Nickel et l'allumage du Wi-Fi dans Nickel (launcher déjà lancé) ; puis reporter dans `scripts/wifi-enable.sh` (branche de suite ou nouvelle PR), corriger le commentaire « Nickel loads these at boot ». À la fin, retirer de la liseuse `.adds/diag-wifi.sh`, `.adds/nm/diag-wifi`, `.adds/diag-wifi-*.txt`, `wifi-trace.log`, `wifi-dmesg.log`, et remettre le script du dépôt.

**Essai sans `sleep 1` (2026-12-19)** : 1re connexion OK et plus rapide (route à +4,9 s ; `7 9 1` prend 1,25 s à lui seul) ; ensuite la liseuse plante et redémarre au lancement de reader-kobo, quand le Wi-Fi s'allume (constat de Gabriel). `info.log` s'arrête à 13:33:40, sans « starting Plato » : écritures perdues au plantage. Conclusion : le `sleep 1` est nécessaire (non prouvé par le journal, seul changement fait).

**Diagnostic prouvé (3/3, 2026-12-19)** : 1er DISCOVER à +2,5 s, association `COMPLETED` à +3,6 s, 2e DISCOVER 10 s après le 1er (`-T10`), bail à +14,2 s. Perte ~8,5 s. Nickel : ~6 s. Correctif : `udhcpc` lancé quand `wpa_state=COMPLETED` (sous-shell en arrière-plan, quitte si wpa_supplicant s'arrête, 30 s max puis lance quand même).

Later : un disable puis enable très rapide pendant l'attente peut laisser deux `udhcpc` (l'ancienne attente voit le nouveau wpa_supplicant) ; bénin, le disable suivant les tue.

**Decisions** : aucune.

**Blocked** : aucun.

## En cours



## Pour l'utilisateur, non lu

- Demandé : Wi-Fi coupé dans Nickel, arrêt complet, lancer Reader hub, dire si ça plante, rebrancher. Cause probable : `wmt_launcher` jamais lancé par notre script à froid. Plantage préexistant, pas dû à #81. Retrait du `sleep 1` abandonné.

- PR #81 fusionnée (connexion Colour 5,6 à 6,0 s au lieu de ~14 s) ; H₂O non essayée. Suite préparée : second `killall` et ligne de journal (remarques du relecteur).
