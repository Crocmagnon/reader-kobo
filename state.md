# Wi-Fi plus lent à se connecter que dans Nickel (issue #79)

https://github.com/Crocmagnon/reader-kobo/issues/79

- [x] Lecture du code (2026-12-19) : `scripts/wifi-enable.sh`, `crates/plato/src/app.rs` (`run_wifi_script`, `read_radio`), `crates/core/src/wifi_events.rs`.
- [x] Mesurer sur la liseuse où part le temps (2026-12-19, horodatages dans `wifi-enable.sh` édité par USB).
- [x] Corriger, mesurer à nouveau (2026-12-19, d2abf05) : Colour 5,6 à 6,0 s au lieu de 14,2 à 14,8 s ; PR https://github.com/Crocmagnon/reader-kobo/pull/81.
- [x] Revue indépendante (Opus, fusionnable sur d2abf05) ; PR #81 fusionnée le 2026-12-19 (0540ecf), issue #79 fermée.
- [ ] Suite (branche `fix/wifi-dhcp-wait-followup`) : remarques du relecteur, second `killall -q udhcpc` dans `wifi-disable.sh` (course enable/disable) et ligne `wifi: … associated, starting DHCP` / `not associated, starting DHCP anyway` dans `info.log` ; le `sleep 1` MediaTek reste (plantages sans lui). À essayer sur la liseuse, puis PR, relecture, fusion.

**Next step** : enquête par shell, approuvée par Gabriel le 2026-12-19 (approbation donnée avant tout `/clear` : la redemander en une ligne après reprise). Sur la liseuse : `.adds/nm/diag-shell` (« Shell diag (on) » : `tcpsvd` port 2023, `sh -i` root sans authentification ; « Shell diag (off) » ; « Adresse IP »). Gabriel : redémarrer (NickelMenu relit sa config), Wi-Fi allumé dans Nickel, « Shell diag (on) », donner l'IP. Puis depuis ici : `ncat <ip> 2023` (commandes en lecture seule : `ls /usr/bin/wmt* /dev/wmt* /dev/stp* /proc/driver`, scripts de `/etc`, `strings` de nickel autour de wmt), trouver la séquence d'initialisation à froid. À la fin : « Shell diag (off) », retirer `.adds/nm/diag-shell`, `.adds/nm/diag-wifi`, `.adds/diag-wifi*`, `reader-kobo/wifi-*.log`.

**Plantage à froid (Libra Colour), état** : Wi-Fi coupé dans Nickel au démarrage → modules MediaTek non chargés, `wmt_launcher` absent, `/proc/driver/wmt_dbg` n'existe pas (« nonexistent directory » dans info.log), et `echo 1 > /dev/wmtWifi` fait planter le noyau. Lancer `wmt_launcher -p /lib/firmware` nous-mêmes ne suffit pas : aucun thread `mtk_stp_*`/`mtk_wmtd` en 7 s, aucun message noyau, plantage identique (2 essais sur 2 ; l'essai « réussi » avait le Wi-Fi de Nickel resté allumé, donc pas de `SwitchOn`). Nickel fait quelque chose de plus (peut-être `wmt_loader` ou une détection de puce avant le launcher), invisible sans shell. Préexistant, pas dû à #81.

**Essai sans `sleep 1` (2026-12-19)** : 1re connexion OK et plus rapide (route à +4,9 s ; `7 9 1` prend 1,25 s à lui seul) ; ensuite la liseuse plante et redémarre au lancement de reader-kobo, quand le Wi-Fi s'allume (constat de Gabriel). `info.log` s'arrête à 13:33:40, sans « starting Plato » : écritures perdues au plantage. Conclusion : le `sleep 1` est nécessaire (non prouvé par le journal, seul changement fait).

**Diagnostic prouvé (3/3, 2026-12-19)** : 1er DISCOVER à +2,5 s, association `COMPLETED` à +3,6 s, 2e DISCOVER 10 s après le 1er (`-T10`), bail à +14,2 s. Perte ~8,5 s. Nickel : ~6 s. Correctif : `udhcpc` lancé quand `wpa_state=COMPLETED` (sous-shell en arrière-plan, quitte si wpa_supplicant s'arrête, 30 s max puis lance quand même).

Later : un disable puis enable très rapide pendant l'attente peut laisser deux `udhcpc` (l'ancienne attente voit le nouveau wpa_supplicant) ; bénin, le disable suivant les tue.

**Decisions** : enquête par shell root sur le réseau local (B) plutôt que le garde-fou (A), choix de Gabriel le 2026-12-19.

**Blocked** : aucun.

## En cours



## Pour l'utilisateur, non lu

- Demandé : redémarrer la Colour, Wi-Fi allumé dans Nickel, « Shell diag (on) », donner l'IP (« Adresse IP »). En attendant le correctif : laisser le Wi-Fi allumé dans Nickel.
- #79 corrigé (PR #81 fusionnée) ; le plantage à froid est un autre bug, préexistant.

- PR #81 fusionnée (connexion Colour 5,6 à 6,0 s au lieu de ~14 s) ; H₂O non essayée. Suite préparée : second `killall` et ligne de journal (remarques du relecteur).
